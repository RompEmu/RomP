use super::navigation::visual_dir;
use super::{Controller, SCREEN_LIBRARY};
use crate::i18n::translate;
use crate::osk::{osk_action, shown, Cap, Keyboard, Layout, OskAction, Typed};
use slint::platform::Key;
use slint::{ModelRc, VecModel};

struct Field {
    layout: Layout,
    password: bool,
}

pub(super) struct OskState {
    field: Option<Field>,
    open: bool,
    keyboard: Keyboard,
    text: String,
}

impl Default for OskState {
    fn default() -> Self {
        Self {
            field: None,
            open: false,
            keyboard: Keyboard::new(Layout::Letters),
            text: String::new(),
        }
    }
}

impl OskState {
    pub(super) fn field_focused(&self) -> bool {
        self.field.is_some()
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }
}

impl Controller {
    pub(super) fn osk_field(&self, focused: bool, layout: i32, opens: bool, password: bool) {
        if !focused {
            self.osk.borrow_mut().field = None;
            return self.osk_close();
        }
        let layout = if layout == 2 {
            Layout::Address
        } else {
            Layout::Letters
        };
        self.osk.borrow_mut().field = Some(Field { layout, password });
        if opens {
            self.osk_open();
        }
    }

    pub(super) fn osk_field_text(&self, text: String) {
        self.osk.borrow_mut().text = text;
        self.show_osk();
    }

    /// Opens the keyboard for the focused text field, if there is one.
    pub(super) fn osk_open(&self) -> bool {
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
                        label: label(*cap, keyboard.shift).into(),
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
            OskAction::Nothing => {}
        }
        self.show_osk();
        true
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

fn label(cap: Cap, shift: bool) -> String {
    match cap {
        Cap::Text(_) => shown(cap, shift),
        Cap::Shift => "⇧".into(),
        Cap::Layout => "?123".into(),
        Cap::Space => translate(crate::gettext_noop!("Space")),
        Cap::Delete => "⌫".into(),
        Cap::Done => translate(crate::gettext_noop!("Done")),
    }
}
