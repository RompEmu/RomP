//! Big Picture mode's Settings screen: fills the row model from what the desktop page shows, and applies
//! a press by setting the value the desktop control sets and calling what it calls.

use super::{with_controller, Controller, SCREEN_SETTINGS};
use crate::big_picture_settings::{
    self as model, hints, rows, stepped, stepped_volume, Device, Focus, Group, Hint, Id, Kind,
    Outcome, Press, Row, Setting, State,
};
use crate::input::{A, B, DOWN, UP};
use crate::{BigPictureListRow, BigPictureSettingRow};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::rc::Rc;
use std::time::Duration;

/// The lists behind the rows change by themselves: controllers come and go, storage gets
/// measured, a sign-in finishes. Looking this often keeps the rows true without a hook in each.
const WATCH_EVERY: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct BigPictureSettings {
    focus: Focus,
    rows: Vec<Row>,
    shown: Option<State>,
    /// The choice row whose list is open, and the choice in focus there.
    choosing: Option<(Id, usize)>,
    editing: Option<Id>,
    /// Whether the keyboard has been up for the text being edited: once it goes, so does the edit.
    typing: bool,
    /// The controller whose page is open; the page follows it through the list.
    page_device: Option<String>,
    watch: Option<Timer>,
    model: Rc<VecModel<BigPictureSettingRow>>,
    /// What the About pages list. Neither changes while Settings is open, so they are read
    /// once as it opens and not on every look.
    notes: Vec<(String, Vec<String>)>,
    licenses: Vec<(String, String)>,
}

fn strings(model: ModelRc<slint::SharedString>) -> Vec<String> {
    model.iter().map(|s| s.to_string()).collect()
}

fn index(i: i32) -> usize {
    usize::try_from(i).unwrap_or(0)
}

fn state(ui: &crate::AppWindow) -> State {
    State {
        pause_unfocused: ui.get_pref_pause_unfocused(),
        resume: ui.get_pref_resume(),
        fullscreen: ui.get_pref_fullscreen(),
        keep_unpacked: ui.get_pref_keep_unpacked_discs(),
        console_order: index(ui.get_pref_console_order()),
        players_filter: index(ui.get_players_index()),
        game_sort: index(ui.get_sort_index()),
        downloaded: ui.get_downloaded_only(),
        pico_path: ui.get_settings_pico8_program().to_string(),
        pico_note: ui.get_settings_pico8_note().to_string(),
        pico_set: ui.get_settings_pico8_set(),
        pico_usable: ui.get_settings_pico8_usable(),
        pico_emulator: index(ui.get_settings_pico8_plays()),
        split_fullscreen: ui.get_pref_split_fullscreen(),
        volume: ui.get_pref_volume().round().clamp(0.0, 100.0) as u8,
        ui_scale: index(ui.get_pref_ui_scale()),
        big_picture_mode: ui.get_pref_big_picture_mode(),
        big_picture_scale: index(ui.get_pref_big_picture_scale()),
        scales: ["1×", "1.5×", "2×"].map(String::from).to_vec(),
        language: index(ui.get_pref_language()),
        languages: strings(ui.get_pref_languages()),
        appearance: index(ui.get_pref_appearance()),
        check_updates: ui.get_pref_check_updates(),
        user: ui.get_user_label().to_string(),
        server: ui.get_settings_server().to_string(),
        offline: ui.get_offline(),
        accept_installs: ui.get_pref_accept_installs(),
        ra_signed_in: ui.get_ra_signed_in(),
        ra_user: ui.get_ra_user().to_string(),
        ra_hardcore: ui.get_ra_hardcore(),
        ra_hardcore_allowed: ui.get_ra_hardcore_allowed(),
        ra_popups: index(ui.get_pref_achievement_popups()),
        ra_popup_levels: strings(ui.get_pref_popup_levels()),
        ra_corner: index(ui.get_pref_achievement_corner()),
        ra_corners: strings(ui.get_pref_popup_corners()),
        ra_username: ui.get_ra_username_input().to_string(),
        ra_password: ui.get_ra_password_input().to_string(),
        ra_busy: ui.get_ra_busy(),
        ra_status: ui.get_ra_status().to_string(),
        devices: ui
            .get_settings_devices()
            .iter()
            .map(|d| Device {
                key: d.key.to_string(),
                name: d.name.to_string(),
                detail: d.detail.to_string(),
                player: index(d.player),
                active: d.active,
            })
            .collect(),
        nintendo_labels: ui.get_pref_nintendo_labels(),
        stick_dpad: ui.get_pref_stick_dpad(),
        shortcuts: ui
            .get_settings_keys()
            .iter()
            .map(|k| (k.action.to_string(), k.keys.to_string()))
            .collect(),
        storage: ui
            .get_settings_storage()
            .iter()
            .map(|r| (r.label.to_string(), r.size.to_string()))
            .collect(),
        library_folder: ui.get_settings_library_folder().to_string(),
        library_note: ui.get_settings_library_note().to_string(),
        consoles: ui
            .get_settings_consoles()
            .iter()
            .map(|g| Group {
                name: g.name.to_string(),
                settings: g
                    .options
                    .iter()
                    .map(|o| Setting {
                        label: o.label.to_string(),
                        detail: o.detail.to_string(),
                        choices: strings(o.choices),
                        current: index(o.current),
                    })
                    .collect(),
            })
            .collect(),
        looks: ui
            .get_settings_looks()
            .iter()
            .map(|c| Group {
                name: c.name.to_string(),
                settings: c
                    .settings
                    .iter()
                    .map(|s| Setting {
                        label: s.label.to_string(),
                        detail: String::new(),
                        choices: strings(s.choices),
                        current: index(s.current),
                    })
                    .collect(),
            })
            .collect(),
        version: crate::whats_new::VERSION.into(),
        update_version: ui.get_update_version().to_string(),
        update_homebrew: ui.get_update_homebrew(),
        update_install: ui.get_update_in_place(),
        update_playing: ui.get_update_playing(),
        update_working: ui.get_update_working(),
        update_failed: ui.get_update_failed(),
        update_shown: ui.get_update_shown(),
        update_detail: if ui.get_update_failed() {
            ui.get_update_status().to_string()
        } else if ui.get_update_working() {
            let percent = (ui.get_update_progress() * 100.0).floor() as i32;
            if percent < 100 {
                tr::tr!("Downloading RomP {}… {}%", ui.get_update_version(), percent)
            } else {
                tr::tr!("Installing RomP {}…", ui.get_update_version())
            }
        } else if ui.get_update_in_place() && !ui.get_update_homebrew() {
            if ui.get_update_playing() {
                tr::tr!(
                    "RomP {} is available. Close the game to update.",
                    ui.get_update_version()
                )
            } else {
                tr::tr!("RomP {} is available. Update now?", ui.get_update_version())
            }
        } else {
            String::new()
        },
        notes: Vec::new(),
        licenses: Vec::new(),
    }
}

/// The names of a choice row's choices, from wherever its words live.
fn choices(ui: &crate::AppWindow, state: &State, id: &Id) -> Vec<String> {
    let named = |count: usize| {
        (0..count)
            .map(|i| {
                ui.global::<crate::BigPictureWords>()
                    .invoke_choice_name(id.key().into(), i as i32)
                    .to_string()
            })
            .collect()
    };
    let of = |groups: &[Group], g: usize, i: usize| {
        groups
            .get(g)
            .and_then(|g| g.settings.get(i))
            .map(|s| s.choices.clone())
            .unwrap_or_default()
    };
    match id {
        Id::UiScale | Id::BigPictureScale => state.scales.clone(),
        Id::Language => state.languages.clone(),
        Id::PlayersFilter | Id::GameSort | Id::ConsoleOrder => named(3),
        Id::PicoEmulator => named(2),
        Id::Appearance => named(model::APPEARANCES),
        Id::RaPopups => state.ra_popup_levels.clone(),
        Id::RaCorner => state.ra_corners.clone(),
        Id::DevicePlayer(_) => named(model::PLAYER_CHOICES),
        Id::ConsoleOption(g, i) => of(&state.consoles, *g, *i),
        Id::LookSetting(g, i) => of(&state.looks, *g, *i),
        _ => Vec::new(),
    }
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Switch(_) => "switch",
        Kind::Choice { .. } => "choice",
        Kind::Slider(_) => "slider",
        Kind::Action { .. } => "action",
        Kind::Text { .. } => "text",
        Kind::Info => "info",
        Kind::Submenu(_) => "submenu",
        Kind::Heading => "heading",
    }
}

fn shown_row(ui: &crate::AppWindow, state: &State, row: &Row) -> BigPictureSettingRow {
    let current = match (&row.kind, &row.id) {
        (Kind::Choice { current, .. }, _) => *current,
        (_, Id::Device(key)) => state
            .devices
            .iter()
            .find(|d| &d.key == key)
            .map_or(0, |d| d.player),
        _ => 0,
    };
    let brand = ui.global::<crate::Brand>();
    let value = match &row.id {
        Id::Appearance
        | Id::PlayersFilter
        | Id::GameSort
        | Id::ConsoleOrder
        | Id::PicoEmulator
        | Id::DevicePlayer(_) => ui
            .global::<crate::BigPictureWords>()
            .invoke_choice_name(row.id.key().into(), current as i32)
            .to_string(),
        Id::Device(_) => ui
            .global::<crate::BigPictureWords>()
            .invoke_choice_name("device-player".into(), current as i32)
            .to_string(),
        Id::Website => brand.get_website_label().to_string(),
        _ => row.value.clone(),
    };
    let label = match &row.id {
        Id::AboutVersion => brand.get_name().to_string(),
        _ => row.label.clone(),
    };
    BigPictureSettingRow {
        key: row.id.key().into(),
        kind: kind_name(&row.kind).into(),
        label: label.into(),
        value: value.into(),
        detail: row.detail.as_str().into(),
        on: row.kind == Kind::Switch(true),
        current: current as i32,
        enabled: row.enabled,
        danger: row.kind == Kind::Action { danger: true },
        active: row.active,
    }
}

impl Controller {
    pub(super) fn big_picture_settings_open(&self) -> bool {
        self.big_picture.get()
            && self
                .ui()
                .is_some_and(|ui| ui.get_screen() == SCREEN_SETTINGS)
    }

    /// What the rows show now, with the About pages' lists as they were read on opening.
    fn big_picture_settings_state(&self, ui: &crate::AppWindow) -> State {
        let settings = self.big_picture_settings.borrow();
        State {
            notes: settings.notes.clone(),
            licenses: settings.licenses.clone(),
            ..state(ui)
        }
    }

    /// Builds the rows again from what Settings holds now, keeping the focus on its row.
    pub(super) fn show_big_picture_settings(&self) {
        let Some(ui) = self.ui() else { return };
        if !self.big_picture_settings_open() {
            self.big_picture_settings.borrow_mut().watch = None;
            return;
        }
        let now = self.big_picture_settings_state(&ui);
        let mut settings = self.big_picture_settings.borrow_mut();
        let settings = &mut *settings;
        settings.focus.section = index(ui.get_settings_section()) % model::SECTIONS;
        let keep = settings.rows.get(settings.focus.row).map(|r| r.id.clone());
        match settings.focus.page {
            Some(i) if settings.focus.section == model::PLAYERS && i != model::SHORTCUTS_PAGE => {
                match &settings.page_device {
                    None => settings.page_device = now.devices.get(i).map(|d| d.key.clone()),
                    Some(key) => {
                        settings.focus.page = now.devices.iter().position(|d| &d.key == key);
                    }
                }
                if settings.focus.page.is_none() {
                    settings.page_device = None;
                }
            }
            _ => settings.page_device = None,
        }
        settings.rows = rows(&now, settings.focus.section, settings.focus.page);
        // A page whose controller or console went away has nothing to show.
        if settings.rows.is_empty() && settings.focus.page.is_some() {
            settings.focus.page = None;
            settings.rows = rows(&now, settings.focus.section, None);
        }
        settings.focus.settle(&settings.rows, keep.as_ref());
        let shown: Vec<BigPictureSettingRow> = settings
            .rows
            .iter()
            .map(|row| shown_row(&ui, &now, row))
            .collect();
        if settings.model.row_count() == shown.len() {
            for (i, row) in shown.into_iter().enumerate() {
                if settings.model.row_data(i).as_ref() != Some(&row) {
                    settings.model.set_row_data(i, row);
                }
            }
        } else {
            settings.model.set_vec(shown);
        }
        let words = ui.global::<crate::BigPictureWords>();
        let page = match (settings.focus.section, settings.focus.page) {
            (_, None) => String::new(),
            (model::PLAYERS, Some(model::SHORTCUTS_PAGE)) => {
                words.invoke_page_name("shortcuts".into()).to_string()
            }
            (model::ABOUT, Some(model::WHATS_NEW_PAGE)) => {
                words.invoke_page_name("whats-new".into()).to_string()
            }
            (model::ABOUT, Some(_)) => words.invoke_page_name("licenses".into()).to_string(),
            (model::PLAYERS, Some(i)) => now
                .devices
                .get(i)
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            (model::CONSOLES, Some(i)) => now
                .consoles
                .get(i)
                .map(|g| g.name.clone())
                .unwrap_or_default(),
            (_, Some(i)) => now.looks.get(i).map(|g| g.name.clone()).unwrap_or_default(),
        };
        ui.set_big_picture_settings_rows(ModelRc::from(settings.model.clone()));
        ui.set_big_picture_settings_page(page.into());
        ui.set_big_picture_settings_in_rows(settings.focus.in_rows);
        ui.set_big_picture_settings_row(settings.focus.row as i32);
        settings.shown = Some(now);
        if settings.watch.is_none() {
            let timer = Timer::default();
            timer.start(TimerMode::Repeated, WATCH_EVERY, || {
                with_controller(|c| c.watch_big_picture_settings());
            });
            settings.watch = Some(timer);
        }
    }

    fn watch_big_picture_settings(&self) {
        let Some(ui) = self.ui() else { return };
        if !self.big_picture_settings_open() {
            self.big_picture_settings.borrow_mut().watch = None;
            return;
        }
        let keyboard = self.osk.borrow().is_open();
        let abandoned = {
            let mut settings = self.big_picture_settings.borrow_mut();
            let typed = settings.typing;
            settings.typing = typed || keyboard;
            settings.editing.is_some() && typed && !keyboard
        };
        if abandoned {
            self.big_picture_settings_editing_closed();
        }
        let now = self.big_picture_settings_state(&ui);
        let changed = self.big_picture_settings.borrow().shown.as_ref() != Some(&now);
        if changed {
            self.show_big_picture_settings();
        }
    }

    /// Reads what the About pages list. The notes' headings are in the language in use, so this
    /// is done again when that changes.
    pub(super) fn read_big_picture_about(&self) {
        let mut settings = self.big_picture_settings.borrow_mut();
        settings.notes = super::whats_new::sections();
        settings.licenses = crate::licenses::notices()
            .into_iter()
            .map(|n| (n.name.to_string(), n.license.to_string()))
            .collect();
    }

    /// Opens on the rows of the section last used, as the desktop page opens on its section.
    pub(super) fn open_big_picture_settings(&self) {
        {
            let mut settings = self.big_picture_settings.borrow_mut();
            settings.focus.in_rows = true;
            settings.focus.page = None;
            settings.focus.row = 0;
            settings.rows.clear();
            settings.choosing = None;
            settings.editing = None;
            settings.page_device = None;
        }
        self.read_big_picture_about();
        if let Some(ui) = self.ui() {
            ui.set_big_picture_settings_choices_open(false);
            ui.set_big_picture_settings_editing("".into());
        }
        self.show_big_picture_settings();
    }

    pub(super) fn open_big_picture_filters(&self) {
        self.open_settings();
        self.big_picture_settings_section_clicked(model::GENERAL);
        let mut settings = self.big_picture_settings.borrow_mut();
        if let Some(i) = settings
            .rows
            .iter()
            .position(|row| row.id == Id::PlayersFilter)
        {
            settings.focus.row = i;
            if let Some(ui) = self.ui() {
                ui.set_big_picture_settings_row(i as i32);
            }
        }
    }

    pub(super) fn big_picture_settings_hints(&self) -> Vec<Hint> {
        let settings = self.big_picture_settings.borrow();
        if settings.choosing.is_some() {
            return vec![Hint::Choose, Hint::Back];
        }
        hints(
            settings.rows.get(settings.focus.row),
            settings.focus.in_rows,
        )
    }

    pub(super) fn big_picture_settings_button(&self, button: u32) {
        if self.big_picture_settings.borrow().choosing.is_some() {
            return self.big_picture_settings_choice_button(button);
        }
        if self.big_picture_settings.borrow().editing.is_some() {
            if button == B {
                self.big_picture_settings_editing_closed();
            }
            return;
        }
        if button == crate::input::START {
            return self.back_to_library();
        }
        let outcome = {
            let mut settings = self.big_picture_settings.borrow_mut();
            let settings = &mut *settings;
            settings.focus.button(button, &settings.rows)
        };
        self.big_picture_settings_outcome(outcome);
    }

    fn big_picture_settings_outcome(&self, outcome: Outcome) {
        let Some(ui) = self.ui() else { return };
        match outcome {
            Outcome::Nothing => {}
            Outcome::Leave => self.back_to_library(),
            Outcome::Moved => {
                let settings = self.big_picture_settings.borrow();
                ui.set_big_picture_settings_in_rows(settings.focus.in_rows);
                ui.set_big_picture_settings_row(settings.focus.row as i32);
            }
            Outcome::Turned => {
                let section = {
                    let mut settings = self.big_picture_settings.borrow_mut();
                    // Another list: the row that had the focus is not to be looked for in it.
                    settings.rows.clear();
                    settings.focus.section as i32
                };
                if ui.get_settings_section() != section {
                    ui.set_settings_section(section);
                    self.settings_section_changed(section);
                }
                self.show_big_picture_settings();
            }
            Outcome::Press(press) => self.big_picture_settings_press(press),
        }
    }

    fn big_picture_settings_press(&self, press: Press) {
        let Some(ui) = self.ui() else { return };
        match press {
            Press::Toggle(id) => self.big_picture_settings_toggle(&ui, &id),
            Press::Step(Id::Volume, by) => {
                let volume = stepped_volume(ui.get_pref_volume().round() as u8, by);
                ui.set_pref_volume(f32::from(volume));
                ui.invoke_prefs_changed();
            }
            Press::Step(id, by) => {
                let row = self.big_picture_settings_row(&id);
                if let Some(Kind::Choice { current, count, .. }) = row.map(|r| r.kind) {
                    if let Some(next) = stepped(current, count, by) {
                        self.big_picture_settings_choose(&ui, &id, next);
                    }
                }
            }
            Press::OpenChoices(id) => {
                let Some(Kind::Choice { current, .. }) =
                    self.big_picture_settings_row(&id).map(|r| r.kind)
                else {
                    return;
                };
                let names = choices(&ui, &state(&ui), &id);
                let rows: Vec<BigPictureListRow> = names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| BigPictureListRow {
                        label: name.as_str().into(),
                        checked: i == current,
                        detail: "".into(),
                    })
                    .collect();
                ui.set_big_picture_settings_choices(ModelRc::new(VecModel::from(rows)));
                ui.set_big_picture_settings_choice_focus(current as i32);
                ui.set_big_picture_settings_choices_open(true);
                self.big_picture_settings.borrow_mut().choosing = Some((id, current));
            }
            Press::Run(id) => self.big_picture_settings_run(&ui, &id),
            Press::Edit(id) => {
                let text = match id {
                    Id::PicoProgram => ui.get_settings_pico8_program(),
                    Id::RaUsername => ui.get_ra_username_input(),
                    Id::RaPassword => ui.get_ra_password_input(),
                    _ => ui.get_settings_library_folder(),
                };
                ui.set_big_picture_settings_editing_text(text);
                ui.set_big_picture_settings_editing(id.key().into());
                let mut settings = self.big_picture_settings.borrow_mut();
                settings.editing = Some(id);
                settings.typing = false;
            }
        }
        self.show_big_picture_settings();
    }

    fn big_picture_settings_row(&self, id: &Id) -> Option<Row> {
        self.big_picture_settings
            .borrow()
            .rows
            .iter()
            .find(|r| &r.id == id)
            .cloned()
    }

    fn big_picture_settings_toggle(&self, ui: &crate::AppWindow, id: &Id) {
        match id {
            Id::PauseUnfocused => ui.set_pref_pause_unfocused(!ui.get_pref_pause_unfocused()),
            Id::Resume => ui.set_pref_resume(!ui.get_pref_resume()),
            Id::Fullscreen => ui.set_pref_fullscreen(!ui.get_pref_fullscreen()),
            Id::Downloaded => {
                ui.invoke_downloaded_only_toggled(!ui.get_downloaded_only());
                return self.refresh_big_picture();
            }
            Id::KeepUnpacked => ui.set_pref_keep_unpacked_discs(!ui.get_pref_keep_unpacked_discs()),
            Id::SplitFullscreen => ui.set_pref_split_fullscreen(!ui.get_pref_split_fullscreen()),
            Id::BigPictureMode => ui.set_pref_big_picture_mode(!ui.get_pref_big_picture_mode()),
            Id::CheckUpdates => ui.set_pref_check_updates(!ui.get_pref_check_updates()),
            Id::AcceptInstalls => ui.set_pref_accept_installs(!ui.get_pref_accept_installs()),
            Id::RaHardcore => {
                ui.set_ra_hardcore(!ui.get_ra_hardcore());
                return ui.invoke_ra_hardcore_changed();
            }
            Id::NintendoLabels => {
                ui.set_pref_nintendo_labels(!ui.get_pref_nintendo_labels());
                return ui.invoke_controller_options_changed();
            }
            Id::StickDpad => {
                ui.set_pref_stick_dpad(!ui.get_pref_stick_dpad());
                return ui.invoke_controller_options_changed();
            }
            _ => return,
        }
        ui.invoke_prefs_changed();
    }

    fn big_picture_settings_choose(&self, ui: &crate::AppWindow, id: &Id, choice: usize) {
        let choice = choice as i32;
        match id {
            Id::ConsoleOrder => {
                ui.set_pref_console_order(choice);
                ui.invoke_prefs_changed();
                return self.refresh_big_picture();
            }
            Id::GameSort => {
                ui.set_sort_index(choice);
                ui.invoke_sort_changed(choice);
                return self.refresh_big_picture();
            }
            Id::PlayersFilter => {
                ui.set_players_index(choice);
                ui.invoke_players_changed(choice);
                return self.refresh_big_picture();
            }
            Id::PicoEmulator => return ui.invoke_pico8_emulator_changed(choice),
            Id::UiScale => ui.set_pref_ui_scale(choice),
            Id::BigPictureScale => ui.set_pref_big_picture_scale(choice),
            Id::Language => ui.set_pref_language(choice),
            Id::Appearance => ui.set_pref_appearance(choice),
            Id::RaPopups => ui.set_pref_achievement_popups(choice),
            Id::RaCorner => ui.set_pref_achievement_corner(choice),
            Id::DevicePlayer(key) => return ui.invoke_assign_player(key.as_str().into(), choice),
            Id::ConsoleOption(g, i) => {
                let option = ui
                    .get_settings_consoles()
                    .row_data(*g)
                    .and_then(|group| group.options.row_data(*i));
                if let Some(option) = option {
                    ui.invoke_console_option_changed(option.key, choice);
                    // The desktop's dropdown remembers what was picked; these rows read the list.
                    self.show_consoles();
                }
                return;
            }
            Id::LookSetting(g, i) => {
                if let Some(console) = ui.get_settings_looks().row_data(*g) {
                    ui.invoke_look_setting_changed(console.slug, *i as i32, choice);
                }
                return;
            }
            _ => return,
        }
        ui.invoke_prefs_changed();
    }

    fn big_picture_settings_run(&self, ui: &crate::AppWindow, id: &Id) {
        match id {
            Id::PairAgain => ui.invoke_pair_again(),
            Id::SignOut => ui.invoke_sign_out(),
            Id::RaSignOut => ui.invoke_ra_sign_out(),
            Id::RaSignIn => {
                ui.invoke_ra_sign_in(ui.get_ra_username_input(), ui.get_ra_password_input());
            }
            Id::DeviceCustomize(key) => ui.invoke_customize(key.as_str().into()),
            Id::ShortcutsCustomize => ui.invoke_customize(super::settings::SHORTCUTS.into()),
            Id::ClearImages => ui.invoke_clear_images(),
            Id::PicoChoose => ui.invoke_choose_pico8_program(),
            Id::PicoClear => ui.invoke_clear_pico8_program(),
            Id::LibraryClear => ui.invoke_clear_library_folder(),
            Id::Update if ui.get_update_in_place() && !ui.get_update_failed() => {
                self.install_update();
            }
            Id::Update => self.download_update(),
            Id::UpdateNotes => self.open_update_notes(),
            Id::SkipUpdate => self.skip_update(),
            Id::DismissUpdate => self.dismiss_update(),
            Id::Website => ui.invoke_open_url(ui.global::<crate::Brand>().get_website()),
            _ => {}
        }
    }

    fn big_picture_settings_choice_button(&self, button: u32) {
        let Some(ui) = self.ui() else { return };
        let count = ui.get_big_picture_settings_choices().row_count();
        let Some((id, focus)) = self.big_picture_settings.borrow().choosing.clone() else {
            return;
        };
        match button {
            UP | DOWN => {
                let next = if button == UP {
                    focus.saturating_sub(1)
                } else {
                    (focus + 1).min(count.saturating_sub(1))
                };
                self.big_picture_settings.borrow_mut().choosing = Some((id, next));
                ui.set_big_picture_settings_choice_focus(next as i32);
            }
            A => self.big_picture_settings_choice_clicked(focus),
            B => self.big_picture_settings_choices_closed(),
            _ => {}
        }
    }

    pub(super) fn big_picture_settings_choice_clicked(&self, choice: usize) {
        let Some(ui) = self.ui() else { return };
        let Some((id, _)) = self.big_picture_settings.borrow_mut().choosing.take() else {
            return;
        };
        ui.set_big_picture_settings_choices_open(false);
        self.big_picture_settings_choose(&ui, &id, choice);
        self.show_big_picture_settings();
    }

    pub(super) fn big_picture_settings_choices_closed(&self) {
        self.big_picture_settings.borrow_mut().choosing = None;
        if let Some(ui) = self.ui() {
            ui.set_big_picture_settings_choices_open(false);
        }
    }

    /// A click on a row puts the focus there and does what A does.
    pub(super) fn big_picture_settings_row_clicked(&self, row: usize) {
        {
            let mut settings = self.big_picture_settings.borrow_mut();
            if settings
                .rows
                .get(row)
                .is_none_or(|r| r.kind == Kind::Heading)
            {
                return;
            }
            settings.focus.in_rows = true;
            settings.focus.row = row;
        }
        self.big_picture_settings_outcome(Outcome::Moved);
        self.big_picture_settings_button(A);
    }

    /// A click on one of a slider's arrows.
    pub(super) fn big_picture_settings_step_clicked(&self, row: usize, by: i32) {
        // Mirrored like the D-pad, so an arrow and the direction it points to agree.
        let button = if (by < 0) != crate::i18n::rtl() {
            crate::input::LEFT
        } else {
            crate::input::RIGHT
        };
        {
            let mut settings = self.big_picture_settings.borrow_mut();
            if settings.rows.get(row).is_none() {
                return;
            }
            settings.focus.in_rows = true;
            settings.focus.row = row;
        }
        self.big_picture_settings_outcome(Outcome::Moved);
        self.big_picture_settings_button(button);
    }

    pub(super) fn big_picture_settings_section_clicked(&self, section: usize) {
        {
            let mut settings = self.big_picture_settings.borrow_mut();
            settings.focus.turn_to(section);
            settings.focus.in_rows = true;
        }
        self.big_picture_settings_outcome(Outcome::Turned);
    }

    pub(super) fn big_picture_settings_text(&self, text: String) {
        let Some(ui) = self.ui() else { return };
        let Some(id) = self.big_picture_settings.borrow_mut().editing.take() else {
            return;
        };
        ui.set_big_picture_settings_editing("".into());
        match id {
            Id::RaUsername => ui.set_ra_username_input(text.into()),
            Id::RaPassword => ui.set_ra_password_input(text.into()),
            Id::PicoProgram => ui.invoke_set_pico8_program(text.into()),
            Id::LibraryFolder => ui.invoke_set_library_folder(text.into()),
            _ => {}
        }
        self.show_big_picture_settings();
    }

    pub(super) fn big_picture_settings_editing_closed(&self) {
        self.big_picture_settings.borrow_mut().editing = None;
        self.osk_close();
        if let Some(ui) = self.ui() {
            ui.set_big_picture_settings_editing("".into());
        }
    }
}
