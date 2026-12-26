//! Keeps to one RomP per data folder, as two could sync the same game's saves at once. A later
//! launch hands its link to the RomP already open, and ends before it touches anything.

use romp_proto::socket::{UnixListener, UnixStream};
use std::fs::{File, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK: &str = "romp.lock";
/// How long a launch keeps trying a RomP that is still starting, or is quitting.
const PATIENCE: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_millis(100);
/// How long the open RomP waits for a launch to say what it wants.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const LONGEST_LINK: u64 = 4096;
const TAKEN: u8 = b'+';

pub enum Launch {
    /// The only RomP, which should run.
    First(Instance),
    /// Another RomP is open and has taken this launch's link.
    HandedOver,
}

/// Held for as long as this RomP is the open one.
pub struct Instance {
    socket: PathBuf,
    listener: Option<UnixListener>,
    /// The system lets go of the lock when RomP ends, even in a crash that leaves the socket.
    _lock: File,
}

/// Claims the data folder for this RomP, or hands `link` to the RomP that has it.
pub fn claim(data: &Path, link: Option<&str>) -> io::Result<Launch> {
    claim_within(data, link, PATIENCE)
}

fn claim_within(data: &Path, link: Option<&str>, patience: Duration) -> io::Result<Launch> {
    std::fs::create_dir_all(data)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join(LOCK))?;
    let socket = socket_path(data);
    let deadline = Instant::now() + patience;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                return Ok(Launch::First(Instance {
                    listener: listen(&socket),
                    socket,
                    _lock: lock,
                }));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e),
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match hand_over(&socket, link, left.max(RETRY)) {
            Ok(()) => return Ok(Launch::HandedOver),
            Err(e) if left.is_zero() => {
                return Err(io::Error::new(io::ErrorKind::ResourceBusy, e));
            }
            Err(_) => std::thread::sleep(RETRY),
        }
    }
}

// Every launch must find the same socket, even through a short alias for a
// long folder, or if someone moves a file in that folder while RomP runs.
fn socket_path(data: &Path) -> PathBuf {
    let canonical = data.canonicalize().unwrap_or_else(|_| data.to_owned());
    let key = crate::cores::sha256_hex(canonical.as_os_str().as_encoded_bytes());
    let dir = socket_dir().unwrap_or_else(|e| {
        eprintln!("RomP can't use the temporary socket folder: {e}");
        canonical
    });
    dir.join(format!("romp-{}.sock", &key[..24]))
}

#[cfg(windows)]
fn socket_dir() -> io::Result<PathBuf> {
    // A desktop shortcut and a terminal can have different TEMP settings.
    let dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Temp");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(unix)]
fn socket_dir() -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};

    // TMPDIR itself can exceed the socket limit. Use a private directory
    // under /tmp and never follow a link another user put there.
    let uid = unsafe { libc::geteuid() };
    let dir = PathBuf::from(format!("/tmp/romp-{uid}"));
    if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn remove_socket(path: &Path) {
    if is_socket(path) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(unix)]
fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    path.symlink_metadata()
        .is_ok_and(|m| m.file_type().is_socket())
}

#[cfg(windows)]
fn is_socket(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            FindClose, FindFirstFileW, FILE_ATTRIBUTE_REPARSE_POINT, WIN32_FIND_DATAW,
        },
        System::SystemServices::IO_REPARSE_TAG_AF_UNIX,
    };

    // Windows marks Unix sockets with a specific reparse tag. Check the entry
    // itself so we never remove a symlink, junction or ordinary file.
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut entry = WIN32_FIND_DATAW::default();
    // SAFETY: name is NUL-terminated, entry is writable and we close only a valid handle.
    unsafe {
        let handle = FindFirstFileW(name.as_ptr(), &mut entry);
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        FindClose(handle);
    }
    entry.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && entry.dwReserved0 == IO_REPARSE_TAG_AF_UNIX
}

/// Only for the holder of the lock, as it replaces the socket an earlier RomP left.
fn listen(socket: &Path) -> Option<UnixListener> {
    remove_socket(socket);
    UnixListener::bind(socket)
        .inspect_err(|e| eprintln!("RomP can't take links from later launches: {e}"))
        .ok()
}

fn hand_over(socket: &Path, link: Option<&str>, wait: Duration) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(wait))?;
    stream.write_all(format!("{}\n", link.unwrap_or_default()).as_bytes())?;
    let mut answer = [0];
    stream.read_exact(&mut answer)?;
    if answer[0] == TAKEN {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

/// A later launch, waiting to hear that its link was taken.
pub struct Visit {
    /// None when RomP was only started again.
    pub link: Option<String>,
    stream: UnixStream,
}

impl Visit {
    /// Lets the later launch end. When RomP quits before this, that launch opens instead.
    pub fn taken(mut self) {
        let _ = self.stream.write_all(&[TAKEN]);
    }
}

fn receive(stream: UnixStream) -> io::Result<Visit> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new((&stream).take(LONGEST_LINK)).read_line(&mut line)?;
    let Some(link) = line.strip_suffix('\n') else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(Visit {
        link: (!link.is_empty()).then(|| link.to_string()),
        stream,
    })
}

impl Instance {
    /// Hands each later launch to `visit`, on a thread of its own.
    pub fn on_visit(&mut self, visit: impl Fn(Visit) + Send + 'static) {
        let Some(listener) = self.listener.take() else {
            return;
        };
        std::thread::spawn(move || loop {
            match listener.accept().and_then(|(stream, _)| receive(stream)) {
                Ok(launch) => visit(launch),
                Err(e) => {
                    tracing::warn!("a later launch of RomP didn't get through: {e}");
                    std::thread::sleep(RETRY);
                }
            }
        });
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // Before the lock goes, so it can't be the next RomP's socket.
        remove_socket(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const SOON: Duration = Duration::from_millis(300);

    fn first(data: &Path) -> Instance {
        match claim_within(data, None, SOON).unwrap() {
            Launch::First(instance) => instance,
            Launch::HandedOver => panic!("another RomP has the folder"),
        }
    }

    #[test]
    fn a_later_launch_hands_over_its_link() {
        let data = tempfile::tempdir().unwrap();
        check_handoff(data.path());
    }

    #[test]
    fn long_data_paths_keep_separate_sockets() {
        let data = tempfile::tempdir().unwrap();
        let long = data.path().join("a".repeat(110));
        let _other = first(&long.join("one"));
        check_handoff(&long.join("two"));
    }

    fn check_handoff(data: &Path) {
        let mut open = first(data);
        let (tx, rx) = mpsc::channel();
        open.on_visit(move |visit| {
            tx.send(visit.link.clone()).unwrap();
            visit.taken();
        });
        for link in [Some("romm://play/123"), None] {
            assert!(matches!(
                claim_within(data, link, PATIENCE).unwrap(),
                Launch::HandedOver
            ));
            assert_eq!(rx.recv().unwrap().as_deref(), link);
        }
    }

    #[test]
    fn only_one_of_many_launches_at_once_runs() {
        let data = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let launches: Vec<_> = (0..8)
            .map(|_| {
                let (data, tx) = (data.path().to_path_buf(), tx.clone());
                std::thread::spawn(move || {
                    match claim_within(&data, Some("romm://play/1"), PATIENCE).unwrap() {
                        Launch::First(mut open) => {
                            open.on_visit(Visit::taken);
                            tx.send(open).unwrap();
                            true
                        }
                        Launch::HandedOver => false,
                    }
                })
            })
            .collect();
        let _open = rx.recv().unwrap();
        let ran = launches
            .into_iter()
            .map(|launch| launch.join().unwrap())
            .filter(|&ran| ran)
            .count();
        assert_eq!(ran, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_short_alias_reaches_the_same_long_data_folder() {
        let data = tempfile::tempdir().unwrap();
        let long = data.path().join("a".repeat(110));
        let short = data.path().join("short");
        let mut open = first(&long);
        std::os::unix::fs::symlink(&long, &short).unwrap();
        open.on_visit(Visit::taken);
        assert!(matches!(claim(&short, None).unwrap(), Launch::HandedOver));
    }

    #[test]
    fn moving_a_file_in_the_data_folder_does_not_change_the_socket() {
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("romp.sock");
        std::fs::write(&path, "keep").unwrap();
        let mut open = first(data.path());
        open.on_visit(Visit::taken);
        std::fs::rename(path, data.path().join("moved")).unwrap();
        assert!(matches!(
            claim(data.path(), None).unwrap(),
            Launch::HandedOver
        ));
    }

    #[test]
    fn a_regular_file_at_the_socket_path_survives_startup_and_shutdown() {
        let data = tempfile::tempdir().unwrap();
        let path = socket_path(data.path());
        std::fs::write(&path, "keep").unwrap();
        drop(first(data.path()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_leaves_a_file_that_replaced_the_socket() {
        let data = tempfile::tempdir().unwrap();
        let open = first(data.path());
        let path = open.socket.clone();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "keep").unwrap();
        drop(open);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_socket_left_by_a_crash_is_replaced() {
        let data = tempfile::tempdir().unwrap();
        drop(UnixListener::bind(socket_path(data.path())).unwrap());
        assert!(socket_path(data.path()).symlink_metadata().is_ok());
        assert!(first(data.path()).listener.is_some());
    }

    #[test]
    fn a_launch_opens_when_the_open_romp_quits_without_taking_its_link() {
        let data = tempfile::tempdir().unwrap();
        let mut open = first(data.path());
        let (tx, rx) = mpsc::channel();
        open.on_visit(move |visit| tx.send(visit).unwrap());
        let folder = data.path().to_path_buf();
        let later =
            std::thread::spawn(move || claim_within(&folder, Some("romm://play/1"), PATIENCE));
        // While saves are syncing, the UI declines the visit and still owns the lock.
        drop(rx.recv_timeout(PATIENCE).unwrap());
        let visit = rx.recv_timeout(PATIENCE).unwrap();
        drop(open);
        drop(visit);
        assert!(matches!(later.join().unwrap().unwrap(), Launch::First(_)));
    }

    #[test]
    fn a_launch_gives_up_on_a_romp_that_never_answers() {
        let data = tempfile::tempdir().unwrap();
        let _open = first(data.path());
        assert!(claim_within(data.path(), None, SOON).is_err());
    }
}
