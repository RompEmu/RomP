use crate::cores::{all_cores, CoreInfo};

pub struct Notice {
    pub name: &'static str,
    pub license: &'static str,
    pub url: &'static str,
}

const fn notice(name: &'static str, license: &'static str, url: &'static str) -> Notice {
    Notice { name, license, url }
}

const ROMP: Notice = notice(
    "RomP",
    "GPL-3.0 or later",
    "https://github.com/RompEmu/RomP/blob/main/LICENSE",
);
const SLINT: Notice = notice(
    "Slint",
    "GPL-3.0",
    "https://github.com/slint-ui/slint/blob/master/LICENSES/GPL-3.0-only.txt",
);
const XEMU: Notice = notice(
    "xemu",
    "GPL-2.0",
    "https://github.com/xemu-project/xemu/blob/master/LICENSE",
);
const RPCS3: Notice = notice(
    "RPCS3",
    "GPL-2.0",
    "https://github.com/RPCS3/rpcs3/blob/master/LICENSE",
);
const RCHEEVOS: Notice = notice(
    "rcheevos",
    "MIT",
    "https://github.com/RetroAchievements/rcheevos/blob/develop/LICENSE",
);
const SDL: Notice = notice(
    "SDL",
    "zlib",
    "https://github.com/libsdl-org/SDL/blob/main/LICENSE.txt",
);
const INTER: Notice = notice(
    "Inter",
    "SIL Open Font License 1.1",
    "https://github.com/rsms/inter/blob/master/LICENSE.txt",
);
const PLEX_ARABIC: Notice = notice(
    "IBM Plex Sans Arabic",
    "SIL Open Font License 1.1",
    "https://github.com/IBM/plex/blob/master/LICENSE.txt",
);
const MOLTENVK: Notice = notice(
    "MoltenVK",
    "Apache-2.0",
    "https://github.com/KhronosGroup/MoltenVK/blob/main/LICENSE",
);

static CORE_LICENSES: &[(&str, &str, &str)] = &[
    (
        "armsx2",
        "GPL-3.0",
        "https://github.com/RompEmu/ARMSX2/blob/romp/COPYING.GPLv3",
    ),
    (
        "pcsx2",
        "GPL-3.0",
        "https://github.com/libretro/ps2/blob/master/COPYING.GPLv3",
    ),
    (
        "play",
        "BSD",
        "https://github.com/jpd002/Play-/blob/master/License.txt",
    ),
    (
        "snes9x",
        "Non-commercial",
        "https://github.com/libretro/snes9x/blob/master/LICENSE",
    ),
    (
        "nestopia",
        "GPL-2.0",
        "https://github.com/libretro/nestopia/blob/master/COPYING",
    ),
    (
        "genesis_plus_gx",
        "Non-commercial",
        "https://github.com/libretro/Genesis-Plus-GX/blob/master/LICENSE.txt",
    ),
    (
        "mgba",
        "MPL-2.0",
        "https://github.com/libretro/mgba/blob/master/LICENSE",
    ),
    (
        "flycast",
        "GPL-2.0",
        "https://github.com/flyinghead/flycast/blob/master/LICENSE",
    ),
    (
        "mupen64plus_next",
        "GPL-2.0",
        "https://github.com/libretro/mupen64plus-libretro-nx/blob/develop/LICENSE",
    ),
    (
        "mednafen_pce_fast",
        "GPL-2.0",
        "https://github.com/libretro/beetle-pce-fast-libretro/blob/master/COPYING",
    ),
    (
        "mednafen_pce",
        "GPL-2.0",
        "https://github.com/libretro/beetle-pce-libretro/blob/master/COPYING",
    ),
    (
        "mednafen_supergrafx",
        "GPL-2.0",
        "https://github.com/libretro/beetle-supergrafx-libretro/blob/master/COPYING",
    ),
    (
        "mednafen_psx_hw",
        "GPL-2.0",
        "https://github.com/libretro/beetle-psx-libretro/blob/master/COPYING",
    ),
    (
        "swanstation",
        "GPL-3.0",
        "https://github.com/libretro/swanstation/blob/main/LICENSE",
    ),
    (
        "mednafen_saturn",
        "GPL-2.0",
        "https://github.com/libretro/beetle-saturn-libretro/blob/master/COPYING",
    ),
    (
        "stella",
        "GPL-2.0",
        "https://github.com/stella-emu/stella/blob/master/License.txt",
    ),
    (
        "a5200",
        "GPL-2.0",
        "https://github.com/libretro/a5200/blob/master/License.txt",
    ),
    (
        "prosystem",
        "GPL-2.0",
        "https://github.com/libretro/prosystem-libretro/blob/master/License.txt",
    ),
    (
        "atari800",
        "GPL-2.0",
        "https://github.com/libretro/libretro-atari800/blob/master/atari800/COPYING",
    ),
    (
        "mednafen_ngp",
        "GPL-2.0",
        "https://github.com/libretro/beetle-ngp-libretro/blob/master/COPYING",
    ),
    (
        "picodrive",
        "Non-commercial",
        "https://github.com/libretro/picodrive/blob/master/COPYING",
    ),
    (
        "virtualjaguar",
        "GPL-3.0",
        "https://github.com/libretro/virtualjaguar-libretro/blob/master/LICENSE",
    ),
    (
        "mednafen_wswan",
        "GPL-2.0",
        "https://github.com/libretro/beetle-wswan-libretro/blob/master/COPYING",
    ),
    (
        "mednafen_vb",
        "GPL-2.0",
        "https://github.com/libretro/beetle-vb-libretro/blob/master/COPYING",
    ),
    (
        "vecx",
        "GPL-3.0",
        "https://github.com/libretro/libretro-vecx/blob/master/LICENSE.md",
    ),
    (
        "vice_x64sc",
        "GPL-2.0",
        "https://github.com/libretro/vice-libretro/blob/master/COPYING",
    ),
    (
        "vice_xvic",
        "GPL-2.0",
        "https://github.com/libretro/vice-libretro/blob/master/COPYING",
    ),
    (
        "vice_xplus4",
        "GPL-2.0",
        "https://github.com/libretro/vice-libretro/blob/master/COPYING",
    ),
    (
        "vice_x128",
        "GPL-2.0",
        "https://github.com/libretro/vice-libretro/blob/master/COPYING",
    ),
    (
        "hatari",
        "GPL-2.0",
        "https://github.com/libretro/hatari/blob/main/gpl.txt",
    ),
    (
        "cap32",
        "GPL-2.0",
        "https://github.com/libretro/libretro-cap32/blob/master/cap32/COPYING.txt",
    ),
    (
        "mednafen_pcfx",
        "GPL-2.0",
        "https://github.com/libretro/beetle-pcfx-libretro/blob/master/COPYING",
    ),
    (
        "neocd",
        "LGPL-3.0",
        "https://github.com/libretro/neocd_libretro/blob/master/LICENSE.md",
    ),
    (
        "pokemini",
        "GPL-3.0",
        "https://github.com/libretro/PokeMini/blob/master/LICENSE",
    ),
    (
        "gw",
        "Zlib",
        "https://github.com/libretro/gw-libretro/blob/master/LICENSE",
    ),
    (
        "potator",
        "Unlicense",
        "https://github.com/libretro/potator/blob/master/LICENSE",
    ),
    (
        "sameduck",
        "MIT",
        "https://github.com/libretro/sameduck/blob/SameDuck-libretro/LICENSE",
    ),
    (
        "freechaf",
        "GPL-3.0",
        "https://github.com/libretro/FreeChaF/blob/master/LICENSE",
    ),
    (
        "fake08",
        "MIT",
        "https://github.com/RompEmu/fake-08/blob/romp/LICENSE.MD",
    ),
    (
        "tic80",
        "MIT",
        "https://github.com/nesbox/TIC-80/blob/main/LICENSE",
    ),
    (
        "fuse",
        "GPL-3.0",
        "https://github.com/libretro/fuse-libretro/blob/master/LICENSE",
    ),
    (
        "puae",
        "GPL-2.0",
        "https://github.com/libretro/libretro-uae/blob/master/COPYING",
    ),
    (
        "mednafen_lynx",
        "GPL-2.0 and zlib",
        "https://github.com/libretro/beetle-lynx-libretro/blob/master/COPYING",
    ),
    (
        "freeintv",
        "GPL-2.0 or later",
        "https://github.com/libretro/FreeIntv/blob/master/LICENSE",
    ),
    (
        "o2em",
        "Artistic License",
        "https://github.com/libretro/libretro-o2em/blob/master/COPYING",
    ),
    (
        "ppsspp",
        "GPL-2.0 or later",
        "https://github.com/hrydgard/ppsspp/blob/master/LICENSE.TXT",
    ),
    (
        "opera",
        "LGPL, parts non-commercial",
        "https://github.com/libretro/opera-libretro",
    ),
    (
        "scummvm",
        "GPL-3.0",
        "https://github.com/scummvm/scummvm/blob/master/COPYING",
    ),
    (
        "dosbox_pure",
        "GPL-2.0",
        "https://github.com/schellingb/dosbox-pure/blob/main/LICENSE",
    ),
    (
        "melondsds",
        "GPL-3.0",
        "https://github.com/JesseTG/melonds-ds/blob/main/LICENSE",
    ),
    (
        "azahar",
        "GPL-2.0",
        "https://github.com/azahar-emu/azahar/blob/master/license.txt",
    ),
    (
        "vita3k",
        "GPL-2.0",
        "https://github.com/Vita3K/Vita3K/blob/master/COPYING.txt",
    ),
    (
        "cemu",
        "MPL-2.0",
        "https://github.com/WizzardSK/cemu-libretro/blob/HEAD/LICENSE.txt",
    ),
    (
        "dolphin",
        "GPL-2.0 or later",
        "https://github.com/libretro/dolphin/blob/master/COPYING",
    ),
    (
        "bluemsx",
        "Mixed: BSD, GPL and freeware",
        "https://github.com/libretro/blueMSX-libretro/blob/master/license.txt",
    ),
    (
        "gearcoleco",
        "GPL-3.0",
        "https://github.com/drhelius/Gearcoleco/blob/main/LICENSE",
    ),
    (
        "same_cdi",
        "GPL-2.0 or later",
        "https://github.com/libretro/same_cdi/blob/master/COPYING",
    ),
    (
        "fbneo",
        "Non-commercial",
        "https://github.com/libretro/FBNeo/blob/master/LICENSE.md",
    ),
];

fn core_notice(core: &CoreInfo) -> Option<Notice> {
    CORE_LICENSES
        .iter()
        .find(|(id, _, _)| *id == core.id)
        .map(|(_, license, url)| notice(core.name, license, url))
}

/// Romp, then every emulator this computer can download, then the libraries it ships with.
pub fn notices() -> Vec<Notice> {
    let mut notices = vec![ROMP];
    let mut cores: Vec<&CoreInfo> = all_cores().collect();
    cores.sort_by_key(|c| c.name.to_lowercase());
    cores.dedup_by_key(|c| c.id);
    notices.extend(cores.into_iter().filter_map(core_notice));
    if crate::rpcs3::available() {
        notices.push(RPCS3);
    }
    if crate::xemu::available() {
        notices.push(XEMU);
    }
    if cfg!(target_os = "macos") {
        notices.push(MOLTENVK);
        notices.push(notice(
            "libusb",
            "LGPL-2.1 or later",
            "https://github.com/libusb/libusb/blob/master/COPYING",
        ));
    }
    notices.push(PLEX_ARABIC);
    notices.push(INTER);
    notices.push(RCHEEVOS);
    notices.push(SDL);
    notices.push(SLINT);
    for credit in include_str!("../ui/controllers/credits.tsv")
        .lines()
        .skip(1)
    {
        let mut fields = credit.split('\t');
        if let (Some(name), Some(attribution), Some(source)) =
            (fields.next(), fields.next(), fields.next())
        {
            notices.push(notice(name, attribution, source));
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_emulator_romp_downloads_has_its_license() {
        for core in all_cores() {
            assert!(
                core_notice(core).is_some(),
                "{} has no license entry",
                core.id
            );
        }
        let names: Vec<_> = notices().iter().map(|n| n.name).collect();
        assert_eq!(names[0], "RomP");
        assert!(names.contains(&"Slint"));
        assert!(names.contains(&"SDL"));
        assert!(names.contains(&"Inter"));
        assert!(names.contains(&"IBM Plex Sans Arabic"));
        assert!(notices().iter().all(|n| n.url.starts_with("https://")));
    }
}
