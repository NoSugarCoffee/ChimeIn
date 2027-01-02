use chimein_core::input::Edit;
use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::CFURL;
use objc2_foundation::{NSDistributedNotificationCenter, NSString};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::Duration,
};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISRegisterInputSource(url: &CFURL) -> i32;
}

/// macOS enumerates an input method only when the bundle identifier contains `.inputmethod.`.
/// Data and Keychain stay on `com.chimein.macos` so existing profiles keep working.
pub const BUNDLE: &str = "com.chimein.inputmethod.chimein";
pub const HOST: &str = BUNDLE;
pub const IME: &str = BUNDLE;
pub const IME_MODE: &str = "com.chimein.inputmethod.chimein.pinyin";
pub const IME_EXECUTABLE: &str = "ChimeInIME";
/// IPC role for the Input Method process. Distinct from the shared bundle identifier.
pub const INLINE: &str = "ime";
/// IPC role for the dictation host process.
pub const HOST_PEER: &str = "host";
/// Inline posts this after it queues a dictionary suggestion. The host process
/// reloads the open Dictionary page; Inline cannot reach that UI directly.
pub const SUGGESTIONS_UPDATED: &str = "com.chimein.macos.suggestions-updated";
pub const SHOW_SETTINGS: &str = "com.chimein.macos.show-settings";
pub const SHOW_PERMISSIONS: &str = "com.chimein.macos.show-permissions";
pub const TOGGLE_DICTATION: &str = "com.chimein.macos.toggle-dictation";
pub const SET_LANGUAGE_SYSTEM: &str = "com.chimein.macos.set-language-system";
pub const SET_LANGUAGE_ZH: &str = "com.chimein.macos.set-language-zh";
pub const SET_LANGUAGE_EN: &str = "com.chimein.macos.set-language-en";
const LIMIT: usize = 131072;

pub fn post_notification(name: &str) {
    let name = NSString::from_str(name);
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(&name, None, None, true);
    }
}

/// Non-blocking `flock`-backed single-instance lock for the `chimein` host process.
/// Released automatically by the kernel when dropped or when the process exits.
pub struct InstanceLock {
    _file: fs::File,
}

impl InstanceLock {
    pub fn default_path() -> anyhow::Result<PathBuf> {
        Ok(chimein_core::app_data_dir()?.join("chimein.lock"))
    }

    /// Attempts to acquire an exclusive non-blocking `flock` at `path`.
    /// Returns `Ok(Some(lock))` if acquired, or `Ok(None)` if another holder owns it.
    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.kind() == io::ErrorKind::WouldBlock
            {
                return Ok(None);
            }
            return Err(err);
        }
        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = writeln!(file, "{}", std::process::id());
        let _ = file.flush();
        Ok(Some(Self { _file: file }))
    }
}

/// Resolves the enclosing `ChimeIn.app` bundle path from the current executable.
/// Bare `Contents/MacOS/<bin>` launches make `NSBundle.mainBundle` point at the
/// executable directory, which `TISRegisterInputSource` ignores.
pub fn current_bundle_path() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let macos = exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Input method executable has no parent directory"))?;
    let contents = macos
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Input method executable is outside Contents/MacOS"))?;
    let bundle = contents
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Input method bundle path is incomplete"))?;
    anyhow::ensure!(
        macos.file_name().and_then(|name| name.to_str()) == Some("MacOS")
            && contents.file_name().and_then(|name| name.to_str()) == Some("Contents")
            && bundle.extension().and_then(|ext| ext.to_str()) == Some("app"),
        "Input method executable must live in ChimeIn.app/Contents/MacOS"
    );
    Ok(bundle.to_path_buf())
}

/// Registers the `ChimeIn.app` input source bundle with LaunchServices and Carbon TIS.
pub fn register_input_source(bundle: &Path, restart_imk_agent: bool) -> anyhow::Result<i32> {
    anyhow::ensure!(
        bundle.join("Contents/MacOS").join(IME_EXECUTABLE).is_file(),
        "ChimeIn.app is not installed in Library/Input Methods"
    );
    let lsregister =
        "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    if Path::new(lsregister).is_file() {
        let _ = std::process::Command::new(lsregister)
            .arg("-f")
            .arg(bundle)
            .status();
    }
    let url = CFURL::from_directory_path(bundle)
        .ok_or_else(|| anyhow::anyhow!("Invalid input method path"))?;
    let status = unsafe { TISRegisterInputSource(&url) };
    anyhow::ensure!(
        status == 0,
        "TISRegisterInputSource failed with status {status}"
    );
    if restart_imk_agent {
        let _ = std::process::Command::new("/usr/bin/killall")
            .arg("imklaunchagent")
            .status();
    }
    Ok(status)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Begin,
    Update,
    Finish,
    Cancel,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Payload {
    pub op: Op,
    pub session: String,
    pub target: i32,
    pub text: String,
}

pub fn installed() -> PathBuf {
    std::env::home_dir()
        .expect("macOS home directory")
        .join("Library/Input Methods/ChimeIn.app")
}

pub fn system_installed() -> PathBuf {
    PathBuf::from("/Library/Input Methods/ChimeIn.app")
}

pub const HOST_EXECUTABLE: &str = "chimein";

fn bundle_executable(bundle: &Path, name: &str) -> PathBuf {
    bundle.join("Contents/MacOS").join(name)
}

fn current_bundle_sibling(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    if macos.file_name().and_then(|s| s.to_str()) != Some("MacOS")
        || contents.file_name().and_then(|s| s.to_str()) != Some("Contents")
        || bundle.extension().and_then(|s| s.to_str()) != Some("app")
    {
        return None;
    }
    macos.join(name).canonicalize().ok()
}

fn peer_path_allowed_with_sibling(path: &Path, executable: &str, sibling: Option<&Path>) -> bool {
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    let allowed = [installed(), system_installed()];
    if allowed.iter().any(|bundle| {
        bundle_executable(bundle, executable)
            .canonicalize()
            .ok()
            .is_some_and(|expected| expected == path)
    }) {
        return true;
    }
    // Local verification running directly from a packaged bundle (e.g. apps/macos/out/ChimeIn.app)
    // trusts only the exact canonical sibling executable inside the same bundle, never an arbitrary
    // suffix-matched path elsewhere on disk.
    sibling
        .and_then(|s| s.canonicalize().ok())
        .is_some_and(|expected| expected == path)
}

pub fn ime_path_allowed(path: &Path) -> bool {
    let sibling = current_bundle_sibling(IME_EXECUTABLE);
    peer_path_allowed_with_sibling(path, IME_EXECUTABLE, sibling.as_deref())
}

pub fn host_path_allowed(path: &Path) -> bool {
    let sibling = current_bundle_sibling(HOST_EXECUTABLE);
    peer_path_allowed_with_sibling(path, HOST_EXECUTABLE, sibling.as_deref())
}

fn host_ready_marker_path(uid: u32, pid: i32) -> PathBuf {
    std::env::temp_dir().join(format!("chimein-host-ready-{uid}-{pid}"))
}

fn write_host_marker(state: &[u8]) {
    let uid = unsafe { libc::getuid() };
    let pid = std::process::id() as i32;
    let path = host_ready_marker_path(uid, pid);
    if fs::write(&path, state).is_ok() {
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
}

pub fn mark_host_ready() {
    write_host_marker(b"ready");
}

pub fn set_host_recording(recording: bool) {
    write_host_marker(if recording { b"recording" } else { b"ready" });
}

pub fn clear_host_ready() {
    let uid = unsafe { libc::getuid() };
    let pid = std::process::id() as i32;
    let _ = fs::remove_file(host_ready_marker_path(uid, pid));
}

pub fn is_host_ready(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let uid = unsafe { libc::getuid() };
    let path = host_ready_marker_path(uid, pid);
    path.symlink_metadata()
        .is_ok_and(|m| m.file_type().is_file() && m.uid() == uid)
}

pub fn is_host_recording(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let uid = unsafe { libc::getuid() };
    let path = host_ready_marker_path(uid, pid);
    path.symlink_metadata()
        .is_ok_and(|m| m.file_type().is_file() && m.uid() == uid)
        && fs::read(&path).is_ok_and(|bytes| bytes == b"recording")
}
fn socket_path() -> PathBuf {
    std::env::temp_dir().join("chimein-inline-v1.sock")
}

pub fn listen() -> io::Result<UnixListener> {
    let path = socket_path();
    if let Ok(m) = path.symlink_metadata() {
        if !m.file_type().is_socket()
            || m.uid() != unsafe { libc::getuid() }
            || UnixStream::connect(&path).is_ok()
        {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub fn authenticate(stream: &UnixStream, peer: &str) -> io::Result<()> {
    let fd = stream.as_raw_fd();
    let (mut uid, mut gid, mut pid) = (0, 0, 0i32);
    let mut len = size_of::<i32>() as libc::socklen_t;
    // LOCAL_PEERPID and getpeereid describe the connected endpoint, not fields from the packet.
    let ok = unsafe {
        libc::getpeereid(fd, &mut uid, &mut gid) == 0
            && uid == libc::getuid()
            && libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut len,
            ) == 0
    };
    let denied = io::ErrorKind::PermissionDenied;
    if !ok || len as usize != size_of::<i32>() || pid <= 0 {
        return Err(denied.into());
    }
    if let Some(m) = objc2::MainThreadMarker::new() {
        verify_process(m, pid, peer)?;
    } else {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let peer = peer.to_owned();
        crate::on_main(move |m| {
            let _ = tx.send(verify_process(m, pid, &peer));
        });
        rx.recv_timeout(Duration::from_millis(400))
            .map_err(|_| denied)??;
    }
    let timeout = Some(Duration::from_millis(if peer == INLINE {
        650
    } else {
        500
    }));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)
}

fn verify_process(_: objc2::MainThreadMarker, pid: i32, peer: &str) -> io::Result<()> {
    let denied = io::ErrorKind::PermissionDenied;
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid).ok_or(denied)?;
    let id = app.bundleIdentifier().ok_or(denied)?;
    let path = PathBuf::from(
        app.executableURL()
            .and_then(|u| u.path())
            .ok_or(denied)?
            .to_string(),
    )
    .canonicalize()?;
    // Both processes share the input-method bundle identifier, so the role is the executable path.
    if id.to_string() != BUNDLE
        || !match peer {
            INLINE => ime_path_allowed(&path),
            HOST_PEER => host_path_allowed(&path),
            _ => false,
        }
    {
        return Err(denied.into());
    }
    Ok(())
}

pub fn reply(stream: &mut UnixStream, result: Edit) -> io::Result<()> {
    stream.write_all(&[match result {
        Edit::Unavailable => 0,
        Edit::Applied => 1,
        Edit::Interrupted => 2,
        Edit::Uncertain => 3,
        Edit::Guarded => 4,
    }])
}

pub fn receive(stream: &mut UnixStream) -> io::Result<Payload> {
    let mut size = [0; 4];
    stream.read_exact(&mut size)?;
    let n = u32::from_be_bytes(size) as usize;
    if !(1..=LIMIT).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; n];
    stream.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn exchange(stream: &mut UnixStream, payload: &Payload) -> Edit {
    let Ok(bytes) = serde_json::to_vec(payload) else {
        return Edit::Interrupted;
    };
    if bytes.len() > LIMIT {
        return Edit::Interrupted;
    }
    let mut result = [0];
    if stream
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .and_then(|_| stream.write_all(&bytes))
        .and_then(|_| stream.read_exact(&mut result))
        .is_err()
    {
        return Edit::Uncertain;
    }
    match result[0] {
        0 => Edit::Unavailable,
        1 => Edit::Applied,
        2 => Edit::Interrupted,
        4 => Edit::Guarded,
        _ => Edit::Uncertain,
    }
}
pub fn request(payload: Payload) -> Edit {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else {
        return Edit::Unavailable;
    };
    if authenticate(&stream, INLINE).is_err() {
        return Edit::Unavailable;
    }
    exchange(&mut stream, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_updated_notification_is_shared() {
        assert_eq!(SUGGESTIONS_UPDATED, "com.chimein.macos.suggestions-updated");
        assert_eq!(SHOW_SETTINGS, "com.chimein.macos.show-settings");
        assert_eq!(SHOW_PERMISSIONS, "com.chimein.macos.show-permissions");
        assert_eq!(TOGGLE_DICTATION, "com.chimein.macos.toggle-dictation");
        assert_eq!(SET_LANGUAGE_SYSTEM, "com.chimein.macos.set-language-system");
        assert_eq!(SET_LANGUAGE_ZH, "com.chimein.macos.set-language-zh");
        assert_eq!(SET_LANGUAGE_EN, "com.chimein.macos.set-language-en");
        assert_eq!(IME_MODE, "com.chimein.inputmethod.chimein.pinyin");
        assert_eq!(BUNDLE, "com.chimein.inputmethod.chimein");
    }

    #[test]
    fn single_instance_flock_blocks_second_holder_until_released() {
        let root =
            std::env::temp_dir().join(format!("chimein-instance-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let lock_path = root.join("nested/chimein.lock");

        let first = InstanceLock::try_acquire(&lock_path)
            .expect("first acquire succeeds")
            .expect("first holder owns lock");
        // Second acquisition on a separate open file description fails cleanly with Ok(None).
        assert!(
            InstanceLock::try_acquire(&lock_path)
                .expect("contended acquire returns Ok(None)")
                .is_none(),
            "second acquisition must fail cleanly while lock is held"
        );

        drop(first);

        // Once released, acquisition succeeds immediately.
        let second = InstanceLock::try_acquire(&lock_path)
            .expect("re-acquire after release succeeds")
            .expect("new holder owns lock after release");
        assert!(InstanceLock::try_acquire(&lock_path).unwrap().is_none());
        drop(second);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn register_input_source_rejects_bundle_without_ime_binary() {
        let root = std::env::temp_dir().join(format!("chimein-reg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let err = register_input_source(&root, false).unwrap_err().to_string();
        assert!(err.contains("not installed"), "{err}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ime_peer_accepts_same_bundle_sibling_and_rejects_spoof_or_host() {
        let root = std::env::temp_dir().join(format!("chimein-ime-peer-{}", std::process::id()));
        let ime = root.join("ChimeIn.app/Contents/MacOS/ChimeInIME");
        let host = root.join("ChimeIn.app/Contents/MacOS/chimein");
        let spoof = root.join("spoof/ChimeIn.app/Contents/MacOS/ChimeInIME");
        std::fs::create_dir_all(ime.parent().unwrap()).unwrap();
        std::fs::create_dir_all(spoof.parent().unwrap()).unwrap();
        std::fs::write(&ime, b"ime").unwrap();
        std::fs::write(&host, b"host").unwrap();
        std::fs::write(&spoof, b"spoof").unwrap();
        assert!(peer_path_allowed_with_sibling(
            &ime,
            IME_EXECUTABLE,
            Some(&ime)
        ));
        assert!(!peer_path_allowed_with_sibling(
            &spoof,
            IME_EXECUTABLE,
            Some(&ime)
        ));
        assert!(!peer_path_allowed_with_sibling(
            &spoof,
            IME_EXECUTABLE,
            None
        ));
        assert!(!peer_path_allowed_with_sibling(
            &host,
            IME_EXECUTABLE,
            Some(&ime)
        ));
        assert!(peer_path_allowed_with_sibling(
            &host,
            HOST_EXECUTABLE,
            Some(&host)
        ));
        assert!(!peer_path_allowed_with_sibling(
            &ime,
            HOST_EXECUTABLE,
            Some(&host)
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn host_ready_marker_tracks_current_process() {
        let pid = std::process::id() as i32;
        clear_host_ready();
        assert!(!is_host_ready(pid));
        assert!(!is_host_recording(pid));
        assert!(!is_host_ready(0));
        mark_host_ready();
        assert!(is_host_ready(pid));
        assert!(!is_host_recording(pid));
        set_host_recording(true);
        assert!(is_host_ready(pid));
        assert!(is_host_recording(pid));
        set_host_recording(false);
        assert!(is_host_ready(pid));
        assert!(!is_host_recording(pid));
        clear_host_ready();
        assert!(!is_host_ready(pid));
        assert!(!is_host_recording(pid));
    }

    #[test]
    fn guarded_protocol() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        assert!(authenticate(&a, INLINE).is_err());
        let t = std::thread::spawn(move || {
            let p = receive(&mut b).unwrap();
            assert_eq!(p.op, Op::Finish);
            assert_eq!(p.text, "中文🌙");
            reply(&mut b, Edit::Applied).unwrap();
            assert!(receive(&mut b).is_err());
        });
        let p = Payload {
            session: "id".into(),
            target: 1,
            text: "中文🌙".into(),
            op: Op::Finish,
        };
        assert_eq!(exchange(&mut a, &p), Edit::Applied);
        a.write_all(&u32::MAX.to_be_bytes()).unwrap();
        t.join().unwrap();
        assert_eq!(exchange(&mut a, &p), Edit::Uncertain);
    }
}
