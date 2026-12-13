//! The rows of Big Picture mode's Settings screen and what a controller button does to them. The words of
//! a fixed row live in the screen itself, looked up by the row's key, where the desktop page's
//! translations already are.

use crate::input::{A, B, DOWN, L, LEFT, R, RIGHT, UP};

pub const SECTIONS: usize = 7;
pub const GENERAL: usize = 0;
pub const ACCOUNT: usize = 1;
pub const PLAYERS: usize = 2;
pub const STORAGE: usize = 3;
pub const CONSOLES: usize = 4;
pub const LOOKS: usize = 5;
/// Only Big Picture mode has this one: the desktop has a window for it.
pub const ABOUT: usize = 6;
/// The pages behind About's rows.
pub const WHATS_NEW_PAGE: usize = 0;
pub const LICENSES_PAGE: usize = 1;
/// The page behind the Shortcuts row, beside one page per controller.
pub const SHORTCUTS_PAGE: usize = usize::MAX;
const VOLUME_STEP: i32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id {
    KeepUnpacked,
    ConsoleOrder,
    PlayersFilter,
    GameSort,
    Downloaded,
    PicoEmulator,
    PicoProgram,
    PicoChoose,
    PicoClear,
    PicoHeading,

    PauseUnfocused,
    Resume,
    Fullscreen,
    SplitFullscreen,
    Volume,
    UiScale,
    BigPictureMode,
    BigPictureScale,
    Language,
    Appearance,
    CheckUpdates,
    SignedInAs,
    Server,
    PairAgain,
    AcceptInstalls,
    SignOut,
    RaHeading,
    RaSignedInAs,
    RaSignOut,
    RaHardcore,
    RaPopups,
    RaCorner,
    RaUsername,
    RaPassword,
    RaSignIn,
    /// A controller, by its key: its place in the list changes as others come and go.
    Device(String),
    DevicePlayer(String),
    DeviceCustomize(String),
    ControllerHeading,
    NintendoLabels,
    StickDpad,
    Shortcuts,
    ShortcutsCustomize,
    Shortcut(usize),
    StorageSize(usize),
    ClearImages,
    LibraryHeading,
    LibraryFolder,
    LibraryClear,
    ConsoleGroup(usize),
    ConsoleOption(usize, usize),
    LookConsole(usize),
    LookSetting(usize, usize),
    AboutVersion,
    WhatsNew,
    Update,
    UpdateNotes,
    SkipUpdate,
    DismissUpdate,
    Licenses,
    Website,
    NoteHeading(usize),
    /// A note, by its section and its place there.
    Note(usize, usize),
    License(usize),
}

impl Id {
    /// What the screen looks a fixed row's words up by.
    pub fn key(&self) -> &'static str {
        match self {
            Self::KeepUnpacked => "keep-unpacked",
            Self::ConsoleOrder => "console-order",
            Self::PlayersFilter => "players-filter",
            Self::GameSort => "game-sort",
            Self::Downloaded => "downloaded",
            Self::PicoEmulator => "pico-emulator",
            Self::PicoProgram => "pico-program",
            Self::PicoChoose => "pico-choose",
            Self::PicoClear => "pico-clear",
            Self::PicoHeading => "pico-heading",
            Self::PauseUnfocused => "pause-unfocused",
            Self::Resume => "resume",
            Self::Fullscreen => "fullscreen",
            Self::SplitFullscreen => "split-fullscreen",
            Self::Volume => "volume",
            Self::UiScale => "ui-scale",
            Self::BigPictureMode => "big-picture-mode",
            Self::BigPictureScale => "big-picture-scale",
            Self::Language => "language",
            Self::Appearance => "appearance",
            Self::CheckUpdates => "check-updates",
            Self::SignedInAs => "signed-in-as",
            Self::Server => "server",
            Self::PairAgain => "pair-again",
            Self::AcceptInstalls => "accept-installs",
            Self::SignOut => "sign-out",
            Self::RaHeading => "ra-heading",
            Self::RaSignedInAs => "ra-signed-in-as",
            Self::RaSignOut => "ra-sign-out",
            Self::RaHardcore => "ra-hardcore",
            Self::RaPopups => "ra-popups",
            Self::RaCorner => "ra-corner",
            Self::RaUsername => "ra-username",
            Self::RaPassword => "ra-password",
            Self::RaSignIn => "ra-sign-in",
            Self::Device(_) => "device",
            Self::DevicePlayer(_) => "device-player",
            Self::DeviceCustomize(_) | Self::ShortcutsCustomize => "customize",
            Self::ControllerHeading => "controller-heading",
            Self::NintendoLabels => "nintendo-labels",
            Self::StickDpad => "stick-dpad",
            Self::Shortcuts => "shortcuts",
            Self::Shortcut(_) => "shortcut",
            Self::StorageSize(_) => "storage-size",
            Self::ClearImages => "clear-images",
            Self::LibraryHeading => "library-heading",
            Self::LibraryFolder => "library-folder",
            Self::LibraryClear => "library-clear",
            Self::ConsoleGroup(_) => "console-group",
            Self::ConsoleOption(..) => "console-option",
            Self::LookConsole(_) => "look-console",
            Self::LookSetting(..) => "look-setting",
            Self::AboutVersion => "about-version",
            Self::WhatsNew => "whats-new",
            Self::UpdateNotes => "update-notes",
            Self::SkipUpdate => "skip-update",
            Self::DismissUpdate => "dismiss-update",
            Self::Update => "update",
            Self::Licenses => "licenses",
            Self::Website => "website",
            Self::NoteHeading(_) => "note-heading",
            Self::Note(..) => "note",
            Self::License(_) => "license",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Switch(bool),
    /// `steps` is whether Left and Right change it, without opening the list.
    Choice {
        current: usize,
        count: usize,
        steps: bool,
    },
    Slider(u8),
    Action {
        danger: bool,
    },
    Text {
        secret: bool,
    },
    Info,
    Submenu(usize),
    Heading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub kind: Kind,
    /// Empty for a fixed row, whose words the screen has.
    pub label: String,
    pub value: String,
    pub detail: String,
    pub enabled: bool,
    /// Marked as the desktop page marks a controller whose button is down.
    pub active: bool,
}

impl Row {
    fn new(id: Id, kind: Kind) -> Self {
        Self {
            id,
            kind,
            label: String::new(),
            value: String::new(),
            detail: String::new(),
            enabled: true,
            active: false,
        }
    }

    fn label(mut self, label: &str) -> Self {
        self.label = label.into();
        self
    }

    fn value(mut self, value: &str) -> Self {
        self.value = value.into();
        self
    }

    fn detail(mut self, detail: &str) -> Self {
        self.detail = detail.into();
        self
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn focusable(&self) -> bool {
        self.kind != Kind::Heading
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Device {
    pub key: String,
    pub name: String,
    pub detail: String,
    pub player: usize,
    pub active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setting {
    pub label: String,
    pub detail: String,
    pub choices: Vec<String>,
    pub current: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub settings: Vec<Setting>,
}

/// Everything the rows show, copied from where the desktop page reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub pause_unfocused: bool,
    pub resume: bool,
    pub fullscreen: bool,
    pub split_fullscreen: bool,
    pub keep_unpacked: bool,
    pub console_order: usize,
    pub players_filter: usize,
    pub game_sort: usize,
    pub downloaded: bool,
    pub pico_emulator: usize,
    pub pico_usable: bool,
    pub pico_set: bool,
    pub pico_path: String,
    pub pico_note: String,
    pub volume: u8,
    pub ui_scale: usize,
    pub big_picture_mode: bool,
    pub big_picture_scale: usize,
    pub scales: Vec<String>,
    pub language: usize,
    pub languages: Vec<String>,
    pub appearance: usize,
    pub check_updates: bool,
    pub user: String,
    pub server: String,
    pub offline: bool,
    pub accept_installs: bool,
    pub ra_signed_in: bool,
    pub ra_user: String,
    pub ra_hardcore: bool,
    pub ra_hardcore_allowed: bool,
    pub ra_popups: usize,
    pub ra_popup_levels: Vec<String>,
    pub ra_corner: usize,
    pub ra_corners: Vec<String>,
    pub ra_username: String,
    pub ra_password: String,
    pub ra_busy: bool,
    pub ra_status: String,
    pub devices: Vec<Device>,
    pub nintendo_labels: bool,
    pub stick_dpad: bool,
    /// Each shortcut as (what it does, its keys).
    pub shortcuts: Vec<(String, String)>,
    /// Each line as (what, its size).
    pub storage: Vec<(String, String)>,
    pub library_folder: String,
    pub library_note: String,
    pub consoles: Vec<Group>,
    pub looks: Vec<Group>,
    pub version: String,
    /// The newer version there is to get, if one is known.
    pub update_version: String,
    pub update_homebrew: bool,
    pub update_install: bool,
    pub update_playing: bool,
    pub update_working: bool,
    pub update_failed: bool,
    pub update_shown: bool,
    pub update_detail: String,
    /// This version's notes: each section as (its title, its notes).
    pub notes: Vec<(String, Vec<String>)>,
    /// Each part RomP is built from as (its name, its licence).
    pub licenses: Vec<(String, String)>,
}

pub const APPEARANCES: usize = 3;
/// Off, then players 1 to 4.
pub const PLAYER_CHOICES: usize = 5;

fn switch(id: Id, on: bool) -> Row {
    Row::new(id, Kind::Switch(on))
}

fn choice(id: Id, current: usize, choices: &[String], steps: bool) -> Row {
    let value = choices.get(current).cloned().unwrap_or_default();
    Row::new(
        id,
        Kind::Choice {
            current,
            count: choices.len(),
            steps,
        },
    )
    .value(&value)
}

fn setting(id: Id, setting: &Setting) -> Row {
    choice(id, setting.current, &setting.choices, true)
        .label(&setting.label)
        .detail(&setting.detail)
}

/// The rows of a section, or of the page behind one of its rows.
pub fn rows(state: &State, section: usize, page: Option<usize>) -> Vec<Row> {
    let named_choice = |id, current, count| {
        Row::new(
            id,
            Kind::Choice {
                current,
                count,
                steps: true,
            },
        )
    };
    let action = |id| Row::new(id, Kind::Action { danger: false });
    match (section, page) {
        (GENERAL, _) => vec![
            switch(Id::PauseUnfocused, state.pause_unfocused),
            switch(Id::Resume, state.resume),
            // Big Picture mode always plays full screen in one window, at its own size.
            switch(Id::Fullscreen, state.fullscreen).enabled(false),
            switch(Id::SplitFullscreen, state.split_fullscreen).enabled(false),
            Row::new(Id::Volume, Kind::Slider(state.volume)).value(&format!("{}%", state.volume)),
            choice(Id::UiScale, state.ui_scale, &state.scales, false).enabled(false),
            switch(Id::BigPictureMode, state.big_picture_mode),
            choice(
                Id::BigPictureScale,
                state.big_picture_scale,
                &state.scales,
                false,
            ),
            choice(Id::Language, state.language, &state.languages, false),
            Row::new(
                Id::Appearance,
                Kind::Choice {
                    current: state.appearance,
                    count: APPEARANCES,
                    steps: true,
                },
            ),
            switch(Id::CheckUpdates, state.check_updates),
            switch(Id::KeepUnpacked, state.keep_unpacked),
            named_choice(Id::ConsoleOrder, state.console_order, 3),
            named_choice(Id::PlayersFilter, state.players_filter, 3),
            named_choice(Id::GameSort, state.game_sort, 3),
            switch(Id::Downloaded, state.downloaded || state.offline).enabled(!state.offline),
        ],
        (ACCOUNT, _) => {
            let mut rows = vec![
                Row::new(Id::SignedInAs, Kind::Info).value(&state.user),
                Row::new(Id::Server, Kind::Info).value(&state.server),
                action(Id::PairAgain).enabled(!state.offline),
                switch(Id::AcceptInstalls, state.accept_installs),
                Row::new(Id::SignOut, Kind::Action { danger: true }),
                Row::new(Id::RaHeading, Kind::Heading),
            ];
            if state.ra_signed_in {
                rows.push(Row::new(Id::RaSignedInAs, Kind::Info).value(&state.ra_user));
                rows.push(action(Id::RaSignOut));
                if state.ra_hardcore_allowed {
                    rows.push(switch(Id::RaHardcore, state.ra_hardcore));
                }
                rows.push(choice(
                    Id::RaPopups,
                    state.ra_popups,
                    &state.ra_popup_levels,
                    true,
                ));
                rows.push(choice(
                    Id::RaCorner,
                    state.ra_corner,
                    &state.ra_corners,
                    true,
                ));
            } else {
                let dots = "•".repeat(state.ra_password.chars().count());
                rows.push(
                    Row::new(Id::RaUsername, Kind::Text { secret: false })
                        .value(&state.ra_username)
                        .enabled(!state.ra_busy),
                );
                rows.push(
                    Row::new(Id::RaPassword, Kind::Text { secret: true })
                        .value(&dots)
                        .enabled(!state.ra_busy),
                );
                rows.push(
                    action(Id::RaSignIn)
                        .detail(&state.ra_status)
                        .enabled(!state.ra_busy),
                );
            }
            rows
        }
        (PLAYERS, None) => {
            let mut rows: Vec<Row> = state
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let mut row = Row::new(Id::Device(d.key.clone()), Kind::Submenu(i))
                        .label(&d.name)
                        .detail(&d.detail);
                    row.active = d.active;
                    row
                })
                .collect();
            rows.push(Row::new(Id::ControllerHeading, Kind::Heading));
            rows.push(switch(Id::NintendoLabels, state.nintendo_labels));
            rows.push(switch(Id::StickDpad, state.stick_dpad));
            rows.push(Row::new(Id::Shortcuts, Kind::Submenu(SHORTCUTS_PAGE)));
            rows
        }
        (PLAYERS, Some(SHORTCUTS_PAGE)) => std::iter::once(action(Id::ShortcutsCustomize))
            .chain(state.shortcuts.iter().enumerate().map(|(i, (what, keys))| {
                Row::new(Id::Shortcut(i), Kind::Info)
                    .label(what)
                    .value(keys)
            }))
            .collect(),
        (PLAYERS, Some(i)) => match state.devices.get(i) {
            Some(device) => vec![
                Row::new(
                    Id::DevicePlayer(device.key.clone()),
                    Kind::Choice {
                        current: device.player,
                        count: PLAYER_CHOICES,
                        steps: true,
                    },
                ),
                action(Id::DeviceCustomize(device.key.clone())),
            ],
            None => Vec::new(),
        },
        (STORAGE, _) => {
            let mut rows: Vec<Row> = state
                .storage
                .iter()
                .enumerate()
                .map(|(i, (what, size))| {
                    Row::new(Id::StorageSize(i), Kind::Info)
                        .label(what)
                        .value(size)
                })
                .collect();
            rows.push(action(Id::ClearImages));
            rows.push(Row::new(Id::LibraryHeading, Kind::Heading));
            rows.push(
                Row::new(Id::LibraryFolder, Kind::Text { secret: false })
                    .value(&state.library_folder)
                    .detail(&state.library_note),
            );
            rows.push(action(Id::LibraryClear).enabled(!state.library_folder.is_empty()));
            rows
        }
        (CONSOLES, None) => {
            let mut rows = groups(&state.consoles, Id::ConsoleGroup);
            rows.extend([
                Row::new(Id::PicoHeading, Kind::Heading),
                named_choice(Id::PicoEmulator, state.pico_emulator, 2).enabled(state.pico_usable),
                Row::new(Id::PicoProgram, Kind::Text { secret: false })
                    .value(&state.pico_path)
                    .detail(&state.pico_note),
                action(Id::PicoChoose),
                action(Id::PicoClear).enabled(state.pico_set),
            ]);
            rows
        }
        (CONSOLES, Some(g)) => settings(&state.consoles, g, |i| Id::ConsoleOption(g, i)),
        (LOOKS, None) => groups(&state.looks, Id::LookConsole),
        (LOOKS, Some(g)) => settings(&state.looks, g, |i| Id::LookSetting(g, i)),
        (ABOUT, None) => {
            let mut rows = vec![
                Row::new(Id::AboutVersion, Kind::Info).value(&state.version),
                Row::new(Id::WhatsNew, Kind::Submenu(WHATS_NEW_PAGE))
                    .enabled(!state.notes.is_empty()),
            ];
            if !state.update_version.is_empty() {
                // Homebrew brings the new version itself: the row only says how.
                let kind = if state.update_homebrew {
                    Kind::Info
                } else {
                    Kind::Action { danger: false }
                };
                rows.push(
                    Row::new(Id::Update, kind)
                        .value(&state.update_version)
                        .detail(&state.update_detail)
                        .enabled(
                            !(state.update_working
                                || state.update_install
                                    && state.update_playing
                                    && !state.update_failed),
                        ),
                );
                if !state.update_working && !state.update_failed {
                    rows.push(action(Id::UpdateNotes));
                    if state.update_shown {
                        rows.push(action(Id::SkipUpdate));
                    }
                }
                if state.update_shown && !state.update_working {
                    rows.push(action(Id::DismissUpdate));
                }
            }
            rows.push(Row::new(Id::Licenses, Kind::Submenu(LICENSES_PAGE)));
            rows.push(action(Id::Website));
            rows
        }
        (ABOUT, Some(WHATS_NEW_PAGE)) => state
            .notes
            .iter()
            .enumerate()
            .flat_map(|(s, (title, notes))| {
                std::iter::once(Row::new(Id::NoteHeading(s), Kind::Heading).label(title)).chain(
                    notes.iter().enumerate().map(move |(i, note)| {
                        // A note is longer than a row: the row in focus is read in full below.
                        Row::new(Id::Note(s, i), Kind::Info)
                            .label(note)
                            .detail(note)
                    }),
                )
            })
            .collect(),
        (ABOUT, Some(LICENSES_PAGE)) => state
            .licenses
            .iter()
            .enumerate()
            .map(|(i, (name, license))| {
                Row::new(Id::License(i), Kind::Info)
                    .label(name)
                    .value(license)
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn groups(groups: &[Group], id: impl Fn(usize) -> Id) -> Vec<Row> {
    groups
        .iter()
        .enumerate()
        .map(|(i, g)| Row::new(id(i), Kind::Submenu(i)).label(&g.name))
        .collect()
}

fn settings(groups: &[Group], group: usize, id: impl Fn(usize) -> Id) -> Vec<Row> {
    groups.get(group).map_or_else(Vec::new, |g| {
        g.settings
            .iter()
            .enumerate()
            .map(|(i, s)| setting(id(i), s))
            .collect()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Toggle(Id),
    /// Move a choice or a slider by this much.
    Step(Id, i32),
    OpenChoices(Id),
    Run(Id),
    Edit(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Moved,
    /// Another section or page: its rows are to be built and the focus settled on them.
    Turned,
    Press(Press),
    Leave,
    Nothing,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    pub section: usize,
    pub in_rows: bool,
    pub row: usize,
    pub page: Option<usize>,
    /// The row a page was opened from, to come back to.
    back: usize,
}

impl Focus {
    /// Puts the focus on a row that can hold it: on `keep` when it is still there, so a list
    /// that rebuilds under the focus doesn't move it, else the nearest one at or after `row`.
    pub fn settle(&mut self, rows: &[Row], keep: Option<&Id>) {
        let kept = keep.and_then(|id| rows.iter().position(|r| &r.id == id));
        if let Some(at) = kept.or_else(|| keep.and_then(|id| heir(id, rows))) {
            self.row = at;
        }
        self.row = self.row.min(rows.len().saturating_sub(1));
        let after = (self.row..rows.len()).find(|i| rows[*i].focusable());
        let before = (0..self.row).rev().find(|i| rows[*i].focusable());
        match after.or(before) {
            Some(row) => self.row = row,
            None => {
                self.row = 0;
                self.in_rows = false;
            }
        }
    }

    pub fn turn_to(&mut self, section: usize) {
        self.section = section % SECTIONS;
        self.page = None;
        self.row = 0;
    }

    fn step_row(&mut self, rows: &[Row], down: bool) -> Outcome {
        let next = if down {
            (self.row + 1..rows.len()).find(|i| rows[*i].focusable())
        } else {
            (0..self.row).rev().find(|i| rows[*i].focusable())
        };
        match next {
            Some(row) => {
                self.row = row;
                Outcome::Moved
            }
            None => Outcome::Nothing,
        }
    }

    pub fn button(&mut self, button: u32, rows: &[Row]) -> Outcome {
        match button {
            L => {
                self.turn_to((self.section + SECTIONS - 1) % SECTIONS);
                return Outcome::Turned;
            }
            R => {
                self.turn_to(self.section + 1);
                return Outcome::Turned;
            }
            _ => {}
        }
        if !self.in_rows {
            return match button {
                UP if self.section > 0 => {
                    self.turn_to(self.section - 1);
                    Outcome::Turned
                }
                DOWN if self.section + 1 < SECTIONS => {
                    self.turn_to(self.section + 1);
                    Outcome::Turned
                }
                RIGHT | A if rows.iter().any(Row::focusable) => {
                    self.in_rows = true;
                    self.settle(rows, None);
                    Outcome::Moved
                }
                B => Outcome::Leave,
                _ => Outcome::Nothing,
            };
        }
        let Some(row) = rows.get(self.row) else {
            return if button == B {
                self.back()
            } else {
                Outcome::Nothing
            };
        };
        match button {
            UP => self.step_row(rows, false),
            DOWN => self.step_row(rows, true),
            B => self.back(),
            LEFT | RIGHT => {
                let by = if button == LEFT { -1 } else { 1 };
                match side_press(row, by) {
                    Some(press) if row.enabled => Outcome::Press(press),
                    Some(_) => Outcome::Nothing,
                    None if button == RIGHT => self.open(row),
                    None if self.page.is_none() => {
                        self.in_rows = false;
                        Outcome::Moved
                    }
                    None => Outcome::Nothing,
                }
            }
            A if !row.enabled => Outcome::Nothing,
            A => match &row.kind {
                Kind::Switch(_) => Outcome::Press(Press::Toggle(row.id.clone())),
                Kind::Choice { .. } => Outcome::Press(Press::OpenChoices(row.id.clone())),
                Kind::Action { .. } => Outcome::Press(Press::Run(row.id.clone())),
                Kind::Text { .. } => Outcome::Press(Press::Edit(row.id.clone())),
                Kind::Submenu(_) => self.open(row),
                Kind::Slider(_) | Kind::Info | Kind::Heading => Outcome::Nothing,
            },
            _ => Outcome::Nothing,
        }
    }

    fn open(&mut self, row: &Row) -> Outcome {
        let Kind::Submenu(page) = row.kind else {
            return Outcome::Nothing;
        };
        self.back = self.row;
        self.page = Some(page);
        self.row = 0;
        Outcome::Turned
    }

    fn back(&mut self) -> Outcome {
        if self.page.take().is_some() {
            self.row = self.back;
            Outcome::Turned
        } else {
            Outcome::Leave
        }
    }
}

/// Where the focus goes when its row is no longer there. Signing in to RetroAchievements, or out
/// of it, swaps the rows under their heading for others: the focus goes to the first of those,
/// not to whatever now has the old row's place.
fn heir(lost: &Id, rows: &[Row]) -> Option<usize> {
    let retroachievements = matches!(
        lost,
        Id::RaSignedInAs
            | Id::RaSignOut
            | Id::RaHardcore
            | Id::RaPopups
            | Id::RaCorner
            | Id::RaUsername
            | Id::RaPassword
            | Id::RaSignIn
    );
    let heading = rows.iter().position(|r| r.id == Id::RaHeading)?;
    (retroachievements && heading + 1 < rows.len()).then_some(heading + 1)
}

/// What Left or Right does to a row that has a use for them.
fn side_press(row: &Row, by: i32) -> Option<Press> {
    match row.kind {
        Kind::Switch(_) => Some(Press::Toggle(row.id.clone())),
        Kind::Choice { steps: true, .. } => Some(Press::Step(row.id.clone(), by)),
        Kind::Slider(_) => Some(Press::Step(row.id.clone(), by * VOLUME_STEP)),
        _ => None,
    }
}

/// Where a step takes a choice: it stops at both ends.
pub fn stepped(current: usize, count: usize, by: i32) -> Option<usize> {
    let next = current as i64 + i64::from(by);
    (next >= 0 && (next as usize) < count && next as usize != current).then_some(next as usize)
}

pub fn stepped_volume(volume: u8, by: i32) -> u8 {
    (i32::from(volume) + by).clamp(0, 100) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Change,
    Choose,
    Adjust,
    Select,
    Type,
    Open,
    Back,
    Section,
}

/// The hints for where the focus is, most useful first.
pub fn hints(row: Option<&Row>, in_rows: bool) -> Vec<Hint> {
    let mut hints = Vec::new();
    match row.filter(|r| in_rows && r.enabled).map(|r| &r.kind) {
        Some(Kind::Switch(_)) => hints.push(Hint::Change),
        Some(Kind::Choice { steps, .. }) => {
            hints.push(Hint::Choose);
            if *steps {
                hints.push(Hint::Adjust);
            }
        }
        Some(Kind::Slider(_)) => hints.push(Hint::Adjust),
        Some(Kind::Action { .. }) => hints.push(Hint::Select),
        Some(Kind::Text { .. }) => hints.push(Hint::Type),
        Some(Kind::Submenu(_)) => hints.push(Hint::Open),
        Some(Kind::Info | Kind::Heading) => {}
        None if !in_rows => hints.push(Hint::Open),
        None => {}
    }
    hints.push(Hint::Back);
    hints.push(Hint::Section);
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            scales: vec!["1×".into(), "1.5×".into(), "2×".into()],
            languages: vec!["System".into(), "English".into(), "Français".into()],
            ra_popup_levels: vec!["All".into(), "Few".into()],
            ra_corners: vec!["Top".into(), "Bottom".into()],
            volume: 80,
            devices: vec![
                Device {
                    key: "pad".into(),
                    name: "Pro Controller".into(),
                    player: 1,
                    ..Device::default()
                },
                Device {
                    key: "keyboard".into(),
                    name: "Keyboard".into(),
                    ..Device::default()
                },
            ],
            shortcuts: vec![("Pause".into(), "P".into())],
            storage: vec![("Games".into(), "2 GB".into())],
            consoles: vec![Group {
                name: "PlayStation".into(),
                settings: vec![Setting {
                    label: "Emulator core".into(),
                    choices: vec!["Beetle".into(), "SwanStation".into()],
                    ..Setting::default()
                }],
            }],
            ..State::default()
        }
    }

    fn ids(rows: &[Row]) -> Vec<Id> {
        rows.iter().map(|r| r.id.clone()).collect()
    }

    fn in_rows(section: usize) -> Focus {
        Focus {
            section,
            in_rows: true,
            ..Focus::default()
        }
    }

    #[test]
    fn general_lists_the_desktop_pages_settings_in_its_order() {
        use Id::*;
        assert_eq!(
            ids(&rows(&state(), GENERAL, None)),
            [
                PauseUnfocused,
                Resume,
                Fullscreen,
                SplitFullscreen,
                Volume,
                UiScale,
                BigPictureMode,
                BigPictureScale,
                Language,
                Appearance,
                CheckUpdates,
                KeepUnpacked,
                ConsoleOrder,
                PlayersFilter,
                GameSort,
                Downloaded
            ]
        );
    }

    fn about() -> State {
        State {
            version: "1.2.3".into(),
            notes: vec![
                ("New".into(), vec!["A thing.".into(), "Another.".into()]),
                ("Fixed".into(), vec!["A fix.".into()]),
            ],
            licenses: vec![("slint".into(), "GPL-3.0".into())],
            ..state()
        }
    }

    #[test]
    fn about_says_the_version_and_offers_the_notes_and_licenses() {
        use Id::*;
        let rows = rows(&about(), ABOUT, None);
        assert_eq!(ids(&rows), [AboutVersion, WhatsNew, Licenses, Website]);
        assert_eq!(
            (rows[0].kind.clone(), rows[0].value.as_str()),
            (Kind::Info, "1.2.3")
        );
        assert_eq!(rows[1].kind, Kind::Submenu(WHATS_NEW_PAGE));
        assert_eq!(rows[2].kind, Kind::Submenu(LICENSES_PAGE));
        assert_eq!(rows[3].kind, Kind::Action { danger: false });
    }

    #[test]
    fn a_version_with_no_notes_has_none_to_open() {
        let mut s = about();
        s.notes.clear();
        let rows = rows(&s, ABOUT, None);
        assert!(!rows[1].enabled);
        assert!(rows[2].enabled);
    }

    #[test]
    fn a_newer_version_is_downloaded_from_its_row_unless_homebrew_brings_it() {
        let mut s = about();
        s.update_version = "1.3.0".into();
        let row = |s: &State| rows(s, ABOUT, None)[2].clone();
        assert_eq!(row(&s).id, Id::Update);
        assert_eq!(row(&s).value, "1.3.0");
        assert_eq!(row(&s).kind, Kind::Action { danger: false });
        s.update_install = true;
        s.update_playing = true;
        assert!(!row(&s).enabled);
        s.update_failed = true;
        assert!(row(&s).enabled);
        s.update_working = true;
        assert!(!row(&s).enabled);
        assert!(!ids(&rows(&s, ABOUT, None)).contains(&Id::UpdateNotes));
        s.update_homebrew = true;
        assert_eq!(row(&s).kind, Kind::Info);
    }

    #[test]
    fn the_notes_are_a_page_of_headings_and_notes_read_in_full_below() {
        let rows = rows(&about(), ABOUT, Some(WHATS_NEW_PAGE));
        assert_eq!(
            ids(&rows),
            [
                Id::NoteHeading(0),
                Id::Note(0, 0),
                Id::Note(0, 1),
                Id::NoteHeading(1),
                Id::Note(1, 0)
            ]
        );
        assert_eq!(
            (rows[0].kind.clone(), rows[0].label.as_str()),
            (Kind::Heading, "New")
        );
        assert_eq!(rows[1].kind, Kind::Info);
        assert_eq!(
            (rows[1].label.as_str(), rows[1].detail.as_str()),
            ("A thing.", "A thing.")
        );
    }

    #[test]
    fn the_licenses_are_a_page_of_names_and_their_licences() {
        let rows = rows(&about(), ABOUT, Some(LICENSES_PAGE));
        assert_eq!(ids(&rows), [Id::License(0)]);
        assert_eq!(
            (rows[0].label.as_str(), rows[0].value.as_str()),
            ("slint", "GPL-3.0")
        );
    }

    #[test]
    fn about_is_the_last_section_and_the_shoulders_wrap_around_it() {
        let mut focus = in_rows(LOOKS);
        assert_eq!(focus.button(R, &[]), Outcome::Turned);
        assert_eq!(focus.section, ABOUT);
        assert_eq!(focus.button(R, &[]), Outcome::Turned);
        assert_eq!(focus.section, GENERAL);
        assert_eq!(focus.button(L, &[]), Outcome::Turned);
        assert_eq!(focus.section, ABOUT);
    }

    #[test]
    fn signing_in_or_out_of_retroachievements_leaves_the_focus_under_its_heading() {
        let mut s = state();
        let signed_out = rows(&s, ACCOUNT, None);
        let mut focus = in_rows(ACCOUNT);
        focus.row = signed_out
            .iter()
            .position(|r| r.id == Id::RaSignIn)
            .unwrap();
        s.ra_signed_in = true;
        let signed_in = rows(&s, ACCOUNT, None);
        focus.settle(&signed_in, Some(&Id::RaSignIn));
        assert_eq!(signed_in[focus.row].id, Id::RaSignedInAs);
        focus.row = signed_in
            .iter()
            .position(|r| r.id == Id::RaSignOut)
            .unwrap();
        focus.settle(&signed_out, Some(&Id::RaSignOut));
        assert_eq!(signed_out[focus.row].id, Id::RaUsername);
        // A row that is still there keeps the focus, and other lost rows keep their place.
        focus.settle(&signed_out, Some(&Id::SignOut));
        assert_eq!(signed_out[focus.row].id, Id::SignOut);
        focus.row = 2;
        focus.settle(&signed_out, Some(&Id::Device("gone".into())));
        assert_eq!(focus.row, 2);
    }

    #[test]
    fn redrawing_choices_are_picked_from_the_list_only() {
        let rows = rows(&state(), GENERAL, None);
        let steps = |id: Id| match rows.iter().find(|r| r.id == id).unwrap().kind {
            Kind::Choice { steps, .. } => steps,
            _ => panic!("not a choice"),
        };
        assert!(!steps(Id::UiScale) && !steps(Id::BigPictureScale) && !steps(Id::Language));
        assert!(steps(Id::Appearance));
    }

    #[test]
    fn retroachievements_rows_follow_being_signed_in() {
        let mut s = state();
        let out = ids(&rows(&s, ACCOUNT, None));
        assert_eq!(
            out[5..],
            [Id::RaHeading, Id::RaUsername, Id::RaPassword, Id::RaSignIn]
        );
        s.ra_signed_in = true;
        let signed_in = ids(&rows(&s, ACCOUNT, None));
        assert_eq!(
            signed_in[5..],
            [
                Id::RaHeading,
                Id::RaSignedInAs,
                Id::RaSignOut,
                Id::RaPopups,
                Id::RaCorner
            ]
        );
        s.ra_hardcore_allowed = true;
        assert!(ids(&rows(&s, ACCOUNT, None)).contains(&Id::RaHardcore));
    }

    #[test]
    fn the_password_never_shows() {
        let mut s = state();
        s.ra_password = "hunter2".into();
        let rows = rows(&s, ACCOUNT, None);
        let row = rows.iter().find(|r| r.id == Id::RaPassword).unwrap();
        assert_eq!(row.value, "•••••••");
    }

    #[test]
    fn settings_for_desktop_mode_cannot_be_changed_from_the_big_picture() {
        let rows = rows(&state(), GENERAL, None);
        for id in [Id::Fullscreen, Id::SplitFullscreen, Id::UiScale] {
            let at = rows.iter().position(|r| r.id == id).unwrap();
            assert!(!rows[at].enabled);
            let mut focus = in_rows(GENERAL);
            focus.row = at;
            assert_eq!(focus.button(A, &rows), Outcome::Nothing);
            assert_eq!(focus.button(RIGHT, &rows), Outcome::Nothing);
        }
        assert!(
            rows.iter()
                .find(|r| r.id == Id::BigPictureScale)
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn pairing_again_needs_the_server() {
        let mut s = state();
        s.offline = true;
        let rows = rows(&s, ACCOUNT, None);
        let row = rows.iter().find(|r| r.id == Id::PairAgain).unwrap();
        assert!(!row.enabled);
        let mut focus = in_rows(ACCOUNT);
        focus.row = 2;
        assert_eq!(focus.button(A, &rows), Outcome::Nothing);
    }

    #[test]
    fn players_open_a_page_per_controller_and_one_for_shortcuts() {
        let s = state();
        let top = rows(&s, PLAYERS, None);
        assert_eq!(
            ids(&top),
            [
                Id::Device("pad".into()),
                Id::Device("keyboard".into()),
                Id::ControllerHeading,
                Id::NintendoLabels,
                Id::StickDpad,
                Id::Shortcuts
            ]
        );
        assert_eq!(
            ids(&rows(&s, PLAYERS, Some(1))),
            [
                Id::DevicePlayer("keyboard".into()),
                Id::DeviceCustomize("keyboard".into())
            ]
        );
        assert_eq!(
            ids(&rows(&s, PLAYERS, Some(SHORTCUTS_PAGE))),
            [Id::ShortcutsCustomize, Id::Shortcut(0)]
        );
        assert!(
            rows(&s, PLAYERS, Some(9)).is_empty(),
            "a controller that went away"
        );
    }

    #[test]
    fn consoles_drill_down_to_their_options() {
        let s = state();
        assert_eq!(
            ids(&rows(&s, CONSOLES, None)),
            [
                Id::ConsoleGroup(0),
                Id::PicoHeading,
                Id::PicoEmulator,
                Id::PicoProgram,
                Id::PicoChoose,
                Id::PicoClear
            ]
        );
        let options = rows(&s, CONSOLES, Some(0));
        assert_eq!(options[0].id, Id::ConsoleOption(0, 0));
        assert_eq!(options[0].value, "Beetle");
        assert_eq!(options[0].label, "Emulator core");
    }

    #[test]
    fn clearing_the_library_folder_needs_one() {
        let mut s = state();
        let clear = |s: &State| {
            rows(s, STORAGE, None)
                .into_iter()
                .find(|r| r.id == Id::LibraryClear)
                .unwrap()
                .enabled
        };
        assert!(!clear(&s));
        s.library_folder = "/mnt/romm".into();
        assert!(clear(&s));
    }

    #[test]
    fn up_and_down_skip_headings_and_stop_at_the_ends() {
        let rows = rows(&state(), ACCOUNT, None);
        let mut focus = in_rows(ACCOUNT);
        assert_eq!(focus.button(UP, &rows), Outcome::Nothing);
        focus.row = 4;
        assert_eq!(focus.button(DOWN, &rows), Outcome::Moved);
        assert_eq!(rows[focus.row].id, Id::RaUsername, "past the heading");
        assert_eq!(focus.button(UP, &rows), Outcome::Moved);
        assert_eq!(rows[focus.row].id, Id::SignOut);
        focus.row = rows.len() - 1;
        assert_eq!(focus.button(DOWN, &rows), Outcome::Nothing);
    }

    #[test]
    fn a_presses_each_kind_of_row() {
        let rows = rows(&state(), GENERAL, None);
        let press = |row: usize| {
            let mut focus = in_rows(GENERAL);
            focus.row = row;
            focus.button(A, &rows)
        };
        assert_eq!(press(0), Outcome::Press(Press::Toggle(Id::PauseUnfocused)));
        assert_eq!(press(4), Outcome::Nothing, "a slider has no A");
        assert_eq!(press(8), Outcome::Press(Press::OpenChoices(Id::Language)));
        let account = super::rows(&state(), ACCOUNT, None);
        let mut focus = in_rows(ACCOUNT);
        focus.row = 4;
        assert_eq!(
            focus.button(A, &account),
            Outcome::Press(Press::Run(Id::SignOut))
        );
        focus.row = 6;
        assert_eq!(
            focus.button(A, &account),
            Outcome::Press(Press::Edit(Id::RaUsername))
        );
        focus.row = 0;
        assert_eq!(
            focus.button(A, &account),
            Outcome::Nothing,
            "nothing to change"
        );
    }

    #[test]
    fn left_and_right_change_what_they_can_and_else_leave_the_rows() {
        let rows = rows(&state(), GENERAL, None);
        let side = |row: usize, button: u32| {
            let mut focus = in_rows(GENERAL);
            focus.row = row;
            (focus.button(button, &rows), focus.in_rows)
        };
        assert_eq!(
            side(0, LEFT).0,
            Outcome::Press(Press::Toggle(Id::PauseUnfocused))
        );
        assert_eq!(side(4, RIGHT).0, Outcome::Press(Press::Step(Id::Volume, 5)));
        assert_eq!(side(4, LEFT).0, Outcome::Press(Press::Step(Id::Volume, -5)));
        assert_eq!(
            side(9, RIGHT).0,
            Outcome::Press(Press::Step(Id::Appearance, 1))
        );
        assert_eq!(
            side(8, LEFT),
            (Outcome::Moved, false),
            "Language only from its list"
        );
        assert_eq!(side(8, RIGHT), (Outcome::Nothing, true));
    }

    #[test]
    fn the_section_column_turns_sections_and_enters_the_rows() {
        let rows = rows(&state(), GENERAL, None);
        let mut focus = Focus::default();
        assert_eq!(focus.button(UP, &rows), Outcome::Nothing);
        assert_eq!(focus.button(DOWN, &rows), Outcome::Turned);
        assert_eq!(focus.section, ACCOUNT);
        assert_eq!(focus.button(RIGHT, &rows), Outcome::Moved);
        assert!(focus.in_rows);
        focus.in_rows = false;
        assert_eq!(focus.button(B, &rows), Outcome::Leave);
        focus.section = ABOUT;
        assert_eq!(focus.button(DOWN, &rows), Outcome::Nothing);
        assert_eq!(focus.button(A, &[]), Outcome::Nothing, "no rows to enter");
    }

    #[test]
    fn the_shoulders_turn_sections_from_anywhere_and_wrap() {
        let mut focus = in_rows(GENERAL);
        focus.row = 3;
        assert_eq!(focus.button(L, &[]), Outcome::Turned);
        assert_eq!((focus.section, focus.row, focus.in_rows), (ABOUT, 0, true));
        focus.page = Some(0);
        assert_eq!(focus.button(R, &[]), Outcome::Turned);
        assert_eq!((focus.section, focus.page), (GENERAL, None));
    }

    #[test]
    fn a_page_opens_from_its_row_and_b_comes_back_to_it() {
        let s = state();
        let top = rows(&s, PLAYERS, None);
        let mut focus = in_rows(PLAYERS);
        focus.row = 1;
        assert_eq!(focus.button(A, &top), Outcome::Turned);
        assert_eq!((focus.page, focus.row), (Some(1), 0));
        let page = rows(&s, PLAYERS, focus.page);
        assert_eq!(
            focus.button(LEFT, &page),
            Outcome::Press(Press::Step(Id::DevicePlayer("keyboard".into()), -1))
        );
        focus.row = 1;
        assert_eq!(
            focus.button(LEFT, &page),
            Outcome::Nothing,
            "a page has no column beside it"
        );
        assert_eq!(focus.button(B, &page), Outcome::Turned);
        assert_eq!((focus.page, focus.row), (None, 1));
        assert_eq!(focus.button(B, &top), Outcome::Leave);
    }

    #[test]
    fn focus_follows_its_row_through_a_rebuild() {
        let mut s = state();
        let mut focus = in_rows(PLAYERS);
        focus.row = 3;
        let kept = rows(&s, PLAYERS, None)[3].id.clone();
        s.devices.push(Device::default());
        let rebuilt = rows(&s, PLAYERS, None);
        focus.settle(&rebuilt, Some(&kept));
        assert_eq!(rebuilt[focus.row].id, Id::NintendoLabels);
    }

    #[test]
    fn focus_stays_on_its_controller_when_an_earlier_one_goes() {
        let mut s = state();
        let mut focus = in_rows(PLAYERS);
        focus.row = 1;
        let kept = rows(&s, PLAYERS, None)[1].id.clone();
        s.devices.remove(0);
        let rebuilt = rows(&s, PLAYERS, None);
        focus.settle(&rebuilt, Some(&kept));
        assert_eq!(rebuilt[focus.row].id, Id::Device("keyboard".into()));
    }

    #[test]
    fn focus_never_rests_on_a_heading_or_past_the_end() {
        let mut s = state();
        let mut focus = in_rows(ACCOUNT);
        focus.row = 99;
        s.ra_signed_in = true;
        let rows = rows(&s, ACCOUNT, None);
        focus.settle(&rows, Some(&Id::LibraryClear));
        assert_eq!(rows[focus.row].id, Id::RaCorner, "clamped to the last row");
        focus.row = 5;
        focus.settle(&rows, None);
        assert_eq!(rows[focus.row].id, Id::RaSignedInAs, "off the heading");
        focus.settle(&[], None);
        assert!(!focus.in_rows, "no rows, so the column has the focus");
    }

    #[test]
    fn choices_and_volume_stop_at_their_ends() {
        assert_eq!(stepped(0, 3, 1), Some(1));
        assert_eq!(stepped(2, 3, 1), None);
        assert_eq!(stepped(0, 3, -1), None);
        assert_eq!(stepped_volume(98, 5), 100);
        assert_eq!(stepped_volume(3, -5), 0);
    }

    #[test]
    fn hints_fit_the_row_in_focus() {
        let rows = rows(&state(), GENERAL, None);
        assert_eq!(
            hints(Some(&rows[0]), true),
            [Hint::Change, Hint::Back, Hint::Section]
        );
        assert_eq!(
            hints(Some(&rows[4]), true),
            [Hint::Adjust, Hint::Back, Hint::Section]
        );
        assert_eq!(
            hints(Some(&rows[8]), true),
            [Hint::Choose, Hint::Back, Hint::Section]
        );
        assert_eq!(
            hints(Some(&rows[9]), true),
            [Hint::Choose, Hint::Adjust, Hint::Back, Hint::Section]
        );
        assert_eq!(
            hints(Some(&rows[0]), false),
            [Hint::Open, Hint::Back, Hint::Section]
        );
    }
}
