use super::big_picture::{BAR_ITEMS, BIG_PICTURE_TABS, TAB_SEARCH};
use super::big_picture::{
    PANEL_ACHIEVEMENTS, PANEL_CONFLICT, PANEL_MORE, PANEL_SLOTS, PANEL_STATUS, PANEL_VERSIONS,
};
use super::{with_controller, Controller, SCREEN_GAME, SCREEN_LIBRARY, SCREEN_SETTINGS};
use crate::gamepads::Button;
use crate::gettext_noop;
use crate::i18n::translate;
use crate::input::{A, B, DOWN, L, LEFT, R, RIGHT, SELECT, START, UP, X, Y};
use crate::mapping::{default_physical, BUTTONS};
use crate::navigation::{move_in_grid, Dir};
use crate::pad_keys::SETTINGS_SECTIONS;
use crate::pad_labels::{badge, Badge, Family};
use slint::platform::Key;
use slint::ComponentHandle;
use slint::{Model, ModelRc, Timer, TimerMode, VecModel};
use std::time::{Duration, Instant};

const DPAD: u16 = 1 << UP | 1 << DOWN | 1 << LEFT | 1 << RIGHT;

impl Controller {
    pub(super) fn start_navigation(&self) {
        // Leave focus with the screen underneath, including the sign-in form.
        if let Some(ui) = self.ui() {
            use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
            let weak = ui.as_weak();
            let mut skipped = None;
            ui.window().on_winit_window_event(move |_, event| {
                if let WindowEvent::KeyboardInput { event, .. } = event {
                    if skipped == Some(event.physical_key) {
                        if !event.state.is_pressed() {
                            skipped = None;
                        }
                        return EventResult::PreventDefault;
                    }
                    if let Some(ui) = weak.upgrade().filter(|ui| ui.get_big_picture_intro()) {
                        if event.state.is_pressed() && !event.repeat {
                            skipped = Some(event.physical_key);
                            ui.set_big_picture_intro(false);
                        }
                        return EventResult::PreventDefault;
                    }
                }
                EventResult::Propagate
            });
        }
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(16), || {
            with_controller(|c| c.nav_tick());
        });
        *self.nav_timer.borrow_mut() = Some(timer);
    }

    fn nav_tick(&self) {
        if self.running.borrow().is_some() {
            self.nav_repeat.borrow_mut().suspend();
            self.big_picture_pointer_rest();
            return;
        }
        let (inputs, family) = {
            let mut gamepads = self.gamepads.borrow_mut();
            gamepads.poll();
            let mappings = self.mappings.borrow();
            let inputs = gamepads.states(&mappings, false);
            let family =
                (!inputs.is_empty()).then(|| gamepads.family_in_use(&mappings).unwrap_or_default());
            (inputs, family)
        };
        self.update_pad_hints(family);
        let buttons = inputs.iter().fold(0u16, |b, p| b | p.menu.buttons);
        let guide = inputs.iter().any(|p| p.opens_power);
        let guide_pressed = guide && !self.big_picture_state.borrow().guide_held;
        self.big_picture_state.borrow_mut().guide_held = guide;
        if let Some(ui) = self.ui().filter(|ui| ui.get_big_picture_intro()) {
            // Consume the skip press here so it can't launch the selected game.
            let pressed = self
                .nav_repeat
                .borrow_mut()
                .update(buttons, 0, Instant::now());
            if pressed != 0 || guide_pressed {
                ui.set_big_picture_intro(false);
            }
            return;
        }
        if guide_pressed && self.big_picture.get() {
            self.big_picture_guide();
        }
        if self.big_picture.get() {
            self.update_big_picture_pointer();
            self.check_osk();
            self.big_picture_pointer_tick(&inputs, buttons & DPAD != 0);
        }
        let pressed = self
            .nav_repeat
            .borrow_mut()
            .update(buttons, DPAD, Instant::now());
        for (button, _) in BUTTONS {
            if pressed & 1 << button != 0 {
                self.nav_button(button);
            }
        }
    }

    fn update_pad_hints(&self, family: Option<Family>) {
        let Some(ui) = self.ui() else { return };
        let place = self.pad_place(&ui);
        let shell = self.big_picture.get() && place.is_none();
        let hints = match (family, place) {
            (Some(family), _) if ui.get_quit_waiting() => vec![(
                vec![badge(family, default_physical(Y))],
                gettext_noop!("Quit now"),
            )],
            _ if ui.get_quit_waiting() => Vec::new(),
            (Some(family), _) if self.osk.borrow().is_open() => osk_hints(family),
            (None, _) if self.osk.borrow().is_open() => Vec::new(),
            _ if ui.get_dialog_open() || ui.get_remap_open() => Vec::new(),
            (Some(family), Some(_)) => pad_hints(family),
            (Some(family), None) if self.big_picture_settings_open() => {
                big_picture_settings_hints(&self.big_picture_settings_hints(), family)
            }
            (Some(family), None) if shell && self.big_picture_view(&ui) == BigPictureView::Game => {
                let slot = ui
                    .get_game_save_slots()
                    .row_data(ui.get_big_picture_game_panel_focus().max(0) as usize);
                big_picture_game_hints(
                    ui.get_big_picture_game_panel(),
                    family,
                    slot.as_ref().is_some_and(|s| !s.in_game) && !ui.get_game_busy(),
                    slot.filter(|_| !ui.get_game_busy()).and_then(|slot| {
                        if slot.offer {
                            Some(gettext_noop!("Use this save"))
                        } else if !slot.in_game
                            && ui.get_game_downloaded()
                            && !ui.get_game_slots_hardcore()
                        {
                            Some(gettext_noop!("Play"))
                        } else {
                            None
                        }
                    }),
                )
            }
            (Some(family), None) if shell => {
                let view = self.big_picture_view(&ui);
                if view == BigPictureView::Notifications {
                    big_picture_inbox_hints(self.big_picture_inbox_row(&ui), family)
                } else {
                    big_picture_hints(view, family, self.big_picture_can_surprise(view))
                }
            }
            (None, None) if shell => keyboard_hints(),
            (Some(family), None) => hints(ui.get_screen(), family, shoulder_menu(&ui)),
            (None, _) => Vec::new(),
        };
        if *self.pad_hints.borrow() == hints {
            return;
        }
        let rows: Vec<crate::PadHint> = hints
            .iter()
            .map(|(keys, action)| crate::PadHint {
                keys: ModelRc::new(VecModel::from(
                    keys.iter().map(|k| pad_key(*k)).collect::<Vec<_>>(),
                )),
                action: translate(action).into(),
            })
            .collect();
        ui.set_pad_hints(ModelRc::new(VecModel::from(rows)));
        *self.pad_hints.borrow_mut() = hints;
    }

    pub(super) fn mouse_back(&self, window: slint::winit_030::winit::window::WindowId) {
        let Some(ui) = self.ui() else { return };
        if crate::mouse::window_id(ui.window()) != Some(window)
            || ui.get_big_picture_intro()
            || ui.get_quit_waiting()
            || ui.get_dialog_open()
            || ui.get_remap_open()
        {
            return;
        }
        if matches!(ui.get_screen(), SCREEN_GAME | SCREEN_SETTINGS) {
            self.back_to_library();
        }
    }

    /// The stick pointer, held against the top or bottom edge, asks for the next row.
    pub(super) fn big_picture_pointer_scrolled(&self, down: bool) {
        // The keyboard and the customizing window are aimed at with the pointer, not scrolled.
        let aiming = self.osk_open() || self.ui().is_some_and(|ui| self.pad_place(&ui).is_some());
        if aiming {
            return;
        }
        self.nav_button(if down { DOWN } else { UP });
    }

    fn nav_button(&self, button: u32) {
        let button = crate::mapping::as_seen(button, crate::i18n::rtl());
        let Some(ui) = self.ui() else { return };
        if ui.get_quit_waiting() {
            if self.big_picture.get() && button == Y {
                ui.invoke_quit_now();
            }
            return;
        }
        if self.big_picture.get() && self.osk_button(button) {
            return;
        }
        if self.big_picture.get() && button == A && self.osk_open() {
            return;
        }
        if let Some(place) = self.pad_place(&ui) {
            return self.pad_button(button, place, &ui);
        }
        if let Some(row) = self.remap_waiting.get().filter(|_| self.big_picture.get()) {
            let device = self.remap_device.borrow().clone();
            let waiting_for_key = crate::pad_keys::waits_for_key(
                device.as_deref() == Some(crate::players::KEYBOARD),
                device.as_deref() == Some(super::settings::SHORTCUTS),
                row,
                crate::mapping::HOTKEYS.len(),
            );
            if crate::pad_keys::cancels_key_wait(button, waiting_for_key) {
                self.remap_key(
                    char::from(Key::Escape).to_string(),
                    crate::mapping::Mods::default(),
                );
            }
            return;
        }
        if ui.get_dialog_open() {
            if button == B {
                self.close_dialog();
            }
            return;
        }
        if ui.get_remap_open() {
            if button == B && self.remap_waiting.get().is_none() {
                self.remap_close();
            }
            return;
        }
        if self.big_picture.get() && matches!(ui.get_screen(), SCREEN_LIBRARY | SCREEN_GAME) {
            return self.big_picture_button(button, &ui);
        }
        if self.big_picture_settings_open() {
            return self.big_picture_settings_button(button);
        }
        match (ui.get_screen(), button) {
            (SCREEN_LIBRARY, UP) => self.move_card(Dir::Up),
            (SCREEN_LIBRARY, DOWN) => self.move_card(Dir::Down),
            (SCREEN_LIBRARY, LEFT) => self.move_card(Dir::Left),
            (SCREEN_LIBRARY, RIGHT) => self.move_card(Dir::Right),
            (SCREEN_LIBRARY, A) => {
                let id = self
                    .nav_card
                    .get()
                    .and_then(|i| self.library.borrow().games.get(i).map(|g| g.id));
                if let Some(id) = id {
                    self.open_game(id);
                }
            }
            (SCREEN_LIBRARY, L) => self.step_sidebar(-1),
            (SCREEN_LIBRARY, R) => self.step_sidebar(1),
            (SCREEN_LIBRARY, START) => self.open_settings(),
            (SCREEN_LIBRARY, Y) => self.surprise(),
            (SCREEN_GAME, A) => {
                if ui.get_game_downloaded() && !ui.get_game_busy() {
                    self.play_game();
                } else if ui.get_game_playable() && ui.get_game_can_download() {
                    self.download_game();
                }
            }
            (SCREEN_GAME, X) => {
                if ui.get_can_edit_collections() {
                    self.toggle_favorite();
                }
            }
            (SCREEN_GAME, L | R) => match shoulder_menu(&ui) {
                Some(Menu::Versions) => {
                    let count = ui.get_game_versions().row_count();
                    if let Some(index) = version_step(button, ui.get_game_version_index(), count) {
                        self.choose_version(index);
                    }
                }
                Some(Menu::Files) => {
                    let count = ui.get_game_files().row_count();
                    if let Some(index) = version_step(button, ui.get_game_file_index(), count) {
                        self.choose_file(index);
                    }
                }
                None => {}
            },
            (SCREEN_GAME | SCREEN_SETTINGS, B) => self.back_to_library(),
            (SCREEN_SETTINGS, L | R) => {
                let step = tab_step(button, crate::i18n::rtl());
                let section = (ui.get_settings_section() + step).rem_euclid(SETTINGS_SECTIONS);
                ui.set_settings_section(section);
                self.settings_section_changed(section);
            }
            _ => {}
        }
    }

    fn big_picture_view(&self, ui: &crate::AppWindow) -> BigPictureView {
        big_picture_view_for(BigPictureFlags {
            power_open: ui.get_big_picture_power_open(),
            notifications_open: ui.get_notifications_open(),
            game_open: ui.get_screen() == SCREEN_GAME,
            in_bar: ui.get_big_picture_in_bar(),
            grid_open: ui.get_big_picture_grid_open(),
            tab: ui.get_big_picture_tab(),
            search_field: ui.get_big_picture_search_field(),
        })
    }

    fn big_picture_guide(&self) {
        let Some(ui) = self.ui() else { return };
        if ui.get_quit_waiting() {
            return;
        }
        if ui.get_notifications_open() {
            ui.set_notifications_open(false);
        } else if ui.get_big_picture_power_open() {
            self.close_power();
        } else if ui.get_screen() == SCREEN_LIBRARY {
            self.open_power();
        }
    }

    pub(super) fn big_picture_key_pressed(&self, text: &str) -> bool {
        if self.pressing.get() {
            return false;
        }
        let Some(ui) = self.ui() else { return false };
        if ui.get_quit_waiting() {
            return true;
        }
        let f11 = char::from(Key::F11).to_string();
        let escape = char::from(Key::Escape).to_string();
        let view = self.big_picture_view(&ui);
        let on_home = matches!(view, BigPictureView::Home | BigPictureView::Bar);
        if text == f11 || (text == escape && on_home && ui.get_big_picture_tab() == 0) {
            self.leave_big_picture();
            return true;
        }
        match big_picture_key(text) {
            Some(button) => {
                self.nav_button(button);
                true
            }
            None => false,
        }
    }

    fn big_picture_button(&self, button: u32, ui: &crate::AppWindow) {
        let view = self.big_picture_view(ui);
        let dir = match button {
            UP => Some(Dir::Up),
            DOWN => Some(Dir::Down),
            LEFT => Some(Dir::Left),
            RIGHT => Some(Dir::Right),
            _ => None,
        };
        let rtl = crate::i18n::rtl();
        if !matches!(view, BigPictureView::Power | BigPictureView::Notifications) {
            match button {
                L | R => {
                    let tab = (ui.get_big_picture_tab() + tab_step(button, crate::i18n::rtl()))
                        .rem_euclid(BIG_PICTURE_TABS);
                    self.big_picture_tab_clicked(tab);
                    return;
                }
                START => return self.open_settings(),
                SELECT if view != BigPictureView::Game => return self.open_notifications(),
                X if view != BigPictureView::Game => return self.big_picture_type_search(),
                Y if self.big_picture_can_surprise(view) => return self.big_picture_surprise(view),
                _ => {}
            }
        }
        match view {
            BigPictureView::Notifications => self.big_picture_inbox_button(button),
            BigPictureView::Power => {
                let focus = ui.get_big_picture_power_focus();
                match button {
                    UP => ui.set_big_picture_power_focus((focus - 1).max(0)),
                    DOWN => ui.set_big_picture_power_focus(
                        (focus + 1).min(ui.get_big_picture_power_items().row_count() as i32 - 1),
                    ),
                    A => self.power_clicked(focus),
                    B => self.close_power(),
                    _ => {}
                }
                if matches!(button, UP | DOWN) {
                    ui.set_big_picture_power_confirm(-1);
                }
            }
            BigPictureView::Bar => match (button, dir.map(|d| visual_dir(d, rtl, false))) {
                (_, Some(Dir::Left)) => {
                    ui.set_big_picture_bar_item((ui.get_big_picture_bar_item() - 1).max(0))
                }
                (_, Some(Dir::Right)) => {
                    ui.set_big_picture_bar_item(
                        (ui.get_big_picture_bar_item() + 1).min(BAR_ITEMS - 1),
                    );
                }
                (_, Some(Dir::Down)) => {
                    ui.set_big_picture_in_bar(false);
                    if ui.get_big_picture_tab() == TAB_SEARCH {
                        ui.set_big_picture_search_field(true);
                    }
                    if ui.get_big_picture_tab() == 0 && !ui.get_big_picture_grid_open() {
                        self.big_picture_move_home(Dir::Down);
                    }
                }
                (A, _) => self.big_picture_bar_clicked(ui.get_big_picture_bar_item()),
                (B, _) if ui.get_big_picture_grid_open() => self.close_big_picture_grid(),
                _ => {}
            },
            BigPictureView::Home => match (button, dir) {
                (_, Some(dir)) => self.big_picture_move_home(dir),
                (A, _) => {
                    if let Some((row, col)) = self.big_picture_state.borrow().focus.current() {
                        let row = row as i32;
                        let col = col as i32;
                        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                            with_controller(|c| {
                                c.big_picture_shelf_clicked(row as usize, col as usize)
                            });
                        });
                    }
                }
                _ => {}
            },
            BigPictureView::Tiles => {
                let (focus, total) = {
                    let state = self.big_picture_state.borrow();
                    (state.tile_focus, state.tiles.len())
                };
                match (button, dir) {
                    (_, Some(Dir::Up)) if focus < super::big_picture::TILE_COLUMNS => {
                        ui.set_big_picture_in_bar(true);
                        ui.set_big_picture_bar_item(ui.get_big_picture_tab());
                    }
                    (_, Some(dir)) if total > 0 => {
                        self.focus_big_picture_tile(move_in_grid(
                            focus,
                            total,
                            super::big_picture::TILE_COLUMNS,
                            dir,
                        ));
                    }
                    (A, _) => {
                        let key = self.big_picture_state.borrow().tiles.get(focus).cloned();
                        if let Some(key) = key {
                            self.big_picture_tile_clicked(&key);
                        }
                    }
                    _ => {}
                }
            }
            BigPictureView::Grid => {
                let columns = self.library.borrow().columns.max(1);
                match (button, dir) {
                    (_, Some(Dir::Up)) if self.nav_card.get().unwrap_or(0) < columns => {
                        ui.set_big_picture_in_bar(true);
                        ui.set_big_picture_bar_item(ui.get_big_picture_tab());
                    }
                    (_, Some(dir)) => {
                        self.move_card(dir);
                        self.big_picture_grid_covers();
                    }
                    (A, _) => {
                        let id = self
                            .nav_card
                            .get()
                            .and_then(|i| self.library.borrow().games.get(i).map(|g| g.id));
                        if let Some(id) = id {
                            self.open_game(id);
                        }
                    }
                    (B, _) => self.close_big_picture_grid(),
                    _ => {}
                }
            }
            BigPictureView::SearchField => match (button, dir) {
                (_, Some(Dir::Up)) => self.big_picture_leave_search_field(-1),
                (_, Some(Dir::Down)) => self.big_picture_leave_search_field(1),
                (A, _) => {
                    self.osk_open();
                }
                (B, _) => self.big_picture_tab_clicked(0),
                _ => {}
            },
            BigPictureView::SearchResults => {
                let columns = self.library.borrow().columns.max(1);
                match (button, dir) {
                    (_, Some(Dir::Up)) if self.nav_card.get().unwrap_or(0) < columns => {
                        ui.set_big_picture_search_field(true);
                    }
                    (_, Some(dir)) => {
                        self.move_card(dir);
                        self.big_picture_grid_covers();
                    }
                    (A, _) => {
                        let id = self
                            .nav_card
                            .get()
                            .and_then(|i| self.library.borrow().games.get(i).map(|g| g.id));
                        if let Some(id) = id {
                            self.open_game(id);
                        }
                    }
                    (B, _) => ui.set_big_picture_search_field(true),
                    _ => {}
                }
            }
            BigPictureView::Game => {
                self.big_picture_game_nav(button, dir.map(|d| visual_dir(d, rtl, false)), ui)
            }
        }
    }

    fn big_picture_can_surprise(&self, view: BigPictureView) -> bool {
        match view {
            BigPictureView::Home => !self.big_picture_shelf_in_focus().is_empty(),
            BigPictureView::Grid | BigPictureView::SearchResults => {
                !self.library.borrow().games.is_empty()
            }
            _ => false,
        }
    }

    fn big_picture_surprise(&self, view: BigPictureView) {
        if view == BigPictureView::Home {
            self.surprise_from(&self.big_picture_shelf_in_focus());
        } else {
            self.surprise();
        }
    }

    fn big_picture_game_nav(&self, button: u32, dir: Option<Dir>, ui: &crate::AppWindow) {
        let panel = ui.get_big_picture_game_panel();
        if panel != 0 {
            let focus = ui.get_big_picture_game_panel_focus();
            let list = panel >= PANEL_VERSIONS;
            let count = match panel {
                PANEL_SLOTS => ui.get_game_save_slots().row_count(),
                PANEL_ACHIEVEMENTS => ui.get_game_achievements().row_count(),
                PANEL_CONFLICT => 2,
                _ if list => ui.get_big_picture_game_list().row_count(),
                _ => ui.get_big_picture_game_more().row_count(),
            } as i32;
            let across = matches!(panel, PANEL_SLOTS | PANEL_CONFLICT);
            let step = match dir {
                Some(Dir::Left) if across => -1,
                Some(Dir::Right) if across => 1,
                Some(Dir::Up) if !across => -1,
                Some(Dir::Down) if !across => 1,
                _ => 0,
            };
            if step != 0 {
                ui.set_big_picture_game_panel_focus((focus + step).clamp(0, (count - 1).max(0)));
            } else if button == A {
                self.big_picture_game_panel_clicked(focus.max(0) as usize);
            } else if button == Y && panel == PANEL_SLOTS {
                self.big_picture_delete_slot();
            } else if button == B {
                self.big_picture_game_panel_closed();
            }
            return;
        }
        let buttons = ui.get_big_picture_game_buttons();
        let focus = ui.get_big_picture_game_focus();
        match (button, dir) {
            (_, Some(Dir::Left)) => ui.set_big_picture_game_focus((focus - 1).max(0)),
            (_, Some(Dir::Right)) => {
                ui.set_big_picture_game_focus((focus + 1).min(buttons.row_count() as i32 - 1));
            }
            (A, _) => {
                if let Some(id) = buttons.row_data(focus.max(0) as usize) {
                    self.big_picture_game_button(id);
                }
            }
            (X, _) => {
                if ui.get_can_edit_collections() {
                    self.toggle_favorite();
                    self.show_big_picture_game();
                }
            }
            (B, _) => self.big_picture_back_from_game(),
            _ => {}
        }
    }

    fn move_card(&self, dir: Dir) {
        let (total, columns) = {
            let lib = self.library.borrow();
            (lib.games.len(), lib.columns)
        };
        if total == 0 {
            return;
        }
        let next = match self.nav_card.get() {
            Some(current) => move_in_grid(current, total, columns, dir),
            None => 0,
        };
        self.focus_card(Some(next));
    }

    pub(super) fn focus_card(&self, index: Option<usize>) {
        let previous = self.nav_card.replace(index);
        for (i, focused) in [(previous, false), (index, true)] {
            let Some(i) = i else { continue };
            let id = self.library.borrow().games.get(i).map(|g| g.id);
            if let Some(id) = id {
                self.set_card_focused(id, focused);
            }
        }
        if let (Some(ui), Some(i)) = (self.ui(), index) {
            let lib = self.library.borrow();
            let row = i / lib.columns.max(1);
            if let Some((top, bottom)) = crate::grid::row_span(&lib.shelves, row) {
                ui.set_grid_focus_top(top);
                ui.set_grid_focus_bottom(bottom);
            }
            ui.set_grid_focus_row(row as i32);
        }
    }

    fn step_sidebar(&self, step: i32) {
        let Some(ui) = self.ui() else { return };
        let keys: Vec<String> = ui
            .get_sidebar()
            .iter()
            .filter(|e| !e.header)
            .map(|e| e.key.to_string())
            .collect();
        if keys.is_empty() {
            return;
        }
        let current = keys
            .iter()
            .position(|k| *k == *self.selected.borrow())
            .unwrap_or(0) as i32;
        let next = (current + step).rem_euclid(keys.len() as i32) as usize;
        self.nav_card.set(None);
        self.select(keys[next].clone());
        self.focus_card(Some(0));
    }
}

/// LB moves to the tab on the left, which is the next one when tabs run right to left.
fn tab_step(button: u32, rtl: bool) -> i32 {
    if (button == L) != rtl {
        -1
    } else {
        1
    }
}

/// The version LB or RB moves to from `index`, staying put at either end of the list.
/// A menu on the game page the shoulder buttons step through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Versions,
    Files,
}

/// The game page's versions, else its files, when it has more than one.
fn shoulder_menu(ui: &crate::AppWindow) -> Option<Menu> {
    if ui.get_game_versions().row_count() > 1 {
        Some(Menu::Versions)
    } else if ui.get_game_files().row_count() > 1 {
        Some(Menu::Files)
    } else {
        None
    }
}

fn version_step(button: u32, index: i32, count: usize) -> Option<usize> {
    if count < 2 {
        return None;
    }
    let step = if button == L { -1 } else { 1 };
    Some((index + step).clamp(0, count as i32 - 1) as usize)
}

/// The buttons in a hint and what pressing them does.
pub(super) type Hint = (Vec<Badge>, &'static str);

fn hints(screen: i32, family: Family, menu: Option<Menu>) -> Vec<Hint> {
    let key = |button: Button| badge(family, button);
    let shoulders = vec![key(Button::LeftTrigger), key(Button::RightTrigger)];
    match screen {
        SCREEN_LIBRARY => vec![
            (
                vec![Badge::Text(gettext_noop!("D-pad"))],
                gettext_noop!("Move"),
            ),
            (vec![key(family.confirm())], gettext_noop!("Open")),
            (shoulders, gettext_noop!("Change list")),
            (vec![key(Button::West)], gettext_noop!("Surprise me")),
            (vec![key(Button::Start)], gettext_noop!("Settings")),
        ],
        SCREEN_GAME => [
            Some((
                vec![key(family.confirm())],
                gettext_noop!("Play or download"),
            )),
            Some((vec![key(Button::North)], gettext_noop!("Favorite"))),
            menu.map(|menu| match menu {
                Menu::Versions => (shoulders.clone(), gettext_noop!("Change version")),
                Menu::Files => (shoulders.clone(), gettext_noop!("Change file")),
            }),
            Some((vec![key(family.back())], gettext_noop!("Back"))),
        ]
        .into_iter()
        .flatten()
        .collect(),
        SCREEN_SETTINGS => vec![
            (shoulders, gettext_noop!("Change section")),
            (vec![key(family.back())], gettext_noop!("Back")),
        ],
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BigPictureView {
    Notifications,
    Home,
    Tiles,
    Grid,
    Game,
    Bar,
    Power,
    SearchField,
    SearchResults,
}

#[derive(Debug, Clone, Copy)]
struct BigPictureFlags {
    power_open: bool,
    notifications_open: bool,
    game_open: bool,
    in_bar: bool,
    grid_open: bool,
    tab: i32,
    search_field: bool,
}

fn big_picture_view_for(f: BigPictureFlags) -> BigPictureView {
    if f.power_open {
        BigPictureView::Power
    } else if f.notifications_open {
        BigPictureView::Notifications
    } else if f.game_open {
        BigPictureView::Game
    } else if f.in_bar {
        BigPictureView::Bar
    } else if f.grid_open {
        BigPictureView::Grid
    } else if f.tab == TAB_SEARCH && f.search_field {
        BigPictureView::SearchField
    } else if f.tab == TAB_SEARCH {
        BigPictureView::SearchResults
    } else if f.tab != 0 {
        BigPictureView::Tiles
    } else {
        BigPictureView::Home
    }
}

/// The buttons already arrive mirrored for right-to-left, which suits mirrored rows; rows that
/// stay left to right need them back.
pub(super) fn visual_dir(dir: Dir, rtl: bool, mirrored: bool) -> Dir {
    match dir {
        Dir::Left if rtl && !mirrored => Dir::Right,
        Dir::Right if rtl && !mirrored => Dir::Left,
        other => other,
    }
}

/// `surprise` says whether Surprise me has games to pick from where the focus is.
fn big_picture_hints(view: BigPictureView, family: Family, surprise: bool) -> Vec<Hint> {
    let key = |button: Button| badge(family, button);
    let confirm = vec![key(family.confirm())];
    let back = vec![key(family.back())];
    let tabs = vec![key(Button::LeftTrigger), key(Button::RightTrigger)];
    let dice = surprise.then(|| (vec![key(default_physical(Y))], gettext_noop!("Surprise me")));
    let settings = (vec![key(Button::Start)], gettext_noop!("Settings"));
    let inbox = (vec![key(Button::Select)], gettext_noop!("Notifications"));
    let pointer = (vec![key(Button::RightThumb)], gettext_noop!("Pointer"));
    match view {
        BigPictureView::Home => [
            Some((confirm, gettext_noop!("Open"))),
            dice,
            Some(inbox),
            Some(settings),
            Some((tabs, gettext_noop!("Switch tabs"))),
        ]
        .into_iter()
        .flatten()
        .collect(),
        BigPictureView::Tiles => vec![
            (confirm, gettext_noop!("Open")),
            inbox,
            settings,
            (tabs, gettext_noop!("Switch tabs")),
            pointer,
        ],
        BigPictureView::Grid | BigPictureView::SearchResults => [
            Some((confirm, gettext_noop!("Open"))),
            Some((back, gettext_noop!("Back"))),
            dice,
            Some(inbox),
            Some(settings),
            Some((tabs, gettext_noop!("Switch tabs"))),
        ]
        .into_iter()
        .flatten()
        .collect(),
        BigPictureView::Bar => vec![
            (confirm, gettext_noop!("Choose")),
            inbox,
            settings,
            (tabs, gettext_noop!("Switch tabs")),
            pointer,
        ],
        BigPictureView::Game => big_picture_game_hints(0, family, false, None),
        BigPictureView::Power => vec![
            (confirm, gettext_noop!("Choose")),
            (back, gettext_noop!("Close")),
        ],
        BigPictureView::Notifications => big_picture_inbox_hints(None, family),
        BigPictureView::SearchField => vec![
            (confirm, gettext_noop!("Type")),
            (back, gettext_noop!("Back")),
        ],
    }
}

/// What the controller does in the notifications panel, by the row in focus.
fn big_picture_inbox_hints(row: Option<crate::big_picture::InboxRow>, family: Family) -> Vec<Hint> {
    use crate::big_picture::InboxPress;
    let key = |button: Button| badge(family, button);
    let word = |press| match press {
        InboxPress::Play => gettext_noop!("Play"),
        InboxPress::OpenGame => gettext_noop!("Open"),
        InboxPress::CancelInstall => gettext_noop!("Cancel"),
        _ => gettext_noop!("Dismiss"),
    };
    let (confirm, x) = crate::big_picture::inbox_actions(row);
    let mut hints = Vec::new();
    if let Some(press) = confirm {
        hints.push((vec![key(family.confirm())], word(press)));
    }
    if let Some(press) = x {
        hints.push((vec![key(default_physical(X))], word(press)));
    }
    hints.push((vec![key(family.back())], gettext_noop!("Close")));
    hints
}

/// What the controller does on the Big Picture game page, by the panel that is open.
fn big_picture_game_hints(
    panel: i32,
    family: Family,
    slot_deletable: bool,
    slot_action: Option<&'static str>,
) -> Vec<Hint> {
    let key = |button: Button| badge(family, button);
    let confirm = |action| (vec![key(family.confirm())], action);
    let back = (vec![key(family.back())], gettext_noop!("Back"));
    match panel {
        PANEL_SLOTS => {
            let mut hints = Vec::new();
            if let Some(action) = slot_action {
                hints.push(confirm(action));
            }
            if slot_deletable {
                hints.push((vec![key(default_physical(Y))], gettext_noop!("Delete")));
            }
            hints.push(back);
            hints
        }
        PANEL_ACHIEVEMENTS => vec![back],
        PANEL_CONFLICT => vec![confirm(gettext_noop!("Choose"))],
        PANEL_STATUS => vec![confirm(gettext_noop!("Change")), back],
        PANEL_MORE | PANEL_VERSIONS.. => vec![confirm(gettext_noop!("Choose")), back],
        _ => vec![
            confirm(gettext_noop!("Choose")),
            back,
            (vec![key(Button::North)], gettext_noop!("Favorite")),
        ],
    }
}

fn pad_hints(family: Family) -> Vec<Hint> {
    let key = |button: Button| badge(family, button);
    let hints = vec![
        (
            vec![Badge::Text(gettext_noop!("D-pad"))],
            gettext_noop!("Move"),
        ),
        (vec![key(family.confirm())], gettext_noop!("Choose")),
        (vec![key(family.back())], gettext_noop!("Back")),
    ];
    hints
}

/// The hints of Big Picture mode's Settings screen, for the row in focus.
fn big_picture_settings_hints(
    hints: &[crate::big_picture_settings::Hint],
    family: Family,
) -> Vec<Hint> {
    use crate::big_picture_settings::Hint as Row;
    let key = |button: Button| badge(family, button);
    let confirm = || vec![key(family.confirm())];
    hints
        .iter()
        .map(|hint| match hint {
            Row::Change => (confirm(), gettext_noop!("Change")),
            Row::Choose => (confirm(), gettext_noop!("Choose")),
            Row::Select => (confirm(), gettext_noop!("Select")),
            Row::Type => (confirm(), gettext_noop!("Type")),
            Row::Open => (confirm(), gettext_noop!("Open")),
            Row::Adjust => (
                vec![Badge::Text(gettext_noop!("D-pad"))],
                gettext_noop!("Adjust"),
            ),
            Row::Back => (vec![key(family.back())], gettext_noop!("Back")),
            Row::Section => (
                vec![key(Button::LeftTrigger), key(Button::RightTrigger)],
                gettext_noop!("Change section"),
            ),
        })
        .collect()
}

fn osk_hints(family: Family) -> Vec<Hint> {
    let key = |button: Button| badge(family, button);
    vec![
        (vec![key(family.confirm())], gettext_noop!("Type")),
        (vec![key(family.back())], gettext_noop!("Delete")),
        (vec![key(default_physical(Y))], gettext_noop!("Space")),
        (
            vec![key(default_physical(X))],
            gettext_noop!("Letters and symbols"),
        ),
        (vec![key(Button::Start)], gettext_noop!("Done")),
    ]
}

fn keyboard_hints() -> Vec<Hint> {
    vec![
        (
            vec![Badge::Text(gettext_noop!("Enter"))],
            gettext_noop!("Open"),
        ),
        (
            vec![Badge::Text(gettext_noop!("Esc"))],
            gettext_noop!("Back"),
        ),
        (
            vec![Badge::Text(gettext_noop!("Tab"))],
            gettext_noop!("Switch tabs"),
        ),
        (
            vec![Badge::Text("F11")],
            gettext_noop!("Exit Big Picture mode"),
        ),
    ]
}

/// What a key does in Big Picture mode, as the controller button it stands for.
fn big_picture_key(text: &str) -> Option<u32> {
    let is = |key: Key| text == char::from(key).to_string();
    match () {
        _ if is(Key::UpArrow) => Some(UP),
        _ if is(Key::DownArrow) => Some(DOWN),
        _ if is(Key::LeftArrow) => Some(LEFT),
        _ if is(Key::RightArrow) => Some(RIGHT),
        _ if is(Key::Return) || text == " " => Some(A),
        _ if is(Key::Escape) || is(Key::Backspace) => Some(B),
        _ if is(Key::Tab) => Some(R),
        _ => None,
    }
}

fn pad_key(badge: Badge) -> crate::PadKey {
    match badge {
        Badge::Text(text) => crate::PadKey {
            text: translate(text).into(),
            shape: "".into(),
        },
        Badge::Shape(shape) => crate::PadKey {
            text: "".into(),
            shape: shape.key().into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad_labels::Shape;

    #[test]
    fn hints_name_the_buttons_of_the_controller_in_use() {
        let library = hints(SCREEN_LIBRARY, Family::Xbox, None);
        assert_eq!(library[1], (vec![Badge::Text("A")], "Open"));
        assert_eq!(
            library[2],
            (vec![Badge::Text("LB"), Badge::Text("RB")], "Change list")
        );
        assert_eq!(library[3], (vec![Badge::Text("X")], "Surprise me"));
        let game = hints(SCREEN_GAME, Family::Ps5, None);
        assert_eq!(
            game[0],
            (vec![Badge::Shape(Shape::Cross)], "Play or download")
        );
        assert_eq!(game[2], (vec![Badge::Shape(Shape::Circle)], "Back"));
        assert_eq!(game.len(), 3);
        let versioned = hints(SCREEN_GAME, Family::Xbox, Some(Menu::Versions));
        assert_eq!(
            versioned[2],
            (vec![Badge::Text("LB"), Badge::Text("RB")], "Change version")
        );
        assert_eq!(versioned[3], (vec![Badge::Text("B")], "Back"));
        let files = hints(SCREEN_GAME, Family::Xbox, Some(Menu::Files));
        assert_eq!(files[2].1, "Change file");
        let settings = hints(SCREEN_SETTINGS, Family::Nintendo, None);
        assert_eq!(settings[1], (vec![Badge::Text("B")], "Back"));
    }

    #[test]
    fn shoulder_buttons_step_through_versions_and_stop_at_the_ends() {
        assert_eq!(version_step(L, 1, 3), Some(0));
        assert_eq!(version_step(R, 1, 3), Some(2));
        assert_eq!(version_step(L, 0, 3), Some(0));
        assert_eq!(version_step(R, 2, 3), Some(2));
        assert_eq!(version_step(R, 0, 1), None);
        assert_eq!(version_step(R, 0, 0), None);
    }

    #[test]
    fn big_picture_hints_name_what_each_screen_does() {
        let actions = |view| {
            big_picture_hints(view, Family::Xbox, false)
                .into_iter()
                .map(|(_, action)| action)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            actions(BigPictureView::Home),
            ["Open", "Notifications", "Settings", "Switch tabs"]
        );
        assert_eq!(
            actions(BigPictureView::Game),
            ["Choose", "Back", "Favorite"]
        );
        assert_eq!(actions(BigPictureView::Power), ["Choose", "Close"]);
        // The pointer is named where the bar has room for a fifth hint.
        for view in [BigPictureView::Tiles, BigPictureView::Bar] {
            assert_eq!(actions(view).last(), Some(&"Pointer"));
            assert_eq!(
                big_picture_hints(view, Family::Xbox, false)
                    .last()
                    .unwrap()
                    .0,
                [Badge::Text("RS")]
            );
        }
        assert_eq!(
            actions(BigPictureView::Grid),
            ["Open", "Back", "Notifications", "Settings", "Switch tabs"]
        );
        assert_eq!(
            big_picture_hints(BigPictureView::Home, Family::Xbox, false)[0].0,
            [Badge::Text("A")]
        );
    }

    #[test]
    fn surprise_me_is_named_where_it_works() {
        let actions = |view, on| {
            big_picture_hints(view, Family::Xbox, on)
                .into_iter()
                .map(|(_, action)| action)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            actions(BigPictureView::Home, true),
            [
                "Open",
                "Surprise me",
                "Notifications",
                "Settings",
                "Switch tabs"
            ]
        );
        assert_eq!(
            actions(BigPictureView::Home, false),
            ["Open", "Notifications", "Settings", "Switch tabs"]
        );
        assert_eq!(
            actions(BigPictureView::Grid, true),
            [
                "Open",
                "Back",
                "Surprise me",
                "Notifications",
                "Settings",
                "Switch tabs"
            ]
        );
        assert!(!actions(BigPictureView::Bar, true).contains(&"Surprise me"));
        assert!(!actions(BigPictureView::Tiles, true).contains(&"Surprise me"));
        assert_eq!(
            big_picture_hints(BigPictureView::Home, Family::Xbox, true)[1].0,
            [Badge::Text("X")]
        );
    }

    #[test]
    fn the_big_picture_game_page_names_what_its_panels_do() {
        let actions = |panel, deletable, hardcore| {
            big_picture_game_hints(
                panel,
                Family::Xbox,
                deletable,
                if hardcore { None } else { Some("Play") },
            )
            .into_iter()
            .map(|(_, action)| action)
            .collect::<Vec<_>>()
        };
        assert_eq!(actions(0, false, false), ["Choose", "Back", "Favorite"]);
        assert_eq!(actions(PANEL_VERSIONS, false, false), ["Choose", "Back"]);
        assert_eq!(actions(PANEL_STATUS, false, false), ["Change", "Back"]);
        assert_eq!(
            actions(PANEL_SLOTS, true, false),
            ["Play", "Delete", "Back"]
        );
        assert_eq!(actions(PANEL_SLOTS, false, false), ["Play", "Back"]);
        assert_eq!(actions(PANEL_SLOTS, true, true), ["Delete", "Back"]);
        assert_eq!(
            big_picture_game_hints(PANEL_SLOTS, Family::Xbox, true, Some("Play"))[1].0,
            [Badge::Text("X")]
        );
    }

    fn on_home() -> BigPictureFlags {
        BigPictureFlags {
            power_open: false,
            notifications_open: false,
            game_open: false,
            in_bar: false,
            grid_open: false,
            tab: 0,
            search_field: false,
        }
    }

    #[test]
    fn open_panels_take_the_controller_first() {
        let notifications = BigPictureFlags {
            notifications_open: true,
            in_bar: true,
            ..on_home()
        };
        assert_eq!(
            big_picture_view_for(notifications),
            BigPictureView::Notifications
        );
        let power = BigPictureFlags {
            power_open: true,
            notifications_open: true,
            ..on_home()
        };
        assert_eq!(big_picture_view_for(power), BigPictureView::Power);
        assert_eq!(
            big_picture_hints(BigPictureView::Notifications, Family::Xbox, false)[0].1,
            "Close"
        );
    }

    #[test]
    fn the_notifications_panel_names_what_its_row_can_do() {
        use crate::big_picture::InboxRow;
        let words = |row| -> Vec<&str> {
            big_picture_inbox_hints(row, Family::Xbox)
                .into_iter()
                .map(|(_, action)| action)
                .collect()
        };
        let install = |downloading, done, failed| {
            Some(InboxRow::Install {
                downloading,
                done,
                failed,
            })
        };
        assert_eq!(
            words(install(true, false, false)),
            ["Open", "Cancel", "Close"]
        );
        assert_eq!(words(install(false, false, false)), ["Open", "Close"]);
        assert_eq!(
            words(install(false, true, false)),
            ["Play", "Dismiss", "Close"]
        );
        assert_eq!(
            words(install(false, false, true)),
            ["Open", "Dismiss", "Close"]
        );
        assert_eq!(words(Some(InboxRow::Note(1))), ["Dismiss", "Close"]);
        assert_eq!(words(None), ["Close"]);
    }

    #[test]
    fn the_top_bar_has_focus_only_when_moved_to() {
        assert_eq!(big_picture_view_for(on_home()), BigPictureView::Home);
        assert_eq!(
            big_picture_view_for(BigPictureFlags {
                in_bar: true,
                ..on_home()
            }),
            BigPictureView::Bar
        );
        let grid = BigPictureFlags {
            grid_open: true,
            tab: 1,
            ..on_home()
        };
        assert_eq!(big_picture_view_for(grid), BigPictureView::Grid);
        assert_eq!(
            big_picture_view_for(BigPictureFlags {
                tab: 2,
                ..on_home()
            }),
            BigPictureView::Tiles
        );
        let game = BigPictureFlags {
            game_open: true,
            in_bar: true,
            ..on_home()
        };
        assert_eq!(big_picture_view_for(game), BigPictureView::Game);
    }

    #[test]
    fn the_search_tab_has_a_field_and_results() {
        let search = BigPictureFlags {
            tab: 3,
            search_field: true,
            ..on_home()
        };
        assert_eq!(big_picture_view_for(search), BigPictureView::SearchField);
        assert_eq!(
            big_picture_view_for(BigPictureFlags {
                search_field: false,
                ..search
            }),
            BigPictureView::SearchResults
        );
        assert_eq!(
            big_picture_view_for(BigPictureFlags {
                in_bar: true,
                ..search
            }),
            BigPictureView::Bar
        );
        assert_eq!(
            big_picture_view_for(BigPictureFlags {
                tab: 1,
                ..on_home()
            }),
            BigPictureView::Tiles
        );
    }

    #[test]
    fn search_hints() {
        let actions = |view| {
            big_picture_hints(view, Family::Xbox, false)
                .into_iter()
                .map(|(_, a)| a)
                .collect::<Vec<_>>()
        };
        assert_eq!(actions(BigPictureView::SearchField), ["Type", "Back"]);
        assert_eq!(
            actions(BigPictureView::SearchResults),
            ["Open", "Back", "Notifications", "Settings", "Switch tabs"]
        );
    }

    #[test]
    fn rows_laid_out_left_to_right_keep_the_d_pad_visual_in_rtl() {
        assert_eq!(visual_dir(Dir::Left, true, false), Dir::Right);
        assert_eq!(visual_dir(Dir::Left, true, true), Dir::Left);
        assert_eq!(visual_dir(Dir::Left, false, false), Dir::Left);
        assert_eq!(visual_dir(Dir::Up, true, false), Dir::Up);
    }

    #[test]
    fn keyboard_keys_drive_big_picture_screens() {
        use slint::platform::Key;
        let key = |k: Key| char::from(k).to_string();
        assert_eq!(big_picture_key(&key(Key::UpArrow)), Some(UP));
        assert_eq!(big_picture_key(&key(Key::Return)), Some(A));
        assert_eq!(big_picture_key(" "), Some(A));
        assert_eq!(big_picture_key(&key(Key::Escape)), Some(B));
        assert_eq!(big_picture_key(&key(Key::Tab)), Some(R));
        assert_eq!(big_picture_key("q"), None);
    }

    #[test]
    fn keyboard_hints_follow_the_buttons_that_do_it() {
        let hints = osk_hints(Family::Xbox);
        assert_eq!(hints[0], (vec![Badge::Text("A")], "Type"));
        assert_eq!(hints[2], (vec![Badge::Text("X")], "Space"));
        assert_eq!(hints[3], (vec![Badge::Text("Y")], "Letters and symbols"));
        assert_eq!(hints[4].1, "Done");
    }

    #[test]
    fn key_driven_places_name_their_buttons() {
        let hints = pad_hints(Family::Xbox);
        let actions: Vec<_> = hints.iter().map(|(_, action)| *action).collect();
        assert_eq!(actions, ["Move", "Choose", "Back"]);
        assert_eq!(hints[1].0, [Badge::Text("A")]);
    }

    #[test]
    fn big_picture_settings_hints_name_their_buttons() {
        use crate::big_picture_settings::Hint as Row;
        let hints = big_picture_settings_hints(
            &[Row::Change, Row::Adjust, Row::Back, Row::Section],
            Family::Xbox,
        );
        let actions: Vec<_> = hints.iter().map(|(_, action)| *action).collect();
        assert_eq!(actions, ["Change", "Adjust", "Back", "Change section"]);
        assert_eq!(hints[0].0, [Badge::Text("A")]);
        assert_eq!(hints[2].0, [Badge::Text("B")]);
    }

    #[test]
    fn shoulder_buttons_move_through_tabs_the_way_they_run() {
        assert_eq!(tab_step(L, false), -1);
        assert_eq!(tab_step(R, false), 1);
        assert_eq!(tab_step(L, true), 1);
        assert_eq!(tab_step(R, true), -1);
    }
}
