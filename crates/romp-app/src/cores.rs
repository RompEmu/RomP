use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

pub const BUILDBOT: &str = "https://buildbot.libretro.com/nightly";
pub const ARMSX2_RELEASE: &str = "https://github.com/RompEmu/ARMSX2/releases/latest/download";
const ARMSX2_ASSET: &str = "armsx2_libretro-macos-arm64.zip";
/// libretro's buildbot has no macOS build of Vita3K, so RomP builds its own.
#[cfg(target_os = "macos")]
pub const VITA3K_RELEASE: &str =
    "https://github.com/RompEmu/vita3k-libretro/releases/latest/download";
#[cfg(target_os = "macos")]
const VITA3K_ASSET: &str = "vita3k_libretro-macos-arm64.zip";
pub const FAKE08_RELEASE: &str = "https://github.com/RompEmu/fake-08/releases/latest/download";
#[cfg(target_os = "macos")]
const FAKE08_ASSET: &str = "fake08_libretro-macos-arm64.zip";
#[cfg(windows)]
const FAKE08_ASSET: &str = "fake08_libretro-windows-x86_64.zip";
#[cfg(not(any(target_os = "macos", windows)))]
const FAKE08_ASSET: &str = "fake08_libretro-linux-x86_64.zip";

#[derive(Debug, PartialEq, Eq)]
pub struct CoreInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub lib: &'static str,
    pub jit: bool,
}

const fn core(id: &'static str, name: &'static str, lib: &'static str, jit: bool) -> CoreInfo {
    CoreInfo { id, name, lib, jit }
}

const ARMSX2: CoreInfo = core("armsx2", "ARMSX2", "armsx2_libretro", true);
const VITA3K: CoreInfo = core("vita3k", "Vita3K", "vita3k_libretro", true);
const FAKE08: CoreInfo = core("fake08", "FAKE-08", "fake08_libretro", false);
const MEDNAFEN_PSX_HW: CoreInfo = core(
    "mednafen_psx_hw",
    "Beetle PSX HW",
    "mednafen_psx_hw_libretro",
    false,
);
const SWANSTATION: CoreInfo = core("swanstation", "SwanStation", "swanstation_libretro", true);

/// Cores the libretro buildbot doesn't build, published from RompEmu's own forks:
/// (core, where its releases are, this computer's file).
#[cfg(target_os = "macos")]
const RELEASED: &[(&CoreInfo, &str, &str)] = &[
    (&ARMSX2, ARMSX2_RELEASE, ARMSX2_ASSET),
    (&FAKE08, FAKE08_RELEASE, FAKE08_ASSET),
    (&VITA3K, VITA3K_RELEASE, VITA3K_ASSET),
];
#[cfg(not(target_os = "macos"))]
const RELEASED: &[(&CoreInfo, &str, &str)] = &[
    (&ARMSX2, ARMSX2_RELEASE, ARMSX2_ASSET),
    (&FAKE08, FAKE08_RELEASE, FAKE08_ASSET),
];

fn released(core: &CoreInfo) -> Option<(&'static str, &'static str)> {
    RELEASED
        .iter()
        .find(|(c, _, _)| c.id == core.id)
        .map(|(_, base, asset)| (*base, *asset))
}

#[cfg(target_os = "macos")]
const PS2: CoreInfo = ARMSX2;
#[cfg(all(target_arch = "x86_64", not(target_os = "macos")))]
const PS2: CoreInfo = core("pcsx2", "PCSX2", "pcsx2_libretro", true);
#[cfg(not(any(target_os = "macos", target_arch = "x86_64")))]
const PS2: CoreInfo = core("play", "Play!", "play_libretro", true);

static CORES: &[(&[&str], CoreInfo)] = &[
    (
        &["snes", "sfam"],
        core("snes9x", "Snes9x", "snes9x_libretro", false),
    ),
    (
        &["nes", "famicom", "fds"],
        core("nestopia", "Nestopia UE", "nestopia_libretro", false),
    ),
    (
        &["genesis", "sms", "gamegear", "segacd", "sg1000"],
        core(
            "genesis_plus_gx",
            "Genesis Plus GX",
            "genesis_plus_gx_libretro",
            false,
        ),
    ),
    (
        &["gb", "gbc", "gba", "sgb"],
        core("mgba", "mGBA", "mgba_libretro", false),
    ),
    (
        &["dc", "naomi", "naomi2", "naomigd", "atomiswave"],
        core("flycast", "Flycast", "flycast_libretro", true),
    ),
    (
        &["n64"],
        core(
            "mupen64plus_next",
            "Mupen64Plus-Next",
            "mupen64plus_next_libretro",
            true,
        ),
    ),
    (
        &["tg16"],
        core(
            "mednafen_pce_fast",
            "Beetle PCE Fast",
            "mednafen_pce_fast_libretro",
            false,
        ),
    ),
    (
        &["turbografx-cd"],
        core("mednafen_pce", "Beetle PCE", "mednafen_pce_libretro", false),
    ),
    (
        &["supergrafx"],
        core(
            "mednafen_supergrafx",
            "Beetle SuperGrafx",
            "mednafen_supergrafx_libretro",
            false,
        ),
    ),
    (&["psx"], MEDNAFEN_PSX_HW),
    // A second PlayStation emulator, offered as a choice on the console's settings; the first
    // entry stays the default.
    (&["psx"], SWANSTATION),
    (
        &["pc-fx"],
        core(
            "mednafen_pcfx",
            "Beetle PC-FX",
            "mednafen_pcfx_libretro",
            false,
        ),
    ),
    (
        &["neo-geo-cd"],
        core("neocd", "NeoCD", "neocd_libretro", false),
    ),
    (
        &["saturn"],
        core(
            "mednafen_saturn",
            "Beetle Saturn",
            "mednafen_saturn_libretro",
            false,
        ),
    ),
    (
        &["atari2600"],
        core("stella", "Stella", "stella_libretro", false),
    ),
    (
        &["atari5200"],
        core("a5200", "a5200", "a5200_libretro", false),
    ),
    (
        &["atari7800"],
        core("prosystem", "ProSystem", "prosystem_libretro", false),
    ),
    (
        &["atari800", "atari8bit", "atari-xegs"],
        core("atari800", "Atari800", "atari800_libretro", false),
    ),
    (
        &["neo-geo-pocket", "neo-geo-pocket-color"],
        core(
            "mednafen_ngp",
            "Beetle NeoPop",
            "mednafen_ngp_libretro",
            false,
        ),
    ),
    (
        &["sega32"],
        core("picodrive", "PicoDrive", "picodrive_libretro", false),
    ),
    (
        &["jaguar", "atari-jaguar-cd"],
        core(
            "virtualjaguar",
            "Virtual Jaguar",
            "virtualjaguar_libretro",
            false,
        ),
    ),
    (
        &["wonderswan", "wonderswan-color"],
        core(
            "mednafen_wswan",
            "Beetle WonderSwan",
            "mednafen_wswan_libretro",
            false,
        ),
    ),
    (
        &["virtualboy"],
        core("mednafen_vb", "Beetle VB", "mednafen_vb_libretro", false),
    ),
    (&["vectrex"], core("vecx", "Vecx", "vecx_libretro", false)),
    (
        &["pokemon-mini"],
        core("pokemini", "PokeMini", "pokemini_libretro", false),
    ),
    (
        &["g-and-w"],
        core("gw", "Game & Watch", "gw_libretro", false),
    ),
    (
        &["supervision"],
        core("potator", "Potator", "potator_libretro", false),
    ),
    (
        &["mega-duck-slash-cougar-boy"],
        core("sameduck", "SameDuck", "sameduck_libretro", false),
    ),
    (
        &["fairchild-channel-f"],
        core("freechaf", "FreeChaF", "freechaf_libretro", false),
    ),
    (
        &["tic-80"],
        core("tic80", "TIC-80", "tic80_libretro", false),
    ),
    (&["pico"], FAKE08),
    (
        &["c64"],
        core("vice_x64sc", "VICE x64sc", "vice_x64sc_libretro", false),
    ),
    (
        &["vic-20"],
        core("vice_xvic", "VICE xvic", "vice_xvic_libretro", false),
    ),
    (
        &["c-plus-4", "c16"],
        core("vice_xplus4", "VICE xplus4", "vice_xplus4_libretro", false),
    ),
    (
        &["c128"],
        core("vice_x128", "VICE x128", "vice_x128_libretro", false),
    ),
    (&["zxs"], core("fuse", "Fuse", "fuse_libretro", false)),
    (
        &["amiga", "amiga-cd32", "commodore-cdtv"],
        core("puae", "PUAE", "puae_libretro", false),
    ),
    (
        &["atari-st"],
        core("hatari", "Hatari", "hatari_libretro", false),
    ),
    (
        &["acpc"],
        core("cap32", "Caprice32", "cap32_libretro", false),
    ),
    (
        &["lynx"],
        core(
            "mednafen_lynx",
            "Beetle Lynx",
            "mednafen_lynx_libretro",
            false,
        ),
    ),
    (
        &["intellivision"],
        core("freeintv", "FreeIntv", "freeintv_libretro", false),
    ),
    (
        &["odyssey-2", "videopac-g7400"],
        core("o2em", "O2EM", "o2em_libretro", false),
    ),
    (&["psp"], core("ppsspp", "PPSSPP", "ppsspp_libretro", true)),
    (&["3do"], core("opera", "Opera", "opera_libretro", false)),
    (
        &["scummvm"],
        core("scummvm", "ScummVM", "scummvm_libretro", false),
    ),
    (
        &["dos"],
        core("dosbox_pure", "DOSBox Pure", "dosbox_pure_libretro", true),
    ),
    (
        &["nds"],
        core("melondsds", "melonDS DS", "melondsds_libretro", true),
    ),
    (
        &["3ds", "new-nintendo-3ds"],
        core("azahar", "Azahar", "azahar_libretro", true),
    ),
    (&["ps2"], PS2),
    (&["psvita"], VITA3K),
    (&["wiiu"], core("cemu", "Cemu", "cemu_libretro", true)),
    (
        &["ngc", "wii"],
        core("dolphin", "Dolphin", "dolphin_libretro", true),
    ),
    (
        &["msx", "msx2", "msx2plus"],
        core("bluemsx", "blueMSX", "bluemsx_libretro", false),
    ),
    (
        &["colecovision"],
        core("gearcoleco", "Gearcoleco", "gearcoleco_libretro", false),
    ),
    (
        &["philips-cd-i"],
        core("same_cdi", "SAME CDi", "same_cdi_libretro", false),
    ),
    (
        &crate::bios::ARCADE,
        core("fbneo", "FinalBurn Neo", "fbneo_libretro", false),
    ),
];

pub fn all_cores() -> impl Iterator<Item = &'static CoreInfo> {
    CORES.iter().map(|(_, core)| core)
}

/// Every platform slug a core plays.
#[cfg(test)]
pub fn all_platforms() -> impl Iterator<Item = &'static str> {
    CORES.iter().flat_map(|(slugs, _)| slugs.iter().copied())
}

pub fn core_for_platform(slug: &str) -> Option<&'static CoreInfo> {
    choices_for_platform(slug).next()
}

/// Every core that can play a platform, the first one being the default.
pub fn choices_for_platform(slug: &str) -> impl Iterator<Item = &'static CoreInfo> + use<'_> {
    CORES
        .iter()
        .filter(move |(slugs, _)| slugs.contains(&slug))
        .map(|(_, c)| c)
}

/// The core chosen for a platform, or its default when none is chosen or the choice is gone.
pub fn core_for_platform_with(slug: &str, chosen: Option<&str>) -> Option<&'static CoreInfo> {
    chosen
        .and_then(|id| choices_for_platform(slug).find(|core| core.id == id))
        .or_else(|| core_for_platform(slug))
}

pub fn is_default_core(slug: &str, core_id: &str) -> bool {
    core_for_platform(slug).is_some_and(|core| core.id == core_id)
}

const NINTENDO: [&str; 15] = [
    "nes",
    "famicom",
    "fds",
    "snes",
    "sfam",
    "n64",
    "gb",
    "gbc",
    "sgb",
    "gba",
    "nds",
    "3ds",
    "new-nintendo-3ds",
    "virtualboy",
    "wiiu",
];

/// FAKE-08 offers save states, but upstream turned off saving the cart's Lua state, so one
/// brings back only the screen and memory while the game carries on where it was.
/// A file the core lists but RomP won't hand it: Vita3K would install a .pkg as a second
/// copy of the game, and it needs a licence RomM has no place for.
pub fn refuses_file(core_id: &str, rom: &std::path::Path) -> bool {
    core_id == VITA3K.id
        && rom
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pkg"))
}

pub fn saves_states(core_id: &str) -> bool {
    core_id != FAKE08.id && core_id != VITA3K.id && !matches!(core_id, "cemu" | "scummvm")
}

pub fn resumes_reliably(core_id: &str) -> bool {
    core_id != "play"
}

pub fn is_computer(core_id: &str) -> bool {
    matches!(
        core_id,
        "puae"
            | "scummvm"
            | "dosbox_pure"
            | "vice_x64sc"
            | "vice_xvic"
            | "vice_xplus4"
            | "vice_x128"
            | "fuse"
            | "atari800"
            | "hatari"
            | "cap32"
    )
}

struct VulkanCore {
    id: &'static str,
    options: &'static [(&'static str, &'static str)],
    /// Shows a picture only through a Vulkan surface, and draws fine with OpenGL without one.
    needs_surface: bool,
}

const fn vulkan_core(
    id: &'static str,
    options: &'static [(&'static str, &'static str)],
) -> VulkanCore {
    VulkanCore {
        id,
        options,
        needs_surface: false,
    }
}

// These draw through Vulkan where this computer has a working Vulkan device, which on
// macOS is the bundled MoltenVK.
const VULKAN_CORES: [VulkanCore; 10] = [
    VulkanCore {
        needs_surface: true,
        ..vulkan_core("dolphin", &[])
    },
    vulkan_core("flycast", &[]),
    vulkan_core(
        "mednafen_psx_hw",
        &[("beetle_psx_hw_renderer", "hardware_vk")],
    ),
    vulkan_core(
        "mupen64plus_next",
        &[("mupen64plus-rdp-plugin", "parallel")],
    ),
    vulkan_core("ppsspp", &[("ppsspp_backend", "vulkan")]),
    vulkan_core("pcsx2", &[("pcsx2_renderer", "Vulkan")]),
    vulkan_core("swanstation", &[("swanstation_GPU_Renderer", "Vulkan")]),
    // Its OpenGL renderer needs 4.3, which macOS doesn't have.
    vulkan_core("azahar", &[("citra_graphics_api", "Vulkan")]),
    vulkan_core("vita3k", &[]),
    vulkan_core("cemu", &[("cemu_gpu_api", "Vulkan")]),
];

fn vulkan_options(core_id: &str) -> Option<&'static [(&'static str, &'static str)]> {
    if core_id == ARMSX2.id {
        return Some(&[("armsx2_renderer", "Vulkan")]);
    }
    if !crate::vulkan::available() {
        return None;
    }
    VULKAN_CORES
        .iter()
        .find(|core| core.id == core_id)
        .filter(|core| !core.needs_surface || crate::vulkan::presents())
        .map(|core| core.options)
}

/// Whether this computer can draw the core through Vulkan.
pub fn vulkan_available(core_id: &str) -> bool {
    vulkan_options(core_id).is_some()
}

/// Whether the core can also draw through OpenGL here, which leaves the player a choice.
pub fn has_graphics_choice(core_id: &str) -> bool {
    core_id != ARMSX2.id
        && !(cfg!(target_os = "macos") && core_id == "cemu")
        && vulkan_available(core_id)
}

pub fn download_base(core: &CoreInfo) -> &'static str {
    released(core).map_or(BUILDBOT, |(base, _)| base)
}

fn core_url(base: &str, core: &CoreInfo) -> String {
    match released(core) {
        Some((_, asset)) => format!("{base}/{asset}"),
        None => buildbot_url(base, core),
    }
}

/// Cores whose disk list can name zipped disks, which they open themselves.
pub fn reads_zipped_disks(core_id: &str) -> bool {
    core_id == "puae"
}

/// Emulators that stack two screens in one frame, which RomP shows in two windows.
pub fn splits_screens(core_id: &str) -> bool {
    matches!(core_id, "melondsds" | "azahar")
}

/// The part of the frame's width beside the bottom screen on each side: the 3DS bottom
/// screen is 320 wide, centred under the 400-wide top one.
pub fn bottom_inset(core_id: &str) -> f32 {
    if core_id == "azahar" {
        0.1
    } else {
        0.0
    }
}

pub fn uses_mouse(core_id: &str) -> bool {
    matches!(core_id, "puae" | "dosbox_pure" | "hatari" | "scummvm")
}

pub fn is_nintendo(platform_slug: &str) -> bool {
    NINTENDO.contains(&platform_slug)
}

pub fn lib_file(core: &CoreInfo) -> String {
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    format!("{}.{ext}", core.lib)
}

pub fn buildbot_url(base: &str, core: &CoreInfo) -> String {
    let target = if cfg!(target_os = "macos") {
        "apple/osx/arm64"
    } else if cfg!(windows) {
        "windows/x86_64"
    } else {
        "linux/x86_64"
    };
    format!("{base}/{target}/latest/{}.zip", lib_file(core))
}

pub fn default_options(core_id: &str, vulkan: bool) -> Vec<(String, String)> {
    let options: &[(&str, &str)] = match core_id {
        "puae" => &[
            // Automatic picks the model a file's name asks for, such as an A1200 for "AGA".
            ("puae_model", "auto"),
            ("puae_model_fd", "A600"),
            ("puae_kickstart", "auto"),
            ("puae_chipmem_size", "4"),
            ("puae_fastmem_size", "8"),
            ("puae_floppy_speed", "800"),
            ("puae_immediate_blits", "immediate"),
        ],
        "mednafen_psx_hw" => &[("beetle_psx_analog_toggle", "enabled")],
        "swanstation" => &[
            // OpenGL always works; Vulkan replaces it where this computer has it.
            ("swanstation_GPU_Renderer", "OpenGL"),
            // The card in save RAM is the game.srm Beetle PSX reads too.
            ("swanstation_MemoryCards_Card1Type", "Libretro"),
        ],
        "vice_x64sc" | "vice_xvic" | "vice_xplus4" | "vice_x128" => {
            &[("vice_drive_true_emulation", "disabled")]
        }
        "same_cdi" => &[("same_cdi_mouse_enable", "enabled")],
        "nestopia" => &[("nestopia_zapper_device", "lightgun")],
        "pcsx2" => &[
            ("pcsx2_renderer", "OpenGL"),
            ("pcsx2_shared_memory_cards", "disabled"),
        ],
        // Both screens stacked with no gap, which Romp splits into two windows, touched with the mouse.
        "melondsds" => &[
            ("melonds_touch_mode", "touch"),
            ("melonds_show_cursor", "disabled"),
            ("melonds_number_of_screen_layouts", "1"),
            ("melonds_screen_layout1", "top-bottom"),
            ("melonds_screen_gap", "0"),
        ],
        // Cemu composites both screens and maps pointer input to the GamePad itself.
        "cemu" => &[
            ("cemu_gpu_api", "OpenGL"),
            ("cemu_number_of_screen_layouts", "5"),
            ("cemu_screen_layout1", "Default Screen"),
            ("cemu_screen_layout2", "GamePad Screen"),
            ("cemu_screen_layout3", "Side by Side"),
            ("cemu_screen_layout4", "Top Bottom"),
            ("cemu_screen_layout5", "Picture in Picture"),
            ("cemu_next_screen_layout_button", "Select + R3"),
        ],
        // The top screen over the bottom one, centred, which Romp splits into two windows. Its
        // user folder goes in the game's save folder, the only place the sandbox lets it write.
        // Touches come from the pointer, and without stick movement the cursor goes after 4 s.
        "azahar" => &[
            ("citra_layout_option", "default"),
            ("citra_swap_screen", "Top"),
            ("citra_render_3d", "off"),
            ("citra_use_libretro_save_path", "LibRetro Default"),
            ("citra_enable_touch_touchscreen", "enabled"),
            ("citra_enable_mouse_touchscreen", "disabled"),
            ("citra_enable_touch_pointer_timeout", "enabled"),
        ],
        // A system's disk stays as RomM has it: what a game changes is kept beside its saves.
        "dosbox_pure" => &[(DOSBOX_DISK_CHANGES, "diff")],
        _ => &[],
    };
    let mut options: Vec<(String, String)> = options
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if vulkan {
        set_options(&mut options, vulkan_options(core_id).unwrap_or_default());
    }
    options
}

const DOSBOX_DISK_CHANGES: &str = "dosbox_pure_bootos_ramdisk";

/// Whether the emulator can install an operating system, in a run the player asks for.
pub fn installs_systems(core_id: &str) -> bool {
    core_id == "dosbox_pure"
}

/// The options for a run that installs a system: what's written goes to the system's own disk,
/// as an install spans restarts and has to be there for every game afterwards.
pub fn for_installing(core_id: &str, mut options: Vec<(String, String)>) -> Vec<(String, String)> {
    if installs_systems(core_id) {
        set_options(&mut options, &[(DOSBOX_DISK_CHANGES, "false")]);
    }
    options
}

fn set_options(options: &mut Vec<(String, String)>, changes: &[(&str, &str)]) {
    for (key, value) in changes {
        match options.iter_mut().find(|(k, _)| k == key) {
            Some(existing) => existing.1 = value.to_string(),
            None => options.push((key.to_string(), value.to_string())),
        }
    }
}

/// A console that shares its core with another one, set up as that console instead.
pub fn with_platform_options(
    platform_slug: &str,
    mut options: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let changes: &[(&str, &str)] = match platform_slug {
        "amiga-cd32" => &[
            ("puae_model", "CD32"),
            ("puae_chipmem_size", "auto"),
            ("puae_fastmem_size", "auto"),
        ],
        "commodore-cdtv" => &[
            ("puae_model", "CDTV"),
            ("puae_chipmem_size", "auto"),
            ("puae_fastmem_size", "auto"),
        ],
        _ => &[],
    };
    set_options(&mut options, changes);
    options
}

/// The BIOS a console was found to have (see `bios::choice`), set over the emulator's own.
pub fn with_bios(
    mut options: Vec<(String, String)>,
    choice: Option<(&str, &str)>,
) -> Vec<(String, String)> {
    if let Some(choice) = choice {
        set_options(&mut options, &[choice]);
    }
    options
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    id: String,
    file: String,
    sha256: String,
    version: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub const SYSTEM_FILES: &str = "https://buildbot.libretro.com/assets/system";

const SYSTEM_FILE_SETS: [(&str, &str, &str); 4] = [
    ("scummvm", "ScummVM.zip", "scummvm/theme/translations.dat"),
    ("dolphin", "Dolphin.zip", "dolphin-emu/Sys/codehandler.bin"),
    ("bluemsx", "blueMSX.zip", "Databases/msxromdb.xml"),
    ("ppsspp", "PPSSPP.zip", "PPSSPP/ppge_atlas.zim"),
];

fn system_file_set(core: &CoreInfo) -> Option<(&'static str, &'static str)> {
    SYSTEM_FILE_SETS
        .iter()
        .find(|(id, _, _)| *id == core.id)
        .map(|(_, zip, marker)| (*zip, *marker))
}

fn resource_root(core: &CoreInfo, system_dir: &std::path::Path) -> PathBuf {
    // Match the runner's private system directory for ScummVM's writable ini.
    if core.id == "scummvm" {
        system_dir.join(core.lib)
    } else {
        system_dir.to_owned()
    }
}

pub fn system_files_present(core: &CoreInfo, system_dir: &std::path::Path) -> bool {
    system_file_set(core)
        .is_none_or(|(_, marker)| resource_root(core, system_dir).join(marker).exists())
}

pub async fn install_system_files(
    http: &reqwest::Client,
    base: &str,
    core: &CoreInfo,
    system_dir: &std::path::Path,
) -> Result<(), String> {
    let Some((zip_name, marker)) = system_file_set(core) else {
        return Ok(());
    };
    let system_dir = resource_root(core, system_dir);
    if system_dir.join(marker).exists() {
        return Ok(());
    }
    let resp = http
        .get(format!("{base}/{zip_name}"))
        .send()
        .await
        .map_err(|_| tr::tr!("Could not reach the download server"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "{}'s system files are not available ({})",
            core.name,
            resp.status()
        ));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let marker = PathBuf::from(marker);
    tokio::task::spawn_blocking(move || extract_into(&bytes, &system_dir, &marker))
        .await
        .map_err(|e| e.to_string())?
}

fn extract_into(
    bytes: &[u8],
    dir: &std::path::Path,
    marker: &std::path::Path,
) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.enclosed_name().ok_or_else(|| {
            format!(
                "unsafe path in download: {}",
                entry.name().unwrap_or_default()
            )
        })?;
        entries.push((i, name, entry.is_dir()));
    }
    entries.sort_by_key(|(_, name, _)| name == marker);
    for (i, name, is_dir) in entries {
        let target = dir.join(&name);
        if is_dir {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn published_checksum(http: &reqwest::Client, url: &str) -> Result<String, String> {
    let published = http
        .get(format!("{url}.sha256"))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| tr::tr!("Could not check the core download"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    Ok(published
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase())
}

pub struct Cores {
    dir: PathBuf,
}

impl Cores {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Whether a core published as a release has a newer build than the one installed.
    pub async fn update_available(
        &self,
        http: &reqwest::Client,
        base: &str,
        core: &CoreInfo,
    ) -> bool {
        if released(core).is_none() {
            return false;
        }
        let Some(manifest) = std::fs::read(self.dir.join(core.id).join("manifest.json"))
            .ok()
            .and_then(|m| serde_json::from_slice::<Manifest>(&m).ok())
        else {
            return false;
        };
        published_checksum(http, &core_url(base, core))
            .await
            .is_ok_and(|latest| latest != manifest.version)
    }

    pub fn installed(&self, core: &CoreInfo) -> Option<PathBuf> {
        let dir = self.dir.join(core.id);
        let manifest: Manifest =
            serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).ok()?).ok()?;
        let path = dir.join(&manifest.file);
        (sha256_hex(&std::fs::read(&path).ok()?) == manifest.sha256).then_some(path)
    }

    pub async fn install(
        &self,
        http: &reqwest::Client,
        base: &str,
        core: &CoreInfo,
    ) -> Result<PathBuf, String> {
        let url = core_url(base, core);
        let resp = http
            .get(&url)
            .send()
            .await
            .map_err(|_| tr::tr!("Could not reach the core download server"))?;
        if !resp.status().is_success() {
            return Err(tr::tr!(
                "{0} is not available for this computer ({1})",
                core.name,
                resp.status()
            ));
        }
        let mut version = resp
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("nightly")
            .to_string();
        let zip_bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        if released(core).is_some() {
            version = published_checksum(http, &url).await?;
            if !version.eq_ignore_ascii_case(&sha256_hex(&zip_bytes)) {
                return Err(tr::tr!("The core download did not match its checksum"));
            }
        }
        let file = lib_file(core);
        let lib = tokio::task::spawn_blocking({
            let file = file.clone();
            move || -> Result<Vec<u8>, String> {
                let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
                    .map_err(|e| e.to_string())?;
                let index = (0..archive.len())
                    .find(|&i| {
                        archive.name_for_index(i).is_some_and(|name| {
                            name.is_ok_and(|name| {
                                std::path::Path::new(name.as_ref()).file_name()
                                    == Some(std::ffi::OsStr::new(&file))
                            })
                        })
                    })
                    .ok_or_else(|| format!("{file} is missing from the download"))?;
                let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                entry.read_to_end(&mut out).map_err(|e| e.to_string())?;
                Ok(out)
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        let dir = self.dir.join(core.id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| e.to_string())?;
        let path = dir.join(&file);
        let tmp = dir.join(format!("{file}.tmp"));
        tokio::fs::write(&tmp, &lib)
            .await
            .map_err(|e| e.to_string())?;
        tokio::fs::rename(&tmp, &path)
            .await
            .map_err(|e| e.to_string())?;
        let manifest = Manifest {
            id: core.id.into(),
            file,
            sha256: sha256_hex(&lib),
            version,
        };
        tokio::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("manifest json"),
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn zip_with(name: &str, body: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body).unwrap();
        zip.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn dosbox_pure_keeps_a_games_changes_apart_except_when_installing_a_system() {
        let kept = |options: &[(String, String)]| {
            options
                .iter()
                .find(|(key, _)| key == DOSBOX_DISK_CHANGES)
                .map(|(_, value)| value.clone())
        };
        let ordinary = default_options("dosbox_pure", false);
        assert_eq!(kept(&ordinary).as_deref(), Some("diff"));
        assert_eq!(
            kept(&for_installing("dosbox_pure", ordinary)).as_deref(),
            Some("false")
        );
        assert!(installs_systems("dosbox_pure") && !installs_systems("snes9x"));
        assert_eq!(for_installing("snes9x", Vec::new()), Vec::new());
    }

    #[test]
    fn wii_u_uses_cemu_with_its_own_screens_and_in_game_saves() {
        let c = core_for_platform("wiiu").unwrap();
        assert_eq!((c.id, c.lib, c.jit), ("cemu", "cemu_libretro", true));
        assert!(is_nintendo("wiiu"));
        assert!(!saves_states(c.id) && !splits_screens(c.id));
        let vulkan = vulkan_available(c.id);
        let options = default_options(c.id, vulkan);
        let api = if vulkan { "Vulkan" } else { "OpenGL" };
        assert!(options.contains(&("cemu_gpu_api".into(), api.into())));
        assert_eq!(
            has_graphics_choice(c.id),
            vulkan && !cfg!(target_os = "macos")
        );
    }

    #[test]
    fn azahar_plays_3ds_games() {
        for slug in ["3ds", "new-nintendo-3ds"] {
            let core = core_for_platform(slug).unwrap();
            assert_eq!(
                (core.id, core.lib, core.jit),
                ("azahar", "azahar_libretro", true)
            );
        }
    }

    #[test]
    fn two_screen_systems_split_and_the_3ds_bottom_one_is_narrower() {
        assert!(splits_screens("melondsds") && splits_screens("azahar"));
        assert!(!splits_screens("snes9x"));
        assert_eq!(bottom_inset("azahar"), 0.1);
        assert_eq!(bottom_inset("melondsds"), 0.0);
    }

    #[test]
    fn vita_pkg_games_are_refused_before_they_start() {
        use std::path::Path;
        assert!(refuses_file(
            "vita3k",
            Path::new("/g/Worms (PCSE00286).pkg")
        ));
        assert!(refuses_file("vita3k", Path::new("/g/Worms.PKG")));
        assert!(!refuses_file(
            "vita3k",
            Path::new("/g/Worms (PCSE00286).zip")
        ));
        assert!(!refuses_file("vita3k", Path::new("/g/Worms.vpk")));
        assert!(!refuses_file("ppsspp", Path::new("/g/Game.pkg")));
    }

    #[test]
    fn ps_vita_plays_on_vita3k() {
        let core = core_for_platform("psvita").unwrap();
        assert_eq!((core.id, core.lib), ("vita3k", "vita3k_libretro"));
        assert!(!saves_states("vita3k"));
        assert_eq!(released(core).is_some(), cfg!(target_os = "macos"));
        let vulkan = VULKAN_CORES
            .iter()
            .find(|core| core.id == "vita3k")
            .unwrap();
        assert!(vulkan.options.is_empty());
    }

    #[test]
    fn azahar_draws_with_vulkan_where_there_is_vulkan() {
        let core = VULKAN_CORES
            .iter()
            .find(|core| core.id == "azahar")
            .unwrap();
        assert_eq!(core.options, [("citra_graphics_api", "Vulkan")]);
    }

    #[test]
    fn azahar_stacks_the_screens_and_takes_touches_not_the_mouse() {
        let options = default_options("azahar", false);
        for (key, value) in [
            ("citra_layout_option", "default"),
            ("citra_swap_screen", "Top"),
            ("citra_render_3d", "off"),
            ("citra_use_libretro_save_path", "LibRetro Default"),
            ("citra_enable_touch_touchscreen", "enabled"),
            ("citra_enable_mouse_touchscreen", "disabled"),
            ("citra_enable_touch_pointer_timeout", "enabled"),
        ] {
            assert!(
                options.contains(&(key.to_string(), value.to_string())),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn both_videopac_platforms_play_on_o2em() {
        assert_eq!(core_for_platform("odyssey-2").unwrap().id, "o2em");
        assert_eq!(core_for_platform("videopac-g7400").unwrap().id, "o2em");
    }

    #[test]
    fn a_chosen_bios_is_set_over_the_emulators_own() {
        let options = vec![("o2em_region".to_string(), "auto".to_string())];
        let set = with_bios(options.clone(), Some(("o2em_bios", "g7400.bin")));
        assert!(set.contains(&("o2em_bios".to_string(), "g7400.bin".to_string())));
        assert!(set.contains(&("o2em_region".to_string(), "auto".to_string())));
        assert_eq!(with_bios(options.clone(), None), options);
    }

    #[test]
    fn scummvm_uses_the_buildbot_keyboard_mouse_and_in_game_saves() {
        let core = core_for_platform("scummvm").unwrap();
        assert_eq!(core.lib, "scummvm_libretro");
        assert!(is_computer(core.id) && uses_mouse(core.id));
        assert!(!saves_states(core.id));
        assert_eq!(system_file_set(core).unwrap().0, "ScummVM.zip");
    }

    #[test]
    fn platforms_map_to_cores() {
        assert_eq!(core_for_platform("snes").unwrap().id, "snes9x");
        assert_eq!(
            core_for_platform("psx").unwrap().lib,
            "mednafen_psx_hw_libretro"
        );
        let psx: Vec<_> = choices_for_platform("psx").map(|c| c.id).collect();
        assert_eq!(psx, ["mednafen_psx_hw", "swanstation"]);
        assert_eq!(
            core_for_platform_with("psx", Some("swanstation"))
                .unwrap()
                .id,
            "swanstation"
        );
        assert_eq!(
            core_for_platform_with("psx", Some("nope")).unwrap().id,
            "mednafen_psx_hw"
        );
        assert_eq!(
            core_for_platform_with("psx", None).unwrap().id,
            "mednafen_psx_hw"
        );
        assert_eq!(choices_for_platform("psx").count(), 2);
        assert_eq!(choices_for_platform("snes").count(), 1);
        assert!(is_default_core("psx", "mednafen_psx_hw"));
        assert!(!is_default_core("psx", "swanstation"));
        assert!(is_default_core("snes", "snes9x"));
        assert!(core_for_platform("dc").unwrap().jit);
        assert!(core_for_platform("xbox").is_none());
        for slug in ["ngc", "wii"] {
            let core = core_for_platform(slug).unwrap();
            assert_eq!((core.id, core.jit), ("dolphin", true));
        }
        for slug in ["msx", "msx2", "msx2plus"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "bluemsx");
        }
        assert_eq!(core_for_platform("colecovision").unwrap().id, "gearcoleco");
        assert_eq!(core_for_platform("atari5200").unwrap().id, "a5200");
        for slug in ["jaguar", "atari-jaguar-cd"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "virtualjaguar");
        }
        assert_eq!(core_for_platform("atari7800").unwrap().id, "prosystem");
        for slug in ["atari800", "atari8bit", "atari-xegs"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "atari800");
        }
        assert!(is_computer("atari800"));
        assert_eq!(core_for_platform("vic-20").unwrap().id, "vice_xvic");
        for slug in ["c-plus-4", "c16"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "vice_xplus4");
        }
        assert_eq!(core_for_platform("c128").unwrap().id, "vice_x128");
        assert_eq!(core_for_platform("atari-st").unwrap().id, "hatari");
        assert_eq!(core_for_platform("pc-fx").unwrap().id, "mednafen_pcfx");
        assert_eq!(core_for_platform("neo-geo-cd").unwrap().id, "neocd");
        for (slug, id) in [
            ("pokemon-mini", "pokemini"),
            ("g-and-w", "gw"),
            ("supervision", "potator"),
            ("mega-duck-slash-cougar-boy", "sameduck"),
            ("fairchild-channel-f", "freechaf"),
            ("tic-80", "tic80"),
        ] {
            assert_eq!(core_for_platform(slug).unwrap().id, id);
        }
        assert!(is_computer("hatari") && uses_mouse("hatari"));
        assert_eq!(core_for_platform("acpc").unwrap().id, "cap32");
        assert!(is_computer("cap32") && !uses_mouse("cap32"));
        assert!(["vice_xvic", "vice_xplus4", "vice_x128"]
            .into_iter()
            .all(|id| is_computer(id)
                && default_options(id, vulkan_available(id))
                    .contains(&("vice_drive_true_emulation".into(), "disabled".into()))));
        assert_eq!(core_for_platform("philips-cd-i").unwrap().id, "same_cdi");
        for slug in ["arcade", "neogeoaes", "cps2"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "fbneo");
        }
    }

    #[test]
    fn romm_5_5_arcade_folders_have_cores() {
        for slug in ["fbneo", "fba", "mame", "mame-advmame", "cps2", "arcade"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "fbneo", "{slug}");
        }
        for slug in ["naomi", "naomi2", "naomigd", "atomiswave"] {
            assert_eq!(core_for_platform(slug).unwrap().id, "flycast", "{slug}");
        }
        assert_eq!(
            core_for_platform("sgb").map(|c| c.id),
            core_for_platform("gb").map(|c| c.id)
        );
        assert!(core_for_platform("sgb-msu1").is_none());
        assert!(core_for_platform("triforce").is_none());
    }

    #[test]
    fn cores_draw_with_vulkan_where_it_works() {
        let vulkan = crate::vulkan::available();
        assert!(vulkan_available("armsx2") && !has_graphics_choice("armsx2"));
        assert!(!vulkan_available("snes9x") && !has_graphics_choice("snes9x"));
        assert_eq!(vulkan_available("dolphin"), crate::vulkan::presents());
        for core in [
            "flycast",
            "mednafen_psx_hw",
            "mupen64plus_next",
            "ppsspp",
            "pcsx2",
            "swanstation",
        ] {
            assert_eq!(vulkan_available(core), vulkan, "{core}");
            assert_eq!(has_graphics_choice(core), vulkan, "{core}");
            let opengl = default_options(core, false);
            assert!(
                vulkan_options(core)
                    .unwrap_or_default()
                    .iter()
                    .all(|(k, v)| !opengl.contains(&(k.to_string(), v.to_string()))),
                "{core} keeps its Vulkan renderer when told to use OpenGL"
            );
        }
        let n64 = default_options("mupen64plus_next", vulkan_available("mupen64plus_next"));
        let rdp = n64.iter().find(|(k, _)| k == "mupen64plus-rdp-plugin");
        assert_eq!(rdp.map(|(_, v)| v.as_str()), vulkan.then_some("parallel"));
        let ps2 = default_options("pcsx2", vulkan_available("pcsx2"));
        let renderer = ps2.iter().filter(|(k, _)| k == "pcsx2_renderer").count();
        assert_eq!(renderer, 1, "one renderer choice, Vulkan replacing OpenGL");
        let swanstation = default_options("swanstation", vulkan_available("swanstation"));
        let renderers: Vec<_> = swanstation
            .iter()
            .filter(|(k, _)| k == "swanstation_GPU_Renderer")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(
            renderers,
            [if vulkan { "Vulkan" } else { "OpenGL" }],
            "one renderer choice, Vulkan replacing OpenGL"
        );
        assert!(swanstation.contains(&(
            "swanstation_MemoryCards_Card1Type".into(),
            "Libretro".into()
        )));
        assert!(
            default_options("mednafen_psx_hw", vulkan_available("mednafen_psx_hw"))
                .contains(&("beetle_psx_analog_toggle".into(), "enabled".into()))
        );
        assert_eq!(download_base(&ARMSX2), ARMSX2_RELEASE);
        assert_eq!(download_base(core_for_platform("snes").unwrap()), BUILDBOT);
        if cfg!(target_os = "macos") {
            assert_eq!(core_for_platform("ps2").unwrap().id, "armsx2");
        }
    }

    #[test]
    fn pico8_plays_on_fake08_from_romps_own_release() {
        let fake08 = core_for_platform("pico").unwrap();
        assert_eq!((fake08.id, fake08.lib), ("fake08", "fake08_libretro"));
        assert_eq!(download_base(fake08), FAKE08_RELEASE);
        let asset = if cfg!(target_os = "macos") {
            "fake08_libretro-macos-arm64.zip"
        } else if cfg!(windows) {
            "fake08_libretro-windows-x86_64.zip"
        } else {
            "fake08_libretro-linux-x86_64.zip"
        };
        assert_eq!(core_url("https://x", fake08), format!("https://x/{asset}"));
        assert_eq!(
            core_url("https://x", core_for_platform("snes").unwrap()),
            buildbot_url("https://x", core_for_platform("snes").unwrap())
        );
    }

    async fn armsx2_release(zip: Vec<u8>, checksum: String) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/{ARMSX2_ASSET}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{ARMSX2_ASSET}.sha256")))
            .respond_with(ResponseTemplate::new(200).set_body_string(checksum))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn release_cores_are_checked_and_found_inside_folders() {
        let zip = zip_with(
            &format!("armsx2-macos-arm64-libretro/{}", lib_file(&ARMSX2)),
            b"ps2",
        );
        let checksum = format!("{}  {ARMSX2_ASSET}\n", sha256_hex(&zip));
        let server = armsx2_release(zip, checksum).await;
        let dir = tempfile::tempdir().unwrap();
        let cores = Cores::new(dir.path().to_path_buf());
        let installed = cores
            .install(&reqwest::Client::new(), &server.uri(), &ARMSX2)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"ps2");
        assert!(installed.ends_with(format!("armsx2/{}", lib_file(&ARMSX2))));
    }

    #[tokio::test]
    async fn a_newer_release_core_is_noticed() {
        let zip = zip_with(&lib_file(&ARMSX2), b"ps2");
        let checksum = sha256_hex(&zip);
        let server = armsx2_release(zip, format!("{checksum}  {ARMSX2_ASSET}\n")).await;
        let dir = tempfile::tempdir().unwrap();
        let cores = Cores::new(dir.path().to_path_buf());
        let http = reqwest::Client::new();
        assert!(!cores.update_available(&http, &server.uri(), &ARMSX2).await);
        cores.install(&http, &server.uri(), &ARMSX2).await.unwrap();
        assert!(!cores.update_available(&http, &server.uri(), &ARMSX2).await);

        let newer = armsx2_release(Vec::new(), format!("{}  x\n", "1".repeat(64))).await;
        assert!(cores.update_available(&http, &newer.uri(), &ARMSX2).await);
        let offline = "http://127.0.0.1:9";
        assert!(!cores.update_available(&http, offline, &ARMSX2).await);
    }

    #[tokio::test]
    async fn release_cores_that_do_not_match_their_checksum_are_refused() {
        let zip = zip_with(&lib_file(&ARMSX2), b"ps2");
        let server = armsx2_release(zip, format!("{}  x\n", "0".repeat(64))).await;
        let dir = tempfile::tempdir().unwrap();
        let cores = Cores::new(dir.path().to_path_buf());
        let result = cores
            .install(&reqwest::Client::new(), &server.uri(), &ARMSX2)
            .await;
        assert!(result.is_err());
        assert!(cores.installed(&ARMSX2).is_none());
    }

    #[test]
    fn play_does_not_resume_from_automatic_saves() {
        assert!(!resumes_reliably("play"));
        assert!(!saves_states("fake08"));
        assert!(saves_states("snes9x") && saves_states("play"));
        assert!(resumes_reliably("snes9x"));
    }

    #[test]
    fn buildbot_url_targets_this_host() {
        let url = buildbot_url(BUILDBOT, core_for_platform("snes").unwrap());
        if cfg!(target_os = "macos") {
            assert_eq!(url, "https://buildbot.libretro.com/nightly/apple/osx/arm64/latest/snes9x_libretro.dylib.zip");
        } else if cfg!(windows) {
            assert_eq!(
                url,
                "https://buildbot.libretro.com/nightly/windows/x86_64/latest/snes9x_libretro.dll.zip"
            );
        } else {
            assert_eq!(
                url,
                "https://buildbot.libretro.com/nightly/linux/x86_64/latest/snes9x_libretro.so.zip"
            );
        }
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, body) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    #[tokio::test]
    async fn system_files_are_installed_once_into_the_system_folder() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/Dolphin.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_of(&[
                ("dolphin-emu/Sys/codehandler.bin", b"code"),
                ("dolphin-emu/Sys/GC/font.bin", b"font"),
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let core = core_for_platform("ngc").unwrap();
        assert!(!system_files_present(core, dir.path()));
        let http = reqwest::Client::new();
        install_system_files(&http, &server.uri(), core, dir.path())
            .await
            .unwrap();
        assert!(system_files_present(core, dir.path()));
        assert_eq!(
            std::fs::read(dir.path().join("dolphin-emu/Sys/GC/font.bin")).unwrap(),
            b"font"
        );
        install_system_files(&http, &server.uri(), core, dir.path())
            .await
            .unwrap();
        let snes = core_for_platform("snes").unwrap();
        assert!(system_files_present(snes, dir.path()));
    }

    #[tokio::test]
    async fn scummvm_installs_resources_once_beside_its_private_config() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ScummVM.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_of(&[
                ("scummvm/theme/translations.dat", b"lang"),
                ("scummvm/extra/vkeybd_default.zip", b"keyboard"),
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let core = core_for_platform("scummvm").unwrap();
        let http = reqwest::Client::new();
        for _ in 0..2 {
            install_system_files(&http, &server.uri(), core, dir.path())
                .await
                .unwrap();
            assert!(system_files_present(core, dir.path()));
        }
        let keyboard = "scummvm_libretro/scummvm/extra/vkeybd_default.zip";
        assert_eq!(
            std::fs::read(dir.path().join(keyboard)).unwrap(),
            b"keyboard"
        );
        assert!(!dir.path().join("scummvm").exists());
    }

    #[tokio::test]
    async fn system_files_that_escape_the_folder_are_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/blueMSX.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_of(&[
                ("Databases/msxromdb.xml", b"db"),
                ("../evil.txt", b"x"),
            ])))
            .mount(&server)
            .await;
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("system");
        let core = core_for_platform("msx").unwrap();
        let result =
            install_system_files(&reqwest::Client::new(), &server.uri(), core, &system).await;
        assert!(result.is_err());
        assert!(!root.path().join("evil.txt").exists());
        assert!(!system_files_present(core, &system));
    }

    #[tokio::test]
    async fn install_extracts_and_verifies() {
        let core = core_for_platform("snes").unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(buildbot_url("", core).as_str()))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(zip_with(&lib_file(core), b"core-bytes")),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let cores = Cores::new(dir.path().to_path_buf());
        assert!(cores.installed(core).is_none());
        let installed = cores
            .install(&reqwest::Client::new(), &server.uri(), core)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"core-bytes");
        assert_eq!(cores.installed(core), Some(installed));
    }

    #[tokio::test]
    async fn tampered_core_is_not_installed() {
        let core = core_for_platform("snes").unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(zip_with(&lib_file(core), b"core-bytes")),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let cores = Cores::new(dir.path().to_path_buf());
        let installed = cores
            .install(&reqwest::Client::new(), &server.uri(), core)
            .await
            .unwrap();
        std::fs::write(&installed, b"evil").unwrap();
        assert!(cores.installed(core).is_none());
    }

    #[tokio::test]
    async fn archive_without_the_library_fails() {
        let core = core_for_platform("snes").unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_with("other.txt", b"x")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        assert!(Cores::new(dir.path().to_path_buf())
            .install(&reqwest::Client::new(), &server.uri(), core)
            .await
            .is_err());
    }

    #[test]
    fn amiga_defaults_boot_a_real_kickstart() {
        let options = default_options("puae", vulkan_available("puae"));
        assert!(options.contains(&("puae_kickstart".into(), "auto".into())));
        assert!(options.contains(&("puae_model".into(), "auto".into())));
        assert!(options.contains(&("puae_model_fd".into(), "A600".into())));
        assert!(options.contains(&("puae_immediate_blits".into(), "immediate".into())));
        assert!(
            default_options("mednafen_psx_hw", vulkan_available("mednafen_psx_hw"))
                .contains(&("beetle_psx_analog_toggle".into(), "enabled".into()))
        );
        assert!(default_options("snes9x", vulkan_available("snes9x")).is_empty());
    }

    #[test]
    fn the_cd32_and_cdtv_run_puae_as_themselves() {
        for (slug, model) in [("amiga-cd32", "CD32"), ("commodore-cdtv", "CDTV")] {
            assert_eq!(core_for_platform(slug).unwrap().id, "puae");
            let options =
                with_platform_options(slug, default_options("puae", vulkan_available("puae")));
            assert!(options.contains(&("puae_model".into(), model.into())));
            assert!(options.contains(&("puae_fastmem_size".into(), "auto".into())));
            assert!(options.contains(&("puae_kickstart".into(), "auto".into())));
        }
        let amiga =
            with_platform_options("amiga", default_options("puae", vulkan_available("puae")));
        assert_eq!(amiga, default_options("puae", vulkan_available("puae")));
    }

    #[test]
    fn super_game_boy_folders_get_what_the_game_boy_gets() {
        let same = |slug: &str, other: &str| {
            assert_eq!(is_nintendo(slug), is_nintendo(other), "{slug} pads");
            assert_eq!(
                crate::achievements::console_id(slug),
                crate::achievements::console_id(other),
                "{slug} console"
            );
            assert_eq!(
                crate::details::box_aspect(slug),
                crate::details::box_aspect(other),
                "{slug} box"
            );
            assert_eq!(
                crate::looks::default_choice(slug),
                crate::looks::default_choice(other),
                "{slug} look"
            );
            assert_eq!(
                crate::controllers::buttons(slug),
                crate::controllers::buttons(other),
                "{slug} buttons"
            );
            assert_eq!(
                crate::saves::server_saves(&[], slug, "x").other.is_none(),
                crate::saves::server_saves(&[], other, "x").other.is_none()
            );
        };
        same("sgb", "gb");
        assert!(is_nintendo("sgb"));
        assert_eq!(crate::achievements::console_id("sgb"), 4);
        assert!(crate::saves::adapt_other_save("sgb", vec![1]).is_some());
    }

    #[test]
    fn flycast_arcade_folders_get_what_arcade_gets() {
        for slug in crate::bios::FLYCAST_ARCADE {
            assert_eq!(
                core_for_platform(slug).map(|c| c.id),
                Some("flycast"),
                "{slug}"
            );
            assert_eq!(
                crate::looks::default_choice(slug),
                crate::looks::default_choice("arcade"),
                "{slug} look"
            );
            assert_eq!(
                crate::details::box_aspect(slug),
                crate::details::box_aspect("arcade"),
                "{slug} box"
            );
        }
    }
}
