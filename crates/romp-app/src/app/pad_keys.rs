use super::{with_controller, Controller, SCREEN_CONNECT, SCREEN_FIND, SCREEN_PAIRING};
use crate::pad_keys::{pad_key, place_for, PadKey, Place, SETTINGS_SECTIONS};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};
use std::time::Duration;

impl Controller {
    pub(super) fn pad_place(&self, ui: &crate::AppWindow) -> Option<Place> {
        if !self.big_picture.get() {
            return None;
        }
        place_for(
            ui.get_screen(),
            ui.get_dialog_open(),
            ui.get_remap_open(),
            self.remap_waiting.get().is_some(),
        )
    }

    /// A key RomP types itself mustn't come back as a controller press when nothing takes it.
    pub(super) fn press_key(&self, text: SharedString) {
        let Some(ui) = self.ui() else { return };
        let outer = self.pressing.replace(true);
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        self.pressing.set(outer);
    }

    pub(super) fn pad_button(&self, button: u32, place: Place, ui: &crate::AppWindow) {
        match pad_key(button, place, crate::i18n::rtl()) {
            PadKey::Press(key) => self.press_key(char::from(key).into()),
            PadKey::Section(step) => {
                let section = (ui.get_settings_section() + step).rem_euclid(SETTINGS_SECTIONS);
                ui.set_settings_section(section);
                self.settings_section_changed(section);
            }
            PadKey::CloseSettings => self.back_to_library(),
            PadKey::Back => self.setup_back(ui),
            PadKey::Nothing => {}
        }
    }

    fn setup_back(&self, ui: &crate::AppWindow) {
        match ui.get_screen() {
            SCREEN_PAIRING => self.cancel_pairing(),
            SCREEN_CONNECT => ui.set_screen(SCREEN_FIND),
            SCREEN_FIND => self.find_back(),
            _ => {}
        }
    }

    /// Runs after the arrow key's own dispatch, which is still under way when this is called.
    pub(super) fn pad_step(&self, step: i32) {
        if let Some(ui) = self.ui() {
            ui.global::<crate::Pad>().set_last_step(step.signum());
        }
        let key = if step < 0 { Key::Backtab } else { Key::Tab };
        slint::Timer::single_shot(Duration::ZERO, move || {
            with_controller(|c| {
                // The dialog or screen the step was for may have closed in between.
                if c.ui().is_some_and(|ui| c.pad_place(&ui).is_some()) {
                    c.press_key(char::from(key).into());
                }
            });
        });
    }
}
