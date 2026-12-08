//! The player's own copy of PICO-8, started as its own program in place of FAKE-08.

use crate::external::Running;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const PLATFORM: &str = "pico";
pub const NAME: &str = "PICO-8";

/// The program to start for what the player chose: the file itself, or on macOS the program
/// inside the app they picked.
pub fn executable(chosen: &Path) -> Option<PathBuf> {
    if chosen.is_file() {
        return Some(chosen.to_path_buf());
    }
    let inside = chosen.join("Contents").join("MacOS");
    let named = inside.join("pico8");
    if named.is_file() {
        return Some(named);
    }
    let mut programs = std::fs::read_dir(inside)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file());
    let only = programs.next()?;
    programs.next().is_none().then_some(only)
}

/// Whether PICO-8 itself loads the file: FAKE-08 also takes carts PICO-8 has no loader for.
pub fn loads(cart: &Path) -> bool {
    let name = cart
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    [".p8", ".p8.png", ".p8.rom"]
        .iter()
        .any(|ending| name.ends_with(ending))
}

pub struct LaunchConfig<'a> {
    /// Where PICO-8 keeps its settings and the data carts save.
    pub home: &'a Path,
    pub cart: &'a Path,
    pub fullscreen: bool,
    /// From 0 to 100.
    pub volume: u8,
}

pub fn args(cfg: &LaunchConfig) -> Vec<OsString> {
    let carts = cfg.cart.parent().unwrap_or(Path::new("."));
    let volume = u32::from(cfg.volume.min(100)) * 256 / 100;
    let mut args: Vec<OsString> = Vec::new();
    let mut push = |flag: &str, value: OsString| {
        args.push(flag.into());
        args.push(value);
    };
    push("-home", cfg.home.into());
    // A cart that loads another finds it beside itself.
    push("-root_path", carts.into());
    push("-desktop", cfg.home.join("screenshots").into());
    push("-windowed", if cfg.fullscreen { "0" } else { "1" }.into());
    push("-volume", volume.to_string().into());
    push("-run", cfg.cart.into());
    args
}

pub fn launch(
    exe: &Path,
    cfg: &LaunchConfig,
    on_exit: impl FnOnce(Option<i32>, Vec<String>) + Send + 'static,
) -> std::io::Result<Running> {
    std::fs::create_dir_all(cfg.home)?;
    let mut command = std::process::Command::new(exe);
    command.args(args(cfg));
    crate::external::launch(command, NAME, on_exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_file_is_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pico8.exe");
        std::fs::write(&exe, b"x").unwrap();
        assert_eq!(executable(&exe), Some(exe));
        assert_eq!(executable(&dir.path().join("gone")), None);
    }

    #[test]
    fn a_mac_app_starts_the_program_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("PICO-8.app");
        let inside = app.join("Contents").join("MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        assert_eq!(executable(&app), None);
        std::fs::write(inside.join("launcher"), b"x").unwrap();
        assert_eq!(executable(&app), Some(inside.join("launcher")));
        std::fs::write(inside.join("helper"), b"x").unwrap();
        assert_eq!(executable(&app), None);
        std::fs::write(inside.join("pico8"), b"x").unwrap();
        assert_eq!(executable(&app), Some(inside.join("pico8")));
    }

    #[cfg(unix)]
    #[test]
    fn the_program_is_started_with_the_cart_and_reports_when_it_closes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pico8");
        std::fs::write(
            &exe,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nexit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let home = dir.path().join("home");
        let cart = dir.path().join("Celeste.p8.png");
        let cfg = LaunchConfig {
            home: &home,
            cart: &cart,
            fullscreen: false,
            volume: 100,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let _running = launch(&exe, &cfg, move |code, _| tx.send(code).unwrap()).unwrap();
        let code = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(code, Some(3));
        assert!(home.is_dir());
        let passed = std::fs::read_to_string(dir.path().join("pico8.args")).unwrap();
        let passed: Vec<&str> = passed.lines().collect();
        assert_eq!(passed[..2], ["-home", home.to_str().unwrap()]);
        assert_eq!(passed[passed.len() - 2..], ["-run", cart.to_str().unwrap()]);
    }

    #[test]
    fn only_carts_pico8_loads_go_to_it() {
        for cart in ["Celeste.p8", "Celeste.p8.png", "CELESTE.P8.PNG", "c.p8.rom"] {
            assert!(loads(Path::new(cart)), "{cart}");
        }
        for cart in ["Celeste.zip", "Celeste.png", "Celeste.p8.png.zip", ""] {
            assert!(!loads(Path::new(cart)), "{cart}");
        }
    }

    #[test]
    fn a_cart_runs_from_its_own_folder_with_a_home_of_romps() {
        let cfg = LaunchConfig {
            home: Path::new("/data/pico8"),
            cart: Path::new("/roms/pico/7/Celeste.p8.png"),
            fullscreen: true,
            volume: 50,
        };
        let args: Vec<String> = args(&cfg)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-home",
                "/data/pico8",
                "-root_path",
                "/roms/pico/7",
                "-desktop",
                "/data/pico8/screenshots",
                "-windowed",
                "0",
                "-volume",
                "128",
                "-run",
                "/roms/pico/7/Celeste.p8.png",
            ]
        );
        let windowed = LaunchConfig {
            fullscreen: false,
            volume: 255,
            ..cfg
        };
        let args = super::args(&windowed);
        assert_eq!(args[7], "1");
        assert_eq!(args[9], "256");
    }
}
