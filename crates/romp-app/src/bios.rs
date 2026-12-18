use crate::download::{download_file, DownloadError};
use crate::romm::client::Client;
use crate::romm::types::Firmware;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

const DC_FILES: [&str; 4] = ["dc_boot.bin", "dc_flash.bin", "naomi.zip", "awbios.zip"];
const XEMU_DIR: &str = "xemu";
const RPCS3_DIR: &str = "rpcs3";
/// Vita3K's own system folder, where it installs the system software from the .pup files.
const VITA_DIR: &str = "vita3k";
const VITA: &str = "psvita";
pub const VITA_FIRMWARE: &str = "the PS Vita system software (PSP2UPDAT.PUP)";
const PCSX2_BIOS_DIR: &str = "pcsx2/bios";
const PS2_BIOS_SIZE: std::ops::RangeInclusive<u64> = 4 << 20..=8 << 20;
/// Folders FinalBurn Neo plays. The cps ones stay for servers before RomM 5.5, which still report them.
pub const ARCADE: [&str; 10] = [
    "arcade",
    "neogeoaes",
    "neogeomvs",
    "cps1",
    "cps2",
    "cps3",
    "fbneo",
    "fba",
    "mame",
    "mame-advmame",
];
/// Arcade boards Flycast plays, which RomM 5.5 files as platforms of their own rather than under
/// the FinalBurn Neo and MAME folders.
pub const FLYCAST_ARCADE: [&str; 4] = ["naomi", "naomi2", "naomigd", "atomiswave"];

static REQUIRED: &[(&str, &[&[&str]])] = &[
    ("psx", &[&["scph5500.bin", "scph5501.bin", "scph5502.bin"]]),
    (
        "segacd",
        &[&["bios_CD_E.bin", "bios_CD_U.bin", "bios_CD_J.bin"]],
    ),
    ("saturn", &[&["sega_101.bin", "mpr-17933.bin"]]),
    (
        "turbografx-cd",
        &[&[
            "syscard3.pce",
            "syscard2.pce",
            "syscard1.pce",
            "gexpress.pce",
        ]],
    ),
    ("intellivision", &[&["grom.bin"], &["exec.bin"]]),
    ("odyssey-2", &[&["o2rom.bin"]]),
    (VIDEOPAC_PLUS, &[&VIDEOPAC_BIOS]),
    ("3do", &[&["panafz1.bin", "panafz10.bin", "goldstar.bin"]]),
    ("lynx", &[&["lynxboot.img"]]),
    ("fds", &[&["disksys.rom"]]),
    ("colecovision", &[&["colecovision.rom", "coleco.rom"]]),
    ("philips-cd-i", &[&["cdimono1.zip"]]),
    ("atari-st", &[&["tos.img"]]),
    ("pc-fx", &[&["pcfx.rom"]]),
    (
        "fairchild-channel-f",
        &[&["sl31253.bin", "sl90025.bin"], &["sl31254.bin"]],
    ),
    (
        "amiga-cd32",
        &[&["kick40060.CD32"], &["kick40060.CD32.ext"]],
    ),
    (
        "commodore-cdtv",
        &[&["kick34005.A500"], &["kick34005.CDTV"]],
    ),
    (
        "neo-geo-cd",
        &[
            &[
                "neocd_f.rom",
                "neocd_sf.rom",
                "front-sp1.bin",
                "neocd_t.rom",
                "neocd_st.rom",
                "top-sp1.bin",
                "neocd_z.rom",
                "neocd_sz.rom",
                "neocd.bin",
                "uni-bioscd.rom",
            ],
            &["000-lo.lo", "ng-lo.rom"],
        ],
    ),
    ("neogeoaes", &[&["neogeo.zip"]]),
    ("neogeomvs", &[&["neogeo.zip"]]),
];

const VIDEOPAC_PLUS: &str = "videopac-g7400";

/// The BIOS files O2EM can start a Videopac+ with, best first: the Videopac+'s own, the French
/// one, the older Videopac G7000's, and the Odyssey 2's, which still plays the older games.
const VIDEOPAC_BIOS: [&str; 4] = ["g7400.bin", "jopac.bin", "c52.bin", "o2rom.bin"];

/// The emulator option that names the BIOS a console starts with, when RomP chooses it by what
/// is in the system folder. O2EM starts an Odyssey 2 with its own choice, o2rom.bin.
pub fn choice(platform_slug: &str, system_dir: &Path) -> Option<(&'static str, &'static str)> {
    if platform_slug != VIDEOPAC_PLUS {
        return None;
    }
    let found = VIDEOPAC_BIOS
        .iter()
        .find(|file| present(system_dir, platform_slug, file))?;
    Some(("o2em_bios", found))
}

pub fn placement(platform_slug: &str, file_name: &str) -> PathBuf {
    if ARCADE.contains(&platform_slug) {
        Path::new("fbneo").join(file_name)
    } else if platform_slug == crate::xemu::PLATFORM {
        Path::new(XEMU_DIR).join(file_name)
    } else if platform_slug == crate::rpcs3::PLATFORM {
        Path::new(RPCS3_DIR).join(file_name)
    } else if platform_slug == "wiiu" {
        if file_name.eq_ignore_ascii_case("keys.txt") {
            PathBuf::from("Cemu/keys.txt")
        } else if file_name.to_ascii_lowercase().ends_with(".ttf") {
            Path::new("Cemu/resources/sharedFonts").join(file_name)
        } else {
            Path::new("Cemu").join(file_name)
        }
    } else if platform_slug == VITA {
        Path::new(VITA_DIR).join(file_name)
    } else if uses_pcsx2(platform_slug) {
        Path::new(PCSX2_BIOS_DIR).join(file_name)
    } else if platform_slug == "philips-cd-i" {
        Path::new("same_cdi/bios").join(file_name)
    } else if platform_slug == "neo-geo-cd" {
        Path::new("neocd").join(file_name)
    } else if uses_dosbox(platform_slug) {
        Path::new(DOSBOX_DIR).join(file_name)
    } else if DC_FILES.iter().any(|f| f.eq_ignore_ascii_case(file_name)) {
        Path::new("dc").join(file_name)
    } else {
        PathBuf::from(file_name)
    }
}

fn present(system_dir: &Path, platform_slug: &str, file_name: &str) -> bool {
    let rel = placement(platform_slug, file_name);
    let dir = system_dir.join(rel.parent().unwrap_or(Path::new("")));
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(file_name)
        })
    })
}

fn join_names(names: &[&str]) -> String {
    match names {
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        [] => String::new(),
    }
}

fn unmet(platform_slug: &str, system_dir: &Path) -> Vec<&'static [&'static str]> {
    let Some((_, groups)) = REQUIRED.iter().find(|(slug, _)| *slug == platform_slug) else {
        return Vec::new();
    };
    groups
        .iter()
        .copied()
        .filter(|group| !group.iter().any(|f| present(system_dir, platform_slug, f)))
        .collect()
}

/// DOSBox Pure's system folder is this one inside RomP's (the runner tells it so), where it can
/// be let to create the disks of systems installed in it without reaching other consoles' BIOS.
const DOSBOX_DIR: &str = "dosbox_pure";

/// Kinds of file only DOSBox Pure reads from the system folder: system disks, soundfonts and
/// the MT-32's ROMs. An .img isn't among them, as other consoles' BIOS files use that ending.
const DOSBOX_ONLY: [&str; 3] = ["vhd", "sf2", "sf3"];
const MT32_ROMS: [&str; 4] = [
    "MT32_CONTROL.ROM",
    "MT32_PCM.ROM",
    "CM32L_CONTROL.ROM",
    "CM32L_PCM.ROM",
];

pub fn uses_dosbox(platform_slug: &str) -> bool {
    crate::cores::core_for_platform(platform_slug).is_some_and(|c| c.id == "dosbox_pure")
}

fn only_dosbox_reads(file_name: &str) -> bool {
    let ext = Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    DOSBOX_ONLY.contains(&ext.as_str())
        || MT32_ROMS
            .iter()
            .any(|rom| rom.eq_ignore_ascii_case(file_name))
}

/// Moves a file from the top of the system folder, where DOSBox Pure's files were kept before
/// it had a folder of its own, unless one of that name is there already.
fn move_to_dosbox(system_dir: &Path, file_name: &str) -> bool {
    let (old, new) = (
        system_dir.join(file_name),
        system_dir.join(DOSBOX_DIR).join(file_name),
    );
    if !old.is_file() || new.exists() {
        return false;
    }
    let moved = std::fs::create_dir_all(system_dir.join(DOSBOX_DIR))
        .and_then(|()| std::fs::rename(&old, &new));
    if let Err(e) = &moved {
        tracing::warn!("moving {} into DOSBox Pure's folder: {e}", old.display());
    }
    moved.is_ok()
}

/// Moves the files the server lists as DOS firmware into DOSBox Pure's folder and marks them as
/// RomM's, for games downloaded before it had a folder of its own. Downloads nothing.
pub async fn move_dos_firmware(
    client: &Client,
    platform_id: i64,
    platform_slug: &str,
    system_dir: &Path,
) -> Result<(), DownloadError> {
    if !uses_dosbox(platform_slug) {
        return Ok(());
    }
    let list = client
        .firmware(Some(platform_id))
        .await
        .map_err(DownloadError::Network)?;
    for fw in list {
        let rel = placement(platform_slug, &fw.file_name);
        if fw.file_name.is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            continue;
        }
        move_to_dosbox(system_dir, &fw.file_name);
        let dest = system_dir.join(rel);
        if dest.is_file() {
            mark_read_only(&dest);
        }
    }
    Ok(())
}

/// Moves into DOSBox Pure's folder what only it reads from the top of the system folder. Needs
/// no server, so systems and soundfonts are there for a game played offline after an update.
pub fn adopt_dosbox_files(system_dir: &Path) -> usize {
    let names: Vec<String> = std::fs::read_dir(system_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| only_dosbox_reads(name))
                .collect()
        })
        .unwrap_or_default();
    names
        .iter()
        .filter(|name| move_to_dosbox(system_dir, name))
        .count()
}

/// Marks a file of RomM's so that DOSBox Pure can't open it for writing, also in a run that
/// installs a system, when its folder is open to it.
fn mark_read_only(file: &Path) {
    if let Ok(meta) = std::fs::metadata(file) {
        let mut permissions = meta.permissions();
        permissions.set_readonly(true);
        let _ = std::fs::set_permissions(file, permissions);
    }
}

fn uses_pcsx2(platform_slug: &str) -> bool {
    crate::cores::core_for_platform(platform_slug)
        .is_some_and(|c| matches!(c.id, "pcsx2" | "armsx2"))
}

fn has_ps2_bios(system_dir: &Path) -> bool {
    std::fs::read_dir(system_dir.join(PCSX2_BIOS_DIR)).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.metadata()
                .is_ok_and(|m| m.is_file() && PS2_BIOS_SIZE.contains(&m.len()))
        })
    })
}

pub fn xbox_dir(system_dir: &Path) -> PathBuf {
    system_dir.join(XEMU_DIR)
}

pub fn ps3_dir(system_dir: &Path) -> PathBuf {
    system_dir.join(RPCS3_DIR)
}

/// Vita3K installs the .pup on the first play, so either counts. Like Vita3K, any .pup that
/// isn't the font or preinstalled package is taken for the system software.
fn vita_firmware_present(system_dir: &Path) -> bool {
    let dir = system_dir.join(VITA_DIR);
    dir.join("vs0/sys/external").is_dir()
        || std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                name.ends_with(".pup") && !name.contains("preinst") && !name.contains("font")
            })
}

pub fn missing(platform_slug: &str, system_dir: &Path) -> Vec<String> {
    if platform_slug == VITA {
        return if vita_firmware_present(system_dir) {
            Vec::new()
        } else {
            vec![VITA_FIRMWARE.to_string()]
        };
    }
    if platform_slug == crate::rpcs3::PLATFORM {
        return match crate::rpcs3::find_firmware(&ps3_dir(system_dir)) {
            Some(_) => Vec::new(),
            None => vec![crate::rpcs3::FIRMWARE.to_string()],
        };
    }
    if platform_slug == crate::xemu::PLATFORM {
        let found = crate::xemu::find_bios(&xbox_dir(system_dir));
        return [
            (found.bootrom.is_none(), "the Xbox boot ROM (mcpx_1.0.bin)"),
            (
                found.flash.is_none(),
                "an Xbox BIOS such as Complex_4627.bin",
            ),
        ]
        .into_iter()
        .filter(|(absent, _)| *absent)
        .map(|(_, name)| name.to_string())
        .collect();
    }
    if uses_pcsx2(platform_slug) && !has_ps2_bios(system_dir) {
        return vec!["a PS2 BIOS such as SCPH-70012.bin".to_string()];
    }
    unmet(platform_slug, system_dir)
        .into_iter()
        .map(join_names)
        .collect()
}

pub fn missing_message(missing: &[String]) -> String {
    tr::tr!(
        "This game needs BIOS files your server doesn't have: {}. Add them to this platform's firmware in RomM.",
        missing.join("; ")
    )
}

pub async fn ensure(
    client: &Client,
    platform_id: i64,
    platform_slug: &str,
    system_dir: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<String>, DownloadError> {
    fetch_firmware(client, platform_id, platform_slug, system_dir, cancel).await?;
    let wanted: Vec<&str> = unmet(platform_slug, system_dir).concat();
    if !wanted.is_empty() {
        let elsewhere: Vec<Firmware> = client
            .firmware(None)
            .await
            .map_err(DownloadError::Network)?
            .into_iter()
            .filter(|fw| wanted.iter().any(|w| w.eq_ignore_ascii_case(&fw.file_name)))
            .collect();
        place(client, elsewhere, platform_slug, system_dir, cancel).await?;
    }
    Ok(missing(platform_slug, system_dir))
}

pub async fn fetch_firmware(
    client: &Client,
    platform_id: i64,
    platform_slug: &str,
    system_dir: &Path,
    cancel: &AtomicBool,
) -> Result<usize, DownloadError> {
    let list = client
        .firmware(Some(platform_id))
        .await
        .map_err(DownloadError::Network)?;
    place(client, list, platform_slug, system_dir, cancel).await
}

async fn place(
    client: &Client,
    list: Vec<Firmware>,
    platform_slug: &str,
    system_dir: &Path,
    cancel: &AtomicBool,
) -> Result<usize, DownloadError> {
    let mut fetched = 0;
    for fw in list {
        let rel = placement(platform_slug, &fw.file_name);
        if fw.file_name.is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(DownloadError::UnsafePath);
        }
        let dest = system_dir.join(rel);
        if platform_slug == "wiiu" && fw.file_name.eq_ignore_ascii_case("keys.txt") {
            if !dest.exists() && crate::cemu::fetch_keys(client, &fw, &dest, cancel).await? {
                fetched += 1;
            }
            continue;
        }
        if uses_dosbox(platform_slug) {
            move_to_dosbox(system_dir, &fw.file_name);
            // A file already here is never replaced: games keep their changes as differences
            // against the disk exactly as it is. Being one RomM lists, it's marked as RomM's.
            if dest.exists() {
                mark_read_only(&dest);
                continue;
            }
        }
        let existed = dest.exists();
        download_file(
            client,
            client.firmware_url(&fw),
            &dest,
            fw.sha1_hash.as_deref(),
            None,
            &|_| {},
            cancel,
        )
        .await?;
        if uses_dosbox(platform_slug) {
            mark_read_only(&dest);
        }
        if !existed {
            fetched += 1;
        }
    }
    Ok(fetched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn xbox_needs_a_boot_rom_and_a_bios_of_the_right_sizes() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            placement("xbox", "mcpx_1.0.bin"),
            PathBuf::from("xemu/mcpx_1.0.bin")
        );
        assert_eq!(missing("xbox", dir.path()).len(), 2);
        std::fs::create_dir_all(dir.path().join("xemu")).unwrap();
        std::fs::write(dir.path().join("xemu/mcpx_1.0.bin"), vec![0u8; 512]).unwrap();
        assert_eq!(missing("xbox", dir.path()).len(), 1);
        std::fs::write(dir.path().join("xemu/bios.bin"), vec![0u8; 262_144]).unwrap();
        assert!(missing("xbox", dir.path()).is_empty());
    }

    #[test]
    fn wii_u_keys_and_fonts_are_optional() {
        assert_eq!(
            placement("wiiu", "Keys.txt"),
            PathBuf::from("Cemu/keys.txt")
        );
        assert_eq!(
            placement("wiiu", "CafeStd.ttf"),
            PathBuf::from("Cemu/resources/sharedFonts/CafeStd.ttf")
        );
        assert!(missing("wiiu", tempfile::tempdir().unwrap().path()).is_empty());
    }

    #[test]
    fn the_vita_needs_its_system_software_once() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            placement("psvita", "PSP2UPDAT.PUP"),
            PathBuf::from("vita3k/PSP2UPDAT.PUP")
        );
        assert_eq!(
            placement("psvita", "font.pup"),
            PathBuf::from("vita3k/font.pup")
        );
        assert_eq!(missing("psvita", dir.path()), [VITA_FIRMWARE]);
        std::fs::create_dir_all(dir.path().join("vita3k")).unwrap();
        std::fs::write(dir.path().join("vita3k/psp2updat.pup"), b"fw").unwrap();
        assert!(missing("psvita", dir.path()).is_empty());
        std::fs::remove_file(dir.path().join("vita3k/psp2updat.pup")).unwrap();
        std::fs::create_dir_all(dir.path().join("vita3k/vs0/sys/external")).unwrap();
        assert!(
            missing("psvita", dir.path()).is_empty(),
            "installed by an earlier play"
        );
    }

    #[test]
    fn the_vita_system_software_counts_by_any_name_vita3k_takes() {
        for name in ["PSVUPDAT.PUP", "firmware.pup"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join("vita3k")).unwrap();
            std::fs::write(dir.path().join("vita3k").join(name), b"fw").unwrap();
            assert!(missing("psvita", dir.path()).is_empty(), "{name}");
        }
        for name in ["PSP2UPDAT_PREINST.PUP", "font.pup", "notes.txt"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join("vita3k")).unwrap();
            std::fs::write(dir.path().join("vita3k").join(name), b"x").unwrap();
            assert_eq!(missing("psvita", dir.path()), [VITA_FIRMWARE], "{name}");
        }
    }

    #[test]
    fn ps3_needs_the_system_software_in_rpcs3s_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            placement("ps3", "PS3UPDAT.PUP"),
            PathBuf::from("rpcs3/PS3UPDAT.PUP")
        );
        assert_eq!(missing("ps3", dir.path()), [crate::rpcs3::FIRMWARE]);
        std::fs::create_dir_all(ps3_dir(dir.path())).unwrap();
        std::fs::write(ps3_dir(dir.path()).join("PS3UPDAT.PUP"), b"fw").unwrap();
        assert!(missing("ps3", dir.path()).is_empty());
    }

    #[test]
    fn pcsx2_needs_a_ps2_bios_in_its_own_folder() {
        if !uses_pcsx2("ps2") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            placement("ps2", "SCPH-70012.bin"),
            PathBuf::from("pcsx2/bios/SCPH-70012.bin")
        );
        assert_eq!(missing("ps2", dir.path()).len(), 1);
        let bios = dir.path().join("pcsx2/bios");
        std::fs::create_dir_all(&bios).unwrap();
        std::fs::write(bios.join("readme.txt"), b"x").unwrap();
        assert_eq!(missing("ps2", dir.path()).len(), 1);
        std::fs::write(bios.join("SCPH-70012.bin"), vec![0u8; 4 << 20]).unwrap();
        assert!(missing("ps2", dir.path()).is_empty());
    }

    #[test]
    fn dreamcast_files_go_under_dc() {
        assert_eq!(
            placement("dc", "dc_boot.bin"),
            PathBuf::from("dc/dc_boot.bin")
        );
        assert_eq!(
            placement("psx", "scph5501.bin"),
            PathBuf::from("scph5501.bin")
        );
    }

    #[test]
    fn coleco_and_cdi_bios_are_required_and_placed_for_their_cores() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            missing("colecovision", dir.path()),
            ["colecovision.rom or coleco.rom"]
        );
        std::fs::write(dir.path().join("coleco.rom"), b"x").unwrap();
        assert!(missing("colecovision", dir.path()).is_empty());
        assert_eq!(
            placement("philips-cd-i", "cdimono1.zip"),
            PathBuf::from("same_cdi/bios/cdimono1.zip")
        );
        assert_eq!(missing("philips-cd-i", dir.path()), ["cdimono1.zip"]);
        std::fs::create_dir_all(dir.path().join("same_cdi/bios")).unwrap();
        std::fs::write(dir.path().join("same_cdi/bios/cdimono1.zip"), b"x").unwrap();
        assert!(missing("philips-cd-i", dir.path()).is_empty());
    }

    #[test]
    fn the_atari_st_needs_tos_but_the_cpc_needs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(missing("atari-st", dir.path()), ["tos.img"]);
        std::fs::write(dir.path().join("TOS.IMG"), b"x").unwrap();
        assert!(missing("atari-st", dir.path()).is_empty());
        assert!(missing("acpc", dir.path()).is_empty());
    }

    #[test]
    fn the_neo_geo_cd_needs_a_bios_and_the_zoom_rom_in_neocd() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(missing("neo-geo-cd", dir.path()).len(), 2);
        assert_eq!(
            placement("neo-geo-cd", "neocd_z.rom"),
            PathBuf::from("neocd/neocd_z.rom")
        );
        std::fs::create_dir_all(dir.path().join("neocd")).unwrap();
        std::fs::write(dir.path().join("neocd/neocd_z.rom"), b"x").unwrap();
        assert_eq!(
            missing("neo-geo-cd", dir.path()),
            ["000-lo.lo or ng-lo.rom"]
        );
        std::fs::write(dir.path().join("neocd/000-lo.lo"), b"x").unwrap();
        assert!(missing("neo-geo-cd", dir.path()).is_empty());
        assert_eq!(missing("pc-fx", dir.path()), ["pcfx.rom"]);
    }

    #[test]
    fn the_cd32_and_cdtv_need_their_kickstarts_but_the_amiga_does_not() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            missing("amiga-cd32", dir.path()),
            ["kick40060.CD32", "kick40060.CD32.ext"]
        );
        assert_eq!(
            missing("commodore-cdtv", dir.path()),
            ["kick34005.A500", "kick34005.CDTV"]
        );
        assert!(missing("amiga", dir.path()).is_empty());
    }

    #[test]
    fn the_channel_f_needs_both_its_bios_halves() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            missing("fairchild-channel-f", dir.path()),
            ["sl31253.bin or sl90025.bin", "sl31254.bin"]
        );
        std::fs::write(dir.path().join("sl90025.bin"), b"x").unwrap();
        std::fs::write(dir.path().join("sl31254.bin"), b"x").unwrap();
        assert!(missing("fairchild-channel-f", dir.path()).is_empty());
        assert!(missing("pokemon-mini", dir.path()).is_empty());
    }

    #[test]
    fn naomi_and_atomiswave_bios_go_under_dc() {
        assert_eq!(
            placement("naomi", "naomi.zip"),
            PathBuf::from("dc/naomi.zip")
        );
        assert_eq!(
            placement("atomiswave", "awbios.zip"),
            PathBuf::from("dc/awbios.zip")
        );
    }

    #[test]
    fn arcade_bios_goes_where_finalburn_neo_looks() {
        for slug in ["arcade", "neogeoaes", "neogeomvs", "cps2"] {
            assert_eq!(
                placement(slug, "neogeo.zip"),
                PathBuf::from("fbneo/neogeo.zip")
            );
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(missing("neogeomvs", dir.path()), ["neogeo.zip"]);
        std::fs::create_dir(dir.path().join("fbneo")).unwrap();
        std::fs::write(dir.path().join("fbneo/neogeo.zip"), b"x").unwrap();
        assert!(missing("neogeomvs", dir.path()).is_empty());
    }

    #[tokio::test]
    async fn missing_bios_is_found_under_other_platforms() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .and(query_param("platform_id", "4"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .and(query_param_is_missing("platform_id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 1, "file_name": "BIOS_CD_U.BIN", "sha1_hash": null},
                {"id": 2, "file_name": "scph5501.bin", "sha1_hash": null}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/firmware/1/content/BIOS_CD_U.BIN"))
            .respond_with(ResponseTemplate::new(200).set_body_string("cd"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/firmware/2/content/scph5501.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ps"))
            .expect(0)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        let still_missing = ensure(&client, 4, "segacd", dir.path(), &AtomicBool::new(false))
            .await
            .unwrap();
        assert!(still_missing.is_empty());
        assert_eq!(
            std::fs::read(dir.path().join("BIOS_CD_U.BIN")).unwrap(),
            b"cd"
        );
    }

    #[tokio::test]
    async fn bios_the_server_lacks_is_reported() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        assert_eq!(
            ensure(&client, 9, "lynx", dir.path(), &AtomicBool::new(false))
                .await
                .unwrap(),
            ["lynxboot.img"]
        );
        assert!(
            ensure(&client, 9, "snes", dir.path(), &AtomicBool::new(false))
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_videopac_plus_plays_with_the_best_bios_there_is() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            missing("videopac-g7400", dir.path()),
            ["g7400.bin, jopac.bin, c52.bin or o2rom.bin"]
        );
        assert_eq!(choice("videopac-g7400", dir.path()), None);

        std::fs::write(dir.path().join("o2rom.bin"), b"x").unwrap();
        assert!(missing("videopac-g7400", dir.path()).is_empty());
        assert_eq!(
            choice("videopac-g7400", dir.path()),
            Some(("o2em_bios", "o2rom.bin"))
        );

        std::fs::write(dir.path().join("C52.BIN"), b"x").unwrap();
        assert_eq!(
            choice("videopac-g7400", dir.path()),
            Some(("o2em_bios", "c52.bin"))
        );
        std::fs::write(dir.path().join("g7400.bin"), b"x").unwrap();
        assert_eq!(
            choice("videopac-g7400", dir.path()),
            Some(("o2em_bios", "g7400.bin"))
        );
        // An Odyssey 2 keeps the BIOS O2EM starts with, whatever else is in the folder.
        assert_eq!(choice("odyssey-2", dir.path()), None);
        assert_eq!(choice("snes", dir.path()), None);
    }

    #[test]
    fn missing_reports_unmet_groups_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            missing("psx", dir.path()),
            ["scph5500.bin, scph5501.bin or scph5502.bin"]
        );
        std::fs::write(dir.path().join("SCPH5501.BIN"), b"x").unwrap();
        assert!(missing("psx", dir.path()).is_empty());
        std::fs::write(dir.path().join("grom.bin"), b"x").unwrap();
        assert_eq!(missing("intellivision", dir.path()), ["exec.bin"]);
        assert!(missing("snes", dir.path()).is_empty());
    }

    #[tokio::test]
    async fn fetch_downloads_platform_firmware_into_place() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .and(query_param("platform_id", "8"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 5, "file_name": "dc_boot.bin", "file_path": "bios/dc", "file_size_bytes": 3, "sha1_hash": null}])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/firmware/5/content/dc_boot.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_string("bio"))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        let n = fetch_firmware(&client, 8, "dc", dir.path(), &AtomicBool::new(false))
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            std::fs::read(dir.path().join("dc/dc_boot.bin")).unwrap(),
            b"bio"
        );
    }

    fn read_only(file: &Path) -> bool {
        std::fs::metadata(file).unwrap().permissions().readonly()
    }

    #[test]
    fn dos_firmware_goes_in_dosbox_pures_own_folder() {
        assert_eq!(
            placement("dos", "Windows 98 SE.vhd"),
            Path::new("dosbox_pure/Windows 98 SE.vhd")
        );
        assert_eq!(placement("psx", "scph5501.bin"), Path::new("scph5501.bin"));
    }

    #[test]
    fn what_only_dosbox_pure_reads_moves_to_its_folder_without_a_server() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path();
        for name in [
            "Windows 98 SE.vhd",
            "Font.SF2",
            "mt32_control.rom",
            "tos.img",
            "scph5501.bin",
        ] {
            std::fs::write(top.join(name), name).unwrap();
        }
        std::fs::create_dir_all(top.join("dosbox_pure")).unwrap();
        std::fs::write(top.join("dosbox_pure/Font.SF2"), "kept").unwrap();
        assert_eq!(adopt_dosbox_files(top), 2);
        assert!(top.join("dosbox_pure/Windows 98 SE.vhd").is_file());
        assert!(top.join("dosbox_pure/mt32_control.rom").is_file());
        assert_eq!(
            std::fs::read(top.join("dosbox_pure/Font.SF2")).unwrap(),
            b"kept"
        );
        // Atari ST's TOS and a PlayStation BIOS are other consoles' files.
        assert!(top.join("tos.img").is_file() && top.join("scph5501.bin").is_file());
        assert_eq!(adopt_dosbox_files(top), 0);
    }

    #[tokio::test]
    async fn dos_firmware_already_here_is_moved_and_kept_and_only_what_is_missing_comes_down() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .and(query_param("platform_id", "4"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 1, "file_name": "Windows 98 SE.vhd", "file_path": "bios/dos", "file_size_bytes": 3, "sha1_hash": "0000"},
                {"id": 2, "file_name": "Mine.vhd", "file_path": "bios/dos", "file_size_bytes": 3, "sha1_hash": "0000"},
                {"id": 3, "file_name": "font.sf2", "file_path": "bios/dos", "file_size_bytes": 3, "sha1_hash": null}])))
            .mount(&server)
            .await;
        for (id, name, times) in [
            (1, "Windows%2098%20SE.vhd", 0),
            (2, "Mine.vhd", 0),
            (3, "font.sf2", 1),
        ] {
            Mock::given(method("GET"))
                .and(path(format!("/api/firmware/{id}/content/{name}")))
                .respond_with(ResponseTemplate::new(200).set_body_string("new"))
                .expect(times)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path();
        std::fs::write(top.join("Windows 98 SE.vhd"), "from before").unwrap();
        std::fs::create_dir_all(top.join("dosbox_pure")).unwrap();
        std::fs::write(top.join("dosbox_pure/Mine.vhd"), "changed here").unwrap();
        let client = Client::new(base_of(&server, "/"));
        let fetched = fetch_firmware(&client, 4, "dos", top, &AtomicBool::new(false))
            .await
            .unwrap();
        assert_eq!(fetched, 1);
        let folder = top.join("dosbox_pure");
        assert!(!top.join("Windows 98 SE.vhd").exists());
        assert_eq!(
            std::fs::read(folder.join("Windows 98 SE.vhd")).unwrap(),
            b"from before"
        );
        assert_eq!(
            std::fs::read(folder.join("Mine.vhd")).unwrap(),
            b"changed here"
        );
        assert_eq!(std::fs::read(folder.join("font.sf2")).unwrap(), b"new");
        for name in ["Windows 98 SE.vhd", "Mine.vhd", "font.sf2"] {
            assert!(read_only(&folder.join(name)), "{name}");
        }
    }
}
