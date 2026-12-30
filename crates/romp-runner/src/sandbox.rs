use std::path::{Path, PathBuf};

/// Cores that write into the system folder keep their data in a subfolder, so the sandbox can
/// let them write there without opening the whole folder: (core id, subfolder). The PS2
/// emulators' folder also holds the BIOS from RomM, so only the cache inside it is opened, and
/// Mupen64Plus-Next writes its game settings to its folder at every start, and Vita3K its
/// installed system software, shader cache and settings.
const SYSTEM_CACHE_DIRS: [(&str, &str); 6] = [
    ("cemu", "Cemu"),
    ("vita3k", "vita3k"),
    ("swanstation", "swanstation"),
    ("armsx2", "pcsx2/cache"),
    ("pcsx2", "pcsx2/cache"),
    ("mupen64plus_next", "Mupen64plus"),
];

/// Where a core keeps data it writes outside its save folder, if it does.
pub fn core_cache_dir(core_path: &Path, system_dir: &Path) -> Option<PathBuf> {
    let stem = core_path.file_stem()?.to_str()?;
    let id = stem.strip_suffix("_libretro").unwrap_or(stem);
    SYSTEM_CACHE_DIRS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, folder)| system_dir.join(folder))
}

/// Cores whose whole system folder is a subfolder of their own: (core id, subfolder). DOSBox
/// Pure creates the disks of systems installed in it at the top of its system folder, so it
/// gets one where that can be allowed without opening every console's BIOS files to it.
const OWN_SYSTEM_DIRS: [(&str, &str); 1] = [("dosbox_pure", "dosbox_pure")];

fn own_system_dir(core_path: &Path, system_dir: &Path) -> Option<PathBuf> {
    let stem = core_path.file_stem()?.to_str()?;
    let id = stem.strip_suffix("_libretro").unwrap_or(stem);
    OWN_SYSTEM_DIRS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, folder)| system_dir.join(folder))
}

/// The folder a core is told is its system folder.
pub fn core_system_dir(core_path: &Path, system_dir: &Path) -> PathBuf {
    own_system_dir(core_path, system_dir).unwrap_or_else(|| system_dir.to_path_buf())
}

/// The folder inside the system folder that this run's core may write to, if any. A core with
/// a system folder of its own may write there only in a run that installs a system.
pub fn writable_system_dir(p: &SandboxParams<'_>) -> Option<PathBuf> {
    match own_system_dir(p.core_path, p.system_dir) {
        Some(dir) => p.installs_system.then_some(dir),
        None => core_cache_dir(p.core_path, p.system_dir),
    }
}

/// Every folder in the system folder that some run may write to and this one must not: other
/// cores' folders, and this core's own in a run that isn't given it. Windows keeps a folder
/// writable once a run was allowed to write there, so each has to be closed again.
pub fn closed_system_dirs(p: &SandboxParams<'_>) -> Vec<PathBuf> {
    let open = writable_system_dir(p);
    let mut dirs: Vec<PathBuf> = SYSTEM_CACHE_DIRS
        .iter()
        .chain(&OWN_SYSTEM_DIRS)
        .map(|(_, folder)| p.system_dir.join(folder))
        .filter(|dir| Some(dir) != open.as_ref())
        .collect();
    // Older versions gave ScummVM write access here. Revoke that label
    // on Windows even though new runs keep settings with each game.
    dirs.push(p.system_dir.join("scummvm_libretro"));
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Creates those folders before the sandbox takes hold, which only lets a core write inside one
/// that already exists.
pub fn create_core_cache_dirs(core_path: &Path, system_dir: &Path) -> std::io::Result<()> {
    for dir in [
        core_cache_dir(core_path, system_dir),
        own_system_dir(core_path, system_dir),
    ]
    .into_iter()
    .flatten()
    {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

/// The folders beside this game's kept disc: other games' kept discs, which a run on Windows has
/// to close again, as a label outlives the run that set it.
#[cfg(any(windows, test))]
pub fn other_kept_discs(dir: &Path) -> Vec<PathBuf> {
    let Some(entries) = dir.parent().and_then(|p| std::fs::read_dir(p).ok()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| p != dir)
        .collect()
}

pub struct SandboxParams<'a> {
    pub rom_path: &'a Path,
    pub core_path: &'a Path,
    pub socket_path: &'a Path,
    pub system_dir: &'a Path,
    pub save_dir: &'a Path,
    /// Where this game's disc is kept unpacked between launches, if the player keeps them.
    pub disc_cache: Option<&'a Path>,
    pub home_dir: &'a Path,
    pub vulkan_library: Option<&'a Path>,
    pub needs_jit: bool,
    /// The player asked for a run that may install a system (DOSBox Pure).
    pub installs_system: bool,
    pub permissive_mach: bool,
    pub permissive_read: bool,
}

#[cfg(target_os = "macos")]
extern "C" {
    fn sandbox_init(
        profile: *const std::ffi::c_char,
        flags: u64,
        errorbuf: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn sandbox_free_error(errorbuf: *mut std::ffi::c_char);
}

#[cfg(target_os = "macos")]
pub fn apply(params: &SandboxParams<'_>) -> anyhow::Result<()> {
    let profile = std::ffi::CString::new(build_profile(params))?;
    let mut err = std::ptr::null_mut();
    if unsafe { sandbox_init(profile.as_ptr(), 0, &mut err) } != 0 {
        let msg = unsafe { std::ffi::CStr::from_ptr(err).to_string_lossy().into_owned() };
        unsafe { sandbox_free_error(err) };
        anyhow::bail!("sandbox_init failed: {msg}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn apply(params: &SandboxParams<'_>) -> anyhow::Result<()> {
    crate::sandbox_linux::apply(params)
}

#[cfg(windows)]
pub fn apply(params: &SandboxParams<'_>) -> anyhow::Result<()> {
    crate::sandbox_windows::apply(params)
}

#[cfg(target_os = "macos")]
fn build_profile(p: &SandboxParams<'_>) -> String {
    let socket = sbpl_string(p.socket_path);
    let save = sbpl_string(p.save_dir);
    let caches = sbpl_string(&p.home_dir.join("Library/Caches"));
    let jit = if p.needs_jit {
        "(allow dynamic-code-generation)\n"
    } else {
        ""
    };
    let mach = if p.permissive_mach {
        WILDCARD_MACH_LOOKUP
    } else {
        TIGHTENED_MACH_LOOKUP
    };
    let reads = if p.permissive_read {
        WILDCARD_FILE_READ.to_string()
    } else {
        tightened_file_read(p)
    };
    let core_cache = writable_system_dir(p)
        .map(|dir| format!("  (subpath {})\n", sbpl_string(&dir)))
        .unwrap_or_default();
    let disc_cache = kept_disc_rule(p);
    format!(
        r#"(version 1)
(deny default)

(allow network-outbound (literal {socket}))
(allow system-socket)

{reads}
(allow file-map-executable)

(allow file-write*
  (subpath {save})
  (subpath {caches})
{core_cache}{disc_cache}  (subpath "/private/tmp")
  (subpath "/private/var/folders"))
(allow file-write-data
  (literal "/dev/null")
  (literal "/dev/dtracehelper")
  (literal "/dev/stderr")
  (literal "/dev/stdout"))

{mach}

(allow iokit-open)
(allow process-info* (target self))
(allow signal (target self))
(allow sysctl-read)
(allow ipc-posix-shm*)
(allow ipc-posix-sem*)
{jit}"#
    )
}

#[cfg(target_os = "macos")]
fn kept_disc_rule(p: &SandboxParams<'_>) -> String {
    p.disc_cache
        .map(|dir| format!("  (subpath {})\n", sbpl_string(dir)))
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn tightened_file_read(p: &SandboxParams<'_>) -> String {
    let parent = |path: &Path| sbpl_string(path.parent().unwrap_or(path));
    // A loose Wii U executable lives in code/ beside content/ and meta/.
    let rom_dir = p.rom_path.parent().unwrap_or(p.rom_path);
    let cemu = p.core_path.file_stem() == Some("cemu_libretro".as_ref());
    let siblings = if cemu
        && p.rom_path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rpx"))
        && rom_dir
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("code"))
    {
        let root = rom_dir.parent().unwrap_or(rom_dir);
        format!(
            "(subpath {}) (subpath {})",
            sbpl_string(&root.join("content")),
            sbpl_string(&root.join("meta"))
        )
    } else {
        String::new()
    };
    let home = p.home_dir;
    format!(
        r#"(allow file-read*
  (literal {rom})
  (subpath {rom_dir})
  {siblings}
  (literal {core})
  (subpath {core_dir})
  (subpath {system})
  {vulkan}
  {usb}
  (subpath {save})
{disc_cache}  (subpath "/System")
  (subpath "/usr/lib")
  (subpath "/usr/share")
  (subpath "/Library/Frameworks")
  (subpath "/Library/Preferences")
  (subpath "/Library/Fonts")
  (subpath "/Applications")
  (subpath "/private/etc")
  (subpath "/var/db/timezone")
  (subpath "/private/var/db/timezone")
  (subpath {prefs})
  (subpath {caches})
  (subpath {fonts})
  (literal {text_enc})
  (literal {home})
  (subpath "/private/tmp")
  (subpath "/private/var/folders")
  (literal "/dev/null")
  (literal "/dev/zero")
  (literal "/dev/urandom")
  (literal "/dev/random")
  (literal "/dev/autofs_nowait"))
(allow file-read-metadata)"#,
        rom = sbpl_string(p.rom_path),
        rom_dir = sbpl_string(rom_dir),
        core = sbpl_string(p.core_path),
        core_dir = parent(p.core_path),
        system = sbpl_string(p.system_dir),
        usb = p
            .vulkan_library
            .filter(|_| cemu)
            .map(|lib| format!(
                "(literal {})",
                sbpl_string(&lib.with_file_name("libusb-1.0.0.dylib"))
            ))
            .unwrap_or_default(),
        vulkan = p
            .vulkan_library
            .map(|l| format!("(literal {})", sbpl_string(l)))
            .unwrap_or_default(),
        save = sbpl_string(p.save_dir),
        disc_cache = kept_disc_rule(p),
        prefs = sbpl_string(&home.join("Library/Preferences")),
        caches = sbpl_string(&home.join("Library/Caches")),
        fonts = sbpl_string(&home.join("Library/Fonts")),
        text_enc = sbpl_string(&home.join(".CFUserTextEncoding")),
        home = sbpl_string(home),
    )
}

#[cfg(target_os = "macos")]
const WILDCARD_FILE_READ: &str = "; ROMP_SANDBOX_PERMISSIVE_READ\n(allow file-read*)";

#[cfg(target_os = "macos")]
const WILDCARD_MACH_LOOKUP: &str =
    "; ROMP_SANDBOX_PERMISSIVE_MACH\n(allow mach-lookup)\n(allow mach-task-name)";

#[cfg(target_os = "macos")]
const TIGHTENED_MACH_LOOKUP: &str = r##"(allow mach-lookup
    ; window server
    (global-name "com.apple.windowserver.active")
    (global-name "com.apple.windowserver.session")
    (global-name "com.apple.CARenderServer")
    ; audio
    (global-name "com.apple.audio.coreaudiod")
    (global-name "com.apple.audio.audiohald")
    (global-name "com.apple.audio.systemsoundserverd")
    (global-name-regex #"^com\.apple\.audio\..*")
    ; GPU and shader compiler
    (global-name "com.apple.IOSurfaceRoot")
    (global-name-regex #"^com\.apple\.Metal.*")
    (global-name-regex #"^com\.apple\.MTL.*")
    ; preferences
    (global-name "com.apple.cfprefsd.agent")
    (global-name "com.apple.cfprefsd.daemon")
    ; launch services
    (global-name "com.apple.coreservices.launchservicesd")
    (global-name "com.apple.lsd.mapdb")
    (global-name "com.apple.lsd.modifydb")
    ; notifications
    (global-name "com.apple.system.notification_center")
    (global-name-regex #"^com\.apple\.distributed_notifications@.*")
    ; logging
    (global-name "com.apple.diagnosticd")
    (global-name "com.apple.logd")
    (global-name "com.apple.system.logger")
    ; security and system config
    (global-name "com.apple.SecurityServer")
    (global-name "com.apple.trustd.agent")
    (global-name "com.apple.SystemConfiguration.configd")
    ; fonts
    (global-name "com.apple.fonts")
    ; the user's cache and temporary folders: without these macOS won't say where they are, and
    ; a graphics driver that can't find its cache compiles every shader again on each run
    (global-name "com.apple.bsd.dirhelper")
    (global-name "com.apple.system.opendirectoryd.membership"))
(allow mach-task-name)"##;

#[cfg(target_os = "macos")]
fn sbpl_string(path: &Path) -> String {
    let mut out = String::from('"');
    for ch in path.to_string_lossy().chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(all(target_os = "macos", test))]
mod tests {
    use super::*;

    fn with_profile(permissive_mach: bool, permissive_read: bool, jit: bool, rom: &str) -> String {
        let core = Path::new(
            "/Users/t/Library/Application Support/Romp/cores/snes9x/snes9x_libretro.dylib",
        );
        let system = Path::new("/Users/t/Library/Application Support/Romp/system");
        let save = Path::new("/Users/t/Library/Application Support/Romp/saves/42");
        build_profile(&SandboxParams {
            rom_path: Path::new(rom),
            core_path: core,
            socket_path: Path::new("/tmp/romp-1.sock"),
            system_dir: system,
            save_dir: save,
            disc_cache: None,
            home_dir: Path::new("/Users/t"),
            vulkan_library: None,
            needs_jit: jit,
            installs_system: false,
            permissive_mach,
            permissive_read,
        })
    }

    fn profile() -> String {
        with_profile(false, false, false, "/Users/t/roms/game.smc")
    }

    #[test]
    fn profile_denies_by_default_and_names_game_paths() {
        let p = profile();
        assert!(p.contains("(deny default)"));
        assert!(p.contains("\"/Users/t/roms/game.smc\""));
        assert!(p.contains("snes9x_libretro.dylib"));
        assert!(p.contains("Romp/system\""));
        assert!(p.contains("Romp/saves/42\""));
    }

    #[test]
    fn writes_are_limited_to_save_dir_and_temp() {
        let p = profile();
        let writes = &p[p.find("(allow file-write*").unwrap()..];
        let writes = &writes[..writes.find("))").unwrap()];
        assert!(writes.contains("saves/42"));
        assert!(!writes.contains("Romp/system"));
        assert!(!writes.contains("cores"));
    }

    #[test]
    fn a_kept_disc_folder_is_writable_and_readable_only_when_given() {
        let kept = Path::new("/Users/t/Library/Application Support/Romp/unpacked/7");
        let writes = |p: &str| {
            let writes = &p[p.find("(allow file-write*").unwrap()..];
            writes[..writes.find("))").unwrap()].to_string()
        };
        let reads = |p: &str| {
            let reads = &p[p.find("(allow file-read*").unwrap()..];
            reads[..reads.find("))").unwrap()].to_string()
        };
        let without = profile();
        assert!(!without.contains("unpacked"));
        let with = build_profile(&SandboxParams {
            disc_cache: Some(kept),
            ..dosbox(false)
        });
        assert!(writes(&with)
            .contains("(subpath \"/Users/t/Library/Application Support/Romp/unpacked/7\")"));
        assert!(reads(&with)
            .contains("(subpath \"/Users/t/Library/Application Support/Romp/unpacked/7\")"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_cores_own_cache_folder_is_writable_in_the_system_folder() {
        let p = build_profile(&SandboxParams {
            rom_path: Path::new("/r/g.cue"),
            core_path: Path::new(
                "/Users/t/Library/Application Support/Romp/cores/swanstation/swanstation_libretro.dylib",
            ),
            socket_path: Path::new("/tmp/romp-1.sock"),
            system_dir: Path::new("/Users/t/Library/Application Support/Romp/system"),
            save_dir: Path::new("/Users/t/Library/Application Support/Romp/saves/1"),
            disc_cache: None,
            home_dir: Path::new("/Users/t"),
            vulkan_library: None,
            needs_jit: true,
            installs_system: false,
            permissive_mach: false,
            permissive_read: false,
        });
        let writes = &p[p.find("(allow file-write*").unwrap()..];
        let writes = &writes[..writes.find("))").unwrap()];
        assert!(writes.contains("Romp/system/swanstation\""));
        assert!(!writes.contains("Romp/system\""));
    }

    fn dosbox(installs_system: bool) -> SandboxParams<'static> {
        SandboxParams {
            rom_path: Path::new("/r/win98.iso"),
            core_path: Path::new("/c/dosbox_pure/dosbox_pure_libretro.dylib"),
            socket_path: Path::new("/tmp/romp-1.sock"),
            system_dir: Path::new("/s"),
            save_dir: Path::new("/saves/1"),
            disc_cache: None,
            home_dir: Path::new("/Users/t"),
            vulkan_library: None,
            needs_jit: false,
            installs_system,
            permissive_mach: false,
            permissive_read: false,
        }
    }

    #[test]
    fn dosbox_pure_has_a_system_folder_of_its_own_and_other_cores_share_one() {
        let system = Path::new("/s");
        assert_eq!(
            core_system_dir(Path::new("/c/dosbox_pure/dosbox_pure_libretro.so"), system),
            PathBuf::from("/s/dosbox_pure")
        );
        assert_eq!(
            core_system_dir(Path::new("/c/snes9x/snes9x_libretro.so"), system),
            PathBuf::from("/s")
        );
    }

    #[test]
    fn dosbox_pure_writes_in_its_folder_only_in_a_run_that_installs_a_system() {
        assert_eq!(writable_system_dir(&dosbox(false)), None);
        assert!(closed_system_dirs(&dosbox(false)).contains(&PathBuf::from("/s/dosbox_pure")));
        assert_eq!(
            writable_system_dir(&dosbox(true)),
            Some(PathBuf::from("/s/dosbox_pure"))
        );
        assert!(!closed_system_dirs(&dosbox(true)).contains(&PathBuf::from("/s/dosbox_pure")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_install_run_opens_only_dosbox_pures_folder_for_writing() {
        let writes = |profile: &str| {
            let writes = &profile[profile.find("(allow file-write*").unwrap()..];
            writes[..writes.find("))").unwrap()].to_string()
        };
        let closed = writes(&build_profile(&dosbox(false)));
        assert!(!closed.contains("\"/s/dosbox_pure\""));
        assert!(!closed.contains("\"/s\""));
        let open = writes(&build_profile(&dosbox(true)));
        assert!(open.contains("\"/s/dosbox_pure\""));
        assert!(!open.contains("\"/s\""));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_ps2_run_writes_to_its_cache_and_not_to_its_bios() {
        let p = build_profile(&SandboxParams {
            rom_path: Path::new("/r/g.iso"),
            core_path: Path::new(
                "/Users/t/Library/Application Support/Romp/cores/armsx2/armsx2_libretro.dylib",
            ),
            socket_path: Path::new("/tmp/romp-1.sock"),
            system_dir: Path::new("/Users/t/Library/Application Support/Romp/system"),
            save_dir: Path::new("/Users/t/Library/Application Support/Romp/saves/1"),
            disc_cache: None,
            home_dir: Path::new("/Users/t"),
            vulkan_library: None,
            needs_jit: true,
            installs_system: false,
            permissive_mach: false,
            permissive_read: false,
        });
        let writes = &p[p.find("(allow file-write*").unwrap()..];
        let writes = &writes[..writes.find("))").unwrap()];
        assert!(writes.contains("Romp/system/pcsx2/cache\""));
        assert!(!writes.contains("Romp/system/pcsx2\""));
        assert!(!writes.contains("pcsx2/bios"));
        assert!(!writes.contains("Romp/system\""));
    }

    #[test]
    fn core_cache_dir_is_named_by_core_id() {
        let system = Path::new("/s");
        for lib in [
            "/c/swanstation/swanstation_libretro.dll",
            "/c/swanstation/swanstation_libretro.so",
            "/c/swanstation/swanstation_libretro.dylib",
        ] {
            assert_eq!(
                core_cache_dir(Path::new(lib), system),
                Some(PathBuf::from("/s/swanstation"))
            );
        }
        assert_eq!(
            core_cache_dir(Path::new("/c/snes9x/snes9x_libretro.so"), system),
            None
        );
    }

    #[test]
    fn tightened_mach_lookup_is_named_and_permissive_is_wildcard() {
        assert!(profile().contains("com.apple.audio.coreaudiod"));
        let permissive = with_profile(true, false, false, "/r/g.smc");
        assert!(permissive.contains("ROMP_SANDBOX_PERMISSIVE_MACH"));
        assert!(!permissive.contains("com.apple.audio.coreaudiod"));
    }

    #[test]
    fn the_services_behind_the_cache_folder_can_be_reached() {
        for service in [
            "com.apple.bsd.dirhelper",
            "com.apple.system.opendirectoryd.membership",
        ] {
            assert!(profile().contains(&format!("(global-name \"{service}\")")));
        }
    }

    #[test]
    fn permissive_read_is_wildcard() {
        let p = with_profile(false, true, false, "/r/g.smc");
        assert!(p.contains("ROMP_SANDBOX_PERMISSIVE_READ"));
        assert!(!p.contains("/dev/urandom"));
    }

    #[test]
    fn jit_only_when_requested() {
        assert!(!profile().contains("dynamic-code-generation"));
        assert!(with_profile(false, false, true, "/r/g.smc")
            .contains("(allow dynamic-code-generation)"));
    }

    #[test]
    fn allows_posix_semaphores() {
        assert!(profile().contains("(allow ipc-posix-sem*)"));
    }

    #[test]
    fn profile_escapes_quotes_in_paths() {
        let p = with_profile(
            false,
            false,
            false,
            "/Users/t/roms/Pokémon \"Blue\" (USA).gb",
        );
        assert!(p.contains(r#""/Users/t/roms/Pokémon \"Blue\" (USA).gb""#));
    }

    #[test]
    fn parentheses_are_balanced() {
        for p in [profile(), with_profile(true, true, true, "/r/g.smc")] {
            let opens = p.bytes().filter(|&b| b == b'(').count();
            let closes = p.bytes().filter(|&b| b == b')').count();
            assert_eq!(opens, closes);
        }
    }
}

/// Where graphics drivers keep the shaders they have compiled: `~/.cache`, and the folder
/// `XDG_CACHE_HOME` names when someone has moved it. A name that isn't a full path is ignored, as
/// the drivers ignore it too.
#[cfg(any(target_os = "linux", all(unix, test)))]
pub fn cache_dirs(home: &Path, xdg_cache_home: Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let mut dirs = vec![home.join(".cache")];
    if let Some(dir) = xdg_cache_home
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
    {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    // A path such as "/big/cache" is a full path only where the Linux sandbox could run.
    #[cfg(unix)]
    #[test]
    fn the_cache_folder_someone_chose_is_writable_beside_the_usual_one() {
        let dirs = |xdg: Option<&str>| cache_dirs(Path::new("/h"), xdg.map(Into::into));
        assert_eq!(dirs(None), [PathBuf::from("/h/.cache")]);
        assert_eq!(
            dirs(Some("/big/cache")),
            [PathBuf::from("/h/.cache"), PathBuf::from("/big/cache")]
        );
        assert_eq!(dirs(Some("")), [PathBuf::from("/h/.cache")]);
        assert_eq!(dirs(Some("cache")), [PathBuf::from("/h/.cache")]);
    }

    fn run_of(core_path: &'static str) -> SandboxParams<'static> {
        SandboxParams {
            rom_path: Path::new("/r/g.iso"),
            core_path: Path::new(core_path),
            socket_path: Path::new("/tmp/romp-1.sock"),
            system_dir: Path::new("/s"),
            save_dir: Path::new("/v"),
            disc_cache: None,
            home_dir: Path::new("/h"),
            vulkan_library: None,
            needs_jit: false,
            installs_system: false,
            permissive_mach: false,
            permissive_read: false,
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn cemu_can_load_the_bundled_usb_library_outside_applications() {
        let mut run = run_of("/c/cemu_libretro.dylib");
        run.vulkan_library = Some(Path::new("/bundle/Frameworks/libMoltenVK.dylib"));
        run.rom_path = Path::new("/r/game/code/game.rpx");
        let profile = tightened_file_read(&run);
        assert!(profile.contains("(literal \"/bundle/Frameworks/libusb-1.0.0.dylib\")"));
        assert!(!profile.contains("(subpath \"/bundle/Frameworks\")"));
        assert!(profile.contains("(subpath \"/r/game/content\")"));
        run.core_path = Path::new("/c/snes9x_libretro.dylib");
        assert!(!tightened_file_read(&run).contains("libusb"));
    }

    #[test]
    fn a_run_closes_every_folder_another_core_may_write_to() {
        let closed = closed_system_dirs(&run_of("/c/snes9x/snes9x_libretro.so"));
        for folder in [
            "swanstation",
            "scummvm_libretro",
            "pcsx2/cache",
            "Mupen64plus",
            "dosbox_pure",
            "vita3k",
            "Cemu",
        ] {
            assert!(closed.contains(&Path::new("/s").join(folder)), "{folder}");
        }
        assert_eq!(closed.len(), 7);

        let ps2 = closed_system_dirs(&run_of("/c/armsx2/armsx2_libretro.dylib"));
        assert!(!ps2.contains(&Path::new("/s").join("pcsx2/cache")));
        assert!(ps2.contains(&Path::new("/s").join("Mupen64plus")));
        assert_eq!(ps2.len(), 6);
    }

    #[test]
    fn scummvm_cannot_write_to_the_shared_resource_folder() {
        let run = run_of("/c/scummvm/scummvm_libretro.dylib");
        assert_eq!(writable_system_dir(&run), None);
        assert!(closed_system_dirs(&run).contains(&PathBuf::from("/s/scummvm_libretro")));
    }

    #[test]
    fn vita3k_writes_its_own_system_folder_and_no_one_elses() {
        let vita = run_of("/c/vita3k/vita3k_libretro.dylib");
        assert_eq!(writable_system_dir(&vita), Some(PathBuf::from("/s/vita3k")));
        assert!(!closed_system_dirs(&vita).contains(&PathBuf::from("/s/vita3k")));
    }

    #[test]
    fn the_ps2_emulators_and_mupen_have_a_cache_folder() {
        let system = Path::new("/s");
        for (lib, folder) in [
            ("/c/armsx2/armsx2_libretro.dylib", "/s/pcsx2/cache"),
            ("/c/pcsx2/pcsx2_libretro.dll", "/s/pcsx2/cache"),
            ("/c/pcsx2/pcsx2_libretro.so", "/s/pcsx2/cache"),
            (
                "/c/mupen64plus_next/mupen64plus_next_libretro.so",
                "/s/Mupen64plus",
            ),
        ] {
            assert_eq!(
                core_cache_dir(Path::new(lib), system),
                Some(PathBuf::from(folder))
            );
        }
    }

    #[test]
    fn the_other_games_kept_discs_are_the_folders_beside_this_ones() {
        let unpacked = tempfile::tempdir().unwrap();
        for game in ["7", "8", "9"] {
            std::fs::create_dir(unpacked.path().join(game)).unwrap();
        }
        std::fs::write(unpacked.path().join("stray"), b"").unwrap();
        let mut others = other_kept_discs(&unpacked.path().join("8"));
        others.sort();
        assert_eq!(
            others,
            [unpacked.path().join("7"), unpacked.path().join("9")]
        );
    }

    #[test]
    fn a_cache_folder_is_made_with_the_folders_above_it() {
        let system = tempfile::tempdir().unwrap();
        let core = Path::new("/c/armsx2/armsx2_libretro.dylib");
        create_core_cache_dirs(core, system.path()).unwrap();
        assert!(system.path().join("pcsx2/cache").is_dir());
        assert!(!system.path().join("pcsx2/bios").exists());
    }
}
