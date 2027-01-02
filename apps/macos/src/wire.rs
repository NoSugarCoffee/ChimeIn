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
    path::PathBuf,
    time::Duration,
};

pub const HOST: &str = "com.chimein.macos";
pub const INLINE: &str = "com.chimein.inputmethod.Inline";
/// Inline posts this after it queues a dictionary suggestion. The host process
/// reloads the open Dictionary page; Inline cannot reach that UI directly.
pub const SUGGESTIONS_UPDATED: &str = "com.chimein.macos.suggestions-updated";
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
        .join("Library/Input Methods/ChimeIn Inline.app")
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
    if id.to_string() != peer
        || !match peer {
            INLINE => {
                path == installed()
                    .join("Contents/MacOS/ChimeInInline")
                    .canonicalize()?
            }
            HOST => path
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
