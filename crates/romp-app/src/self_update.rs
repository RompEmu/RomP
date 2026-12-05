//! Putting a newer RomP in place of this one, for installs RomP owns: a Mac app, a Windows
//! folder or an AppImage someone downloaded.

use crate::updates::{Platform, Release};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

const STAGING: &str = ".romp-update";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    MacApp { app: PathBuf },
    WindowsFolder { dir: PathBuf },
    AppImage { file: PathBuf },
}

impl Install {
    /// The folder holding this install, where the update is unpacked so it moves in by renaming.
    pub fn place(&self) -> &Path {
        match self {
            Self::MacApp { app } => app.parent().unwrap_or(app),
            Self::WindowsFolder { dir } => dir,
            Self::AppImage { file } => file.parent().unwrap_or(file),
        }
    }
}

/// How this RomP was installed, when it is one RomP can update itself. Homebrew and the
/// Linux packages have their own way to update.
pub fn install_for(
    platform: Platform,
    exe: &Path,
    appimage: Option<&Path>,
    homebrew: bool,
) -> Option<Install> {
    match platform {
        Platform::MacOs if !homebrew => {
            let app = exe.ancestors().nth(3)?;
            let bundled = app.extension().is_some_and(|e| e == "app")
                && exe.parent()?.ends_with("Contents/MacOS");
            // macOS runs an app opened where it was downloaded from a read-only copy elsewhere.
            let translocated = app.components().any(|c| c.as_os_str() == "AppTranslocation");
            (bundled && !translocated).then(|| Install::MacApp {
                app: app.to_path_buf(),
            })
        }
        Platform::Windows => Some(Install::WindowsFolder {
            dir: exe.parent()?.to_path_buf(),
        }),
        Platform::AppImage => Some(Install::AppImage {
            file: appimage?.to_path_buf(),
        }),
        _ => None,
    }
}

/// This RomP's install, when it can update itself and its folder can be changed.
pub fn here() -> Option<Install> {
    let exe = std::env::current_exe().ok()?;
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    install_for(
        Platform::current(),
        &exe,
        appimage.as_deref(),
        crate::updates::homebrew(),
    )
    .filter(|install| writable(install.place()))
}

fn writable(dir: &Path) -> bool {
    tempfile::tempfile_in(dir).is_ok()
}

/// An empty folder beside the install for the update, left over from no earlier one.
pub fn staging(install: &Install) -> Result<PathBuf, String> {
    let dir = install.place().join(STAGING);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Downloads the release's file for this computer into `staging`, telling `progress` how much
/// has come (0 to 1), and keeps it only when it matches the checksum GitHub recorded for it.
pub async fn download(
    http: &reqwest::Client,
    release: &Release,
    staging: &Path,
    progress: impl Fn(f32),
) -> Result<PathBuf, String> {
    let (Some(url), Some(file)) = (&release.download, &release.file) else {
        return Err(tr::tr!("This version has no download for this computer"));
    };
    let Some(expected) = release.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) else {
        return Err(tr::tr!("GitHub has no checksum for this download"));
    };
    let path = staging.join(file);
    let result = fetch(http, url, &path, progress).await.and_then(|hex| {
        if hex.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(tr::tr!("The download did not match its checksum"))
        }
    });
    match result {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

/// Writes `url` to `path` and returns its SHA-256.
async fn fetch(
    http: &reqwest::Client,
    url: &str,
    path: &Path,
    progress: impl Fn(f32),
) -> Result<String, String> {
    let mut response = http
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| tr::tr!("Could not download the update ({e})", e))?;
    let total = response.content_length().filter(|&n| n > 0);
    let mut out = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| tr::tr!("Could not download the update ({e})", e))?
    {
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        hasher.update(&chunk);
        received += chunk.len() as u64;
        if let Some(total) = total {
            progress((received as f64 / total as f64).min(1.0) as f32);
        }
    }
    out.sync_all().map_err(|e| e.to_string())?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(exe: &str, homebrew: bool) -> Option<Install> {
        install_for(Platform::MacOs, Path::new(exe), None, homebrew)
    }

    #[test]
    fn a_mac_app_updates_in_place() {
        assert_eq!(
            mac("/Applications/RomP.app/Contents/MacOS/romp", false),
            Some(Install::MacApp {
                app: PathBuf::from("/Applications/RomP.app")
            })
        );
    }

    #[test]
    fn homebrew_and_translocated_apps_do_not() {
        assert_eq!(mac("/Applications/RomP.app/Contents/MacOS/romp", true), None);
        assert_eq!(
            mac(
                "/private/var/folders/x/AppTranslocation/ABC/d/RomP.app/Contents/MacOS/romp",
                false
            ),
            None
        );
        assert_eq!(mac("/Users/a/src/RomP/target/debug/romp", false), None);
    }

    #[test]
    fn windows_updates_its_folder() {
        assert_eq!(
            install_for(
                Platform::Windows,
                Path::new("C:/Games/RomP/romp.exe"),
                None,
                false
            ),
            Some(Install::WindowsFolder {
                dir: PathBuf::from("C:/Games/RomP")
            })
        );
    }

    #[test]
    fn an_appimage_updates_its_file() {
        let exe = Path::new("/tmp/.mount_x/usr/bin/romp");
        assert_eq!(
            install_for(
                Platform::AppImage,
                exe,
                Some(Path::new("/home/a/RomP.AppImage")),
                false
            ),
            Some(Install::AppImage {
                file: PathBuf::from("/home/a/RomP.AppImage")
            })
        );
        assert_eq!(install_for(Platform::AppImage, exe, None, false), None);
    }

    #[test]
    fn packages_do_not() {
        for platform in [Platform::Deb, Platform::Rpm, Platform::Linux] {
            assert_eq!(
                install_for(platform, Path::new("/usr/bin/romp"), None, false),
                None
            );
        }
    }

    #[test]
    fn each_install_says_which_folder_holds_it() {
        let app = Install::MacApp {
            app: PathBuf::from("/Applications/RomP.app"),
        };
        assert_eq!(app.place(), Path::new("/Applications"));
        let image = Install::AppImage {
            file: PathBuf::from("/home/a/RomP.AppImage"),
        };
        assert_eq!(image.place(), Path::new("/home/a"));
    }

    #[test]
    fn a_normal_folder_is_writable() {
        let dir = tempfile::tempdir().unwrap();
        assert!(writable(dir.path()));
        assert!(!writable(&dir.path().join("missing")));
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_not_writable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = writable(dir.path());
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!result);
    }

    async fn serve(body: &'static [u8], status: u16) -> wiremock::MockServer {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path("/RomP.zip"))
            .respond_with(wiremock::ResponseTemplate::new(status).set_body_bytes(body))
            .mount(&server)
            .await;
        server
    }

    fn offered(server: &wiremock::MockServer, digest: Option<String>) -> Release {
        Release {
            version: "0.31.0".into(),
            page: "https://example.com".into(),
            download: Some(format!("{}/RomP.zip", server.uri())),
            file: Some("RomP.zip".into()),
            digest,
        }
    }

    fn sha(bytes: &[u8]) -> Option<String> {
        Some(format!("sha256:{}", crate::cores::sha256_hex(bytes)))
    }

    fn left_in(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[tokio::test]
    async fn a_download_that_matches_its_digest_is_kept() {
        let server = serve(b"new romp", 200).await;
        let staging = tempfile::tempdir().unwrap();
        let seen = std::sync::Mutex::new(Vec::new());
        let file = download(
            &reqwest::Client::new(),
            &offered(&server, sha(b"new romp")),
            staging.path(),
            |p| seen.lock().unwrap().push(p),
        )
        .await
        .unwrap();
        assert_eq!(file, staging.path().join("RomP.zip"));
        assert_eq!(std::fs::read(&file).unwrap(), b"new romp");
        assert_eq!(seen.lock().unwrap().last(), Some(&1.0));
    }

    #[tokio::test]
    async fn a_download_without_a_digest_is_refused() {
        let server = serve(b"new romp", 200).await;
        let staging = tempfile::tempdir().unwrap();
        let result = download(
            &reqwest::Client::new(),
            &offered(&server, None),
            staging.path(),
            |_| {},
        )
        .await;
        assert!(result.is_err());
        assert_eq!(left_in(staging.path()), 0);
    }

    #[tokio::test]
    async fn a_download_that_does_not_match_is_refused() {
        let server = serve(b"tampered", 200).await;
        let staging = tempfile::tempdir().unwrap();
        let result = download(
            &reqwest::Client::new(),
            &offered(&server, sha(b"new romp")),
            staging.path(),
            |_| {},
        )
        .await;
        assert!(result.is_err());
        assert_eq!(left_in(staging.path()), 0);
    }

    #[tokio::test]
    async fn a_failed_download_leaves_nothing() {
        let server = serve(b"", 404).await;
        let staging = tempfile::tempdir().unwrap();
        let result = download(
            &reqwest::Client::new(),
            &offered(&server, sha(b"")),
            staging.path(),
            |_| {},
        )
        .await;
        assert!(result.is_err());
        assert_eq!(left_in(staging.path()), 0);
    }

    #[tokio::test]
    async fn a_release_without_a_file_for_this_computer_is_refused() {
        let server = serve(b"new romp", 200).await;
        let staging = tempfile::tempdir().unwrap();
        let mut release = offered(&server, sha(b"new romp"));
        release.download = None;
        release.file = None;
        let result = download(&reqwest::Client::new(), &release, staging.path(), |_| {}).await;
        assert!(result.is_err());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn staging_starts_empty_beside_the_install() {
        let dir = tempfile::tempdir().unwrap();
        let install = Install::WindowsFolder {
            dir: dir.path().to_path_buf(),
        };
        let first = staging(&install).unwrap();
        assert_eq!(first, dir.path().join(".romp-update"));
        std::fs::write(first.join("old"), b"x").unwrap();
        let again = staging(&install).unwrap();
        assert_eq!(left_in(&again), 0);
    }
}
