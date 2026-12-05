//! Putting a newer RomP in place of this one, for installs RomP owns: a Mac app, a Windows
//! folder or an AppImage someone downloaded.

use crate::updates::Platform;
use std::path::{Path, PathBuf};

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
}
