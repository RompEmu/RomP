use crate::gettext_noop;
use crate::input::{A, B, DOWN, L, L2, L3, LEFT, R, R2, R3, RIGHT, SELECT, START, UP, X, Y};
use crate::mapping::BUTTONS;

/// NES, Famicom, Game Boy and their kin share one pad shape, so they share one list.
const NES_PAD: [(u32, &str); 8] = [
    (UP, gettext_noop!("Up")),
    (DOWN, gettext_noop!("Down")),
    (LEFT, gettext_noop!("Left")),
    (RIGHT, gettext_noop!("Right")),
    (A, "A"),
    (B, "B"),
    (SELECT, gettext_noop!("Select")),
    (START, gettext_noop!("Start")),
];

/// The buttons a console's controller has, under the names the console gives them, so
/// the controls page does not offer buttons the console cannot read. A controller that
/// came in versions lists the most buttons any version has.
pub fn buttons(console: &str) -> Vec<(u32, &'static str)> {
    let dpad = [
        (UP, gettext_noop!("Up")),
        (DOWN, gettext_noop!("Down")),
        (LEFT, gettext_noop!("Left")),
        (RIGHT, gettext_noop!("Right")),
    ];
    let mut list = dpad.to_vec();
    match console {
        "nes" | "famicom" | "gb" | "gbc" | "sgb" => return NES_PAD.to_vec(),
        // Nestopia reads these from L and R on a Disk System game
        // (poll_fds_buttons in its libretro.cpp); R moves on to the next disk.
        "fds" => {
            let mut fds = NES_PAD.to_vec();
            fds.extend([
                (L, gettext_noop!("Disk side")),
                (R, gettext_noop!("Eject disk")),
            ]);
            return fds;
        }
        "gba" => {
            list.extend([(A, "A"), (B, "B"), (L, "L"), (R, "R")]);
            list.extend([
                (SELECT, gettext_noop!("Select")),
                (START, gettext_noop!("Start")),
            ]);
        }
        "snes" | "sfam" => {
            list.extend([(A, "A"), (B, "B"), (X, "X"), (Y, "Y"), (L, "L"), (R, "R")]);
            list.extend([
                (SELECT, gettext_noop!("Select")),
                (START, gettext_noop!("Start")),
            ]);
        }
        "genesis" | "segacd" | "sega32" => {
            list.extend([(Y, "A"), (B, "B"), (A, "C"), (L, "X"), (X, "Y"), (R, "Z")]);
            list.extend([
                (SELECT, gettext_noop!("Mode")),
                (START, gettext_noop!("Start")),
            ]);
        }
        "sms" | "gamegear" | "sg1000" => {
            list.extend([(B, "1"), (A, "2"), (START, gettext_noop!("Start"))]);
        }
        // RPCS3 binds the same sixteen buttons by the PlayStation names, so the PS3 shares the PS1 list.
        "psx" | "ps3" => {
            list.extend([
                (B, gettext_noop!("Cross")),
                (A, gettext_noop!("Circle")),
                (Y, gettext_noop!("Square")),
                (X, gettext_noop!("Triangle")),
                (L, "L1"),
                (R, "R1"),
                (L2, "L2"),
                (R2, "R2"),
                (L3, "L3"),
                (R3, "R3"),
            ]);
            list.extend([
                (SELECT, gettext_noop!("Select")),
                (START, gettext_noop!("Start")),
            ]);
        }
        // xemu swaps A/B and X/Y against the libretro names (see PAD_BUTTONS in xemu.rs).
        "xbox" => {
            list.extend([
                (B, "A"),
                (A, "B"),
                (Y, "X"),
                (X, "Y"),
                (L, gettext_noop!("White")),
                (R, gettext_noop!("Black")),
                (L2, gettext_noop!("Left trigger")),
                (R2, gettext_noop!("Right trigger")),
                (L3, gettext_noop!("Left stick")),
                (R3, gettext_noop!("Right stick")),
            ]);
            list.extend([
                (SELECT, gettext_noop!("Back")),
                (START, gettext_noop!("Start")),
            ]);
        }
        "wii" => {
            list.extend([(A, "A"), (B, "B"), (X, "X"), (Y, "Y"), (L, "L"), (R, "R")]);
            list.extend([
                (START, gettext_noop!("Start")),
                (SELECT, gettext_noop!("Select")),
            ]);
        }
        // Beetle Saturn, 3D Control Pad.
        "saturn" => list.extend([
            (B, "A"),
            (A, "B"),
            (R, "C"),
            (Y, "X"),
            (X, "Y"),
            (L, "Z"),
            (L2, "L"),
            (R2, "R"),
            (SELECT, gettext_noop!("Mode switch")),
            (START, gettext_noop!("Start")),
        ]),
        // Flycast’s extended Dreamcast pad adds C, D and Z to the standard pad.
        "dc" => list.extend([
            (B, "A"),
            (A, "B"),
            (L, "C"),
            (SELECT, "D"),
            (Y, "X"),
            (X, "Y"),
            (R, "Z"),
            (L2, gettext_noop!("Left trigger")),
            (R2, gettext_noop!("Right trigger")),
            (START, gettext_noop!("Start")),
        ]),
        // FAKE-08 exposes pause alongside the two cartridge action buttons.
        "pico" => list.extend([(B, "O"), (A, "X"), (START, gettext_noop!("Pause"))]),
        // Mupen64Plus-Next multiplexes the four face buttons while R2 is held.
        "n64" => list.extend([
            (B, gettext_noop!("A / C down")),
            (Y, gettext_noop!("B / C left")),
            (A, gettext_noop!("C right")),
            (X, gettext_noop!("C up")),
            (L, "L"),
            (R, "R"),
            (L2, "Z"),
            (R2, gettext_noop!("Hold for C buttons")),
            (START, gettext_noop!("Start")),
        ]),
        _ => return BUTTONS.to_vec(),
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_button_is_a_known_button_once() {
        for slug in [
            "nes", "famicom", "fds", "gb", "gbc", "gba", "snes", "sfam", "genesis", "sms",
            "gamegear", "sg1000", "psx", "ps3", "xbox", "wii",
        ] {
            let list = buttons(slug);
            let mut seen = Vec::new();
            for (id, _) in &list {
                assert!(BUTTONS.iter().any(|(b, _)| b == id), "{slug}");
                assert!(!seen.contains(id), "{slug} repeats a button");
                seen.push(*id);
            }
            for must in [UP, DOWN, LEFT, RIGHT, START] {
                assert!(seen.contains(&must), "{slug} lacks a required button");
            }
        }
    }

    #[test]
    fn genesis_names_its_buttons_the_way_the_console_does() {
        let list = buttons("genesis");
        for want in [(Y, "A"), (B, "B"), (A, "C"), (L, "X"), (X, "Y"), (R, "Z")] {
            assert!(list.contains(&want), "{want:?}");
        }
    }

    #[test]
    fn the_xbox_names_its_buttons_the_way_the_console_does() {
        let list = buttons("xbox");
        for want in [
            (B, "A"),
            (A, "B"),
            (Y, "X"),
            (X, "Y"),
            (L, "White"),
            (R, "Black"),
            (L2, "Left trigger"),
            (R2, "Right trigger"),
            (L3, "Left stick"),
            (R3, "Right stick"),
            (SELECT, "Back"),
        ] {
            assert!(list.contains(&want), "{want:?}");
        }
    }

    #[test]
    fn the_ps3_pad_is_named_like_the_playstation_one() {
        assert_eq!(buttons("ps3"), buttons("psx"));
    }

    #[test]
    fn a_console_shows_the_most_buttons_of_its_versions() {
        let psx = buttons("psx");
        assert!(psx.iter().any(|(b, _)| *b == L3));
        assert!(psx.iter().any(|(b, _)| *b == R3));
        let snes = buttons("snes");
        assert!(snes.iter().any(|(b, _)| *b == X));
        assert!(snes.iter().any(|(b, _)| *b == Y));
        assert!(!snes.iter().any(|(b, _)| *b == L3));
    }

    #[test]
    fn the_disk_system_shows_its_disk_buttons() {
        let fds = buttons("fds");
        assert!(fds.contains(&(L, "Disk side")));
        assert!(fds.contains(&(R, "Eject disk")));
        assert!(NES_PAD.iter().all(|b| fds.contains(b)));
        assert!(!buttons("nes").iter().any(|(b, _)| *b == L || *b == R));
    }

    #[test]
    fn a_console_without_an_entry_lists_every_button() {
        assert_eq!(buttons("atari7800").len(), BUTTONS.len());
        assert_eq!(buttons("not-a-console").len(), BUTTONS.len());
    }
}
