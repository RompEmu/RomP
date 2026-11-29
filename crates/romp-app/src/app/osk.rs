use super::navigation::visual_dir;
use super::{Controller, SCREEN_LIBRARY};
use crate::i18n::translate;
use crate::osk::{osk_action, shown, Cap, Keyboard, Layout, OskAction, Typed};
use slint::platform::Key;
use slint::{ModelRc, VecModel};

/// Where a text field was focused. Slint doesn't say when a focused field is destroyed, so a
/// field counts only while the screen it was on is still showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Context {
    screen: i32,
    dialog: bool,
    remap: bool,
    tab: i32,
    power: bool,
    notifications: bool,
    section: i32,
    ra_signed_in: bool,
}

impl Context {
    pub(super) fn of(ui: &crate::AppWindow) -> Self {
        Self {
            screen: ui.get_screen(),
            dialog: ui.get_dialog_open(),
            remap: ui.get_remap_open(),
            tab: ui.get_big_picture_tab(),
            power: ui.get_big_picture_power_open(),
            notifications: ui.get_notifications_open(),
            section: ui.get_settings_section(),
            ra_signed_in: ui.get_ra_signed_in(),
        }
    }
}

struct Field {
    layout: Layout,
    password: bool,
    context: Context,
}

pub(super) struct OskState {
    field: Option<Field>,
    /// Fields report gaining focus before the one they took it from reports losing it.
    focused: usize,
    open: bool,
    keyboard: Keyboard,
    text: String,
}

impl Default for OskState {
    fn default() -> Self {
        Self {
            field: None,
            focused: 0,
            open: false,
            keyboard: Keyboard::new(Layout::Letters),
            text: String::new(),
        }
    }
}

impl OskState {
    fn focus(&mut self, field: Field) {
        if self.field.as_ref().map(|f| f.context) != Some(field.context) {
            self.focused = 0;
        }
        self.focused += 1;
        self.field = Some(field);
    }

    fn blur(&mut self) {
        self.focused = self.focused.saturating_sub(1);
        if self.focused == 0 {
            self.field = None;
            self.open = false;
        }
    }

    fn live(&self, now: Context) -> bool {
        self.focused > 0 && self.field.as_ref().is_some_and(|f| f.context == now)
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }
}

impl Controller {
    pub(super) fn osk_field(&self, focused: bool, layout: i32, opens: bool, password: bool) {
        let Some(ui) = self.ui() else { return };
        if !focused {
            self.osk.borrow_mut().blur();
            if !self.osk.borrow().is_open() {
                ui.set_osk_open(false);
            }
            return;
        }
        let layout = if layout == 2 {
            Layout::Address
        } else {
            Layout::Letters
        };
        self.osk.borrow_mut().focus(Field {
            layout,
            password,
            context: Context::of(&ui),
        });
        if opens {
            self.osk_open();
        }
    }

    pub(super) fn field_focused(&self) -> bool {
        self.ui()
            .is_some_and(|ui| self.osk.borrow().live(Context::of(&ui)))
    }

    /// Closes the keyboard once its field has gone with the screen it was on.
    pub(super) fn check_osk(&self) {
        if self.osk.borrow().is_open() && !self.field_focused() {
            self.osk_close();
        }
    }

    pub(super) fn osk_field_text(&self, text: String) {
        self.osk.borrow_mut().text = text;
        self.show_osk();
    }

    /// Opens the keyboard for the focused text field, if there is one.
    pub(super) fn osk_open(&self) -> bool {
        if !self.field_focused() {
            return false;
        }
        let mut osk = self.osk.borrow_mut();
        let Some(layout) = osk.field.as_ref().map(|f| f.layout) else {
            return false;
        };
        osk.open = true;
        osk.keyboard = Keyboard::new(layout);
        drop(osk);
        self.show_osk();
        true
    }

    pub(super) fn osk_close(&self) {
        self.osk.borrow_mut().open = false;
        if let Some(ui) = self.ui() {
            ui.set_osk_open(false);
        }
    }

    fn show_osk(&self) {
        let Some(ui) = self.ui() else { return };
        let osk = self.osk.borrow();
        if !osk.open {
            return;
        }
        let keyboard = &osk.keyboard;
        let rows: Vec<crate::BigPictureKeyRow> = keyboard
            .rows()
            .iter()
            .enumerate()
            .map(|(r, row)| {
                let keys: Vec<crate::BigPictureKey> = row
                    .iter()
                    .enumerate()
                    .map(|(c, cap)| crate::BigPictureKey {
                        label: label(*cap, keyboard.shift, keyboard.layout).into(),
                        wide: !matches!(cap, Cap::Text(t) if t.len() == 1),
                        focused: (r, c) == (keyboard.row, keyboard.col),
                    })
                    .collect();
                crate::BigPictureKeyRow {
                    keys: ModelRc::new(VecModel::from(keys)),
                }
            })
            .collect();
        ui.set_osk_rows(ModelRc::new(VecModel::from(rows)));
        let password = osk.field.as_ref().is_some_and(|f| f.password);
        let text = if password {
            "•".repeat(osk.text.chars().count())
        } else {
            osk.text.clone()
        };
        ui.set_osk_text(text.into());
        ui.set_osk_open(true);
    }

    /// Whether the keyboard took the press.
    pub(super) fn osk_button(&self, button: u32) -> bool {
        self.check_osk();
        if !self.osk.borrow().open {
            return false;
        }
        match osk_action(button) {
            OskAction::Move(dir) => {
                let dir = visual_dir(dir, crate::i18n::rtl(), false);
                self.osk.borrow_mut().keyboard.step(dir);
            }
            OskAction::Press => {
                let typed = self.osk.borrow_mut().keyboard.press();
                self.osk_typed(typed);
            }
            OskAction::Delete if self.osk.borrow().text.is_empty() => {
                self.osk_close();
                return true;
            }
            OskAction::Delete => self.osk_typed(Typed::Delete),
            OskAction::Space => self.osk_typed(Typed::Insert(" ".into())),
            OskAction::Cycle => self.osk.borrow_mut().keyboard.cycle(),
            OskAction::CursorLeft => self.press_key(char::from(Key::LeftArrow).into()),
            OskAction::CursorRight => self.press_key(char::from(Key::RightArrow).into()),
            OskAction::Done => self.osk_typed(Typed::Done),
            // Nothing changed, and drawing the keys again would take away the one a pointer has
            // just pressed, before its click lands.
            OskAction::Nothing => return true,
        }
        self.show_osk();
        true
    }

    /// A key pressed with a pointer: the keyboard's focus goes to it, as if moved there.
    pub(super) fn osk_key_clicked(&self, row: usize, column: usize) {
        if !self.osk.borrow().open {
            return;
        }
        let typed = {
            let mut osk = self.osk.borrow_mut();
            osk.keyboard.focus(row, column);
            osk.keyboard.press()
        };
        self.osk_typed(typed);
        self.show_osk();
    }

    fn osk_typed(&self, typed: Typed) {
        match typed {
            Typed::Insert(text) => {
                for c in text.chars() {
                    self.press_key(c.to_string().into());
                }
            }
            Typed::Delete => self.press_key(char::from(Key::Backspace).into()),
            Typed::Done => {
                self.osk_close();
                self.press_key(char::from(Key::Return).into());
                self.osk_done();
            }
            Typed::Nothing => {}
        }
    }

    /// What finishing typing does beyond submitting the field.
    fn osk_done(&self) {
        let on_search = self.ui().is_some_and(|ui| {
            ui.get_screen() == SCREEN_LIBRARY
                && ui.get_big_picture_tab() == super::big_picture::TAB_SEARCH
        });
        if on_search {
            self.big_picture_search_results();
        }
    }
}

fn label(cap: Cap, shift: bool, layout: Layout) -> String {
    match cap {
        Cap::Text(_) => shown(cap, shift),
        Cap::Shift => "⇧".into(),
        Cap::Layout => layout.next_label().into(),
        Cap::Space => translate(crate::gettext_noop!("Space")),
        Cap::Delete => "⌫".into(),
        Cap::Done => translate(crate::gettext_noop!("Done")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Context {
        Context {
            screen: crate::app::SCREEN_SETTINGS,
            ..Context::default()
        }
    }

    fn field(context: Context, password: bool) -> Field {
        Field {
            layout: Layout::Letters,
            password,
            context,
        }
    }

    #[test]
    fn moving_from_one_field_to_the_next_keeps_the_new_one() {
        let mut osk = OskState::default();
        osk.focus(field(settings(), false));
        osk.focus(field(settings(), true));
        osk.blur();
        assert!(osk.live(settings()));
        assert!(osk.field.as_ref().is_some_and(|f| f.password));
        osk.blur();
        assert!(!osk.live(settings()));
    }

    #[test]
    fn a_field_whose_screen_went_away_is_forgotten() {
        let mut osk = OskState::default();
        osk.focus(field(settings(), false));
        let home = Context {
            screen: crate::app::SCREEN_LIBRARY,
            ..Context::default()
        };
        assert!(!osk.live(home));
        let in_dialog = Context {
            dialog: true,
            ..settings()
        };
        assert!(!osk.live(in_dialog));
    }

    #[test]
    fn a_field_on_a_new_screen_starts_the_count_again() {
        let mut osk = OskState::default();
        osk.focus(field(settings(), false));
        let connect = Context::default();
        osk.focus(field(connect, false));
        osk.blur();
        assert!(!osk.live(connect));
    }
}
