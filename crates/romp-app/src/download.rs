use crate::romm::client::{refusal, Client, Error};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tr::tr;
use url::Url;

#[derive(Debug)]
pub enum DownloadError {
    Network(Error),
    Io(String),
    HashMismatch,
    Cancelled,
    UnsafePath,
    Unpack(String),
    Foreign(Foreign),
    /// Looked for in RomM's library folder only, and not all there.
    NotInLibrary,
}

/// A game kept in another emulator's own format, which no core RomP runs can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    pub ext: String,
    pub owner: &'static str,
    pub instead: &'static str,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(Error::Unreachable) => f.write_str(&tr!("Could not reach the server")),
            Self::Network(e) => f.write_str(&tr!("Download failed: {e}", e)),
            Self::Io(e) => f.write_str(&tr!("Could not save the file: {e}", e)),
            Self::HashMismatch => f.write_str(&tr!("The downloaded file is corrupted; try again")),
            Self::Cancelled => f.write_str(&tr!("Download cancelled")),
            Self::UnsafePath => f.write_str(&tr!("The server sent an invalid file path")),
            Self::Unpack(e) => write!(f, "{e}"),
            Self::NotInLibrary => f.write_str(&tr!("Not in RomM's library on this computer")),
            Self::Foreign(found) => f.write_str(&tr!(
                "This copy is in {0}'s own format ({1}), which RomP can't play. A {2} copy of the game would play.",
                found.owner,
                found.ext,
                found.instead
            )),
        }
    }
}

fn io(e: std::io::Error) -> DownloadError {
    DownloadError::Io(e.to_string())
}

pub fn sha1_file(path: &Path) -> std::io::Result<String> {
    use sha1::Digest;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha1::Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// RomM hashes what's inside an archive, which it tells by its first bytes rather than its
/// name: a Game & Watch .mgw, for one, is a zip.
fn is_archive(path: &Path) -> bool {
    let mut head = [0u8; 262];
    let Ok(n) = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) else {
        return false;
    };
    let head = &head[..n];
    let starts = |magic: &[u8]| head.starts_with(magic);
    starts(b"PK\x03\x04")
        || starts(b"PK\x05\x06")
        || starts(b"PK\x07\x08")
        || starts(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C])
        || starts(&[0x1F, 0x8B])
        || starts(b"BZh")
        || head.get(257..262) == Some(b"ustar")
}

/// Whether a download would find the file already in place and fetch nothing.
pub async fn already_there(path: &Path, sha1: Option<&str>, size: Option<u64>) -> bool {
    tokio::fs::metadata(path).await.is_ok() && matches(path, sha1, size).await
}

async fn matches(path: &Path, sha1: Option<&str>, size: Option<u64>) -> bool {
    let owned = path.to_path_buf();
    let archive = tokio::task::spawn_blocking(move || is_archive(&owned))
        .await
        .unwrap_or(false);
    let Some(expected) = sha1.filter(|h| !h.is_empty() && !archive) else {
        let len = tokio::fs::metadata(path).await.map(|m| m.len()).ok();
        return size.is_none() || len == size;
    };
    let path = path.to_path_buf();
    let expected = expected.to_ascii_lowercase();
    tokio::task::spawn_blocking(move || sha1_file(&path).is_ok_and(|h| h == expected))
        .await
        .unwrap_or(false)
}

/// Tries in a row that fetch nothing before a download gives up.
const ATTEMPTS: u32 = 4;
/// The wait before the second try, doubled for each one after it.
#[cfg(not(test))]
const FIRST_WAIT: Duration = Duration::from_secs(1);
#[cfg(test)]
const FIRST_WAIT: Duration = Duration::from_millis(10);
/// The longest a server is given when it asks to be left alone.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How often a wait looks for the download having been cancelled.
const CANCEL_CHECK: Duration = Duration::from_millis(100);

/// Statuses a server or the proxy before it gives while it is busy or starting.
const PASSING: [u16; 5] = [408, 429, 502, 503, 504];

enum Stop {
    /// The connection or the server gave way, and trying again may get further.
    Dropped {
        error: Error,
        wait: Option<Duration>,
    },
    Failed(DownloadError),
}

impl From<DownloadError> for Stop {
    fn from(e: DownloadError) -> Self {
        Self::Failed(e)
    }
}

fn dropped(error: Error) -> Stop {
    Stop::Dropped { error, wait: None }
}

fn header(resp: &reqwest::Response, name: reqwest::header::HeaderName) -> Option<&str> {
    resp.headers().get(name)?.to_str().ok()
}

/// What tells one version of a file on the server from the next: its ETag, or the date it
/// changed when the ETag is a weak one, which a server won't resume by.
fn version_of(resp: &reqwest::Response) -> Option<&str> {
    header(resp, reqwest::header::ETAG)
        .filter(|tag| !tag.starts_with("W/"))
        .or_else(|| header(resp, reqwest::header::LAST_MODIFIED))
}

fn wait_asked(resp: &reqwest::Response) -> Option<Duration> {
    let seconds = header(resp, reqwest::header::RETRY_AFTER)?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds).min(LONGEST_WAIT))
}

async fn request(
    client: &Client,
    url: &Url,
    offset: u64,
    version: Option<&str>,
) -> Result<reqwest::Response, Stop> {
    let resp = client
        .download(url.clone(), offset, version)
        .await
        .map_err(dropped)?;
    let status = resp.status().as_u16();
    match refusal(status) {
        None => Ok(resp),
        Some(error) if PASSING.contains(&status) => Err(Stop::Dropped {
            error,
            wait: wait_asked(&resp),
        }),
        Some(error) => Err(DownloadError::Network(error).into()),
    }
}

/// One request for what the .part file lacks, written to it as it arrives.
async fn fetch(
    client: &Client,
    url: &Url,
    part: &Path,
    check: (Option<&str>, Option<u64>),
    progress: &(dyn Fn(u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<(), Stop> {
    // Beside the .part file: the version of the server's file its bytes came from.
    let mut note = part.as_os_str().to_owned();
    note.push(".version");
    let note = PathBuf::from(note);
    let mut offset = tokio::fs::metadata(part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    let version = match offset {
        0 => None,
        _ => tokio::fs::read_to_string(&note).await.ok(),
    };
    let mut resp = match request(client, url, offset, version.as_deref()).await {
        Err(Stop::Failed(DownloadError::Network(Error::Status(416)))) if offset > 0 => {
            if matches(part, check.0, check.1).await {
                let _ = tokio::fs::remove_file(&note).await;
                progress(offset);
                return Ok(());
            }
            let _ = tokio::fs::remove_file(part).await;
            offset = 0;
            request(client, url, 0, None).await?
        }
        other => other?,
    };
    let mut file = if resp.status().as_u16() == 206 && offset > 0 {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(part)
            .await
            .map_err(io)?
    } else {
        offset = 0;
        match version_of(&resp) {
            Some(version) => tokio::fs::write(&note, version).await.map_err(io)?,
            None => drop(tokio::fs::remove_file(&note).await),
        }
        tokio::fs::File::create(part).await.map_err(io)?
    };
    progress(offset);
    loop {
        let chunk = match resp.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                tracing::debug!("download dropped: {e:?}");
                file.flush().await.map_err(io)?;
                return Err(dropped(Error::Unreachable));
            }
        };
        if cancel.load(Ordering::SeqCst) {
            file.flush().await.map_err(io)?;
            return Err(DownloadError::Cancelled.into());
        }
        file.write_all(&chunk).await.map_err(io)?;
        offset += chunk.len() as u64;
        progress(offset);
    }
    file.flush().await.map_err(io)?;
    drop(file);
    if !matches(part, check.0, check.1).await {
        let _ = tokio::fs::remove_file(part).await;
        let _ = tokio::fs::remove_file(&note).await;
        return Err(DownloadError::HashMismatch.into());
    }
    let _ = tokio::fs::remove_file(&note).await;
    Ok(())
}

async fn pause(wait: Duration, cancel: &AtomicBool) -> Result<(), DownloadError> {
    let until = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < until {
        if cancel.load(Ordering::SeqCst) {
            return Err(DownloadError::Cancelled);
        }
        tokio::time::sleep_until(until.min(tokio::time::Instant::now() + CANCEL_CHECK)).await;
    }
    Ok(())
}

pub async fn download_file(
    client: &Client,
    url: Url,
    dest: &Path,
    sha1: Option<&str>,
    size: Option<u64>,
    progress: &(dyn Fn(u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    if let Ok(meta) = tokio::fs::metadata(dest).await {
        if matches(dest, sha1, size).await {
            progress(meta.len());
            return Ok(());
        }
    }
    let dir = dest.parent().ok_or(DownloadError::UnsafePath)?;
    tokio::fs::create_dir_all(dir).await.map_err(io)?;
    let name = dest
        .file_name()
        .ok_or(DownloadError::UnsafePath)?
        .to_string_lossy();
    let part = dir.join(format!("{name}.part"));
    let mut failed = 0;
    let mut furthest = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(DownloadError::Cancelled);
        }
        let (error, wait) = match fetch(client, &url, &part, (sha1, size), progress, cancel).await {
            Ok(()) => return tokio::fs::rename(&part, dest).await.map_err(io),
            Err(Stop::Failed(e)) => return Err(e),
            Err(Stop::Dropped { error, wait }) => (error, wait),
        };
        // A long download over a poor connection may drop any number of times and still end,
        // as long as each try gets further than the ones before it: a server that can't
        // resume starts over every time.
        let reached = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        failed = if reached > furthest { 1 } else { failed + 1 };
        furthest = furthest.max(reached);
        if failed >= ATTEMPTS {
            return Err(DownloadError::Network(error));
        }
        let wait = wait.unwrap_or(FIRST_WAIT * 2u32.pow(failed - 1));
        tracing::info!("download of {name} stopped ({error}); trying again in {wait:?}");
        pause(wait, cancel).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const BODY: &[u8] = b"0123456789abcdefghij";

    fn sha1_hex(bytes: &[u8]) -> String {
        use sha1::Digest;
        sha1::Sha1::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    async fn serve(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/f"))
            .and(header("range", "bytes=10-"))
            .respond_with(ResponseTemplate::new(206).set_body_bytes(&BODY[10..]))
            .with_priority(1)
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(BODY))
            .with_priority(2)
            .mount(server)
            .await;
    }

    fn setup(server: &MockServer) -> (Client, Url, tempfile::TempDir) {
        let client = Client::new(base_of(server, "/"));
        let url = client.url("/f");
        (client, url, tempfile::tempdir().unwrap())
    }

    #[tokio::test]
    async fn downloads_and_verifies() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("a/b/game.bin");
        let seen = std::sync::Mutex::new(0u64);
        download_file(
            &client,
            url,
            &dest,
            Some(&sha1_hex(BODY)),
            None,
            &|n| *seen.lock().unwrap() = n,
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert_eq!(*seen.lock().unwrap(), BODY.len() as u64);
        assert!(!dest.with_file_name("game.bin.part").exists());
    }

    #[tokio::test]
    async fn files_the_server_did_not_hash_are_checked_by_size() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.iso");
        download_file(
            &client,
            url,
            &dest,
            Some(""),
            Some(BODY.len() as u64),
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[tokio::test]
    async fn resumes_from_part_file() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        std::fs::write(dir.path().join("game.bin.part"), &BODY[..10]).unwrap();
        download_file(
            &client,
            url,
            &dest,
            Some(&sha1_hex(BODY)),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[tokio::test]
    async fn hash_mismatch_deletes_part() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        let err = download_file(
            &client,
            url,
            &dest,
            Some("00"),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::HashMismatch));
        assert!(!dest.exists());
        assert!(!dir.path().join("game.bin.part").exists());
    }

    #[tokio::test]
    async fn an_archive_under_another_name_is_checked_by_size() {
        // A Game & Watch .mgw is a zip, which RomM hashes by what's inside it.
        const MGW: &[u8] = b"PK\x03\x04 the rest of a zip";
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(MGW))
            .mount(&server)
            .await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("Banana.mgw");
        let len = MGW.len() as u64;
        download_file(
            &client,
            url.clone(),
            &dest,
            Some("00"),
            Some(len),
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), MGW);
        std::fs::remove_file(&dest).unwrap();
        let err = download_file(
            &client,
            url,
            &dest,
            Some("00"),
            Some(len + 1),
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::HashMismatch));
    }

    #[tokio::test]
    async fn cancel_keeps_part() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        let err = download_file(
            &client,
            url,
            &dest,
            None,
            None,
            &|_| {},
            &AtomicBool::new(true),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::Cancelled));
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn existing_verified_file_is_not_downloaded_again() {
        let server = MockServer::start().await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        std::fs::write(&dest, BODY).unwrap();
        download_file(
            &client,
            url,
            &dest,
            Some(&sha1_hex(BODY)),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn complete_part_answered_with_416_is_finished() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(416))
            .mount(&server)
            .await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        std::fs::write(dir.path().join("game.bin.part"), BODY).unwrap();
        download_file(
            &client,
            url,
            &dest,
            Some(&sha1_hex(BODY)),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[tokio::test]
    async fn bad_part_answered_with_416_restarts_from_zero() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .and(header("range", "bytes=20-"))
            .respond_with(ResponseTemplate::new(416))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/f"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(BODY))
            .with_priority(2)
            .mount(&server)
            .await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        std::fs::write(dir.path().join("game.bin.part"), b"XXXXXXXXXXXXXXXXXXXX").unwrap();
        download_file(
            &client,
            url,
            &dest,
            Some(&sha1_hex(BODY)),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[tokio::test]
    async fn without_a_hash_the_size_must_match() {
        let server = MockServer::start().await;
        serve(&server).await;
        let (client, url, dir) = setup(&server);
        let dest = dir.path().join("game.bin");
        std::fs::write(&dest, b"truncated").unwrap();
        download_file(
            &client,
            url.clone(),
            &dest,
            None,
            Some(BODY.len() as u64),
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        let err = download_file(
            &client,
            url,
            &dir.path().join("other.bin"),
            None,
            Some(999),
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::HashMismatch));
    }

    /// A server that answers each connection in turn with what `answers` says, given the
    /// request's head, and then closes it.
    fn scripted(answers: Vec<fn(&str) -> Vec<u8>>) -> (Url, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/f", listener.local_addr().unwrap())).unwrap();
        let served = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                while reader.read_line(&mut head).unwrap() > 2 {}
                stream
                    .write_all(&answer(&head.to_ascii_lowercase()))
                    .unwrap();
                seen.push(head.to_ascii_lowercase());
            }
            seen
        });
        (url, served)
    }

    fn head(status: &str, length: usize, more: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n{more}\r\n")
            .into_bytes()
    }

    async fn fetch_to(url: Url, dest: &Path) -> Result<(), DownloadError> {
        let client = Client::new(Url::parse("http://unused.invalid/").unwrap());
        download_file(
            &client,
            url,
            dest,
            Some(&sha1_hex(BODY)),
            None,
            &|_| {},
            &AtomicBool::new(false),
        )
        .await
    }

    #[tokio::test]
    async fn a_dropped_download_carries_on_from_where_it_stopped() {
        let (url, served) = scripted(vec![
            |_| [head("200 OK", 20, "ETag: \"v1\"\r\n"), BODY[..10].to_vec()].concat(),
            |_| [head("206 Partial Content", 10, ""), BODY[10..].to_vec()].concat(),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("game.bin");
        fetch_to(url, &dest).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        let seen = served.join().unwrap();
        assert!(seen[1].contains("range: bytes=10-"));
        assert!(seen[1].contains("if-range: \"v1\""));
        assert!(!dir.path().join("game.bin.part.version").exists());
    }

    #[tokio::test]
    async fn a_file_that_changed_on_the_server_is_fetched_whole_again() {
        let (url, served) = scripted(vec![|_| {
            [head("200 OK", 20, "ETag: \"v2\"\r\n"), BODY.to_vec()].concat()
        }]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("game.bin");
        std::fs::write(dir.path().join("game.bin.part"), b"an older file").unwrap();
        std::fs::write(dir.path().join("game.bin.part.version"), "\"v1\"").unwrap();
        fetch_to(url, &dest).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert!(served.join().unwrap()[0].contains("if-range: \"v1\""));
    }

    #[tokio::test]
    async fn a_weak_etag_gives_way_to_the_date_the_file_changed() {
        const DATE: &str = "Sat, 28 Nov 2026 10:00:00 GMT";
        let (url, served) = scripted(vec![
            |_| {
                let more = format!("ETag: W/\"v1\"\r\nLast-Modified: {DATE}\r\n");
                [head("200 OK", 20, &more), BODY[..10].to_vec()].concat()
            },
            |_| [head("206 Partial Content", 10, ""), BODY[10..].to_vec()].concat(),
        ]);
        let dir = tempfile::tempdir().unwrap();
        fetch_to(url, &dir.path().join("game.bin")).await.unwrap();
        let seen = served.join().unwrap();
        assert!(seen[1].contains(&format!("if-range: {}", DATE.to_ascii_lowercase())));
    }

    #[tokio::test]
    async fn a_busy_server_is_asked_again() {
        let (url, served) = scripted(vec![
            |_| head("503 Service Unavailable", 0, "Retry-After: 0\r\n"),
            |_| head("502 Bad Gateway", 0, ""),
            |_| [head("200 OK", 20, ""), BODY.to_vec()].concat(),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("game.bin");
        fetch_to(url, &dest).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert_eq!(served.join().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_server_that_stays_busy_ends_the_download() {
        let busy: fn(&str) -> Vec<u8> = |_| head("503 Service Unavailable", 0, "");
        let (url, served) = scripted(vec![busy; ATTEMPTS as usize]);
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_to(url, &dir.path().join("game.bin"))
            .await
            .unwrap_err();
        assert!(matches!(err, DownloadError::Network(Error::Status(503))));
        assert_eq!(served.join().unwrap().len(), ATTEMPTS as usize);
    }

    #[tokio::test]
    async fn a_server_that_starts_over_every_time_ends_the_download() {
        let half: fn(&str) -> Vec<u8> = |_| [head("200 OK", 20, ""), BODY[..10].to_vec()].concat();
        let (url, served) = scripted(vec![half; ATTEMPTS as usize]);
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_to(url, &dir.path().join("game.bin"))
            .await
            .unwrap_err();
        assert!(matches!(err, DownloadError::Network(Error::Unreachable)));
        assert_eq!(served.join().unwrap().len(), ATTEMPTS as usize);
    }

    #[tokio::test]
    async fn a_refusal_is_not_asked_again() {
        let (url, served) = scripted(vec![|_| head("404 Not Found", 0, "")]);
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_to(url, &dir.path().join("game.bin"))
            .await
            .unwrap_err();
        assert!(matches!(err, DownloadError::Network(Error::Status(404))));
        assert_eq!(served.join().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_wait_ends_when_the_download_is_cancelled() {
        let cancel = AtomicBool::new(true);
        let err = pause(Duration::from_secs(60), &cancel).await.unwrap_err();
        assert!(matches!(err, DownloadError::Cancelled));
    }
}
