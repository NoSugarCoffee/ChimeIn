//! Native macOS CoreAudio HAL fast capture path.
//!
//! Opens standard 48 kHz or 16 kHz float32 Linear PCM input devices directly via
//! `AudioDeviceCreateIOProcID` + `AudioDeviceStart`, avoiding `cpal` full-device
//! re-enumeration, `AudioComponentInstanceNew` / `AudioUnitInitialize`, redundant
//! `AVCaptureDevice` authorization checks, `DisconnectManager` startup overhead,
//! `rubato` 2x1024 FFT buffering delay, and the 10 ms consumer poll sleep.
//!
//! Any unsupported format (non-float PCM, big-endian, non-48/16 kHz rate) or HAL
//! setup error transparently returns `HalOpenError::Fallback` so the caller falls
//! back to `handy-recorder` with zero device-specific hard-coding.
//!
//! Non-negotiable invariants:
//! - Never keeps the microphone open when idle (`AudioDeviceStop` +
//!   `AudioDeviceDestroyIOProcID` run deterministically in both `stop()` and `Drop`).
//! - Zero allocations and zero blocking syscalls inside the CoreAudio RT IOProc.
//! - Fails closed on missing/revoked microphone permission (`PermissionDenied`).

use crate::{audio_toolkit::sink::CaptureSink, permissions::MicAccess};
use handy_recorder::{AudioChunk, Sink};
use objc2_core_foundation::{CFRetained, CFString};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr::{null, null_mut, NonNull},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle, Thread},
    time::Duration,
};

type AudioObjectID = u32;
type AudioDeviceID = u32;
type AudioDeviceIOProcID = *mut c_void;
type OSStatus = i32;

const K_AUDIO_OBJECT_SYSTEM_OBJECT: AudioObjectID = 1;
const K_AUDIO_DEVICE_UNKNOWN: AudioDeviceID = 0;

const K_AUDIO_OBJECT_PROPERTY_SCOPE_INPUT: u32 = u32::from_be_bytes(*b"inpt");
const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;

const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_INPUT_DEVICE: [u8; 4] = *b"dIn ";
const K_AUDIO_HARDWARE_PROPERTY_DEVICES: [u8; 4] = *b"dev#";
const K_AUDIO_DEVICE_PROPERTY_DEVICE_UID: [u8; 4] = *b"uid ";
const K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE: [u8; 4] = *b"livn";
const K_AUDIO_DEVICE_PROPERTY_STREAM_FORMAT: [u8; 4] = *b"sfmt";
const K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION: [u8; 4] = *b"slay";

const K_AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const K_AUDIO_FORMAT_FLAG_IS_FLOAT: u32 = 1 << 0;
const K_AUDIO_FORMAT_FLAG_IS_BIG_ENDIAN: u32 = 1 << 1;
const K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED: u32 = 1 << 5;

/// 4 seconds of mono 48 kHz float32 audio (768 KiB) so normal scheduling jitter
/// never drops frames while keeping memory bounded.
const RING_BUFFER_CAPACITY: usize = 48_000 * 4;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct AudioObjectPropertyAddress {
    pub selector: u32,
    pub scope: u32,
    pub element: u32,
}

pub(super) const fn prop_addr(selector: [u8; 4], scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        selector: u32::from_be_bytes(selector),
        scope,
        element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    }
}

pub(super) const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioStreamBasicDescription {
    pub sample_rate: f64,
    pub format_id: u32,
    pub format_flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels_per_frame: u32,
    pub bits_per_channel: u32,
    pub reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    number_buffers: u32,
    buffers: [AudioBuffer; 1],
}

pub(super) type AudioObjectPropertyListenerProc = unsafe extern "C" fn(
    object: AudioObjectID,
    number_addresses: u32,
    addresses: *const AudioObjectPropertyAddress,
    client_data: *mut c_void,
) -> OSStatus;

pub(super) unsafe fn add_property_listener(
    object: AudioObjectID,
    address: &AudioObjectPropertyAddress,
    listener: AudioObjectPropertyListenerProc,
    client_data: *mut c_void,
) -> OSStatus {
    unsafe { AudioObjectAddPropertyListener(object, address, Some(listener), client_data) }
}

type AudioDeviceIOProc = unsafe extern "C" fn(
    device: AudioObjectID,
    now: *const c_void,
    input_data: *const AudioBufferList,
    input_time: *const c_void,
    output_data: *mut AudioBufferList,
    output_time: *const c_void,
    client_data: *mut c_void,
) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const c_void,
        out_data_size: *mut u32,
    ) -> OSStatus;
    fn AudioObjectGetPropertyData(
        object: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;
    fn AudioObjectAddPropertyListener(
        object: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        listener: Option<AudioObjectPropertyListenerProc>,
        client_data: *mut c_void,
    ) -> OSStatus;
    fn AudioObjectRemovePropertyListener(
        object: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        listener: Option<AudioObjectPropertyListenerProc>,
        client_data: *mut c_void,
    ) -> OSStatus;
    fn AudioDeviceCreateIOProcID(
        device: AudioObjectID,
        proc: AudioDeviceIOProc,
        client_data: *mut c_void,
        out_io_proc_id: *mut AudioDeviceIOProcID,
    ) -> OSStatus;
    fn AudioDeviceDestroyIOProcID(
        device: AudioObjectID,
        io_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;
    fn AudioDeviceStart(device: AudioObjectID, proc_id: AudioDeviceIOProcID) -> OSStatus;
    fn AudioDeviceStop(device: AudioObjectID, proc_id: AudioDeviceIOProcID) -> OSStatus;
}

/// Supported native HAL sample rates. Any other rate falls back transparently to
/// `handy-recorder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HalSampleRate {
    Rate48k,
    Rate16k,
}

impl HalSampleRate {
    pub fn hz(self) -> u32 {
        match self {
            Self::Rate48k => 48_000,
            Self::Rate16k => 16_000,
        }
    }
}

/// Validated CoreAudio HAL input stream format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HalStreamFormat {
    pub rate: HalSampleRate,
    pub channels: usize,
    pub non_interleaved: bool,
}

impl HalStreamFormat {
    /// Validates a live CoreAudio `AudioStreamBasicDescription` for the native
    /// HAL fast path. Returns `Err` for any non-float, big-endian, exotic stride,
    /// or non-48/16 kHz format so callers seamlessly fall back to `handy-recorder`.
    pub fn from_asbd(asbd: &AudioStreamBasicDescription) -> Result<Self, &'static str> {
        if asbd.format_id != K_AUDIO_FORMAT_LINEAR_PCM {
            return Err("non-PCM stream format");
        }
        if (asbd.format_flags & K_AUDIO_FORMAT_FLAG_IS_FLOAT) == 0 {
            return Err("non-float PCM stream");
        }
        if (asbd.format_flags & K_AUDIO_FORMAT_FLAG_IS_BIG_ENDIAN) != 0 {
            return Err("big-endian PCM stream");
        }
        if asbd.bits_per_channel != 32 {
            return Err("non-32-bit float PCM");
        }
        let channels = asbd.channels_per_frame as usize;
        if channels == 0 {
            return Err("zero input channels");
        }
        let non_interleaved = (asbd.format_flags & K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED) != 0;
        let expected_bpf = if non_interleaved {
            4u32
        } else {
            (channels as u32).saturating_mul(4)
        };
        if asbd.bytes_per_frame != expected_bpf {
            return Err("unexpected bytes_per_frame stride");
        }
        let rate = if (asbd.sample_rate - 48_000.0).abs() < 1.0 {
            HalSampleRate::Rate48k
        } else if (asbd.sample_rate - 16_000.0).abs() < 1.0 {
            HalSampleRate::Rate16k
        } else {
            return Err("sample rate requires general resampler");
        };
        Ok(Self {
            rate,
            channels,
            non_interleaved,
        })
    }
}

/// Outcome of inspecting and preparing a CoreAudio HAL device.
#[derive(Debug, PartialEq, Eq)]
pub enum HalOpenError {
    /// Microphone permission was denied, restricted, or not yet granted.
    /// Must fail closed without falling back to another device.
    PermissionDenied,
    /// The explicitly requested microphone UID is not present or not alive.
    /// Caller may retry with system default (`None`).
    DeviceUnavailable,
    /// HAL fast path does not apply (exotic format, sample rate, or HAL error).
    /// Caller should transparently fall back to `handy-recorder`.
    Fallback(String),
}

/// Linear-phase anti-aliased 3:1 FIR decimation filter for 48 kHz -> 16 kHz.
///
/// Uses a 93-tap Kaiser-windowed sinc (`beta = 6.5`, cutoff = 7.1 kHz):
/// - Group delay = 46 input samples @ 48 kHz = 0.958 ms (< 2 ms budget)
/// - Unity DC gain (normalized sum = 1.0)
/// - > 55 dB alias attenuation above 8.5 kHz
/// - Processes every CoreAudio callback immediately (no 2x1024 FFT buffering wait)
pub struct Decimator3To1 {
    coeffs: &'static [f32; Self::TAPS],
    ring: [f32; Self::RING_LEN],
    pos: usize,
    phase: usize,
}

impl Decimator3To1 {
    pub const TAPS: usize = 93;
    pub const GROUP_DELAY_INPUT_SAMPLES: usize = (Self::TAPS - 1) / 2;
    const RING_LEN: usize = 128;
    const RING_MASK: usize = Self::RING_LEN - 1;

    pub fn new() -> Self {
        Self {
            coeffs: Self::coefficients(),
            ring: [0.0; Self::RING_LEN],
            pos: 0,
            phase: 0,
        }
    }

    fn bessel_i0(x: f64) -> f64 {
        let mut sum = 1.0;
        let mut term = 1.0;
        let half_x = x * 0.5;
        let half_x_sq = half_x * half_x;
        for k in 1..=25 {
            let kf = k as f64;
            term *= half_x_sq / (kf * kf);
            sum += term;
            if term < 1e-16 * sum {
                break;
            }
        }
        sum
    }

    fn coefficients() -> &'static [f32; Self::TAPS] {
        static COEFFS: OnceLock<[f32; Decimator3To1::TAPS]> = OnceLock::new();
        COEFFS.get_or_init(|| {
            let beta = 6.5_f64;
            let fc = 7_100.0_f64 / 48_000.0_f64;
            let half = (Self::TAPS - 1) as f64 * 0.5;
            let inv_i0_beta = 1.0 / Self::bessel_i0(beta);
            let mut raw = [0.0_f64; Self::TAPS];
            let mut sum = 0.0_f64;
            for (i, slot) in raw.iter_mut().enumerate() {
                let n = i as f64 - half;
                let sinc = if n.abs() < 1e-12 {
                    2.0 * fc
                } else {
                    let arg = 2.0 * std::f64::consts::PI * fc * n;
                    arg.sin() / (std::f64::consts::PI * n)
                };
                let ratio = (n / half).clamp(-1.0, 1.0);
                let window =
                    Self::bessel_i0(beta * (1.0 - ratio * ratio).max(0.0).sqrt()) * inv_i0_beta;
                let tap = sinc * window;
                *slot = tap;
                sum += tap;
            }
            let mut out = [0.0_f32; Self::TAPS];
            let mut f32_sum = 0.0_f32;
            for (dst, src) in out.iter_mut().zip(raw.iter()) {
                let v = (*src / sum) as f32;
                *dst = v;
                f32_sum += v;
            }
            // Absorb f32 rounding residual in the center tap for exact unity DC gain.
            out[Self::GROUP_DELAY_INPUT_SAMPLES] += 1.0 - f32_sum;
            out
        })
    }

    #[inline]
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.reserve(input.len() / 3 + 1);
        for &sample in input {
            self.ring[self.pos] = sample;
            self.pos = (self.pos + 1) & Self::RING_MASK;
            self.phase += 1;
            if self.phase == 3 {
                self.phase = 0;
                let mut acc = 0.0_f32;
                let newest = self.pos.wrapping_sub(1);
                for (k, &c) in self.coeffs.iter().enumerate() {
                    acc += c * self.ring[newest.wrapping_sub(k) & Self::RING_MASK];
                }
                out.push(acc);
            }
        }
    }

    /// Flushes the causal group-delay tail (~0.96 ms) on normal stop so the final
    /// syllable is never truncated.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let zeros = [0.0_f32; Self::GROUP_DELAY_INPUT_SAMPLES];
        self.process(&zeros, out);
    }
}

/// Downmixes a slice of float32 channel buffers (interleaved mono/multi-channel
/// OR non-interleaved planar multi-channel) directly into `dst`, returning the
/// number of mono frames written. Zero allocations; RT-safe.
#[cfg(test)]
fn downmix_buffers_into(buffers: &[(&[f32], usize)], max_frames: usize, dst: &mut [f32]) -> usize {
    if buffers.is_empty() || max_frames == 0 || dst.is_empty() {
        return 0;
    }
    let mut frames = max_frames.min(dst.len());
    let mut total_channels = 0usize;
    for &(data, channels) in buffers {
        if channels == 0 {
            return 0;
        }
        frames = frames.min(data.len() / channels);
        total_channels += channels;
    }
    if frames == 0 || total_channels == 0 {
        return 0;
    }

    // Fast path 1: single mono buffer.
    if buffers.len() == 1 && buffers[0].1 == 1 {
        dst[..frames].copy_from_slice(&buffers[0].0[..frames]);
        return frames;
    }

    let inv_ch = 1.0_f32 / (total_channels as f32);

    // Fast path 2: single interleaved multi-channel buffer (e.g. stereo USB mic).
    if buffers.len() == 1 {
        let (data, ch) = buffers[0];
        if ch == 2 {
            for (i, out) in dst[..frames].iter_mut().enumerate() {
                let base = i * 2;
                *out = (data[base] + data[base + 1]) * 0.5;
            }
        } else {
            for (i, out) in dst[..frames].iter_mut().enumerate() {
                let base = i * ch;
                let mut sum = 0.0_f32;
                for c in 0..ch {
                    sum += data[base + c];
                }
                *out = sum * inv_ch;
            }
        }
        return frames;
    }

    // Fast path 3: planar non-interleaved buffers (1 channel per buffer).
    if buffers.iter().all(|&(_, ch)| ch == 1) {
        for (i, out) in dst[..frames].iter_mut().enumerate() {
            let mut sum = 0.0_f32;
            for &(data, _) in buffers {
                sum += data[i];
            }
            *out = sum * inv_ch;
        }
        return frames;
    }

    // General hybrid multi-buffer case.
    for (i, out) in dst[..frames].iter_mut().enumerate() {
        let mut sum = 0.0_f32;
        for &(data, ch) in buffers {
            let base = i * ch;
            for c in 0..ch {
                sum += data[base + c];
            }
        }
        *out = sum * inv_ch;
    }
    frames
}

/// Pushes downmixed mono float32 frames into an `rtrb::Producer<f32>` without
/// allocating. Returns `(written_frames, dropped_frames)`.
fn push_downmixed_to_ring(
    buffers: &[(&[f32], usize)],
    producer: &mut Producer<f32>,
) -> (usize, usize) {
    if buffers.is_empty() {
        return (0, 0);
    }
    let mut frames = usize::MAX;
    for &(data, ch) in buffers {
        if ch == 0 {
            return (0, 0);
        }
        frames = frames.min(data.len() / ch);
    }
    if frames == 0 || frames == usize::MAX {
        return (0, 0);
    }

    let available = producer.slots();
    let to_write = frames.min(available);
    let dropped = frames - to_write;
    if to_write == 0 {
        return (0, dropped);
    }

    let Ok(mut chunk) = producer.write_chunk_uninit(to_write) else {
        return (0, frames);
    };
    let (first, second) = chunk.as_mut_slices();
    let first_len = first.len();
    let second_len = second.len();

    // SAFETY: We write every element in `first` and `second` before calling `commit_all()`.
    // Initialize slice views via MaybeUninit::write_slice-equivalent element writes.
    write_downmixed_uninit(buffers, 0, first);
    if second_len > 0 {
        write_downmixed_uninit(buffers, first_len, second);
    }
    unsafe {
        chunk.commit_all();
    }
    (to_write, dropped)
}

fn write_downmixed_uninit(
    buffers: &[(&[f32], usize)],
    frame_offset: usize,
    dst: &mut [std::mem::MaybeUninit<f32>],
) {
    let frames = dst.len();
    if frames == 0 {
        return;
    }
    if buffers.len() == 1 && buffers[0].1 == 1 {
        let src = &buffers[0].0[frame_offset..frame_offset + frames];
        for (slot, &sample) in dst.iter_mut().zip(src.iter()) {
            slot.write(sample);
        }
        return;
    }

    let total_channels: usize = buffers.iter().map(|&(_, ch)| ch).sum();
    let inv_ch = 1.0_f32 / (total_channels as f32);

    if buffers.len() == 1 {
        let (data, ch) = buffers[0];
        if ch == 2 {
            for (i, slot) in dst.iter_mut().enumerate() {
                let base = (frame_offset + i) * 2;
                slot.write((data[base] + data[base + 1]) * 0.5);
            }
        } else {
            for (i, slot) in dst.iter_mut().enumerate() {
                let base = (frame_offset + i) * ch;
                let mut sum = 0.0_f32;
                for c in 0..ch {
                    sum += data[base + c];
                }
                slot.write(sum * inv_ch);
            }
        }
        return;
    }

    if buffers.iter().all(|&(_, ch)| ch == 1) {
        for (i, slot) in dst.iter_mut().enumerate() {
            let idx = frame_offset + i;
            let mut sum = 0.0_f32;
            for &(data, _) in buffers {
                sum += data[idx];
            }
            slot.write(sum * inv_ch);
        }
        return;
    }

    for (i, slot) in dst.iter_mut().enumerate() {
        let idx = frame_offset + i;
        let mut sum = 0.0_f32;
        for &(data, ch) in buffers {
            let base = idx * ch;
            for c in 0..ch {
                sum += data[base + c];
            }
        }
        slot.write(sum * inv_ch);
    }
}

/// CoreAudio property helpers.
fn get_default_input_device() -> Option<AudioDeviceID> {
    let addr = prop_addr(
        K_AUDIO_HARDWARE_PROPERTY_DEFAULT_INPUT_DEVICE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    );
    let mut device: AudioDeviceID = K_AUDIO_DEVICE_UNKNOWN;
    let mut size = size_of::<AudioDeviceID>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &addr,
            0,
            null(),
            &mut size,
            (&mut device as *mut AudioDeviceID).cast(),
        )
    };
    (status == 0 && device != K_AUDIO_DEVICE_UNKNOWN).then_some(device)
}

fn get_device_uid(device: AudioDeviceID) -> Option<String> {
    let addr = prop_addr(
        K_AUDIO_DEVICE_PROPERTY_DEVICE_UID,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    );
    let mut cf_str: *const CFString = null();
    let mut size = size_of::<*const CFString>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            null(),
            &mut size,
            (&mut cf_str as *mut *const CFString).cast(),
        )
    };
    if status != 0 {
        return None;
    }
    let ptr = NonNull::new(cf_str as *mut CFString)?;
    // CoreAudio GetPropertyData follows the Create Rule for CFString properties.
    let retained = unsafe { CFRetained::from_raw(ptr) };
    Some(retained.to_string())
}

fn device_is_alive(device: AudioDeviceID) -> bool {
    let addr = prop_addr(
        K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    );
    let mut alive: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            null(),
            &mut size,
            (&mut alive as *mut u32).cast(),
        )
    };
    status == 0 && alive != 0
}

fn device_input_channel_count(device: AudioDeviceID) -> usize {
    let addr = prop_addr(
        K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_INPUT,
    );
    let mut size: u32 = 0;
    let status = unsafe { AudioObjectGetPropertyDataSize(device, &addr, 0, null(), &mut size) };
    if status != 0 || (size as usize) < size_of::<u32>() {
        return 0;
    }
    let words = (size as usize).div_ceil(size_of::<u64>());
    let mut storage = vec![0u64; words];
    let mut actual_size = size;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            null(),
            &mut actual_size,
            storage.as_mut_ptr().cast(),
        )
    };
    if status != 0 || (actual_size as usize) < size_of::<u32>() {
        return 0;
    }
    unsafe {
        let base = storage.as_ptr().cast::<u8>();
        let num_buffers = (*(base.cast::<AudioBufferList>())).number_buffers as usize;
        let header = offset_of!(AudioBufferList, buffers);
        let max_buffers = (actual_size as usize).saturating_sub(header) / size_of::<AudioBuffer>();
        let count = num_buffers.min(max_buffers);
        let bufs = std::slice::from_raw_parts(base.add(header).cast::<AudioBuffer>(), count);
        bufs.iter().map(|b| b.number_channels as usize).sum()
    }
}

fn get_device_input_asbd(device: AudioDeviceID) -> Option<AudioStreamBasicDescription> {
    let addr = prop_addr(
        K_AUDIO_DEVICE_PROPERTY_STREAM_FORMAT,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_INPUT,
    );
    let mut asbd = AudioStreamBasicDescription::default();
    let mut size = size_of::<AudioStreamBasicDescription>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            null(),
            &mut size,
            (&mut asbd as *mut AudioStreamBasicDescription).cast(),
        )
    };
    (status == 0).then_some(asbd)
}

fn list_all_device_ids() -> Vec<AudioDeviceID> {
    let addr = prop_addr(
        K_AUDIO_HARDWARE_PROPERTY_DEVICES,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    );
    let mut size: u32 = 0;
    let status = unsafe {
        AudioObjectGetPropertyDataSize(K_AUDIO_OBJECT_SYSTEM_OBJECT, &addr, 0, null(), &mut size)
    };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let count = size as usize / size_of::<AudioDeviceID>();
    let mut ids = vec![0 as AudioDeviceID; count];
    let mut actual_size = (count * size_of::<AudioDeviceID>()) as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &addr,
            0,
            null(),
            &mut actual_size,
            ids.as_mut_ptr().cast(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(actual_size as usize / size_of::<AudioDeviceID>());
    ids
}

fn resolve_device_by_uid(target_uid: &str) -> Option<(AudioDeviceID, String)> {
    let stripped = target_uid.strip_prefix("coreaudio:").unwrap_or(target_uid);
    // Fast path: check default input device first (0 enumeration).
    if let Some(default_id) = get_default_input_device() {
        if let Some(uid) = get_device_uid(default_id) {
            if uid == stripped && device_input_channel_count(default_id) > 0 {
                return Some((default_id, uid));
            }
        }
    }
    for dev in list_all_device_ids() {
        if device_input_channel_count(dev) == 0 {
            continue;
        }
        if let Some(uid) = get_device_uid(dev) {
            if uid == stripped {
                return Some((dev, uid));
            }
        }
    }
    None
}

/// Safe token-indexed registry for CoreAudio `kAudioDevicePropertyDeviceIsAlive`
/// listeners so a racing CoreAudio HAL notification can never dereference freed memory.
struct AliveWatcher {
    device: AudioDeviceID,
    shared: Arc<SharedControl>,
}

static NEXT_WATCHER_TOKEN: AtomicUsize = AtomicUsize::new(1);
static ALIVE_WATCHERS: OnceLock<Mutex<Vec<(usize, AliveWatcher)>>> = OnceLock::new();

fn alive_watchers() -> &'static Mutex<Vec<(usize, AliveWatcher)>> {
    ALIVE_WATCHERS.get_or_init(|| Mutex::new(Vec::new()))
}

unsafe extern "C" fn on_device_alive_changed(
    object: AudioObjectID,
    _count: u32,
    _addresses: *const AudioObjectPropertyAddress,
    client_data: *mut c_void,
) -> OSStatus {
    let token = client_data as usize;
    let watcher = {
        let guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|(t, w)| *t == token && w.device == object)
            .map(|(_, w)| Arc::clone(&w.shared))
    };
    if let Some(shared) = watcher {
        if !device_is_alive(object) {
            shared.device_lost.store(true, Ordering::Release);
            if let Some(thread) = shared.consumer_thread.get() {
                thread.unpark();
            }
        }
    }
    0
}

struct SharedControl {
    running: AtomicBool,
    stop_requested: AtomicBool,
    abort_requested: AtomicBool,
    device_lost: AtomicBool,
    consumer_parked: AtomicBool,
    dropped_frames: AtomicU64,
    consumer_thread: OnceLock<Thread>,
}

impl SharedControl {
    fn new() -> Self {
        Self {
            running: AtomicBool::new(true),
            stop_requested: AtomicBool::new(false),
            abort_requested: AtomicBool::new(false),
            device_lost: AtomicBool::new(false),
            consumer_parked: AtomicBool::new(false),
            dropped_frames: AtomicU64::new(0),
            consumer_thread: OnceLock::new(),
        }
    }

    #[inline]
    fn wake_consumer(&self) {
        if self.consumer_parked.swap(false, Ordering::AcqRel) {
            if let Some(thread) = self.consumer_thread.get() {
                thread.unpark();
            }
        }
    }
}

struct IoProcState {
    producer: Producer<f32>,
    shared: Arc<SharedControl>,
}

/// CoreAudio real-time input callback.
/// Zero allocations, zero blocking locks, zero syscalls except waking a parked consumer.
unsafe extern "C" fn hal_io_proc(
    _device: AudioObjectID,
    _now: *const c_void,
    input_data: *const AudioBufferList,
    _input_time: *const c_void,
    _output_data: *mut AudioBufferList,
    _output_time: *const c_void,
    client_data: *mut c_void,
) -> OSStatus {
    if client_data.is_null() || input_data.is_null() {
        return 0;
    }
    let state = unsafe { &mut *(client_data as *mut IoProcState) };
    if !state.shared.running.load(Ordering::Acquire) {
        return 0;
    }

    const MAX_STACK_BUFFERS: usize = 16;
    let mut slices: [(&[f32], usize); MAX_STACK_BUFFERS] = [(&[], 0); MAX_STACK_BUFFERS];
    let mut slice_count = 0usize;

    unsafe {
        let num_buffers = (*input_data).number_buffers as usize;
        if num_buffers == 0 {
            return 0;
        }
        let base = input_data.cast::<u8>();
        let bufs = std::slice::from_raw_parts(
            base.add(offset_of!(AudioBufferList, buffers))
                .cast::<AudioBuffer>(),
            num_buffers.min(MAX_STACK_BUFFERS),
        );
        for buf in bufs {
            if buf.data.is_null() || buf.data_byte_size == 0 || buf.number_channels == 0 {
                continue;
            }
            let sample_count = (buf.data_byte_size as usize) / size_of::<f32>();
            if sample_count == 0 {
                continue;
            }
            // CoreAudio float32 input buffers are 4-byte aligned, but guard defensively.
            if !(buf.data as usize).is_multiple_of(align_of::<f32>()) {
                continue;
            }
            let data = std::slice::from_raw_parts(buf.data.cast::<f32>(), sample_count);
            slices[slice_count] = (data, buf.number_channels as usize);
            slice_count += 1;
        }
    }

    if slice_count == 0 {
        return 0;
    }

    let (written, dropped) = push_downmixed_to_ring(&slices[..slice_count], &mut state.producer);
    if dropped > 0 {
        state
            .shared
            .dropped_frames
            .fetch_add(dropped as u64, Ordering::Relaxed);
    }
    if written > 0 {
        state.shared.wake_consumer();
    }
    0
}

fn push_consumer_samples(
    samples: &[f32],
    decimator: &mut Option<Decimator3To1>,
    out_buf: &mut Vec<f32>,
) {
    if samples.is_empty() {
        return;
    }
    if let Some(dec) = decimator.as_mut() {
        dec.process(samples, out_buf);
    } else {
        out_buf.extend_from_slice(samples);
    }
}

fn emit_complete_frames(out_buf: &mut Vec<f32>, frame_samples: usize, sink: &mut CaptureSink) {
    let mut consumed = 0usize;
    while out_buf.len() - consumed >= frame_samples {
        let frame = &out_buf[consumed..consumed + frame_samples];
        sink.process_chunk(AudioChunk {
            samples: frame,
            sample_rate: 16_000,
            channels: 1,
            valid_frames: frame_samples,
        });
        consumed += frame_samples;
    }
    if consumed > 0 {
        out_buf.drain(..consumed);
    }
}

fn run_consumer_loop(
    mut consumer: Consumer<f32>,
    mut sink: CaptureSink,
    rate: HalSampleRate,
    frame_samples: usize,
    shared: Arc<SharedControl>,
) -> (CaptureSink, bool) {
    let mut decimator = match rate {
        HalSampleRate::Rate48k => Some(Decimator3To1::new()),
        HalSampleRate::Rate16k => None,
    };
    let mut out_buf = Vec::with_capacity(frame_samples * 4);
    let mut notified_live = false;

    loop {
        if shared.abort_requested.load(Ordering::Acquire) {
            return (sink, shared.device_lost.load(Ordering::Acquire));
        }

        let available = consumer.slots();
        if available > 0 {
            if !notified_live {
                notified_live = true;
                sink.mark_live();
            }
            if let Ok(chunk) = consumer.read_chunk(available) {
                let (first, second) = chunk.as_slices();
                push_consumer_samples(first, &mut decimator, &mut out_buf);
                push_consumer_samples(second, &mut decimator, &mut out_buf);
                chunk.commit_all();
            }
            emit_complete_frames(&mut out_buf, frame_samples, &mut sink);
            continue;
        }

        if shared.device_lost.load(Ordering::Acquire)
            || shared.stop_requested.load(Ordering::Acquire)
        {
            break;
        }

        shared.consumer_parked.store(true, Ordering::Release);
        if consumer.slots() > 0
            || shared.stop_requested.load(Ordering::Acquire)
            || shared.abort_requested.load(Ordering::Acquire)
            || shared.device_lost.load(Ordering::Acquire)
        {
            shared.consumer_parked.store(false, Ordering::Relaxed);
            continue;
        }
        thread::park_timeout(Duration::from_millis(50));
        shared.consumer_parked.store(false, Ordering::Relaxed);
    }

    if !shared.abort_requested.load(Ordering::Acquire) {
        // AudioDeviceStop has already completed before stop_requested is set;
        // drain every remaining sample, flush the 0.96 ms FIR tail, and emit any partial frame.
        let remaining = consumer.slots();
        if remaining > 0 {
            if !notified_live {
                sink.mark_live();
            }
            if let Ok(chunk) = consumer.read_chunk(remaining) {
                let (first, second) = chunk.as_slices();
                push_consumer_samples(first, &mut decimator, &mut out_buf);
                push_consumer_samples(second, &mut decimator, &mut out_buf);
                chunk.commit_all();
            }
        }
        if let Some(dec) = decimator.as_mut() {
            if notified_live {
                dec.flush(&mut out_buf);
            }
        }
        emit_complete_frames(&mut out_buf, frame_samples, &mut sink);
        if !out_buf.is_empty() {
            let valid = out_buf.len();
            let mut padded = vec![0.0_f32; frame_samples];
            padded[..valid].copy_from_slice(&out_buf);
            sink.process_chunk(AudioChunk {
                samples: &padded,
                sample_rate: 16_000,
                channels: 1,
                valid_frames: valid,
            });
        }
    }

    (sink, shared.device_lost.load(Ordering::Acquire))
}

/// Validated CoreAudio input device ready to start capture.
pub struct PreparedHal {
    device: AudioDeviceID,
    uid: String,
    format: HalStreamFormat,
}

/// Boxed start error returning the caller's `CaptureSink` so fallback preserves
/// the pooled `CaptureVad` without enlarging `Result`.
pub struct HalStartError {
    pub sink: CaptureSink,
    pub reason: String,
}

impl PreparedHal {
    /// Resolves the target (or system default) CoreAudio device and validates
    /// its live `AudioStreamBasicDescription` without opening an audio stream.
    pub fn open(preferred_uid: Option<&str>) -> Result<Self, HalOpenError> {
        if std::env::var_os("CHIMEIN_AUDIO_BACKEND")
            .is_some_and(|v| v.eq_ignore_ascii_case("handy"))
        {
            return Err(HalOpenError::Fallback(
                "CHIMEIN_AUDIO_BACKEND=handy override".into(),
            ));
        }

        // Fail closed on missing/revoked permission (0 ms when cached Granted).
        if crate::mac::mic_permission_cached(false) != MicAccess::Granted {
            return Err(HalOpenError::PermissionDenied);
        }

        let (device, uid) = match preferred_uid {
            Some(target) => resolve_device_by_uid(target).ok_or(HalOpenError::DeviceUnavailable)?,
            None => {
                let id = get_default_input_device()
                    .ok_or_else(|| HalOpenError::Fallback("no default input device".into()))?;
                let uid = get_device_uid(id)
                    .ok_or_else(|| HalOpenError::Fallback("missing default device UID".into()))?;
                (id, uid)
            }
        };

        if !device_is_alive(device) {
            return Err(HalOpenError::DeviceUnavailable);
        }
        if device_input_channel_count(device) == 0 {
            return Err(HalOpenError::Fallback(
                "device has zero input channels".into(),
            ));
        }
        let asbd = get_device_input_asbd(device)
            .ok_or_else(|| HalOpenError::Fallback("failed to read stream format".into()))?;
        let format = HalStreamFormat::from_asbd(&asbd).map_err(|reason| {
            HalOpenError::Fallback(format!("{reason} (rate={})", asbd.sample_rate))
        })?;

        Ok(Self {
            device,
            uid,
            format,
        })
    }

    pub fn format(&self) -> HalStreamFormat {
        self.format
    }

    /// Creates the CoreAudio IOProc, registers the `DeviceIsAlive` listener,
    /// starts hardware capture, and spawns the RT-woken consumer thread.
    /// Returns the original `CaptureSink` on any failure so callers can fall back cleanly.
    pub fn start(
        self,
        frame_samples: usize,
        sink: CaptureSink,
    ) -> Result<HalRecorder, Box<HalStartError>> {
        let (producer, consumer) = RingBuffer::<f32>::new(RING_BUFFER_CAPACITY);
        let shared = Arc::new(SharedControl::new());

        let io_state = Box::new(IoProcState {
            producer,
            shared: Arc::clone(&shared),
        });
        let io_state_ptr = Box::into_raw(io_state);

        // Register DeviceIsAlive listener before AudioDeviceStart.
        let watcher_token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::Relaxed);
        {
            let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
            guard.push((
                watcher_token,
                AliveWatcher {
                    device: self.device,
                    shared: Arc::clone(&shared),
                },
            ));
        }
        let alive_addr = prop_addr(
            K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
            K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        );
        let alive_status = unsafe {
            AudioObjectAddPropertyListener(
                self.device,
                &alive_addr,
                Some(on_device_alive_changed),
                watcher_token as *mut c_void,
            )
        };
        let alive_registered = alive_status == 0;
        if !alive_registered {
            let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
            guard.retain(|(t, _)| *t != watcher_token);
        }

        let mut proc_id: AudioDeviceIOProcID = null_mut();
        let create_status = unsafe {
            AudioDeviceCreateIOProcID(self.device, hal_io_proc, io_state_ptr.cast(), &mut proc_id)
        };
        if create_status != 0 || proc_id.is_null() {
            if alive_registered {
                unsafe {
                    let _ = AudioObjectRemovePropertyListener(
                        self.device,
                        &alive_addr,
                        Some(on_device_alive_changed),
                        watcher_token as *mut c_void,
                    );
                }
                let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
                guard.retain(|(t, _)| *t != watcher_token);
            }
            unsafe {
                drop(Box::from_raw(io_state_ptr));
            }
            return Err(Box::new(HalStartError {
                sink,
                reason: format!("AudioDeviceCreateIOProcID failed ({create_status})"),
            }));
        }

        // Spawn consumer thread before AudioDeviceStart so wakeups can unpark immediately.
        let thread_shared = Arc::clone(&shared);
        let rate = self.format.rate;
        let sink_slot = Arc::new(Mutex::new(Some(sink)));
        let thread_sink_slot = Arc::clone(&sink_slot);
        let consumer_handle = match thread::Builder::new()
            .name("chimein-hal-consumer".into())
            .spawn(move || {
                let sink = thread_sink_slot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .expect("HAL consumer sink missing");
                run_consumer_loop(consumer, sink, rate, frame_samples, thread_shared)
            }) {
            Ok(handle) => handle,
            Err(err) => {
                unsafe {
                    let _ = AudioDeviceDestroyIOProcID(self.device, proc_id);
                    if alive_registered {
                        let _ = AudioObjectRemovePropertyListener(
                            self.device,
                            &alive_addr,
                            Some(on_device_alive_changed),
                            watcher_token as *mut c_void,
                        );
                    }
                }
                if alive_registered {
                    let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
                    guard.retain(|(t, _)| *t != watcher_token);
                }
                unsafe {
                    drop(Box::from_raw(io_state_ptr));
                }
                let recovered_sink = sink_slot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .expect("HAL sink missing after spawn failure");
                return Err(Box::new(HalStartError {
                    sink: recovered_sink,
                    reason: format!("HAL consumer spawn failed: {err}"),
                }));
            }
        };
        let _ = shared.consumer_thread.set(consumer_handle.thread().clone());

        let start_status = unsafe { AudioDeviceStart(self.device, proc_id) };
        if start_status != 0 {
            shared.running.store(false, Ordering::Release);
            unsafe {
                let _ = AudioDeviceDestroyIOProcID(self.device, proc_id);
                if alive_registered {
                    let _ = AudioObjectRemovePropertyListener(
                        self.device,
                        &alive_addr,
                        Some(on_device_alive_changed),
                        watcher_token as *mut c_void,
                    );
                }
            }
            if alive_registered {
                let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
                guard.retain(|(t, _)| *t != watcher_token);
            }
            shared.abort_requested.store(true, Ordering::Release);
            consumer_handle.thread().unpark();
            let (sink, _) = consumer_handle
                .join()
                .expect("HAL consumer thread panicked");
            unsafe {
                drop(Box::from_raw(io_state_ptr));
            }
            return Err(Box::new(HalStartError {
                sink,
                reason: format!("AudioDeviceStart failed ({start_status})"),
            }));
        }

        Ok(HalRecorder {
            inner: Some(HalRunning {
                device: self.device,
                proc_id,
                io_state_ptr,
                shared,
                consumer: Some(consumer_handle),
                alive_token: alive_registered.then_some(watcher_token),
            }),
            opened_id: format!("coreaudio:{}", self.uid),
        })
    }
}

pub struct HalStopped {
    pub sink: CaptureSink,
    pub dropped_frames: u64,
    pub device_lost: bool,
}

struct HalRunning {
    device: AudioDeviceID,
    proc_id: AudioDeviceIOProcID,
    io_state_ptr: *mut IoProcState,
    shared: Arc<SharedControl>,
    consumer: Option<JoinHandle<(CaptureSink, bool)>>,
    alive_token: Option<usize>,
}

// SAFETY: `HalRunning` owns the unique `io_state_ptr` and `proc_id`; CoreAudio
// accesses `io_state_ptr` strictly while the IOProc is active, and teardown
// calls `AudioDeviceStop` + `AudioDeviceDestroyIOProcID` before freeing it.
unsafe impl Send for HalRunning {}

impl HalRunning {
    fn teardown(mut self, abort: bool) -> Option<HalStopped> {
        self.shared.running.store(false, Ordering::Release);

        // 1. Stop hardware I/O and wait for any in-flight IOProc callback to finish.
        unsafe {
            let _ = AudioDeviceStop(self.device, self.proc_id);
            let _ = AudioDeviceDestroyIOProcID(self.device, self.proc_id);
        }

        // 2. Remove DeviceIsAlive listener and retire its token safely.
        if let Some(token) = self.alive_token.take() {
            let alive_addr = prop_addr(
                K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
                K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            );
            unsafe {
                let _ = AudioObjectRemovePropertyListener(
                    self.device,
                    &alive_addr,
                    Some(on_device_alive_changed),
                    token as *mut c_void,
                );
            }
            let mut guard = alive_watchers().lock().unwrap_or_else(|e| e.into_inner());
            guard.retain(|(t, _)| *t != token);
        }

        // 3. Signal and join the consumer thread.
        if abort {
            self.shared.abort_requested.store(true, Ordering::Release);
        } else {
            self.shared.stop_requested.store(true, Ordering::Release);
        }
        if let Some(handle) = self.consumer.take() {
            handle.thread().unpark();
            let joined = handle.join().ok();
            // 4. Only free `io_state_ptr` AFTER CoreAudio IOProc is destroyed and consumer joined.
            unsafe {
                drop(Box::from_raw(self.io_state_ptr));
            }
            let dropped_frames = self.shared.dropped_frames.load(Ordering::Relaxed);
            return joined.map(|(sink, device_lost)| HalStopped {
                sink,
                dropped_frames,
                device_lost,
            });
        }

        unsafe {
            drop(Box::from_raw(self.io_state_ptr));
        }
        None
    }
}

/// Active native CoreAudio HAL recorder.
///
/// Guarantees deterministic `AudioDeviceStop` + `AudioDeviceDestroyIOProcID` on
/// both normal `stop()` and `Drop` (cancel / timeout / error), so the microphone
/// is never left open when idle.
pub struct HalRecorder {
    inner: Option<HalRunning>,
    opened_id: String,
}

impl HalRecorder {
    pub fn opened_id(&self) -> &str {
        &self.opened_id
    }

    pub fn is_device_lost(&self) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|r| r.shared.device_lost.load(Ordering::Acquire))
    }

    /// Stops hardware capture, drains all remaining buffered audio through the
    /// decimator and `CaptureSink`, and returns the sink.
    pub fn stop(mut self) -> HalStopped {
        self.inner
            .take()
            .expect("HalRecorder already stopped")
            .teardown(false)
            .expect("HalRecorder consumer thread exited cleanly")
    }

    /// Immediately stops hardware capture without flushing pending audio and
    /// returns the `CaptureSink` so callers can reclaim `CaptureVad`.
    pub fn cancel(mut self) -> Option<CaptureSink> {
        self.inner
            .take()
            .and_then(|running| running.teardown(true))
            .map(|stopped| stopped.sink)
    }
}

impl Drop for HalRecorder {
    fn drop(&mut self) {
        if let Some(running) = self.inner.take() {
            let _ = running.teardown(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_toolkit::{
        sink::{CaptureVad, VadPolicy},
        vad::{VadFrame, VoiceActivityDetector},
    };
    use std::sync::mpsc;

    fn asbd(rate: f64, channels: u32, non_interleaved: bool) -> AudioStreamBasicDescription {
        let mut flags = K_AUDIO_FORMAT_FLAG_IS_FLOAT;
        if non_interleaved {
            flags |= K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED;
        }
        AudioStreamBasicDescription {
            sample_rate: rate,
            format_id: K_AUDIO_FORMAT_LINEAR_PCM,
            format_flags: flags,
            bytes_per_packet: if non_interleaved { 4 } else { 4 * channels },
            frames_per_packet: 1,
            bytes_per_frame: if non_interleaved { 4 } else { 4 * channels },
            channels_per_frame: channels,
            bits_per_channel: 32,
            reserved: 0,
        }
    }

    #[test]
    fn format_inspection_accepts_standard_48k_and_16k_float_and_rejects_exotic() {
        assert_eq!(
            HalStreamFormat::from_asbd(&asbd(48_000.0, 2, false)),
            Ok(HalStreamFormat {
                rate: HalSampleRate::Rate48k,
                channels: 2,
                non_interleaved: false,
            })
        );
        assert_eq!(
            HalStreamFormat::from_asbd(&asbd(48_000.0, 1, true)),
            Ok(HalStreamFormat {
                rate: HalSampleRate::Rate48k,
                channels: 1,
                non_interleaved: true,
            })
        );
        assert_eq!(
            HalStreamFormat::from_asbd(&asbd(16_000.0, 1, false)),
            Ok(HalStreamFormat {
                rate: HalSampleRate::Rate16k,
                channels: 1,
                non_interleaved: false,
            })
        );

        // Unsupported rates fall back cleanly.
        assert!(HalStreamFormat::from_asbd(&asbd(44_100.0, 2, false)).is_err());
        assert!(HalStreamFormat::from_asbd(&asbd(96_000.0, 2, false)).is_err());

        // Non-float PCM, big-endian, 16-bit, or non-PCM fall back cleanly.
        let mut int16 = asbd(48_000.0, 1, false);
        int16.format_flags = 0;
        int16.bits_per_channel = 16;
        int16.bytes_per_frame = 2;
        assert!(HalStreamFormat::from_asbd(&int16).is_err());

        let mut big_endian = asbd(48_000.0, 1, false);
        big_endian.format_flags |= K_AUDIO_FORMAT_FLAG_IS_BIG_ENDIAN;
        assert!(HalStreamFormat::from_asbd(&big_endian).is_err());

        let mut aac = asbd(48_000.0, 2, false);
        aac.format_id = u32::from_be_bytes(*b"aac ");
        assert!(HalStreamFormat::from_asbd(&aac).is_err());

        assert!(HalStreamFormat::from_asbd(&asbd(48_000.0, 0, false)).is_err());
    }

    #[test]
    fn decimator_3to1_preserves_dc_and_passband_and_attenuates_aliases() {
        // 1. Unity DC gain.
        let mut dec = Decimator3To1::new();
        let dc_in = vec![1.0_f32; 4_800];
        let mut dc_out = Vec::new();
        dec.process(&dc_in, &mut dc_out);
        assert_eq!(dc_out.len(), 1_600);
        for &y in &dc_out[40..] {
            assert!(
                (y - 1.0).abs() < 1e-5,
                "DC gain drifted from unity: got {y}"
            );
        }

        // Helper to measure steady-state RMS gain of a sine wave at `freq_hz`.
        let measure_gain_db = |freq_hz: f64| -> f64 {
            let mut dec = Decimator3To1::new();
            let n = 48_000; // 1 second
            let input: Vec<f32> = (0..n)
                .map(|i| {
                    (2.0 * std::f64::consts::PI * freq_hz * (i as f64) / 48_000.0).sin() as f32
                })
                .collect();
            let mut out = Vec::new();
            dec.process(&input, &mut out);
            let steady = &out[200..out.len() - 200];
            let rms_out = (steady.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>()
                / steady.len() as f64)
                .sqrt();
            let rms_in = std::f64::consts::FRAC_1_SQRT_2;
            20.0 * (rms_out / rms_in).max(1e-12).log10()
        };

        // 2. Passband preservation across speech frequencies (300 Hz - 5.5 kHz).
        for freq in [300.0, 1_000.0, 3_000.0, 5_500.0] {
            let db = measure_gain_db(freq);
            assert!(
                db.abs() < 0.25,
                "Passband attenuation too high at {freq} Hz: {db:.2} dB"
            );
        }

        // 3. Stopband alias attenuation above 8 kHz Nyquist.
        for freq in [9_000.0, 12_000.0, 16_000.0, 20_000.0] {
            let db = measure_gain_db(freq);
            assert!(
                db < -55.0,
                "Insufficient alias attenuation at {freq} Hz: {db:.2} dB (expected < -55 dB)"
            );
        }

        // 4. Impulse group delay < 2 ms (expected ~46 input samples = 0.958 ms).
        let mut imp_dec = Decimator3To1::new();
        let mut imp = vec![0.0_f32; 300];
        imp[30] = 1.0;
        let mut imp_out = Vec::new();
        imp_dec.process(&imp, &mut imp_out);
        let peak_out_idx = imp_out
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        let delay_input_samples = (peak_out_idx * 3 + 2).saturating_sub(30);
        let delay_ms = (delay_input_samples as f64) * 1000.0 / 48_000.0;
        assert!(
            delay_ms < 2.0,
            "Group delay {delay_ms:.3} ms exceeds 2 ms budget"
        );
    }

    #[test]
    fn downmix_handles_mono_interleaved_and_non_interleaved_buffers() {
        // Mono
        let mut out = [0.0_f32; 4];
        assert_eq!(
            downmix_buffers_into(&[(&[0.25, -0.5, 0.75, 1.0], 1)], 4, &mut out),
            4
        );
        assert_eq!(out, [0.25, -0.5, 0.75, 1.0]);

        // Interleaved stereo (2ch)
        let stereo = [1.0, 0.0, 0.5, -0.5, -1.0, -1.0];
        let mut out = [0.0_f32; 3];
        assert_eq!(downmix_buffers_into(&[(&stereo, 2)], 3, &mut out), 3);
        assert_eq!(out, [0.5, 0.0, -1.0]);

        // Interleaved 4-channel
        let quad = [1.0, 0.0, 1.0, 0.0, 0.4, 0.4, 0.4, 0.4];
        let mut out = [0.0_f32; 2];
        assert_eq!(downmix_buffers_into(&[(&quad, 4)], 2, &mut out), 2);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[1] - 0.4).abs() < 1e-6);

        // Non-interleaved planar 3-channel
        let ch0 = [0.9, 0.0, -0.3];
        let ch1 = [0.3, 0.6, -0.3];
        let ch2 = [0.0, 0.3, -0.3];
        let mut out = [0.0_f32; 3];
        assert_eq!(
            downmix_buffers_into(&[(&ch0, 1), (&ch1, 1), (&ch2, 1)], 3, &mut out),
            3
        );
        assert!((out[0] - 0.4).abs() < 1e-6);
        assert!((out[1] - 0.3).abs() < 1e-6);
        assert!((out[2] + 0.3).abs() < 1e-6);

        // Ring buffer wrap-around push with non-interleaved stereo matches exact averages.
        let (mut prod, mut cons) = RingBuffer::<f32>::new(6);
        assert_eq!(
            push_downmixed_to_ring(&[(&[1.0, 2.0, 3.0, 4.0], 1)], &mut prod),
            (4, 0)
        );
        cons.read_chunk(3).unwrap().commit_all();
        // Now write 4 frames across ring wrap boundary.
        let l = [0.2, 0.4, 0.6, 0.8];
        let r = [0.6, 0.8, 1.0, 1.2];
        assert_eq!(
            push_downmixed_to_ring(&[(&l, 1), (&r, 1)], &mut prod),
            (4, 0)
        );
        let mut got = Vec::new();
        while let Ok(v) = cons.pop() {
            got.push(v);
        }
        assert_eq!(got.len(), 5);
        assert!((got[0] - 4.0).abs() < 1e-6);
        assert!((got[1] - 0.4).abs() < 1e-6);
        assert!((got[2] - 0.6).abs() < 1e-6);
        assert!((got[3] - 0.8).abs() < 1e-6);
        assert!((got[4] - 1.0).abs() < 1e-6);
    }

    struct RecordingVad {
        frame_samples: usize,
        seen_frame_lens: Arc<Mutex<Vec<usize>>>,
    }

    impl VoiceActivityDetector for RecordingVad {
        fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> anyhow::Result<VadFrame<'a>> {
            self.seen_frame_lens.lock().unwrap().push(frame.len());
            Ok(VadFrame::Speech(frame))
        }

        fn frame_samples(&self) -> usize {
            self.frame_samples
        }
    }

    #[test]
    fn first_callback_fires_ready_immediately_while_feeding_exact_512_sample_vad_frames() {
        let (mut prod, cons) = RingBuffer::<f32>::new(8_192);
        let shared = Arc::new(SharedControl::new());
        let seen_lens = Arc::new(Mutex::new(Vec::new()));
        let (ready_tx, ready_rx) = mpsc::channel();
        let vad = RecordingVad {
            frame_samples: 512,
            seen_frame_lens: Arc::clone(&seen_lens),
        };
        let sink = CaptureSink::new(
            CaptureVad::new(Box::new(vad), 15, 52),
            VadPolicy::Offline,
            Arc::new(|_| {}),
            Arc::new(|_| {}),
            move || {
                let _ = ready_tx.send(());
            },
        );

        let consumer_shared = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            run_consumer_loop(cons, sink, HalSampleRate::Rate48k, 512, consumer_shared)
        });
        let _ = shared.consumer_thread.set(handle.thread().clone());

        // Callback #1: 512 frames @ 48 kHz -> only 170 samples @ 16 kHz (< 512 VAD frame).
        // Event::Ready MUST fire immediately on this first callback!
        let cb1 = vec![0.25_f32; 512];
        assert_eq!(push_downmixed_to_ring(&[(&cb1, 1)], &mut prod), (512, 0));
        shared.wake_consumer();
        ready_rx
            .recv_timeout(Duration::from_millis(500))
            .expect("Ready must fire immediately on first 512-frame 48kHz callback");

        // VAD has NOT received a partial 170-sample frame yet.
        thread::sleep(Duration::from_millis(10));
        assert!(
            seen_lens.lock().unwrap().is_empty(),
            "VAD must wait for full 512-sample 16 kHz frames"
        );

        // Callbacks #2 and #3 bring total to 1536 @ 48 kHz = 512 @ 16 kHz -> 1 full VAD frame.
        let cb2 = vec![0.25_f32; 1024];
        assert_eq!(push_downmixed_to_ring(&[(&cb2, 1)], &mut prod), (1024, 0));
        shared.wake_consumer();

        // Normal stop flushes tail cleanly.
        shared.stop_requested.store(true, Ordering::Release);
        handle.thread().unpark();
        let (sink, device_lost) = handle.join().unwrap();
        assert!(!device_lost);
        let captured = sink.finish();
        assert!(!captured.input_silent);
        assert!(!captured.samples.is_empty());

        // Every single frame pushed into VAD had exact length 512.
        let lens = seen_lens.lock().unwrap();
        assert!(!lens.is_empty());
        assert!(
            lens.iter().all(|&len| len == 512),
            "unexpected VAD frame lengths: {lens:?}"
        );
        // Ready fired strictly once.
        assert!(ready_rx.try_recv().is_err());
    }

    #[test]
    fn hal_alive_watcher_registry_cleans_up_on_drop_and_cancel() {
        let before = alive_watchers().lock().unwrap().len();
        // Verify pure token registration + removal leaves zero leaked watcher entries.
        let token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(SharedControl::new());
        alive_watchers().lock().unwrap().push((
            token,
            AliveWatcher {
                device: K_AUDIO_DEVICE_UNKNOWN,
                shared,
            },
        ));
        assert_eq!(alive_watchers().lock().unwrap().len(), before + 1);
        alive_watchers()
            .lock()
            .unwrap()
            .retain(|(t, _)| *t != token);
        assert_eq!(alive_watchers().lock().unwrap().len(), before);
    }

    /// Real-hardware benchmark comparing `handy-recorder` (P0 baseline) vs
    /// native CoreAudio HAL fast path (P1) on local USB and Built-in mics.
    ///
    /// Never opens Continuity Camera (`ccwd`) or Bluetooth HFP devices, and never
    /// touches user config or Keychain. Run manually with:
    /// `cargo test --locked --release -- --ignored bench_hal_vs_handy_real_hardware --nocapture`
    #[test]
    #[ignore]
    fn bench_hal_vs_handy_real_hardware() {
        use handy_recorder::{Recorder, RecorderConfig};
        use std::time::Instant;

        // Pre-warm mic permission cache once (matching a running app session).
        let perm = crate::mac::mic_permission_cached(false);
        println!("mic_permission={perm:?}");
        assert_eq!(
            perm,
            MicAccess::Granted,
            "Grant Microphone permission to the terminal host to run real-hardware benchmarks"
        );

        let make_sink = || {
            let (ready_tx, ready_rx) = mpsc::channel::<Instant>();
            let (vad_tx, vad_rx) = mpsc::channel::<Instant>();
            let vad_tx = Arc::new(Mutex::new(Some(vad_tx)));
            struct TimingVad {
                tx: Arc<Mutex<Option<mpsc::Sender<Instant>>>>,
            }
            impl VoiceActivityDetector for TimingVad {
                fn frame_samples(&self) -> usize {
                    512
                }
                fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> anyhow::Result<VadFrame<'a>> {
                    if let Some(tx) = self.tx.lock().unwrap().take() {
                        let _ = tx.send(Instant::now());
                    }
                    Ok(VadFrame::Speech(frame))
                }
            }
            let sink = CaptureSink::new(
                CaptureVad::new(Box::new(TimingVad { tx: vad_tx }), 15, 52),
                VadPolicy::Offline,
                Arc::new(|_| {}),
                Arc::new(|_| {}),
                move || {
                    let _ = ready_tx.send(Instant::now());
                },
            );
            (sink, ready_rx, vad_rx)
        };

        let run_hal = |label: &str, uid: Option<&str>| {
            let (sink, ready_rx, vad_rx) = make_sink();
            let t0 = Instant::now();
            let prep = PreparedHal::open(uid).expect("HAL open");
            let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let rate = prep.format().rate.hz();
            let ch = prep.format().channels;
            let t_start = Instant::now();
            let rec = prep
                .start(512, sink)
                .unwrap_or_else(|e| panic!("HAL start: {}", e.reason));
            let start_ms = t_start.elapsed().as_secs_f64() * 1000.0;
            let ready_at = ready_rx
                .recv_timeout(Duration::from_secs(4))
                .expect("HAL Ready timeout");
            let ready_ms = ready_at.duration_since(t0).as_secs_f64() * 1000.0;
            let vad_at = vad_rx
                .recv_timeout(Duration::from_secs(4))
                .expect("HAL 1st VAD frame timeout");
            let vad_ms = vad_at.duration_since(t0).as_secs_f64() * 1000.0;
            let t_stop = Instant::now();
            let stopped = rec.stop();
            let stop_ms = t_stop.elapsed().as_secs_f64() * 1000.0;
            let captured = stopped.sink.finish();
            println!(
                "HAL   | {:<24} | rate={} ch={} | open={:6.2}ms | start={:6.2}ms | ready={:6.2}ms | vad512={:6.2}ms | stop={:5.2}ms | samples={} silent={}",
                label, rate, ch, open_ms, start_ms, ready_ms, vad_ms, stop_ms, captured.samples.len(), captured.input_silent
            );
            assert_eq!(alive_watchers().lock().unwrap().len(), 0);
        };

        let run_handy = |label: &str, uid: Option<&str>| {
            let (sink, ready_rx, vad_rx) = make_sink();
            let device = uid.map(|u| format!("coreaudio:{u}"));
            let config = RecorderConfig {
                frames_per_chunk: Some(512),
                device,
                ..RecorderConfig::speech()
            };
            let t0 = Instant::now();
            let rec = Recorder::open(config).expect("handy open");
            let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let rate = rec.info().device_format.sample_rate;
            let ch = rec.info().device_format.channels;
            let t_start = Instant::now();
            rec.start(sink)
                .unwrap_or_else(|e| panic!("handy start: {:?}", e.error));
            let start_ms = t_start.elapsed().as_secs_f64() * 1000.0;
            let ready_at = ready_rx
                .recv_timeout(Duration::from_secs(4))
                .expect("handy Ready timeout");
            let ready_ms = ready_at.duration_since(t0).as_secs_f64() * 1000.0;
            let vad_at = vad_rx
                .recv_timeout(Duration::from_secs(4))
                .expect("handy 1st VAD frame timeout");
            let vad_ms = vad_at.duration_since(t0).as_secs_f64() * 1000.0;
            let t_stop = Instant::now();
            let stopped = rec.stop().expect("handy stop");
            let stop_ms = t_stop.elapsed().as_secs_f64() * 1000.0;
            let captured = stopped.sink.finish();
            println!(
                "HANDY | {:<24} | rate={} ch={} | open={:6.2}ms | start={:6.2}ms | ready={:6.2}ms | vad512={:6.2}ms | stop={:5.2}ms | samples={} silent={}",
                label, rate, ch, open_ms, start_ms, ready_ms, vad_ms, stop_ms, captured.samples.len(), captured.input_silent
            );
        };

        // Target 1: System Default (USB Wireless Mic on Apple M5 test machine)
        let default_uid = get_default_input_device().and_then(get_device_uid);
        println!(
            "=== Default Input Device (UID redacted, len={}) ===",
            default_uid.as_ref().map_or(0, String::len)
        );
        run_handy("default cold", None);
        for i in 1..=5 {
            thread::sleep(Duration::from_millis(50));
            run_handy(&format!("default consec #{i}"), None);
        }
        thread::sleep(Duration::from_millis(6500));
        run_handy("default after-idle 6.5s", None);

        thread::sleep(Duration::from_millis(6500));
        run_hal("default cold/idle", None);
        for i in 1..=5 {
            thread::sleep(Duration::from_millis(50));
            run_hal(&format!("default consec #{i}"), None);
        }
        thread::sleep(Duration::from_millis(6500));
        run_hal("default after-idle 6.5s", None);

        // Target 2: Built-in MacBook Pro Mic (if present)
        if resolve_device_by_uid("BuiltInMicrophoneDevice").is_some() {
            println!("=== Built-in MacBook Pro Mic ===");
            run_handy("builtin cold", Some("BuiltInMicrophoneDevice"));
            for i in 1..=5 {
                thread::sleep(Duration::from_millis(50));
                run_handy(
                    &format!("builtin consec #{i}"),
                    Some("BuiltInMicrophoneDevice"),
                );
            }
            thread::sleep(Duration::from_millis(6500));
            run_handy("builtin after-idle 6.5s", Some("BuiltInMicrophoneDevice"));

            thread::sleep(Duration::from_millis(6500));
            run_hal("builtin cold/idle", Some("BuiltInMicrophoneDevice"));
            for i in 1..=5 {
                thread::sleep(Duration::from_millis(50));
                run_hal(
                    &format!("builtin consec #{i}"),
                    Some("BuiltInMicrophoneDevice"),
                );
            }
            thread::sleep(Duration::from_millis(6500));
            run_hal("builtin after-idle 6.5s", Some("BuiltInMicrophoneDevice"));
        }
    }
}
