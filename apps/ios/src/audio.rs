use block2::RcBlock;
use objc2::{rc::Retained, AnyThread};
use objc2_avf_audio::*;
use objc2_foundation::{ns_string, NSBundle, NSString};
use std::{cell::Cell, ptr::NonNull};

pub const SECONDS: usize = 30;
const RATE: usize = 16000;

#[derive(Default)]
pub struct Audio {
    samples: Vec<f32>,
    rate: f64,
}

impl Audio {
    pub fn append(&mut self, buffer: &AVAudioPCMBuffer) -> bool {
        // AVFAudio lends the channel pointers only for this callback. Copy before returning.
        unsafe {
            let format = buffer.format();
            let rate = format.sampleRate();
            let count = format.channelCount() as usize;
            let channels = buffer.floatChannelData();
            if channels.is_null()
                || count == 0
                || !(8000.0..=384000.).contains(&rate)
                || format.commonFormat() != AVAudioCommonFormat::PCMFormatFloat32
            {
                return false;
            }
            let first = self.samples.is_empty();
            if first {
                self.rate = rate;
                self.samples.reserve(rate as usize * SECONDS);
            }
            let frames = (buffer.frameLength() as usize)
                .min((self.rate as usize * SECONDS).saturating_sub(self.samples.len()));
            if frames == 0 || rate != self.rate {
                return false;
            }
            let stride = buffer.stride();
            if count == 1 && stride == 1 {
                self.samples
                    .extend_from_slice(std::slice::from_raw_parts((*channels).as_ptr(), frames));
            } else {
                let channels = std::slice::from_raw_parts(channels, count);
                for frame in 0..frames {
                    let sum: f32 = channels
                        .iter()
                        .map(|c| *c.as_ptr().add(frame * stride))
                        .sum();
                    self.samples.push(sum / count as f32);
                }
            }
            first
        }
    }

    pub fn pcm(&self) -> Option<Vec<f32>> {
        if self.samples.is_empty() {
            return None;
        }
        // Both buffers are mono Float32. The input block is synchronous and returns
        // a borrowed pointer, so the input stays alive through convertToBuffer.
        unsafe {
            let source = format(self.rate)?;
            let target = format(RATE as f64)?;
            let converter = AVAudioConverter::initFromFormat_toFormat(
                AVAudioConverter::alloc(),
                &source,
                &target,
            )?;
            let input = buffer(&source, self.samples.len().try_into().ok()?)?;
            let output = buffer(&target, (RATE * SECONDS) as u32)?;
            input.setFrameLength(input.frameCapacity());
            (*input.floatChannelData())
                .as_ptr()
                .copy_from_nonoverlapping(self.samples.as_ptr(), self.samples.len());
            let sent = Cell::new(false);
            let supply = RcBlock::new(
                move |_packets: u32, mut status: NonNull<AVAudioConverterInputStatus>| {
                    if sent.replace(true) {
                        *status.as_mut() = AVAudioConverterInputStatus::EndOfStream;
                        std::ptr::null_mut()
                    } else {
                        *status.as_mut() = AVAudioConverterInputStatus::HaveData;
                        Retained::as_ptr(&input).cast_mut().cast::<AVAudioBuffer>()
                    }
                },
            );
            let status = converter.convertToBuffer_error_withInputFromBlock(
                &output,
                None,
                RcBlock::as_ptr(&supply),
            );
            if status == AVAudioConverterOutputStatus::Error {
                return None;
            }
            Some(
                std::slice::from_raw_parts(
                    (*output.floatChannelData()).as_ptr(),
                    output.frameLength() as usize,
                )
                .to_vec(),
            )
        }
    }
}

fn format(rate: f64) -> Option<Retained<AVAudioFormat>> {
    unsafe {
        AVAudioFormat::initStandardFormatWithSampleRate_channels(AVAudioFormat::alloc(), rate, 1)
    }
}

fn buffer(format: &AVAudioFormat, count: u32) -> Option<Retained<AVAudioPCMBuffer>> {
    unsafe {
        AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), format, count)
    }
}

pub fn sample(index: usize) -> Option<Vec<f32>> {
    let name = NSString::from_str(["Chinese", "Mixed"].get(index)?);
    let url = NSBundle::mainBundle()
        .URLForResource_withExtension(Some(&name), Some(ns_string!("aiff")))?;
    let mut audio = Audio::default();
    unsafe {
        let file = AVAudioFile::initForReading_error(AVAudioFile::alloc(), &url).ok()?;
        let input = buffer(&file.processingFormat(), file.length().try_into().ok()?)?;
        file.readIntoBuffer_error(&input).ok()?;
        audio.append(&input);
    }
    audio.pcm()
}
