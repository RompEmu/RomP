use crate::app::{SCREEN_CONNECT, SCREEN_FIND, SCREEN_PAIRING, SCREEN_WELCOME};
use crate::input::{A, B, DOWN, LEFT, RIGHT, UP};
use slint::platform::Key;

pub const SETTINGS_SECTIONS: i32 = 6;

/// The screens a controller drives as a keyboard in Big Picture mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Dialog,
    Setup,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadKey {
    Press(Key),
    Back,
    Nothing,
}

/// No place while a button is being remapped, so the presses aren't taken as the new binding.
/// Settings is not one either: Big Picture mode has a Settings screen of its own, driven directly.
pub fn place_for(
    screen: i32,
    dialog_open: bool,
    remap_open: bool,
    remap_waiting: bool,
) -> Option<Place> {
    if remap_waiting {
        return None;
    }
    if dialog_open || remap_open {
        return Some(Place::Dialog);
    }
    match screen {
        SCREEN_CONNECT | SCREEN_PAIRING | SCREEN_WELCOME | SCREEN_FIND => Some(Place::Setup),
        _ => None,
    }
}

/// Buttons arrive mirrored for right-to-left; arrow keys mean the physical direction.
pub fn pad_key(button: u32, place: Place, rtl: bool) -> PadKey {
    let (left, right) = if rtl {
        (Key::RightArrow, Key::LeftArrow)
    } else {
        (Key::LeftArrow, Key::RightArrow)
    };
    match (button, place) {
        (UP, _) => PadKey::Press(Key::UpArrow),
        (DOWN, _) => PadKey::Press(Key::DownArrow),
        (LEFT, _) => PadKey::Press(left),
        (RIGHT, _) => PadKey::Press(right),
        (A, _) => PadKey::Press(Key::Return),
        (B, Place::Setup) => PadKey::Back,
        (B, _) => PadKey::Press(Key::Escape),
        _ => PadKey::Nothing,
    }
}

/// Whether the controls dialog is waiting for a keyboard key. `row` is the row that waits; the
/// row after the `hotkeys` shortcuts is the buttons that open the game menu, pressed on a
/// controller.
pub fn waits_for_key(keyboard: bool, shortcuts: bool, row: u32, hotkeys: usize) -> bool {
    keyboard || (shortcuts && (row as usize) < hotkeys)
}

/// A wait for a keyboard key only ends on a keyboard, so the controller needs a way out of it.
pub fn cancels_key_wait(button: u32, waiting_for_key: bool) -> bool {
    waiting_for_key && button == B
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        SCREEN_CONNECT, SCREEN_FIND, SCREEN_GAME, SCREEN_LIBRARY, SCREEN_PAIRING, SCREEN_SETTINGS,
        SCREEN_WELCOME,
    };
    use crate::input::{A, B, DOWN, LEFT, RIGHT, UP};
    use slint::platform::Key;

    #[test]
    fn the_d_pad_moves_focus_and_adjusts_values() {
        assert_eq!(
            pad_key(UP, Place::Dialog, false),
            PadKey::Press(Key::UpArrow)
        );
        assert_eq!(
            pad_key(DOWN, Place::Dialog, false),
            PadKey::Press(Key::DownArrow)
        );
        assert_eq!(
            pad_key(LEFT, Place::Dialog, false),
            PadKey::Press(Key::LeftArrow)
        );
        assert_eq!(
            pad_key(RIGHT, Place::Setup, false),
            PadKey::Press(Key::RightArrow)
        );
    }

    #[test]
    fn left_and_right_stay_physical_in_rtl() {
        assert_eq!(
            pad_key(LEFT, Place::Dialog, true),
            PadKey::Press(Key::RightArrow)
        );
        assert_eq!(
            pad_key(RIGHT, Place::Dialog, true),
            PadKey::Press(Key::LeftArrow)
        );
    }

    #[test]
    fn a_activates_and_b_goes_back() {
        assert_eq!(pad_key(A, Place::Dialog, false), PadKey::Press(Key::Return));
        assert_eq!(pad_key(B, Place::Dialog, false), PadKey::Press(Key::Escape));
        assert_eq!(pad_key(B, Place::Setup, false), PadKey::Back);
    }

    #[test]
    fn dialogs_come_before_the_screen_under_them() {
        assert_eq!(place_for(SCREEN_SETTINGS, false, false, false), None);
        assert_eq!(
            place_for(SCREEN_SETTINGS, true, false, false),
            Some(Place::Dialog)
        );
        assert_eq!(
            place_for(SCREEN_SETTINGS, false, true, false),
            Some(Place::Dialog)
        );
        assert_eq!(
            place_for(SCREEN_LIBRARY, true, false, false),
            Some(Place::Dialog)
        );
        assert_eq!(
            place_for(SCREEN_SETTINGS, false, true, false),
            Some(Place::Dialog)
        );
        assert_eq!(place_for(SCREEN_LIBRARY, false, false, false), None);
        assert_eq!(place_for(SCREEN_GAME, false, false, false), None);
        for setup in [SCREEN_CONNECT, SCREEN_PAIRING, SCREEN_WELCOME, SCREEN_FIND] {
            assert_eq!(place_for(setup, false, false, false), Some(Place::Setup));
        }
    }

    #[test]
    fn pad_keys_wait_while_remapping() {
        assert_eq!(place_for(SCREEN_SETTINGS, false, true, true), None);
    }

    #[test]
    fn b_gives_up_waiting_for_a_keyboard_key() {
        assert!(
            waits_for_key(true, false, 0, 4),
            "a keyboard key for a player"
        );
        assert!(waits_for_key(false, true, 3, 4), "a keyboard shortcut");
        assert!(
            !waits_for_key(false, true, 4, 4),
            "the row after the shortcuts takes controller buttons, B among them"
        );
        assert!(!waits_for_key(false, false, 0, 4), "a controller button");
        assert!(cancels_key_wait(B, true));
        assert!(!cancels_key_wait(B, false));
        assert!(!cancels_key_wait(A, true));
    }

    #[test]
    fn settings_tabs_wrap_over_all_six() {
        assert_eq!((5 + 1i32).rem_euclid(SETTINGS_SECTIONS), 0);
        assert_eq!((-1i32).rem_euclid(SETTINGS_SECTIONS), 5);
    }
}
