//! Digital targets in RomP's remapper. IDs are the emulator inputs, not positions
//! on the player’s physical pad. See the [libretro controller tables](https://docs.libretro.com/library/)
//! and the named cores’ input descriptors for assignments. Sticks and touch travel separately.

use crate::gettext_noop;
use crate::input::{A, B, DOWN, L, L2, L3, LEFT, R, R2, R3, RIGHT, SELECT, START, UP, X, Y};
use crate::mapping::BUTTONS;

/// Two face buttons, Start and Select, shared by several consoles and handhelds.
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
        "nes" | "famicom" | "gb" | "gbc" | "sgb" | "supervision" | "mega-duck-slash-cougar-boy" => {
            return NES_PAD.to_vec()
        }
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
        // DualShock layouts, including the extended Vita TV buttons exposed by Vita3K.
        "psx" | "ps2" | "ps3" | "psvita" => {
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
        // Dolphin's Classic Controller Pro has both pairs of shoulder buttons and Home.
        "wii" => list.extend([
            (A, "A"),
            (B, "B"),
            (X, "X"),
            (Y, "Y"),
            (L, "L"),
            (R, "R"),
            (L2, "ZL"),
            (R2, "ZR"),
            (START, "+"),
            (SELECT, "−"),
            (R3, gettext_noop!("Home")),
        ]),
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
        "psp" => list.extend([
            (B, gettext_noop!("Cross")),
            (A, gettext_noop!("Circle")),
            (Y, gettext_noop!("Square")),
            (X, gettext_noop!("Triangle")),
            (L, "L"),
            (R, "R"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start")),
        ]),
        "nds" => list.extend([
            (A, "A"),
            (B, "B"),
            (X, "X"),
            (Y, "Y"),
            (L, "L"),
            (R, "R"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start")),
            (L2, gettext_noop!("Microphone")),
            (R2, gettext_noop!("Next screen layout")),
            (L3, gettext_noop!("Close lid")),
            (R3, gettext_noop!("Touch screen")),
        ]),
        "3ds" | "new-nintendo-3ds" => list.extend([
            (A, "A"),
            (B, "B"),
            (X, "X"),
            (Y, "Y"),
            (L, "L"),
            (R, "R"),
            (L2, "ZL"),
            (R2, "ZR"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start")),
            (L3, gettext_noop!("Home / swap screens")),
            (R3, gettext_noop!("Touch screen")),
        ]),
        "ngc" => list.extend([
            (A, "A"),
            (B, "B"),
            (X, "X"),
            (Y, "Y"),
            (R, "Z"),
            (L2, "L"),
            (R2, "R"),
            (L3, gettext_noop!("L soft press")),
            (R3, gettext_noop!("R soft press")),
            (START, gettext_noop!("Start")),
        ]),
        "virtualboy" => {
            return vec![
                (UP, gettext_noop!("Left pad up")),
                (DOWN, gettext_noop!("Left pad down")),
                (LEFT, gettext_noop!("Left pad left")),
                (RIGHT, gettext_noop!("Left pad right")),
                (L2, gettext_noop!("Right pad up")),
                (L3, gettext_noop!("Right pad down")),
                (R2, gettext_noop!("Right pad left")),
                (R3, gettext_noop!("Right pad right")),
                (A, "A"),
                (B, "B"),
                (L, "L"),
                (R, "R"),
                (SELECT, gettext_noop!("Select")),
                (START, gettext_noop!("Start")),
            ]
        }
        "pokemon-mini" => list.extend([
            (A, "A"),
            (B, "B"),
            (R, "C"),
            (L, gettext_noop!("Shake")),
            (SELECT, gettext_noop!("Power")),
        ]),
        "wonderswan" | "wonderswan-color" => {
            return vec![
                (UP, "X1"),
                (RIGHT, "X2"),
                (DOWN, "X3"),
                (LEFT, "X4"),
                (R2, "Y1"),
                (R, "Y2"),
                (L2, "Y3"),
                (L, "Y4"),
                (A, "A"),
                (B, "B"),
                (START, gettext_noop!("Start")),
                (SELECT, gettext_noop!("Rotate screen and controls")),
            ]
        }
        "neo-geo-pocket" | "neo-geo-pocket-color" => {
            list.extend([(B, "A"), (A, "B"), (START, gettext_noop!("Option"))]);
        }
        "neo-geo-cd" => list.extend([
            (B, "A"),
            (A, "B"),
            (Y, "C"),
            (X, "D"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start")),
        ]),
        "tg16" | "turbografx-cd" | "supergrafx" => list.extend([
            (A, "I"),
            (B, "II"),
            (Y, "III"),
            (X, "IV"),
            (L, "V"),
            (R, "VI"),
            (L2, gettext_noop!("Mode switch")),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Run")),
        ]),
        "pc-fx" => list.extend([
            (A, "I"),
            (B, "II"),
            (X, "III"),
            (Y, "IV"),
            (L, "V"),
            (R, "VI"),
            (L2, gettext_noop!("Mode 1")),
            (R2, gettext_noop!("Mode 2")),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Run")),
        ]),
        "3do" => list.extend([
            (Y, "A"),
            (B, "B"),
            (A, "C"),
            (L, "L"),
            (R, "R"),
            (SELECT, gettext_noop!("X (Stop)")),
            (START, gettext_noop!("P (Play / Pause)")),
        ]),
        "vectrex" => list.extend([(A, "1"), (B, "2"), (X, "3"), (Y, "4")]),
        "lynx" => list.extend([
            (A, "A"),
            (B, "B"),
            (L, gettext_noop!("Option 1")),
            (R, gettext_noop!("Option 2")),
            (START, gettext_noop!("Pause")),
        ]),
        // Stella exposes the Booster Grip and the console switches.
        "atari2600" => list.extend([
            (B, gettext_noop!("Fire")),
            (A, gettext_noop!("Trigger")),
            (Y, gettext_noop!("Booster")),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Reset")),
            (L, gettext_noop!("Left difficulty A")),
            (L2, gettext_noop!("Left difficulty B")),
            (R, gettext_noop!("Right difficulty A")),
            (R2, gettext_noop!("Right difficulty B")),
            (L3, gettext_noop!("Color")),
            (R3, gettext_noop!("Black and white")),
        ]),
        "atari7800" => list.extend([
            (B, "1"),
            (A, "2"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Pause")),
            (X, gettext_noop!("Reset")),
            (L, gettext_noop!("Left difficulty")),
            (R, gettext_noop!("Right difficulty")),
        ]),
        "atari5200" => list.extend([
            (A, gettext_noop!("Fire 1")),
            (B, gettext_noop!("Fire 2")),
            (X, gettext_noop!("Keypad #")),
            (Y, gettext_noop!("Keypad *")),
            (R, gettext_noop!("Keypad 0")),
            (R2, gettext_noop!("Keypad 1")),
            (L2, gettext_noop!("Keypad 3")),
            (R3, gettext_noop!("Keypad 5")),
            (L3, gettext_noop!("Keypad 7")),
            (L, gettext_noop!("Keypad 9 / on-screen keypad")),
            (SELECT, gettext_noop!("Pause")),
            (START, gettext_noop!("Start")),
        ]),
        "jaguar" | "atari-jaguar-cd" => list.extend([
            (A, "A"),
            (B, "B"),
            (Y, "C"),
            (X, gettext_noop!("X (Pro) / keypad 0")),
            (L2, gettext_noop!("Y (Pro) / keypad 3")),
            (R2, gettext_noop!("Z (Pro) / keypad 4")),
            (L, gettext_noop!("L (Pro) / keypad 1")),
            (R, gettext_noop!("R (Pro) / keypad 2")),
            (L3, gettext_noop!("Keypad 5")),
            (R3, gettext_noop!("Keypad 6")),
            (SELECT, gettext_noop!("Pause")),
            (START, gettext_noop!("Option")),
        ]),
        "tic-80" => list.extend([(B, "A"), (A, "B"), (Y, "X"), (X, "Y")]),
        // Each GW simulation assigns its own actions and has its own controller overlay.
        "g-and-w" => list.extend([
            (A, "A"),
            (B, "B"),
            (X, "X"),
            (Y, "Y"),
            (L, "L1"),
            (R, "R1"),
            (L2, "L2"),
            (R2, "R2"),
            (L3, "L3"),
            (R3, "R3"),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start / show game controls")),
        ]),
        "fairchild-channel-f" => {
            return vec![
                (UP, gettext_noop!("Forward")),
                (DOWN, gettext_noop!("Back")),
                (LEFT, gettext_noop!("Left")),
                (RIGHT, gettext_noop!("Right")),
                (B, gettext_noop!("Push")),
                (X, gettext_noop!("Pull")),
                (Y, gettext_noop!("Rotate left")),
                (A, gettext_noop!("Rotate right")),
                (SELECT, gettext_noop!("Swap controllers")),
                (START, gettext_noop!("Switch console / controller")),
            ]
        }
        // Gearcoleco assigns 0, 9 and the Super Action Controller’s other two colors to analog axes.
        "colecovision" => list.extend([
            (B, gettext_noop!("Yellow (left)")),
            (A, gettext_noop!("Red (right)")),
            (Y, gettext_noop!("Keypad 1")),
            (X, gettext_noop!("Keypad 2")),
            (L, gettext_noop!("Keypad 3")),
            (R, gettext_noop!("Keypad 4")),
            (L2, gettext_noop!("Keypad 5")),
            (R2, gettext_noop!("Keypad 6")),
            (L3, gettext_noop!("Keypad 7")),
            (R3, gettext_noop!("Keypad 8")),
            (START, gettext_noop!("Keypad *")),
            (SELECT, gettext_noop!("Keypad #")),
        ]),
        "intellivision" => list.extend([
            (A, gettext_noop!("Right action")),
            (B, gettext_noop!("Left action")),
            (Y, gettext_noop!("Top action")),
            (X, gettext_noop!("Last keypad key")),
            (L, gettext_noop!("Open keypad (left)")),
            (R, gettext_noop!("Open keypad (right)")),
            (L2, gettext_noop!("Keypad clear")),
            (R2, gettext_noop!("Keypad enter")),
            (L3, gettext_noop!("Keypad 0")),
            (R3, gettext_noop!("Keypad 5")),
            (START, gettext_noop!("Pause")),
            (SELECT, gettext_noop!("Swap controllers")),
        ]),
        "odyssey-2" | "videopac-g7400" => list.extend([
            (B, gettext_noop!("Action")),
            (SELECT, gettext_noop!("Show keyboard")),
            (Y, gettext_noop!("Move keyboard")),
        ]),
        "c64" | "c128" | "c16" | "c-plus-4" | "vic-20" => list.extend([
            (B, gettext_noop!("Fire 1")),
            (A, gettext_noop!("Fire 2")),
            (X, gettext_noop!("Space")),
            (L2, gettext_noop!("Run / Stop")),
            (R2, gettext_noop!("Return")),
            (SELECT, gettext_noop!("Virtual keyboard")),
        ]),
        // PUAE’s seven-button CD32 pad can also be used on an Amiga.
        "amiga" | "amiga-cd32" | "commodore-cdtv" => list.extend([
            (B, gettext_noop!("Red / fire")),
            (A, gettext_noop!("Blue / second fire")),
            (Y, gettext_noop!("Green")),
            (X, gettext_noop!("Yellow")),
            (L, gettext_noop!("Rewind")),
            (R, gettext_noop!("Fast forward")),
            (START, gettext_noop!("Play / Pause")),
            (SELECT, gettext_noop!("Virtual keyboard")),
            (L2, gettext_noop!("Left mouse button")),
            (R2, gettext_noop!("Right mouse button")),
        ]),
        "atari800" | "atari8bit" | "atari-xegs" => list.extend([
            (B, gettext_noop!("Fire 1")),
            (A, gettext_noop!("Fire 2")),
            (Y, gettext_noop!("Space / fire 3")),
            (X, gettext_noop!("Return")),
            (SELECT, gettext_noop!("Select")),
            (START, gettext_noop!("Start")),
            (L, gettext_noop!("Option")),
            (L2, gettext_noop!("Escape")),
            (R2, gettext_noop!("Help")),
            (L3, gettext_noop!("Virtual keyboard")),
        ]),
        "zxs" => list.extend([
            (A, gettext_noop!("Fire")),
            (X, gettext_noop!("Fire (X)")),
            (Y, gettext_noop!("Fire (Y)")),
            (B, gettext_noop!("Jump (up)")),
            (L, gettext_noop!("Return")),
            (R, gettext_noop!("Space")),
            (SELECT, gettext_noop!("Virtual keyboard")),
        ]),
        "acpc" => list.extend([
            (B, gettext_noop!("Fire 1")),
            (A, gettext_noop!("Fire 2")),
            (L, gettext_noop!("Control")),
            (R, gettext_noop!("Enter")),
            (L2, "F1"),
            (R2, "F2"),
            (SELECT, gettext_noop!("Shortcut modifier")),
        ]),
        // Hatari's src/retro/main_retro.c and joy_ui.c agree on these three fire inputs.
        "atari-st" => list.extend([
            (B, gettext_noop!("Fire")),
            (Y, gettext_noop!("Fire 2 / jump")),
            (A, gettext_noop!("Fire 3")),
        ]),
        "dos" => list.extend([
            (Y, gettext_noop!("Button 1")),
            (X, gettext_noop!("Button 2")),
            (B, gettext_noop!("Button 3")),
            (A, gettext_noop!("Button 4")),
        ]),
        // blueMSX’s MSX joypad path maps EC_JOY1_BUTTON1 through EC_JOY1_BUTTON6.
        "msx" | "msx2" | "msx2plus" => list.extend([
            (A, gettext_noop!("Button 1")),
            (B, gettext_noop!("Button 2")),
            (Y, gettext_noop!("Button 3")),
            (X, gettext_noop!("Button 4")),
            (START, gettext_noop!("Button 5")),
            (SELECT, gettext_noop!("Button 6")),
        ]),
        // The runner translates these pad inputs to the CD-i pointing device.
        "philips-cd-i" => list.extend([
            (A, gettext_noop!("Button 1")),
            (B, gettext_noop!("Button 2")),
            (X, gettext_noop!("Button 3")),
        ]),
        "neogeoaes" | "neogeomvs" => list.extend([
            (B, "A"),
            (A, "B"),
            (Y, "C"),
            (X, "D"),
            (START, gettext_noop!("Start")),
            (SELECT, gettext_noop!("Coin")),
            (L3, gettext_noop!("Select")),
        ]),
        // FinalBurn Neo’s six-button Capcom fighting panel.
        "cps1" | "cps2" | "cps3" => list.extend([
            (Y, gettext_noop!("Light punch")),
            (X, gettext_noop!("Medium punch")),
            (L, gettext_noop!("Heavy punch")),
            (B, gettext_noop!("Light kick")),
            (A, gettext_noop!("Medium kick")),
            (R, gettext_noop!("Heavy kick")),
            (SELECT, gettext_noop!("Coin")),
            (START, gettext_noop!("Start")),
        ]),
        // Generic numbered cabinet inputs in FinalBurn Neo’s Classic layout.
        slug if crate::bios::ARCADE.contains(&slug) => list.extend([
            (B, gettext_noop!("Button 1")),
            (A, gettext_noop!("Button 2")),
            (Y, gettext_noop!("Button 3")),
            (X, gettext_noop!("Button 4")),
            (R, gettext_noop!("Button 5")),
            (L, gettext_noop!("Button 6")),
            (R2, gettext_noop!("Button 7")),
            (L2, gettext_noop!("Button 8")),
            (R3, gettext_noop!("Button 9")),
            (L3, gettext_noop!("Button 10")),
            (SELECT, gettext_noop!("Coin")),
            (START, gettext_noop!("Start")),
        ]),
        // Flycast assigns cabinet inputs by game and reserves the stick clicks for the operator.
        slug if crate::bios::FLYCAST_ARCADE.contains(&slug) => list.extend([
            (B, gettext_noop!("Button 1")),
            (A, gettext_noop!("Button 2")),
            (Y, gettext_noop!("Button 3")),
            (X, gettext_noop!("Button 4")),
            (R, gettext_noop!("Button 5")),
            (L, gettext_noop!("Button 6")),
            (R2, gettext_noop!("Button 7")),
            (L2, gettext_noop!("Button 8")),
            (SELECT, gettext_noop!("Coin")),
            (START, gettext_noop!("Start")),
            (L3, gettext_noop!("Test")),
            (R3, gettext_noop!("Service")),
        ]),
        _ => return BUTTONS.to_vec(),
    }
    list
}

/// Button centres in the 960-pixel-wide photographs in ui/controllers. The
/// SNES shoulder buttons have labeled callouts along the top edge of the pad.
pub fn photo_point(console: &str, button: u32) -> Option<(i32, i32)> {
    Some(match (console, button) {
        ("nes", UP) => (184, 243),
        ("nes", DOWN) => (184, 345),
        ("nes", LEFT) => (132, 294),
        ("nes", RIGHT) => (236, 294),
        ("nes", SELECT) => (387, 339),
        ("nes", START) => (505, 339),
        ("nes", B) => (662, 340),
        ("nes", A) => (780, 340),
        ("snes", UP) => (250, 201),
        ("snes", DOWN) => (222, 291),
        ("snes", LEFT) => (191, 235),
        ("snes", RIGHT) => (278, 256),
        ("snes", SELECT) => (385, 310),
        ("snes", START) => (472, 334),
        ("snes", Y) => (623, 343),
        ("snes", X) => (721, 302),
        ("snes", B) => (684, 421),
        ("snes", A) => (782, 380),
        ("snes", L) => (249, 90),
        ("snes", R) => (759, 220),
        _ => return None,
    })
}

/// Explain layouts whose extra buttons depend on the controller type or game.
pub fn layout_note(console: &str) -> Option<&'static str> {
    Some(match console {
        "genesis" | "segacd" | "sega32" => gettext_noop!("Shows the six-button Mega Drive pad."),
        "saturn" => gettext_noop!("Shows the Saturn 3D Control Pad."),
        "dc" => gettext_noop!("C, D and Z are on the extended Dreamcast pad."),
        "n64" => gettext_noop!(
            "Use the right stick for C, or hold the C-buttons modifier and press a face button."
        ),
        "pico" => gettext_noop!(
            "These bindings apply to FAKE-08. Standalone PICO-8 uses its own controls."
        ),
        "wii" => gettext_noop!("Shows the Wii Classic Controller Pro."),
        "tg16" | "turbografx-cd" | "supergrafx" => {
            gettext_noop!("Use the mode switch for six-button games.")
        }
        "g-and-w" => gettext_noop!(
            "Each handheld has its own controls. Press Start in the game to see its layout."
        ),
        "dos" => gettext_noop!(
            "Shows the four-button Gravis GamePad. DOSBox can also choose a mapping for the game."
        ),
        slug if crate::bios::ARCADE.contains(&slug)
            || crate::bios::FLYCAST_ARCADE.contains(&slug) =>
        {
            gettext_noop!("The cabinet buttons used depend on the game.")
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_controller_photos_cover_every_remappable_button_once() {
        for (slug, height) in [("nes", 482), ("snes", 632)] {
            let mut used = std::collections::HashSet::new();
            for (id, name) in buttons(slug) {
                let (x, y) = photo_point(slug, id).expect(name);
                assert!((0..960).contains(&x) && (0..height).contains(&y));
                assert!(used.insert((x, y)), "{slug} repeats the hotspot for {name}");
            }
        }
        assert_eq!(photo_point("gb", A), None);
    }

    #[test]
    fn every_listed_button_is_a_known_button_once() {
        for slug in
            crate::cores::all_platforms().chain([crate::rpcs3::PLATFORM, crate::xemu::PLATFORM])
        {
            let list = buttons(slug);
            assert_ne!(list, BUTTONS, "{slug} uses the unknown-console fallback");
            let mut seen = Vec::new();
            for (id, _) in &list {
                assert!(BUTTONS.iter().any(|(b, _)| b == id), "{slug}");
                assert!(!seen.contains(id), "{slug} repeats a button");
                seen.push(*id);
            }
            for must in [UP, DOWN, LEFT, RIGHT] {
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
    fn sega_add_ons_share_the_six_button_pad_but_saturn_has_its_own_wiring() {
        for slug in ["segacd", "sega32"] {
            assert_eq!(buttons(slug), buttons("genesis"));
        }
        let saturn = buttons("saturn");
        for button in [
            (B, "A"),
            (R, "C"),
            (L, "Z"),
            (L2, "L"),
            (SELECT, "Mode switch"),
        ] {
            assert!(saturn.contains(&button));
        }
    }

    #[test]
    fn reported_consoles_expose_their_core_inputs() {
        let n64 = buttons("n64");
        for button in [
            (B, "A / C down"),
            (Y, "B / C left"),
            (A, "C right"),
            (X, "C up"),
            (R2, "Hold for C buttons"),
            (L2, "Z"),
        ] {
            assert!(n64.contains(&button));
        }
        let dc = buttons("dc");
        for button in [
            (B, "A"),
            (L, "C"),
            (SELECT, "D"),
            (R, "Z"),
            (L2, "Left trigger"),
            (R2, "Right trigger"),
        ] {
            assert!(dc.contains(&button));
        }
        assert_eq!(
            &buttons("pico")[4..],
            &[(B, "O"), (A, "X"), (START, "Pause")]
        );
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
        assert_eq!(buttons("not-a-console").len(), BUTTONS.len());
    }
}
