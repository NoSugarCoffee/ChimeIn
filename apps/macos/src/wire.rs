use chimein_core::input::Edit;
use objc2_app_kit::NSRunningApplication;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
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
const LIMIT: usize = 131072;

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

fn ime_executable(bundle: &Path) -> PathBuf {
    bundle.join("Contents/MacOS").join(IME_EXECUTABLE)
}

pub fn ime_path_allowed(path: &Path) -> bool {
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    let allowed = [installed(), system_installed()];
    if allowed.iter().any(|bundle| {
        ime_executable(bundle)
            .canonicalize()
            .ok()
            .is_some_and(|expected| expected == path)
    }) {
        return true;
    }
    // Local verification may register the packaged bundle before it is copied
    // into an Input Methods folder.
    path.ends_with(format!("ChimeIn.app/Contents/MacOS/{IME_EXECUTABLE}"))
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
            HOST_PEER => path
                .to_string_lossy()
                .ends_with(".app/Contents/MacOS/chimein"),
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
        assert_eq!(IME_MODE, "com.chimein.inputmethod.chimein.pinyin");
        assert_eq!(BUNDLE, "com.chimein.inputmethod.chimein");
    }

    #[test]
    fn ime_peer_accepts_packaged_bundle_and_rejects_host() {
        let root = std::env::temp_dir().join(format!("chimein-ime-peer-{}", std::process::id()));
        let ime = root.join("ChimeIn.app/Contents/MacOS/ChimeInIME");
        let host = root.join("ChimeIn.app/Contents/MacOS/chimein");
        std::fs::create_dir_all(ime.parent().unwrap()).unwrap();
        std::fs::write(&ime, b"ime").unwrap();
        std::fs::write(&host, b"host").unwrap();
        assert!(ime_path_allowed(&ime));
        assert!(!ime_path_allowed(&host));
        let _ = std::fs::remove_dir_all(root);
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
