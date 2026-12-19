use crate::gamepads::Gamepads;
use crate::input::{self, map_key, Command, Controls, KeyAction};
use crate::mapping::{Hotkey, Mappings};
use crate::paths;
use crate::players::{Assignments, KEYBOARD};
use crate::ports;
use crate::prefs::Preferences;
use crate::restore::{Observed, Placement};
use crate::session::{Session, SessionConfig, SessionEvent};
use crate::GameWindow;
use crate::{LookRow, PortRow};
use anyhow::Context;
use romp_proto::msg::{AppMsg, RunnerMsg};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use slint::{ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;
use tr::tr;

pub type MissingKey = Box<dyn FnOnce(&GameWindow)>;
pub type SavePorts = Box<dyn Fn(Vec<(u8, u32)>)>;
pub type VolumeChanged = Box<dyn Fn(u8)>;
pub type PopupsChanged = Box<dyn Fn(u8, u8)>;
pub type SavePlacement = Box<dyn Fn(usize, &Observed)>;
pub type ScreenshotTaken = Box<dyn Fn(PathBuf)>;

/// How a console is drawn, and where the player's changes to it are kept.
pub struct LookOptions {
    pub platform: String,
    pub choice: crate::looks::Choice,
    pub shaders: PathBuf,
    pub changed: Box<dyn Fn(crate::looks::Choice)>,
}
type Saved = Result<PathBuf, String>;

/// How a game's Vulkan graphics let it down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphicsFailure {
    /// The runner said so, and why.
    Reported(String),
    /// The runner died without a word before showing a frame, as a graphics driver can make it.
    Unconfirmed,
}

pub type GraphicsFailed = Box<dyn Fn(GraphicsFailure)>;

pub struct GameOptions {
    pub core: PathBuf,
    pub rom: PathBuf,
    pub save_dir: PathBuf,
    pub states_dir: PathBuf,
    pub title: String,
    pub jit: bool,
    pub vulkan: bool,
    /// A run in which the emulator may install a system.
    pub install_system: bool,
    /// Where the game's disc stays once unpacked from an archive, when the player keeps them.
    pub disc_cache: Option<PathBuf>,
    /// Told when Vulkan fails, for a game that can be played again without it; the game then
    /// closes by itself.
    pub graphics_failed: Option<GraphicsFailed>,
    pub missing_key: Option<MissingKey>,
    pub first_frame: Box<dyn Fn()>,
    pub options: Vec<(String, String)>,
    pub split_screens: bool,
    /// The part of the frame's width beside the bottom screen, on each side, when it is
    /// narrower than the top one, as on the 3DS.
    pub bottom_inset: f32,
    /// The game's art, for behind both screens when they share a window.
    pub backdrop: Option<std::path::PathBuf>,
    pub gamepads: Rc<RefCell<Gamepads>>,
    pub players: Rc<RefCell<Assignments>>,
    pub prefs: Preferences,
    pub load_slot: Option<u8>,
    pub auto_state: bool,
    /// Whether the emulator's save states bring a game back; without them there are no slots.
    pub states: bool,
    pub mappings: Rc<RefCell<Mappings>>,
    pub nintendo: bool,
    pub mouse: bool,
    pub computer: bool,
    pub port_devices: Vec<(u8, u32)>,
    pub save_ports: SavePorts,
    pub volume_changed: VolumeChanged,
    pub popups_changed: PopupsChanged,
    pub placements: Vec<Option<Placement>>,
    pub save_placement: SavePlacement,
    pub screenshot_taken: ScreenshotTaken,
    pub achievements: Option<crate::achievements::popups::Launch>,
    pub look: Option<LookOptions>,
    pub smoke: Option<crate::smoke::Smoke>,
}

pub struct CoreGame {
    game: Rc<Game>,
    _timer: Timer,
}

pub enum RunningGame {
    Core(CoreGame),
    External(crate::external::Running),
}

impl RunningGame {
    pub fn wait_exit(&self, timeout: Duration) -> bool {
        match self {
            Self::Core(core) => core.game.session.borrow().wait_exit(timeout),
            Self::External(running) => running.wait_exit(timeout),
        }
    }

    pub fn apply_prefs(&self, prefs: &Preferences) {
        if let Self::Core(core) = self {
            core.game.apply_prefs(prefs);
        }
    }

    pub fn save_placements(&self) {
        if let Self::Core(core) = self {
            core.game.save_placements();
        }
    }

    /// Shows a line in the game's window for long enough to read.
    pub fn notify(&self, text: &str) {
        if let Self::Core(core) = self {
            flash_for(core.game.primary(), text.to_string(), NOTICE_FOR);
        }
    }
}

pub fn run(
    core: PathBuf,
    rom: PathBuf,
    jit: bool,
    vulkan: bool,
    smoke: Option<PathBuf>,
) -> anyhow::Result<()> {
    let core_id = core
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix("_libretro"))
        .map(str::to_owned);
    let states = core_id.as_deref().is_none_or(crate::cores::saves_states);
    // Played as RomP plays it, except in a smoke test, which checks the emulator on its own.
    let as_romp = core_id.as_deref().filter(|_| smoke.is_none());
    let (smoke, outcome) = match smoke {
        Some(dir) => {
            let (mut smoke, outcome) =
                crate::smoke::Smoke::new(dir.clone(), std::time::Instant::now());
            if !states {
                smoke.skip_states();
            }
            (Some(smoke), Some((outcome, dir)))
        }
        None => (None, None),
    };
    let rom =
        dunce::canonicalize(&rom).with_context(|| format!("ROM not found: {}", rom.display()))?;
    let title = rom
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let save_dir = paths::data_dir()
        .join("saves")
        .join(paths::local_save_dir_name(&rom));
    let game = launch(
        GameOptions {
            screenshot_taken: Box::new(|_| {}),
            achievements: None,
            look: std::env::var("ROMP_PLATFORM")
                .ok()
                .map(|platform| LookOptions {
                    choice: crate::looks::default_choice(&platform),
                    platform,
                    shaders: paths::shaders_dir(),
                    changed: Box::new(|_| {}),
                }),
            smoke,
            core,
            rom,
            states_dir: save_dir.clone(),
            save_dir,
            title,
            jit,
            vulkan,
            install_system: false,
            disc_cache: None,
            graphics_failed: None,
            missing_key: None,
            first_frame: Box::new(|| {}),
            options: as_romp.map_or_else(Vec::new, |id| crate::cores::default_options(id, vulkan)),
            split_screens: as_romp.is_some_and(crate::cores::splits_screens),
            bottom_inset: as_romp.map_or(0.0, crate::cores::bottom_inset),
            backdrop: None,
            gamepads: Rc::new(RefCell::new(Gamepads::new())),
            players: Rc::default(),
            prefs: Preferences::default(),
            load_slot: None,
            auto_state: states,
            states,
            mappings: Rc::default(),
            nintendo: false,
            mouse: false,
            computer: false,
            port_devices: Vec::new(),
            save_ports: Box::new(|_| {}),
            volume_changed: Box::new(|_| {}),
            popups_changed: Box::new(|_, _| {}),
            placements: Vec::new(),
            save_placement: Box::new(|_, _| {}),
        },
        |_, _| {},
        || {},
    )?;
    slint::run_event_loop()?;
    game.wait_exit(Duration::from_secs(4));
    let Some((outcome, dir)) = outcome else {
        return Ok(());
    };
    let result = outcome
        .borrow_mut()
        .take()
        .unwrap_or_else(|| Err("the window closed before it finished".into()));
    crate::smoke::report(&dir, &result);
    result.map_err(|reason| anyhow::anyhow!("smoke test failed: {reason}"))
}

pub type CoreIdentity = (String, String);

const RESUME_GRACE: Duration = Duration::from_secs(20);
const NOTICE_FOR: Duration = Duration::from_secs(8);

/// Whether the runner's end looks like a graphics driver taking it down: on Vulkan, before any
/// frame, with no error of its own, and not while loading a save that could be to blame.
fn died_early_on_vulkan(
    vulkan: bool,
    said_why: bool,
    frame_shown: bool,
    code: Option<i32>,
    failed_resume: bool,
) -> bool {
    vulkan && !said_why && !frame_shown && code != Some(0) && !failed_resume
}

struct Game {
    session: RefCell<Session>,
    windows: Vec<GameWindow>,
    /// Both screens show in the first window, and the second is hidden.
    stacked: Cell<bool>,
    split_fullscreen: bool,
    /// The picture on screen is to be shown again, as its windows changed.
    redraw: Cell<bool>,
    shading: Vec<Rc<RefCell<crate::shading::Shading>>>,
    look: RefCell<Option<LookOptions>>,
    look_open: Cell<bool>,
    look_focus: Cell<i32>,
    controls: RefCell<Controls>,
    paused: Cell<bool>,
    menu_open: Cell<bool>,
    focus_paused: Cell<bool>,
    pause_unfocused: Cell<bool>,
    finish: Rc<dyn Fn()>,
    open_controllers: Box<dyn Fn()>,
    mappings: Rc<RefCell<Mappings>>,
    menu_focus: Cell<i32>,
    pad_buttons: Cell<u16>,
    menu_combo: Cell<bool>,
    mouse_captured: Cell<bool>,
    mouse_buttons: Cell<u8>,
    always_mouse: bool,
    port_options: RefCell<Vec<ports::Options>>,
    port_devices: RefCell<Vec<u32>>,
    discs: Cell<Option<Discs>>,
    rumble: RefCell<crate::rumble::Rumble>,
    saved_ports: Vec<(u8, u32)>,
    save_ports: SavePorts,
    volume: Cell<u8>,
    volume_changed: VolumeChanged,
    popups: Cell<u8>,
    corner: Cell<u8>,
    popups_changed: PopupsChanged,
    achievements_focus: Cell<i32>,
    save_placement: SavePlacement,
    computer: bool,
    held_keys: RefCell<HashSet<u32>>,
    modifiers: Cell<u16>,
    rotation: Cell<u8>,
    bottom_inset: f32,
    aim: Cell<(i16, i16)>,
    title: String,
    screenshot_dir: PathBuf,
    screenshot_wanted: Cell<bool>,
    screenshots: (
        std::sync::mpsc::Sender<Saved>,
        std::sync::mpsc::Receiver<Saved>,
    ),
    screenshot_taken: ScreenshotTaken,
    achievements: RefCell<Option<crate::achievements::popups::Link>>,
    achievements_open: Cell<bool>,
    smoke: Option<RefCell<crate::smoke::Smoke>>,
    _awake: crate::awake::Awake,
    achievement_list: RefCell<Vec<romp_proto::msg::AchievementInfo>>,
    hardcore: Cell<bool>,
    states: bool,
    states_dir: PathBuf,
    slots_open: Cell<bool>,
    slots_focus: Cell<u8>,
    slots_load: Cell<bool>,
    thumbnail_wanted: Cell<Option<u8>>,
    thumbnail_frame: Cell<u32>,
    recent_thumbnail: RefCell<Option<image::RgbaImage>>,
    thumbnails: (std::sync::mpsc::Sender<u8>, std::sync::mpsc::Receiver<u8>),
}

const MENU_RESUME: i32 = 0;
const MENU_PAUSE: i32 = 1;
const MENU_RESTART: i32 = 2;
const MENU_SAVE_STATES: i32 = 3;
const MENU_LOOK: i32 = 4;
const MENU_VOLUME: i32 = 5;
const MENU_FULLSCREEN: i32 = 6;
const MENU_SCREENSHOT: i32 = 7;
const MENU_ACHIEVEMENTS: i32 = 8;
const MENU_CONTROLLERS: i32 = 9;
const MENU_PORTS_START: i32 = 10;
const ACHIEVEMENT_ROW: f32 = 52.0;
const VOLUME_STEP: i32 = 10;
/// How often, in frames, the small picture kept for the automatic save is refreshed.
const THUMBNAIL_EVERY: u32 = 120;

/// A game's discs, as its emulator reports them, and the one that's in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Discs {
    count: u32,
    current: u32,
}

impl Discs {
    fn stepped(self, step: i32) -> u32 {
        (i64::from(self.current) + i64::from(step)).rem_euclid(i64::from(self.count)) as u32
    }
}

/// The menu row that changes discs, after the controller ports, for games with more than one.
fn disc_row(discs: Option<Discs>, ports: usize) -> Option<i32> {
    discs
        .filter(|d| d.count > 1)
        .map(|_| MENU_PORTS_START + ports as i32)
}

const MENU_ROW: [i32; 3] = [MENU_RESUME, MENU_PAUSE, MENU_RESTART];

fn menu_move(focus: i32, button: u32, items: i32) -> Option<i32> {
    let directional = matches!(button, input::UP | input::DOWN | input::LEFT | input::RIGHT);
    if focus < 0 {
        return directional.then_some(MENU_RESUME);
    }
    if let Some(c) = MENU_ROW.iter().position(|&i| i == focus) {
        return match button {
            input::LEFT => Some(MENU_ROW[c.saturating_sub(1)]),
            input::RIGHT => Some(MENU_ROW[(c + 1).min(2)]),
            input::UP => Some(focus),
            input::DOWN => Some(MENU_SAVE_STATES),
            _ => None,
        };
    }
    match button {
        input::UP if focus == MENU_SAVE_STATES => Some(MENU_RESUME),
        input::UP => Some((focus - 1).max(0)),
        input::DOWN => Some((focus + 1).min(items - 1)),
        _ => None,
    }
}

/// Moves between the Save and Load buttons of the 2×2 grid of save slots, stopping at its
/// edges and skipping Load on slots that can't be loaded.
fn slot_button_move(
    slot: u8,
    load: bool,
    button: u32,
    loadable: impl Fn(u8) -> bool,
) -> (u8, bool) {
    let (row, col) = ((slot.max(1) - 1) / 2, (slot.max(1) - 1) % 2);
    let at = |row: u8, column: u8| (row * 2 + column / 2 + 1, column % 2 == 1);
    let usable = |(slot, load): (u8, bool)| !load || loadable(slot);
    let column = col * 2 + u8::from(load);
    let found = match button {
        input::LEFT => (0..column).rev().map(|c| at(row, c)).find(|f| usable(*f)),
        input::RIGHT => (column + 1..4).map(|c| at(row, c)).find(|f| usable(*f)),
        input::UP | input::DOWN => {
            let row = if button == input::UP { 0 } else { 1 };
            let (slot, load) = at(row, column);
            Some((slot, load && loadable(slot)))
        }
        _ => None,
    };
    found.unwrap_or((slot, load))
}

/// Command-W on a Mac, which Slint reports as Control there, and Control-W elsewhere.
fn closes_window(text: &str, mods: crate::mapping::Mods) -> bool {
    mods.ctrl && !mods.alt && !mods.meta && matches!(text, "w" | "W" | "\u{17}")
}

fn stepped_volume(volume: u8, delta: i32) -> u8 {
    let volume = i32::from(volume);
    let stepped = if delta > 0 {
        (volume / VOLUME_STEP + 1) * VOLUME_STEP
    } else if volume % VOLUME_STEP != 0 {
        volume / VOLUME_STEP * VOLUME_STEP
    } else {
        volume - VOLUME_STEP
    };
    stepped.clamp(0, 100) as u8
}

impl Game {
    fn primary(&self) -> &GameWindow {
        &self.windows[0]
    }

    fn save_placements(&self) {
        for (i, window) in self.windows.iter().enumerate() {
            if window.window().is_visible() {
                (self.save_placement)(i, &Observed::of(window.window()));
            }
        }
    }

    fn send(&self, msg: &AppMsg) {
        self.session.borrow_mut().send(msg);
    }

    fn run_commands(&self, commands: Vec<Command>) {
        for command in commands {
            match command {
                Command::Send(AppMsg::LoadSlot(slot)) => self.load_slot(slot),
                Command::Send(AppMsg::SaveSlot(slot)) => self.save_slot(slot),
                Command::Send(msg) => self.send(&msg),
                Command::Menu => self.toggle_menu(),
                Command::TogglePause => self.set_paused(!self.paused.get()),
                Command::ToggleFullscreen => self.toggle_fullscreen(),
                Command::Screenshot => self.screenshot_wanted.set(true),
                Command::SlotChanged(slot) => self.show_slot(slot),
            }
        }
    }

    fn capture_mouse(&self, on: bool) {
        if self.mouse_captured.replace(on) == on {
            return;
        }
        crate::mouse::capture(self.primary().window(), on);
        self.primary().set_mouse_captured(on);
        self.release_mouse_buttons();
        if on {
            let key = if self.computer { "F12" } else { "Esc" };
            flash(
                self.primary(),
                tr!("Mouse captured. Press {key} to release it.", key),
            );
        }
    }

    fn release_mouse_buttons(&self) {
        self.mouse_buttons.set(0);
        self.send(&AppMsg::Mouse {
            dx: 0,
            dy: 0,
            buttons: 0,
        });
    }

    fn pointer(&self, u: f32, v: f32, pressed: bool, bottom_half: bool) {
        let (u, v) = crate::rotation::unrotate_point(u, v, self.rotation.get());
        let inset = if bottom_half { self.bottom_inset } else { 0.0 };
        let (x, y) = input::pointer_coords(u, v, bottom_half, inset);
        self.aim.set((x, y));
        self.send(&AppMsg::Pointer { x, y, pressed });
    }

    fn mouse_button(&self, bit: i32, pressed: bool) {
        let Ok(bit) = u8::try_from(bit) else { return };
        let buttons = if pressed {
            self.mouse_buttons.get() | bit
        } else {
            self.mouse_buttons.get() & !bit
        };
        self.mouse_buttons.set(buttons);
        if self.primary().get_lightgun_mode() {
            let (x, y) = self.aim.get();
            self.send(&AppMsg::Pointer {
                x,
                y,
                pressed: buttons & 1 != 0,
            });
        }
        self.send(&AppMsg::Mouse {
            dx: 0,
            dy: 0,
            buttons,
        });
    }

    fn send_mouse_motion(&self) {
        if !self.mouse_captured.get() {
            return;
        }
        let (dx, dy) = crate::mouse::take_motion();
        let (dx, dy) = crate::rotation::unrotate_delta(dx, dy, self.rotation.get());
        if (dx, dy) != (0, 0) {
            self.send(&AppMsg::Mouse {
                dx,
                dy,
                buttons: self.mouse_buttons.get(),
            });
        }
    }

    fn set_paused(&self, paused: bool) {
        if paused {
            self.capture_mouse(false);
            self.release_keys();
            let released = self.controls.borrow_mut().release_all();
            self.run_commands(released);
        }
        self.paused.set(paused);
        self.send(&AppMsg::Pause(paused));
        for window in &self.windows {
            window.set_paused(paused);
        }
    }

    /// The menu key closes an open list first, then the menu.
    fn toggle_menu(&self) {
        if self.achievements_open.get() {
            self.close_achievements();
        } else if self.slots_open.get() {
            self.close_slots();
        } else if self.look_open.get() {
            self.close_look();
        } else {
            self.set_menu(!self.menu_open.get());
        }
    }

    fn set_menu(&self, open: bool) {
        // The menu covers the game, so a button let go over it never reaches the game. Held through
        // a restart, the left button stops an Amiga booting from its disk.
        self.release_mouse_buttons();
        self.menu_open.set(open);
        self.set_menu_focus(-1);
        self.primary().set_menu_open(open);
        self.focus_paused.set(false);
        self.set_paused(open);
    }

    fn toggle_fullscreen(&self) {
        self.set_fullscreen(!self.primary().window().is_fullscreen());
    }

    /// Two windows can't both fill one display, so there both screens share the first window,
    /// unless each is to fill a display of its own.
    fn set_fullscreen(&self, fullscreen: bool) {
        let primary = self.primary();
        primary.window().set_fullscreen(fullscreen);
        primary.set_fullscreen(fullscreen);
        let Some(second) = self.windows.get(1) else {
            return;
        };
        if self.split_fullscreen {
            second.window().set_fullscreen(fullscreen);
            return;
        }
        self.stacked.set(fullscreen);
        self.redraw.set(true);
        primary.set_backdrop_shown(fullscreen);
        let _ = if fullscreen {
            second.hide()
        } else {
            second.show()
        };
    }

    /// Saves the frame on screen off the UI thread; `screenshot_saved` picks up the result.
    fn capture(&self, rgba: &[u8], shown: Option<(u32, u32, f32)>) {
        let Some((width, height, aspect)) = shown else {
            return flash(self.primary(), tr!("The game hasn't drawn anything yet"));
        };
        let (pixels, width, height) =
            crate::rotation::rotate(rgba, width, height, self.rotation.get());
        let dir = self.screenshot_dir.clone();
        let title = self.title.clone();
        let done = self.screenshots.0.clone();
        std::thread::spawn(move || {
            let saved = crate::screenshot::image(&pixels, width, height, aspect)
                .ok_or_else(|| "the picture was incomplete".to_string())
                .and_then(|picture| {
                    crate::screenshot::save(&dir, &title, std::time::SystemTime::now(), &picture)
                        .map_err(|e| e.to_string())
                });
            let _ = done.send(saved);
        });
    }

    fn screenshot_saved(&self) {
        while let Ok(saved) = self.screenshots.1.try_recv() {
            match saved {
                Ok(path) => {
                    flash(self.primary(), tr!("Screenshot saved"));
                    (self.screenshot_taken)(path);
                }
                Err(e) => flash(self.primary(), tr!("Couldn't save the screenshot: {e}", e)),
            }
        }
    }

    fn show_achievements(&self, now: std::time::Instant) {
        let polled = self.achievements.borrow_mut().as_mut().map(|l| l.poll(now));
        let Some(polled) = polled else {
            return;
        };
        for reply in &polled.replies {
            self.send(reply);
        }
        if polled.new_badges && self.achievements_open.get() {
            self.show_achievement_rows();
        }
        let chip = polled.chip.clone().unwrap_or_default();
        if self.primary().get_chip_text() != chip.as_str() {
            self.primary().set_chip_text(chip.into());
        }
        let overlay = self
            .achievements
            .borrow_mut()
            .as_mut()
            .and_then(|l| l.overlay(now));
        if let Some(overlay) = overlay {
            let ui = self.primary();
            ui.set_trackers(ModelRc::new(VecModel::from(
                overlay
                    .trackers
                    .into_iter()
                    .map(slint::SharedString::from)
                    .collect::<Vec<_>>(),
            )));
            ui.set_challenge_badges(ModelRc::new(VecModel::from(overlay.challenges)));
            match overlay.progress {
                Some(progress) => {
                    ui.set_progress_title(progress.title.into());
                    ui.set_progress_detail(progress.detail.into());
                    ui.set_has_progress_badge(progress.badge.is_some());
                    ui.set_progress_badge(progress.badge.unwrap_or_default());
                }
                None => ui.set_progress_title("".into()),
            }
        }
        let ui = self.primary();
        match polled.view {
            Some(view) => {
                let changed = ui.get_toast_title() != view.title.as_str()
                    || ui.get_toast_detail() != view.detail.as_str();
                if changed || ui.get_toast_has_badge() != view.badge.is_some() {
                    ui.set_toast_title(view.title.into());
                    ui.set_toast_detail(view.detail.into());
                    ui.set_toast_has_badge(view.badge.is_some());
                    ui.set_toast_badge(view.badge.unwrap_or_default());
                }
            }
            None if !ui.get_toast_title().is_empty() => ui.set_toast_title("".into()),
            None => {}
        }
    }

    /// Draws every window with the console's look, and shows it in the menu.
    fn apply_look(&self) {
        let look = self.look.borrow();
        let Some(options) = look.as_ref() else {
            for (window, shading) in self.windows.iter().zip(&self.shading) {
                shading.borrow_mut().set_stages(Vec::new());
                show_plain(window, &shading.borrow());
            }
            return;
        };
        let choice = options.choice;
        let stages = crate::looks::stages(&choice, &options.platform, &options.shaders);
        let rows: Vec<LookRow> = crate::looks::rows(&choice, &options.platform)
            .into_iter()
            .map(|row| LookRow {
                label: crate::i18n::translate(crate::looks::row_label(row)).into(),
                value: crate::i18n::translate(crate::looks::row_value(
                    &choice,
                    &options.platform,
                    row,
                ))
                .into(),
            })
            .collect();
        let rows = ModelRc::new(VecModel::from(rows));
        for (window, shading) in self.windows.iter().zip(&self.shading) {
            shading.borrow_mut().set_stages(stages.clone());
            if !shading.borrow().active() {
                show_plain(window, &shading.borrow());
            }
            match choice.look {
                crate::looks::Look::Sharp => window.set_sharp(true),
                crate::looks::Look::Smooth => window.set_sharp(false),
                _ => {}
            }
            window.set_look_label(crate::i18n::translate(crate::looks::label(choice.look)).into());
            window.set_look_rows(rows.clone());
            window.window().request_redraw();
        }
    }

    fn look_rows(&self) -> Vec<crate::looks::Row> {
        self.look
            .borrow()
            .as_ref()
            .map(|l| crate::looks::rows(&l.choice, &l.platform))
            .unwrap_or_default()
    }

    fn open_look(&self) {
        if self.look.borrow().is_none() {
            return;
        }
        self.look_open.set(true);
        self.focus_look(0);
        self.primary().set_look_open(true);
        self.primary().window().request_redraw();
    }

    fn close_look(&self) {
        self.look_open.set(false);
        self.primary().set_look_open(false);
    }

    fn focus_look(&self, row: i32) {
        self.look_focus.set(row);
        self.primary().set_look_focus(row);
    }

    /// Steps one of the look panel's rows left or right.
    fn step_look(&self, row: i32, delta: i32) {
        let Some(row) = usize::try_from(row)
            .ok()
            .and_then(|i| self.look_rows().get(i).copied())
        else {
            return;
        };
        {
            let mut look = self.look.borrow_mut();
            let Some(options) = look.as_mut() else {
                return;
            };
            crate::looks::step(&mut options.choice, &options.platform, row, delta);
            (options.changed)(options.choice);
        }
        self.apply_look();
        if self.look_focus.get() >= self.look_rows().len() as i32 {
            self.focus_look(0);
        }
    }

    /// Says so when the emulator can't save states, and then does nothing.
    fn without_states(&self) -> bool {
        if !self.states {
            flash(self.primary(), tr!("This emulator can't save states"));
        }
        !self.states
    }

    fn open_slots(&self) {
        if self.without_states() {
            return;
        }
        self.slots_open.set(true);
        self.slots_focus.set(self.controls.borrow().slot());
        self.slots_load.set(false);
        self.show_slots();
        self.primary().set_slots_open(true);
    }

    fn close_slots(&self) {
        self.slots_open.set(false);
        self.primary().set_slots_open(false);
    }

    fn focus_slot(&self, slot: u8, load: bool) {
        self.slots_focus.set(slot.clamp(1, input::SLOTS));
        self.slots_load.set(load);
        let ui = self.primary();
        ui.set_slots_focus(i32::from(self.slots_focus.get()));
        ui.set_slots_focus_load(load);
    }

    fn loadable(&self, slot: u8) -> bool {
        !self.hardcore.get()
            && crate::slots::read(&self.states_dir, [slot])
                .first()
                .is_some_and(|info| !info.is_empty())
    }

    fn show_slots(&self) {
        let now = std::time::SystemTime::now();
        let current = self.controls.borrow().slot();
        let cards: Vec<crate::SlotCard> = crate::slots::read(&self.states_dir, 1..=input::SLOTS)
            .iter()
            .map(|info| crate::slots::card(info, now, Some(current)))
            .collect();
        let ui = self.primary();
        ui.set_slot_cards(ModelRc::new(VecModel::from(cards)));
        ui.set_slots_focus(i32::from(self.slots_focus.get()));
        ui.set_slots_focus_load(self.slots_load.get());
    }

    /// Saves to `slot`, which becomes the current one, with a picture of the game as it is now.
    fn save_slot(&self, slot: u8) {
        if self.without_states() {
            return;
        }
        self.controls.borrow_mut().set_slot(slot);
        self.thumbnail_wanted.set(Some(slot));
        self.send(&AppMsg::SaveSlot(slot));
    }

    fn load_from(&self, slot: u8) {
        let saved = crate::slots::read(&self.states_dir, [slot]);
        if saved.first().is_none_or(crate::slots::SlotInfo::is_empty) {
            return;
        }
        self.controls.borrow_mut().set_slot(slot);
        self.load_slot(slot);
        if !self.hardcore.get() {
            self.close_slots();
            self.set_menu(false);
        }
    }

    /// Writes a slot's picture off the UI thread; `thumbnail_written` hears when it's there.
    fn write_thumbnail(&self, slot: u8, picture: image::RgbaImage) {
        let path = crate::slots::thumbnail_path(&self.states_dir, slot);
        let done = self.thumbnails.0.clone();
        std::thread::spawn(move || {
            if let Err(e) = picture.save_with_format(&path, image::ImageFormat::Png) {
                tracing::warn!("saving the picture for slot {slot}: {e}");
            }
            let _ = done.send(slot);
        });
    }

    fn take_thumbnails(&self, rgba: &[u8], shown: Option<(u32, u32, f32)>, frame: u32) {
        let wanted = self.thumbnail_wanted.take();
        let due = frame != self.thumbnail_frame.get() && frame.is_multiple_of(THUMBNAIL_EVERY);
        if wanted.is_none() && !due {
            return;
        }
        self.thumbnail_frame.set(frame);
        let Some((width, height, aspect)) = shown else {
            return;
        };
        let turns = self.rotation.get();
        let (pixels, width, height) = if turns.is_multiple_of(4) {
            (std::borrow::Cow::Borrowed(rgba), width, height)
        } else {
            let (rotated, w, h) = crate::rotation::rotate(rgba, width, height, turns);
            (std::borrow::Cow::Owned(rotated), w, h)
        };
        let Some(picture) = crate::slots::thumbnail(&pixels, width, height, aspect) else {
            return;
        };
        if let Some(slot) = wanted {
            self.write_thumbnail(slot, picture.clone());
        }
        *self.recent_thumbnail.borrow_mut() = Some(picture);
    }

    fn thumbnail_written(&self) {
        let mut any = false;
        while self.thumbnails.1.try_recv().is_ok() {
            any = true;
        }
        if any && self.slots_open.get() {
            self.show_slots();
        }
    }

    /// The automatic save made on quitting gets the most recent picture of the game.
    fn write_auto_thumbnail(&self) {
        if let Some(picture) = self.recent_thumbnail.borrow_mut().take() {
            self.write_thumbnail(crate::slots::AUTO, picture);
        }
    }

    /// Hardcore mode never loads a state; the runner refuses too, this explains why nothing happened.
    fn load_slot(&self, slot: u8) {
        if self.without_states() {
            return;
        }
        if self.hardcore.get() {
            return flash(
                self.primary(),
                tr!("Loading states is off in hardcore mode"),
            );
        }
        self.send(&AppMsg::LoadSlot(slot));
    }

    fn open_achievements(&self) {
        if self.achievements.borrow().is_none() {
            return;
        }
        self.achievements_open.set(true);
        self.focus_achievements(0);
        self.send(&AppMsg::ListAchievements);
        let ui = self.primary();
        ui.set_achievements_scroll(0.0);
        ui.set_achievements_open(true);
        self.show_achievement_rows();
    }

    fn smoke_step(&self, step: crate::smoke::Step) {
        match step {
            crate::smoke::Step::Wait => {}
            crate::smoke::Step::SaveState => self.save_slot(crate::smoke::SLOT),
            crate::smoke::Step::Finish => (self.finish)(),
        }
    }

    /// Shows how much RetroAchievements may show over the game, and where.
    fn apply_popups(&self) {
        use crate::achievements::popups::{Level, CORNERS, LEVELS};
        if let Some(link) = self.achievements.borrow_mut().as_mut() {
            link.set_level(Level::from_index(self.popups.get()));
        }
        let label = |list: &[&str], i: u8| {
            crate::i18n::translate(list.get(usize::from(i)).copied().unwrap_or("")).into()
        };
        for window in &self.windows {
            window.set_popups_label(label(&LEVELS, self.popups.get()));
            window.set_corner_label(label(&CORNERS, self.corner.get()));
            window.set_achievement_corner(i32::from(self.corner.get()));
        }
    }

    fn step_popups(&self, delta: i32) {
        let levels = crate::achievements::popups::LEVELS.len() as i32;
        let level = (i32::from(self.popups.get()) + delta).clamp(0, levels - 1);
        self.popups.set(level as u8);
        self.popups_saved();
    }

    fn step_corner(&self, delta: i32) {
        let corners = crate::achievements::popups::CORNERS.len() as i32;
        let corner = (i32::from(self.corner.get()) + delta).rem_euclid(corners);
        self.corner.set(corner as u8);
        self.popups_saved();
    }

    fn popups_saved(&self) {
        self.apply_popups();
        (self.popups_changed)(self.popups.get(), self.corner.get());
    }

    /// Moves between the panel's popup settings (0 and 1) and its list (2).
    fn focus_achievements(&self, focus: i32) {
        self.achievements_focus.set(focus);
        self.primary().set_achievements_focus(focus);
    }

    fn close_achievements(&self) {
        self.achievements_open.set(false);
        self.primary().set_achievements_open(false);
    }

    fn scroll_achievements(&self, rows: f32) {
        let ui = self.primary();
        let max = -(self.achievement_list.borrow().len() as f32 * ACHIEVEMENT_ROW);
        let scroll =
            (ui.get_achievements_scroll() - rows * ACHIEVEMENT_ROW).clamp(max.min(0.0), 0.0);
        ui.set_achievements_scroll(scroll);
    }

    fn achievement_list_arrived(&self, list: Vec<romp_proto::msg::AchievementInfo>) {
        let list = crate::achievements::without_notices(list);
        let label = crate::achievements::summary(&list);
        if let Some(link) = self.achievements.borrow_mut().as_mut() {
            for a in &list {
                link.want_badge(crate::achievements::badge_url(a));
            }
        }
        *self.achievement_list.borrow_mut() = list;
        for window in &self.windows {
            window.set_achievements_label(label.clone().into());
        }
        if self.achievements_open.get() {
            self.show_achievement_rows();
        }
    }

    fn show_achievement_rows(&self) {
        let link = self.achievements.borrow();
        let mut rows: Vec<crate::AchievementRow> = self
            .achievement_list
            .borrow()
            .iter()
            .map(|a| {
                let badge = link
                    .as_ref()
                    .and_then(|l| l.badge(crate::achievements::badge_url(a)));
                let note = link.as_ref().and_then(|l| l.session_note(&a.title));
                crate::AchievementRow {
                    title: a.title.clone().into(),
                    detail: crate::achievements::row_detail(a).into(),
                    has_badge: badge.is_some(),
                    badge: badge.unwrap_or_default(),
                    unlocked: a.unlocked,
                    note: crate::i18n::translate(note.unwrap_or_default()).into(),
                }
            })
            .collect();
        // What happened while playing comes first.
        rows.sort_by_key(|row| row.note.is_empty());
        self.primary()
            .set_achievement_rows(ModelRc::new(VecModel::from(rows)));
    }

    fn show_slot(&self, slot: u8) {
        flash(self.primary(), tr!("Save slot {slot}", slot));
    }

    fn set_menu_focus(&self, focus: i32) {
        self.menu_focus.set(focus);
        self.primary().set_menu_focus(focus);
    }

    fn menu_items(&self) -> i32 {
        let ports = self.pickable_ports().len();
        MENU_PORTS_START + ports as i32 + i32::from(self.disc_row().is_some()) + 1
    }

    fn disc_row(&self) -> Option<i32> {
        disc_row(self.discs.get(), self.pickable_ports().len())
    }

    fn set_discs(&self, discs: Discs) {
        self.discs.set(Some(discs));
        let label = if discs.count > 1 {
            tr!("{} of {}", discs.current + 1, discs.count)
        } else {
            String::new()
        };
        self.primary().set_disc_label(label.into());
    }

    fn step_disc(&self, step: i32) {
        if let Some(discs) = self.discs.get().filter(|d| d.count > 1) {
            self.send(&AppMsg::ChangeDisc(discs.stepped(step)));
        }
    }

    fn pickable_ports(&self) -> Vec<usize> {
        ports::pickable(&self.port_options.borrow())
    }

    fn port_row(&self, item: i32) -> Option<usize> {
        let row = usize::try_from(item - MENU_PORTS_START).ok()?;
        self.pickable_ports().get(row).copied()
    }

    fn set_ports(&self, offered: Vec<ports::Options>) {
        tracing::debug!(?offered, "controller ports");
        let devices: Vec<u32> = offered
            .iter()
            .enumerate()
            .map(|(port, options)| {
                let saved = self
                    .saved_ports
                    .iter()
                    .find(|(p, _)| usize::from(*p) == port)
                    .map(|(_, d)| *d);
                ports::choose(options, saved)
            })
            .collect();
        for (port, device) in devices.iter().enumerate() {
            if *device != ports::JOYPAD {
                self.send(&AppMsg::PortDevice {
                    port: port as u8,
                    device: *device,
                });
            }
        }
        *self.port_options.borrow_mut() = offered;
        *self.port_devices.borrow_mut() = devices;
        self.refresh_ports();
    }

    fn cycle_port(&self, port: usize, step: i32) {
        let device = {
            let options = self.port_options.borrow();
            let Some(options) = options.get(port) else {
                return;
            };
            let current = self
                .port_devices
                .borrow()
                .get(port)
                .copied()
                .unwrap_or(ports::JOYPAD);
            ports::cycle(options, current, step)
        };
        if let Some(slot) = self.port_devices.borrow_mut().get_mut(port) {
            *slot = device;
        }
        self.send(&AppMsg::PortDevice {
            port: port as u8,
            device,
        });
        let chosen = self
            .port_devices
            .borrow()
            .iter()
            .enumerate()
            .map(|(p, d)| (p as u8, *d))
            .collect();
        (self.save_ports)(chosen);
        self.refresh_ports();
    }

    fn refresh_ports(&self) {
        let devices = self.port_devices.borrow().clone();
        let mouse = self.always_mouse || ports::uses_mouse(&devices);
        let gun = !mouse && ports::uses_lightgun(&devices);
        if !mouse {
            self.capture_mouse(false);
        }
        let rows: Vec<PortRow> = {
            let options = self.port_options.borrow();
            self.pickable_ports()
                .into_iter()
                .map(|port| PortRow {
                    label: tr!("Port {}", port + 1).into(),
                    device: ports::name_of(&options[port], devices[port]).into(),
                })
                .collect()
        };
        for window in &self.windows {
            window.set_mouse_mode(mouse);
            window.set_lightgun_mode(gun);
        }
        self.primary().set_ports(ModelRc::new(VecModel::from(rows)));
    }

    fn activate(&self, item: i32) {
        if let Some(port) = self.port_row(item) {
            return self.cycle_port(port, 1);
        }
        if Some(item) == self.disc_row() {
            return self.step_disc(1);
        }
        if item == self.menu_items() - 1 {
            return (self.finish)();
        }
        match item {
            MENU_RESUME => self.set_menu(false),
            MENU_PAUSE => self.set_paused(!self.paused.get()),
            MENU_RESTART => self.restart(),
            MENU_SAVE_STATES => self.open_slots(),
            MENU_LOOK => self.open_look(),
            MENU_VOLUME => self.step_volume(1),
            MENU_FULLSCREEN => self.toggle_fullscreen(),
            MENU_SCREENSHOT => self.screenshot_wanted.set(true),
            MENU_ACHIEVEMENTS => self.open_achievements(),
            MENU_CONTROLLERS => (self.open_controllers)(),
            _ => {}
        }
    }

    fn restart(&self) {
        self.send(&AppMsg::Reset);
        self.set_menu(false);
    }

    fn step_volume(&self, delta: i32) {
        let volume = stepped_volume(self.volume.get(), delta);
        self.volume.set(volume);
        self.send(&AppMsg::Volume(volume));
        for window in &self.windows {
            window.set_volume(i32::from(volume));
        }
        (self.volume_changed)(volume);
    }

    fn menu_button(&self, button: u32) {
        let button = crate::mapping::as_seen(button, crate::i18n::rtl());
        if self.look_open.get() {
            let rows = self.look_rows().len() as i32;
            let focus = self.look_focus.get();
            match button {
                input::UP => self.focus_look((focus - 1).max(0)),
                input::DOWN => self.focus_look((focus + 1).min(rows - 1)),
                input::LEFT => self.step_look(focus, -1),
                input::RIGHT => self.step_look(focus, 1),
                input::A | input::B | input::START => self.close_look(),
                _ => {}
            }
            return;
        }
        if self.slots_open.get() {
            let (focus, load) = (self.slots_focus.get(), self.slots_load.get());
            match button {
                input::LEFT | input::RIGHT | input::UP | input::DOWN => {
                    let (slot, load) =
                        slot_button_move(focus, load, button, |slot| self.loadable(slot));
                    self.focus_slot(slot, load);
                }
                input::A | input::START if load => self.load_from(focus),
                input::A | input::START => self.save_slot(focus),
                input::B => self.close_slots(),
                _ => {}
            }
            return;
        }
        if self.achievements_open.get() {
            let focus = self.achievements_focus.get();
            let step = if button == input::LEFT { -1 } else { 1 };
            match button {
                input::UP if focus == 2 && self.primary().get_achievements_scroll() >= 0.0 => {
                    self.focus_achievements(1);
                }
                input::UP if focus == 2 => self.scroll_achievements(-1.0),
                input::UP => self.focus_achievements((focus - 1).max(0)),
                input::DOWN if focus == 2 => self.scroll_achievements(1.0),
                input::DOWN => self.focus_achievements(focus + 1),
                input::LEFT | input::RIGHT if focus == 0 => self.step_popups(step),
                input::LEFT | input::RIGHT if focus == 1 => self.step_corner(step),
                input::B | input::A | input::START => self.close_achievements(),
                _ => {}
            }
            return;
        }
        let focus = self.menu_focus.get();
        if let Some(next) = menu_move(focus, button, self.menu_items()) {
            return self.set_menu_focus(next);
        }
        let step = if button == input::LEFT { -1 } else { 1 };
        match button {
            input::LEFT | input::RIGHT => {
                if let Some(port) = self.port_row(focus) {
                    self.cycle_port(port, step);
                } else if Some(focus) == self.disc_row() {
                    self.step_disc(step);
                } else if focus == MENU_VOLUME {
                    self.step_volume(step);
                }
            }
            input::A | input::START => self.activate(focus.max(0)),
            input::B => self.set_menu(false),
            _ => {}
        }
    }

    fn pads(&self, inputs: &[crate::gamepads::PadInput]) {
        let buttons = inputs.iter().fold(0u16, |b, p| b | p.menu.buttons);
        let pressed = buttons & !self.pad_buttons.replace(buttons);
        if !self.primary().get_failure().is_empty() {
            failure_input(self.primary(), pressed);
            return;
        }
        let combo = inputs.iter().any(|p| p.opens_menu);
        if combo && !self.menu_combo.get() {
            self.toggle_menu();
        }
        self.menu_combo.set(combo);
        if self.menu_open.get() {
            for (button, _) in crate::mapping::BUTTONS {
                if pressed & 1 << button != 0 {
                    self.menu_button(button);
                }
            }
        }
    }

    fn computer_key(&self, text: &str, pressed: bool, repeat: bool) -> bool {
        let Some(key) = crate::keyboard::retro_key(text) else {
            return false;
        };
        if repeat {
            return true;
        }
        let bit = crate::keyboard::modifier_bit(key.code);
        let modifiers = if pressed {
            self.modifiers.get() | bit
        } else {
            self.modifiers.get() & !bit
        };
        self.modifiers.set(modifiers);
        {
            let mut held = self.held_keys.borrow_mut();
            if pressed {
                held.insert(key.code);
            } else if !held.remove(&key.code) {
                return true;
            }
        }
        self.send(&AppMsg::Key {
            code: key.code,
            character: if pressed { key.character } else { 0 },
            modifiers,
            down: pressed,
        });
        true
    }

    fn release_keys(&self) {
        let held: Vec<u32> = self.held_keys.borrow_mut().drain().collect();
        self.modifiers.set(0);
        for code in held {
            self.send(&AppMsg::Key {
                code,
                character: 0,
                modifiers: 0,
                down: false,
            });
        }
    }

    fn key(&self, text: &str, mods: crate::mapping::Mods, pressed: bool, repeat: bool) -> bool {
        if closes_window(text, mods) {
            if pressed && !repeat {
                (self.finish)();
            }
            return true;
        }
        if !self.primary().get_failure().is_empty() {
            return false;
        }
        if self.computer {
            let menu_key = text.chars().eq([char::from(slint::platform::Key::F12)]);
            if menu_key {
                if pressed && !repeat {
                    self.toggle_menu();
                }
                return true;
            }
            if !self.menu_open.get() {
                return self.paused.get() || self.computer_key(text, pressed, repeat);
            }
        }
        let mappings = self.mappings.borrow();
        let action = map_key(text, mods, &mappings);
        if self.menu_open.get() {
            if let Some(KeyAction::Button(button)) = action {
                if pressed {
                    self.menu_button(button);
                }
                return true;
            }
        }
        let result = self
            .controls
            .borrow_mut()
            .key(text, mods, pressed, repeat, &mappings);
        match result {
            None => false,
            Some(commands) => {
                self.run_commands(commands);
                true
            }
        }
    }

    fn window_active(&self, active: bool) {
        if !active {
            self.capture_mouse(false);
        }
        // Smoke tests must produce frames even when another window has focus.
        if active {
            if self.focus_paused.replace(false) && !self.menu_open.get() {
                self.set_paused(false);
            }
        } else if self.smoke.is_none() && self.pause_unfocused.get() && !self.paused.get() {
            self.focus_paused.set(true);
            self.set_paused(true);
        }
    }

    fn apply_prefs(&self, prefs: &Preferences) {
        self.pause_unfocused.set(prefs.pause_unfocused);
        self.popups.set(prefs.achievement_popups);
        self.corner.set(prefs.achievement_corner);
        self.apply_popups();
        self.volume.set(prefs.volume);
        for window in &self.windows {
            window.set_volume(i32::from(prefs.volume));
            window
                .global::<crate::Palette>()
                .set_color_scheme(prefs.color_scheme());
        }
        self.send(&AppMsg::Volume(prefs.volume));
    }
}

pub fn launch(
    opts: GameOptions,
    on_closed: impl Fn(Option<CoreIdentity>, bool) + 'static,
    open_controllers: impl Fn() + 'static,
) -> anyhow::Result<RunningGame> {
    let hardcore = opts.achievements.as_ref().is_some_and(|a| a.hardcore);
    let tracks_achievements = opts.achievements.is_some();
    let cfg = SessionConfig {
        title: opts.title.clone(),
        runner: paths::runner_exe()?,
        core: opts.core,
        rom: opts.rom,
        system_dir: paths::system_dir(),
        save_dir: opts.save_dir.clone(),
        states_dir: opts.states_dir.clone(),
        jit: opts.jit,
        vulkan: opts.vulkan,
        install_system: opts.install_system,
        load_slot: opts.load_slot,
        options: opts.options,
        volume: opts.prefs.volume,
        auto_state: opts.auto_state,
        disc_cache: opts.disc_cache,
    };
    let session = Session::start(&cfg)?;
    let states = opts.states;

    let ui = GameWindow::new()?;
    if !crate::i18n::applied() {
        crate::i18n::apply(crate::i18n::pick(0));
    }
    ui.set_game_title(format!("{} — RomP", opts.title).into());
    ui.set_game_name(opts.title.clone().into());
    ui.set_mouse_mode(opts.mouse);
    ui.set_menu_key(if opts.computer { "F12" } else { "Esc" }.into());
    ui.set_has_achievements(tracks_achievements);
    ui.set_hardcore(hardcore);
    ui.set_states(states);
    ui.set_achievements_label(tr!("Not started yet").into());
    {
        let mappings = opts.mappings.borrow();
        let label = |hotkey| crate::mapping::combo_label(&mappings.hotkey_key(hotkey)).into();
        ui.set_pause_key(label(Hotkey::Pause));
        ui.set_save_key(label(Hotkey::SaveState));
        ui.set_load_key(label(Hotkey::LoadState));
        ui.set_slot_key(label(Hotkey::NextSlot));
        ui.set_fullscreen_key(label(Hotkey::Fullscreen));
        ui.set_screenshot_key(label(Hotkey::Screenshot));
    }
    ui.set_has_menu(true);
    ui.set_status(tr!("Starting…").into());
    let backdrop = opts.backdrop.as_deref().and_then(blurred);
    ui.set_backdrop_shown(backdrop.is_some() && !opts.split_screens);
    ui.set_backdrop(backdrop.unwrap_or_default());
    let mut windows = vec![ui];
    if opts.split_screens {
        let window = GameWindow::new()?;
        window.set_game_title(format!("{} — Touch screen", opts.title).into());
        windows.push(window);
    }
    for window in &windows {
        window.global::<crate::Locale>().set_rtl(crate::i18n::rtl());
        window
            .global::<crate::Palette>()
            .set_color_scheme(opts.prefs.color_scheme());
        window.set_volume(i32::from(opts.prefs.volume));
    }

    let finished = Rc::new(Cell::new(false));
    let closing = finished.clone();
    let started: Rc<RefCell<Option<CoreIdentity>>> = Rc::default();
    let game = Rc::new_cyclic(|weak: &Weak<Game>| {
        let finish: Rc<dyn Fn()> = Rc::new({
            let weak = weak.clone();
            let started = started.clone();
            move || {
                if finished.replace(true) {
                    return;
                }
                let game = weak.upgrade();
                // Whether the session ended in hardcore mode, which RomM records with the save.
                let hardcore = game.as_ref().is_some_and(|g| g.hardcore.get());
                if let Some(game) = game {
                    game.write_auto_thumbnail();
                    game.save_placements();
                    game.capture_mouse(false);
                    game.session.borrow_mut().request_stop();
                    for window in &game.windows {
                        let _ = window.hide();
                    }
                }
                on_closed(started.borrow().clone(), hardcore);
            }
        });
        Game {
            session: RefCell::new(session),
            shading: windows.iter().map(shade).collect(),
            look: RefCell::new(opts.look),
            look_open: Cell::new(false),
            look_focus: Cell::new(0),
            windows,
            stacked: Cell::new(false),
            split_fullscreen: opts.prefs.split_fullscreen,
            redraw: Cell::new(false),
            controls: RefCell::new(Controls::default()),
            paused: Cell::new(false),
            menu_open: Cell::new(false),
            focus_paused: Cell::new(false),
            pause_unfocused: Cell::new(opts.prefs.pause_unfocused),
            finish,
            open_controllers: Box::new(open_controllers),
            mappings: opts.mappings.clone(),
            menu_focus: Cell::new(-1),
            pad_buttons: Cell::new(0),
            menu_combo: Cell::new(false),
            mouse_captured: Cell::new(false),
            mouse_buttons: Cell::new(0),
            always_mouse: opts.mouse,
            port_options: RefCell::default(),
            port_devices: RefCell::default(),
            discs: Cell::new(None),
            rumble: RefCell::default(),
            saved_ports: opts.port_devices.clone(),
            save_ports: opts.save_ports,
            volume: Cell::new(opts.prefs.volume),
            volume_changed: opts.volume_changed,
            popups: Cell::new(opts.prefs.achievement_popups),
            corner: Cell::new(opts.prefs.achievement_corner),
            popups_changed: opts.popups_changed,
            achievements_focus: Cell::new(0),
            save_placement: opts.save_placement,
            computer: opts.computer,
            held_keys: RefCell::default(),
            modifiers: Cell::new(0),
            rotation: Cell::new(0),
            bottom_inset: opts.bottom_inset,
            aim: Cell::new((0, 0)),
            title: opts.title.clone(),
            screenshot_dir: opts.save_dir.join(crate::screenshot::FOLDER),
            screenshot_wanted: Cell::new(false),
            screenshots: std::sync::mpsc::channel(),
            screenshot_taken: opts.screenshot_taken,
            achievements: RefCell::new(
                opts.achievements
                    .map(crate::achievements::popups::Link::new),
            ),
            achievements_open: Cell::new(false),
            smoke: opts.smoke.map(RefCell::new),
            _awake: crate::awake::Awake::begin(),
            achievement_list: RefCell::default(),
            hardcore: Cell::new(hardcore),
            states,
            states_dir: opts.states_dir.clone(),
            slots_open: Cell::new(false),
            slots_focus: Cell::new(1),
            slots_load: Cell::new(false),
            thumbnail_wanted: Cell::new(None),
            thumbnail_frame: Cell::new(0),
            recent_thumbnail: RefCell::new(None),
            thumbnails: std::sync::mpsc::channel(),
        }
    });
    let _ = game
        .controls
        .borrow_mut()
        .set_keyboard_player(opts.players.borrow().player(KEYBOARD));
    for (i, window) in game.windows.iter().enumerate() {
        wire(window, &game, i == 1);
    }
    game.apply_look();
    game.apply_popups();

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(4), {
        let weak = Rc::downgrade(&game);
        let mut buf = Vec::new();
        let mut last_seq = 0;
        let mut shown = None;
        let mut frame_count: u32 = 0;
        let gamepads = opts.gamepads.clone();
        let players = opts.players.clone();
        let mappings = opts.mappings.clone();
        let nintendo = opts.nintendo;
        let mut known: HashSet<String> = HashSet::new();
        let mut first_poll = true;
        let resumed = opts.load_slot == Some(0);
        let launched = std::time::Instant::now();
        let states_dir = opts.states_dir.clone();
        let vulkan = opts.vulkan;
        let graphics_failed = opts.graphics_failed;
        let mut missing_key = opts.missing_key;
        let first_frame = opts.first_frame;
        let mut frame_shown = false;
        let mut said_why = false;
        let mut vulkan_reported = false;
        let mut ended = false;
        move || {
            let Some(game) = weak.upgrade() else { return };
            let ui = game.primary();
            if ended && game.smoke.is_none() {
                // Keep the dialog usable without sending input to the stopped runner.
                if !ui.get_failure().is_empty() {
                    let inputs = {
                        let mut pads = gamepads.borrow_mut();
                        pads.poll();
                        pads.states(&mappings.borrow(), nintendo)
                    };
                    game.pads(&inputs);
                }
                return;
            }
            let (inputs, states): (Vec<_>, Vec<_>) = {
                let mut pads = gamepads.borrow_mut();
                pads.poll();
                let connected = pads.connected();
                let keys: Vec<String> = connected.iter().map(|p| p.key.clone()).collect();
                let mut players = players.borrow_mut();
                for pad in &connected {
                    if !known.insert(pad.key.clone()) {
                        continue;
                    }
                    let player = players.connect(&pad.key, &keys);
                    if !first_poll {
                        flash(
                            ui,
                            match player {
                                Some(p) => tr!("{name} → Player {p}", name = pad.name, p),
                                None => tr!(
                                    "{} connected. Choose its player in Settings.",
                                    pad.name
                                ),
                            },
                        );
                    }
                }
                known.retain(|k| keys.contains(k));
                first_poll = false;
                let inputs = pads.states(&mappings.borrow(), nintendo);
                let family = pads.family_in_use(&mappings.borrow());
                let combo = mappings.borrow().menu_combo();
                let guide = if combo.is_empty() {
                    crate::i18n::translate(family.map_or("Guide", |family| {
                        crate::pad_labels::name(family, crate::gamepads::Button::Mode)
                    }))
                } else {
                    crate::pad_labels::combo_name(family.unwrap_or_default(), &combo)
                };
                if ui.get_guide_name() != guide.as_str() {
                    ui.set_guide_name(guide.into());
                }
                let states = inputs
                    .iter()
                    .map(|p| (players.player(&p.key), p.state))
                    .collect();
                (inputs, states)
            };
            game.pads(&inputs);
            game.send_mouse_motion();
            game.rumble
                .borrow_mut()
                .set_quiet(game.paused.get() || game.menu_open.get());
            if let Some(motors) = game.rumble.borrow_mut().due(std::time::Instant::now()) {
                let players = players.borrow();
                gamepads.borrow_mut().rumble(
                    |key| {
                        players
                            .player(key)
                            .map_or((0, 0), |p| motors[usize::from(p) - 1])
                    },
                    crate::rumble::RUMBLE_FOR,
                );
            }
            if !game.paused.get() && !game.menu_open.get() {
                let keyboard = players.borrow().player(KEYBOARD);
                let mut commands = game.controls.borrow_mut().set_keyboard_player(keyboard);
                commands.extend(game.controls.borrow_mut().set_gamepads(states));
                game.run_commands(commands);
            }
            let mut fresh = false;
            let events = {
                let session = game.session.borrow();
                let arrived = session.frames.read_into(last_seq, &mut buf).map(|info| {
                    last_seq = info.seq;
                    fresh = true;
                    frame_count = frame_count.wrapping_add(1);
                    if !frame_shown {
                        frame_shown = true;
                        first_frame();
                    }
                    FrameShape {
                        width: info.width,
                        height: info.height,
                        aspect: info.aspect,
                    }
                });
                let again = game.redraw.take();
                let last = shown.map(|(width, height, aspect)| FrameShape {
                    width,
                    height,
                    aspect,
                });
                if let Some(info) = arrived.or(last.filter(|_| again)) {
                    shown = Some((info.width, info.height, info.aspect));
                    match (
                        game.windows.get(1).filter(|_| !game.stacked.get()),
                        split_frame(&buf, info.width, info.height),
                    ) {
                        (Some(bottom), Some((top_half, bottom_half, half))) => {
                            show_frame(ui, &game.shading[0], top_half, info.width, half, 0.0);
                            if game.bottom_inset > 0.0 {
                                let (screen, width) =
                                    inset_columns(bottom_half, info.width, half, game.bottom_inset);
                                show_frame(bottom, &game.shading[1], &screen, width, half, 0.0);
                            } else {
                                show_frame(bottom, &game.shading[1], bottom_half, info.width, half, 0.0);
                            }
                        }
                        _ if game.rotation.get() % 4 != 0 => {
                            let turns = game.rotation.get();
                            let (rotated, w, h) =
                                crate::rotation::rotate(&buf, info.width, info.height, turns);
                            show_frame(ui, &game.shading[0], &rotated, w, h, info.aspect);
                        }
                        _ => show_frame(ui, &game.shading[0], &buf, info.width, info.height, info.aspect),
                    }
                }
                session.poll_events()
            };
            if game.screenshot_wanted.take() {
                game.capture(&buf, shown);
            }
            game.take_thumbnails(&buf, shown, frame_count);
            if let Some(smoke) = &game.smoke {
                let mut step = smoke.borrow().tick(std::time::Instant::now());
                if let (crate::smoke::Step::Wait, true, Some((w, h, _))) = (&step, fresh, shown) {
                    step = smoke.borrow_mut().frame(&buf, w, h, last_seq);
                }
                game.smoke_step(step);
            }
            game.thumbnail_written();
            game.screenshot_saved();
            game.show_achievements(std::time::Instant::now());
            for event in events {
                if let SessionEvent::Runner(RunnerMsg::AchievementsRequest {
                    id,
                    url,
                    post,
                    content_type,
                    agent,
                }) = event
                {
                    if let Some(link) = game.achievements.borrow().as_ref() {
                        link.request(id, url, post, content_type, agent);
                    }
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::Achievement(event)) = event {
                    if let Some(link) = game.achievements.borrow_mut().as_mut() {
                        link.event(&event);
                    }
                    if matches!(event, romp_proto::msg::AchievementEvent::HardcoreOff(_)) {
                        game.hardcore.set(false);
                        for window in &game.windows {
                            window.set_hardcore(false);
                        }
                    }
                    if matches!(
                        event,
                        romp_proto::msg::AchievementEvent::GameLoaded { .. }
                            | romp_proto::msg::AchievementEvent::Unlocked { .. }
                    ) {
                        game.send(&AppMsg::ListAchievements);
                    }
                    continue;
                }
                if let (Some(smoke), SessionEvent::Runner(RunnerMsg::StateWritten { slot, ok })) =
                    (&game.smoke, &event)
                {
                    game.smoke_step(smoke.borrow().state_written(*slot, *ok, &states_dir));
                }
                if let (Some(smoke), SessionEvent::Ended { code, .. }) = (&game.smoke, &event) {
                    if *code != Some(0) {
                        smoke.borrow().ended(*code);
                        (game.finish)();
                    }
                }
                if let SessionEvent::Runner(RunnerMsg::StateWritten { ok: true, .. }) = &event {
                    if game.slots_open.get() {
                        game.show_slots();
                    }
                }
                if let SessionEvent::Runner(RunnerMsg::AchievementList(list)) = event {
                    game.achievement_list_arrived(list);
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::Controllers { ports }) = event {
                    game.set_ports(ports);
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::Rumble { port, strong, weak }) = event {
                    game.rumble.borrow_mut().set(port, strong, weak);
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::Discs { count, current }) = event {
                    game.set_discs(Discs { count, current });
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::Rotation(turns)) = event {
                    tracing::debug!(turns, "rotation");
                    game.rotation.set(turns);
                    let tall = turns % 2 == 1;
                    let window = ui.window();
                    let size = window.size();
                    let window_tall = size.height > size.width;
                    if tall != window_tall && !window.is_fullscreen() {
                        let (w, h) = if tall { (600.0, 800.0) } else { (960.0, 720.0) };
                        window.set_size(slint::LogicalSize::new(w, h));
                    }
                    continue;
                }
                if let SessionEvent::Runner(RunnerMsg::VulkanFailed { reason }) = event {
                    tracing::warn!("the emulator's Vulkan graphics failed: {reason}");
                    said_why = true;
                    vulkan_reported = true;
                    if let Some(failed) = &graphics_failed {
                        failed(GraphicsFailure::Reported(reason));
                        // No automatic save is written, so its picture stays as it was too.
                        game.recent_thumbnail.borrow_mut().take();
                        (game.finish)();
                    }
                    continue;
                }
                if matches!(
                    event,
                    SessionEvent::Runner(RunnerMsg::Exited { error: Some(_) })
                ) {
                    said_why = true;
                }
                let started_now = matches!(event, SessionEvent::Runner(RunnerMsg::Started { .. }));
                // A runner stopped by its graphics didn't fail to load the save.
                let failed_resume = resumed
                    && !vulkan_reported
                    && launched.elapsed() < RESUME_GRACE
                    && matches!(event, SessionEvent::Ended { code, .. } if code != Some(0));
                let died_early = !closing.get()
                    && matches!(&event, SessionEvent::Ended { code, .. }
                        if died_early_on_vulkan(vulkan, said_why, frame_shown, *code, failed_resume));
                if matches!(event, SessionEvent::Ended { .. }) {
                    ended = true;
                    game.capture_mouse(false);
                }
                handle_event(ui, event, &game.finish, &started);
                if ended && !closing.get() && crate::cemu::missing_key(&ui.get_failure()) {
                    if let Some(check) = missing_key.take() {
                        check(ui);
                    }
                }
                if let (true, Some(failed)) = (died_early, &graphics_failed) {
                    failed(GraphicsFailure::Unconfirmed);
                    (game.finish)();
                }
                if failed_resume {
                    if let Err(e) = crate::saves::set_aside_auto_state(&states_dir) {
                        tracing::warn!("setting aside the automatic save: {e}");
                    }
                    ui.set_resume_advice(
                        tr!("The game couldn't continue from where you left off, so that automatic save was set aside. Start the game again to play from the beginning or from a save slot.").into(),
                    );
                }
                if started_now {
                    let start = game
                        .achievements
                        .borrow()
                        .as_ref()
                        .map(crate::achievements::popups::Link::start_message);
                    if let Some(message) = start {
                        game.send(&message);
                    }
                }
                if started_now && game.computer {
                    flash(
                        ui,
                        tr!("Your keyboard goes to the game. Press {key} for the menu.", key = "F12"),
                    );
                }
            }
        }
    });

    let placements = opts.placements;
    let saved = |i: usize| placements.get(i).copied().flatten();
    for (i, window) in game.windows.iter().enumerate() {
        if let Some(placement) = saved(i) {
            placement.apply(window.window());
        }
    }
    let ui = game.primary();
    ui.show()?;
    crate::scale::track(ui);
    if let Some(window) = game.windows.get(1) {
        // Opening straight into one shared window, the second would only flash by.
        if !opts.prefs.fullscreen || opts.prefs.split_fullscreen {
            window.show()?;
        }
        crate::scale::track(window);
        if saved(1).is_none() {
            let position = ui.window().position();
            let width = ui.window().size().width as i32;
            window.window().set_position(slint::PhysicalPosition::new(
                position.x + width + 16,
                position.y,
            ));
        }
    }
    if opts.prefs.fullscreen {
        game.set_fullscreen(true);
    }
    Ok(RunningGame::Core(CoreGame {
        game,
        _timer: timer,
    }))
}

/// Draws `window`'s game through the shader with the window's own OpenGL, as the picture it shows.
fn shade(window: &GameWindow) -> Rc<RefCell<crate::shading::Shading>> {
    let shading = Rc::new(RefCell::new(crate::shading::Shading::default()));
    let state = shading.clone();
    let weak = window.as_weak();
    let installed = window
        .window()
        .set_rendering_notifier(move |rendering, api| {
            let mut state = state.borrow_mut();
            match rendering {
                slint::RenderingState::RenderingSetup => {
                    if let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api {
                        state.setup(get_proc_address);
                    } else {
                        tracing::warn!("shaders need OpenGL, which this window doesn't draw with");
                        state.set_unavailable();
                        if let Some(window) = weak.upgrade() {
                            show_plain(&window, &state);
                        }
                    }
                }
                slint::RenderingState::BeforeRendering => {
                    let Some(window) = weak.upgrade() else { return };
                    if !state.active() {
                        return;
                    }
                    let size = window.window().size();
                    if let Some(drawn) = state.draw((size.width, size.height)) {
                        let texture = unsafe {
                            slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                                drawn.texture,
                                (drawn.width, drawn.height).into(),
                            )
                        }
                        .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
                        .build();
                        window.set_frame(texture);
                    } else if !state.active() {
                        show_plain(&window, &state);
                    }
                    if state.settling() {
                        window.window().request_redraw();
                    }
                }
                slint::RenderingState::RenderingTeardown => state.teardown(),
                _ => {}
            }
        });
    if let Err(e) = installed {
        tracing::warn!("shaders are unavailable in this window: {e}");
        shading.borrow_mut().set_unavailable();
    }
    shading
}

/// Shows the game's last frame as it is, for when the shader stops drawing it.
fn show_plain(window: &GameWindow, shading: &crate::shading::Shading) {
    if let Some((rgba, width, height)) = shading.frame() {
        let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, width, height);
        window.set_frame(Image::from_rgba8(pixels));
    }
}

fn show_frame(
    window: &GameWindow,
    shading: &RefCell<crate::shading::Shading>,
    rgba: &[u8],
    width: u32,
    height: u32,
    aspect: f32,
) {
    let aspect = if aspect > 0.0 {
        aspect
    } else {
        width as f32 / height.max(1) as f32
    };
    window.set_aspect(aspect);
    shading.borrow_mut().set_frame(rgba, width, height, aspect);
    if shading.borrow().active() {
        window.window().request_redraw();
        return;
    }
    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, width, height);
    window.set_frame(Image::from_rgba8(pixels));
}

fn wire(window: &GameWindow, game: &Rc<Game>, bottom_half: bool) {
    let weak = Rc::downgrade(game);
    let with = move |f: &dyn Fn(&Game)| {
        if let Some(game) = weak.upgrade() {
            f(&game);
        }
    };
    let with = Rc::new(with);
    window.on_pointer({
        let with = with.clone();
        move |u, v, pressed| with(&|g| g.pointer(u, v, pressed, bottom_half))
    });
    window.window().on_close_requested({
        let with = with.clone();
        move || {
            with(&|g| (g.finish)());
            slint::CloseRequestResponse::HideWindow
        }
    });
    window.on_key_event({
        let with = with.clone();
        move |text, pressed, repeat, modifiers| {
            let mods = crate::mapping::Mods {
                ctrl: modifiers.control,
                alt: modifiers.alt,
                shift: modifiers.shift,
                meta: modifiers.meta,
            };
            let handled = Cell::new(false);
            with(&|g| handled.set(g.key(&text, mods, pressed, repeat)));
            handled.get()
        }
    });
    window.on_focus_lost({
        let with = with.clone();
        move || {
            with(&|g| {
                g.release_keys();
                let released = g.controls.borrow_mut().release_all();
                g.run_commands(released);
            });
        }
    });
    window.on_window_active({
        let with = with.clone();
        move |active| with(&|g| g.window_active(active))
    });
    window.on_capture_mouse({
        let with = with.clone();
        move || with(&|g| g.capture_mouse(true))
    });
    window.on_mouse_button({
        let with = with.clone();
        move |bit, pressed| with(&|g| g.mouse_button(bit, pressed))
    });
    window.on_cycle_port({
        let with = with.clone();
        move |row, step| {
            with(&|g| {
                let port = usize::try_from(row)
                    .ok()
                    .and_then(|r| g.pickable_ports().get(r).copied());
                if let Some(port) = port {
                    g.cycle_port(port, step);
                }
            });
        }
    });
    window.on_step_disc({
        let with = with.clone();
        move |step| with(&|g| g.step_disc(step))
    });
    window.on_resume({
        let with = with.clone();
        move || with(&|g| g.set_menu(false))
    });
    window.on_toggle_pause({
        let with = with.clone();
        move || with(&|g| g.set_paused(!g.paused.get()))
    });
    window.on_restart({
        let with = with.clone();
        move || with(&|g| g.restart())
    });
    window.on_step_volume({
        let with = with.clone();
        move |delta| with(&|g| g.step_volume(delta))
    });
    window.on_toggle_fullscreen({
        let with = with.clone();
        move || with(&|g| g.toggle_fullscreen())
    });
    window.on_take_screenshot({
        let with = with.clone();
        move || with(&|g| g.screenshot_wanted.set(true))
    });
    window.on_open_look({
        let with = with.clone();
        move || with(&|g| g.open_look())
    });
    window.on_close_look({
        let with = with.clone();
        move || with(&|g| g.close_look())
    });
    window.on_step_look({
        let with = with.clone();
        move |row, delta| with(&|g| g.step_look(row, delta))
    });
    window.on_open_slots({
        let with = with.clone();
        move || with(&|g| g.open_slots())
    });
    window.on_close_slots({
        let with = with.clone();
        move || with(&|g| g.close_slots())
    });
    window.on_save_slot({
        let with = with.clone();
        move |slot| with(&|g| g.save_slot(u8::try_from(slot).unwrap_or(1)))
    });
    window.on_load_slot({
        let with = with.clone();
        move |slot| with(&|g| g.load_from(u8::try_from(slot).unwrap_or(1)))
    });
    window.on_open_achievements({
        let with = with.clone();
        move || with(&|g| g.open_achievements())
    });
    window.on_close_achievements({
        let with = with.clone();
        move || with(&|g| g.close_achievements())
    });
    window.on_step_popups({
        let with = with.clone();
        move |delta| with(&|g| g.step_popups(delta))
    });
    window.on_step_corner({
        let with = with.clone();
        move |delta| with(&|g| g.step_corner(delta))
    });
    window.on_open_controllers({
        let with = with.clone();
        move || with(&|g| (g.open_controllers)())
    });
    window.on_quit({
        let with = with.clone();
        move || with(&|g| (g.finish)())
    });
}

/// What the game window says while the runner unpacks a disc; once it is all out the core is
/// starting, as for a game that needed no unpacking.
fn unpacking_text(percent: u8) -> String {
    if percent >= 100 {
        tr!("Starting…")
    } else {
        tr!("Unpacking the disc… {percent}%", percent)
    }
}

fn failure_input(ui: &GameWindow, pressed: u16) {
    use slint::platform::Key;
    for (button, key) in [
        (input::B, Key::Escape),
        (input::LEFT, Key::LeftArrow),
        (input::RIGHT, Key::RightArrow),
        (input::UP, Key::UpArrow),
        (input::DOWN, Key::DownArrow),
        (input::A, Key::Return),
        (input::START, Key::Return),
    ] {
        if pressed & (1 << button) != 0 {
            ui.invoke_failure_key(key.into());
            break;
        }
    }
}

fn handle_event(
    ui: &GameWindow,
    event: SessionEvent,
    finish: &Rc<dyn Fn()>,
    started: &RefCell<Option<CoreIdentity>>,
) {
    if let SessionEvent::Ended { code, .. } = &event {
        tracing::info!(?code, "emulator exited");
    }
    match event {
        SessionEvent::Runner(RunnerMsg::Started {
            core_name,
            core_version,
            ..
        }) => {
            tracing::info!("running {core_name} {core_version}");
            ui.set_status("".into());
            *started.borrow_mut() = Some((core_name, core_version));
        }
        SessionEvent::Runner(RunnerMsg::StateWritten { slot, ok }) => flash(
            ui,
            if ok {
                tr!("Saved to slot {slot}", slot)
            } else {
                tr!("Could not save slot {slot}", slot)
            },
        ),
        SessionEvent::Runner(RunnerMsg::StateLoaded { slot, ok }) => flash(
            ui,
            if ok {
                tr!("Loaded slot {slot}", slot)
            } else {
                tr!("Slot {slot} is empty or unreadable", slot)
            },
        ),
        SessionEvent::Runner(RunnerMsg::Unpacking { percent }) => {
            ui.set_status(unpacking_text(percent).into());
        }
        SessionEvent::Runner(RunnerMsg::Exited { error: Some(error) }) => {
            ui.set_failure(error.into());
        }
        SessionEvent::Runner(_) => {}
        SessionEvent::Ended { code: Some(0), .. } if ui.get_failure().is_empty() => finish(),
        SessionEvent::Ended { code, log_tail } => {
            let code = code.map_or(tr!("a signal"), |c| tr!("code {}", c));
            let stopped = tr!("The emulator stopped ({code}).", code);
            if ui.get_failure().is_empty() {
                ui.set_failure(stopped.clone().into());
                ui.set_diagnostics(log_tail.join("\n").into());
            } else {
                ui.set_diagnostics(format!("{stopped}\n\n{}", log_tail.join("\n")).into());
            }
        }
    }
}

fn flash(ui: &GameWindow, text: String) {
    flash_for(ui, text, Duration::from_secs(2));
}

fn flash_for(ui: &GameWindow, text: String, shown_for: Duration) {
    ui.set_status(text.into());
    let ui = ui.as_weak();
    Timer::single_shot(shown_for, move || {
        if let Some(ui) = ui.upgrade() {
            ui.set_status("".into());
        }
    });
}

/// The middle columns of a frame, without `inset` of its width on each side.
pub fn inset_columns(rgba: &[u8], width: u32, height: u32, inset: f32) -> (Vec<u8>, u32) {
    let side = (width as f32 * inset).round() as usize;
    let (width, height) = (width as usize, height as usize);
    let kept = width.saturating_sub(side * 2);
    let mut out = Vec::with_capacity(kept * height * 4);
    for row in rgba.chunks_exact(width * 4).take(height) {
        out.extend_from_slice(&row[side * 4..(side + kept) * 4]);
    }
    (out, kept as u32)
}

struct FrameShape {
    width: u32,
    height: u32,
    aspect: f32,
}

/// A picture made small and soft, to be stretched over a window as a quiet background.
fn blurred(path: &std::path::Path) -> Option<Image> {
    let soft = image::open(path)
        .ok()?
        .thumbnail(96, 96)
        .blur(3.0)
        .to_rgba8();
    Some(Image::from_rgba8(
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            soft.as_raw(),
            soft.width(),
            soft.height(),
        ),
    ))
}

pub fn split_frame(rgba: &[u8], width: u32, height: u32) -> Option<(&[u8], &[u8], u32)> {
    let half = height / 2;
    let split = (width * half * 4) as usize;
    if half == 0 || rgba.len() < split * 2 {
        return None;
    }
    let (top, bottom) = rgba.split_at(split);
    Some((top, &bottom[..split], half))
}

#[cfg(test)]
mod tests {
    fn test_window() -> GameWindow {
        struct Display;
        impl slint::platform::Platform for Display {
            fn create_window_adapter(
                &self,
            ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
                Ok(
                    slint::platform::software_renderer::MinimalSoftwareWindow::new(
                        Default::default(),
                    ),
                )
            }
        }
        slint::platform::set_platform(Box::new(Display)).unwrap();
        GameWindow::new().unwrap()
    }

    #[test]
    fn controller_can_read_a_failure_and_retry_when_the_key_check_finishes() {
        let ui = test_window();
        ui.set_failure("Missing disc key".into());
        ui.set_diagnostics("Runner stopped".into());
        let actions = Rc::new(RefCell::new(Vec::new()));
        let log = actions.clone();
        ui.on_retry_game(move || log.borrow_mut().push("retry"));
        let log = actions.clone();
        ui.on_quit(move || log.borrow_mut().push("close"));

        let press = |button: u32| failure_input(&ui, 1 << button);
        press(input::A);
        assert!(ui.get_details_open());
        press(input::B);
        assert!(!ui.get_details_open());
        press(input::RIGHT);
        press(input::RIGHT);
        assert!(actions.borrow().is_empty());
        ui.set_can_retry(true);
        press(input::RIGHT);
        press(input::START);
        assert_eq!(*actions.borrow(), ["retry", "close"]);
    }

    #[test]
    fn shutdown_keeps_the_load_error_and_the_entire_log_tail() {
        let ui = test_window();
        let started = RefCell::new(None);
        let finish: Rc<dyn Fn()> = Rc::new(|| panic!("dismissed the error"));
        handle_event(
            &ui,
            SessionEvent::Runner(RunnerMsg::Exited {
                error: Some("Missing disc key".into()),
            }),
            &finish,
            &started,
        );
        let log_tail: Vec<_> = (0..40).map(|i| format!("line {i}")).collect();
        let log = log_tail.join("\n");
        handle_event(
            &ui,
            SessionEvent::Ended {
                code: None,
                log_tail,
            },
            &finish,
            &started,
        );
        assert_eq!(ui.get_failure(), "Missing disc key");
        assert!(ui.get_diagnostics().ends_with(&log));
    }

    #[test]
    fn only_a_silent_death_before_the_first_frame_on_vulkan_blames_the_graphics() {
        use super::died_early_on_vulkan as died;
        assert!(died(true, false, false, Some(1), false));
        assert!(died(true, false, false, None, false), "killed by a signal");
        assert!(!died(false, false, false, Some(1), false), "on OpenGL");
        assert!(!died(true, true, false, Some(1), false), "it said why");
        assert!(!died(true, false, true, Some(1), false), "it had drawn");
        assert!(!died(true, false, false, Some(0), false), "it closed");
        assert!(!died(true, false, false, Some(1), true), "a bad resume");
    }

    use super::*;

    #[test]
    fn command_or_control_w_closes_the_game() {
        let mods = |ctrl, alt, shift, meta| crate::mapping::Mods {
            ctrl,
            alt,
            shift,
            meta,
        };
        assert!(closes_window("w", mods(true, false, false, false)));
        assert!(closes_window("W", mods(true, false, true, false)));
        assert!(closes_window("\u{17}", mods(true, false, false, false)));
        assert!(
            !closes_window("w", mods(false, false, false, false)),
            "plain W is a game key"
        );
        assert!(
            !closes_window("w", mods(false, false, false, true)),
            "Control-W on a Mac"
        );
        assert!(!closes_window("w", mods(true, true, false, false)));
        assert!(!closes_window("s", mods(true, false, false, false)));
    }

    #[test]
    fn stepping_through_discs_wraps_around() {
        let discs = Discs {
            count: 3,
            current: 0,
        };
        assert_eq!(discs.stepped(1), 1);
        assert_eq!(discs.stepped(-1), 2);
        assert_eq!(
            Discs {
                current: 2,
                ..discs
            }
            .stepped(1),
            0
        );
    }

    #[test]
    fn only_a_game_with_several_discs_gets_a_disc_row() {
        let one = Discs {
            count: 1,
            current: 0,
        };
        assert_eq!(disc_row(None, 2), None);
        assert_eq!(disc_row(Some(one), 2), None);
        assert_eq!(
            disc_row(Some(Discs { count: 2, ..one }), 2),
            Some(MENU_PORTS_START + 2)
        );
    }

    #[test]
    fn menu_focus_moves_across_the_button_row_and_down_the_list() {
        let items = MENU_PORTS_START + 1;
        assert_eq!(menu_move(-1, input::DOWN, items), Some(MENU_RESUME));
        assert_eq!(
            menu_move(MENU_RESUME, input::RIGHT, items),
            Some(MENU_PAUSE)
        );
        assert_eq!(
            menu_move(MENU_PAUSE, input::RIGHT, items),
            Some(MENU_RESTART)
        );
        assert_eq!(
            menu_move(MENU_RESTART, input::RIGHT, items),
            Some(MENU_RESTART)
        );
        assert_eq!(
            menu_move(MENU_RESTART, input::LEFT, items),
            Some(MENU_PAUSE)
        );
        assert_eq!(
            menu_move(MENU_RESUME, input::LEFT, items),
            Some(MENU_RESUME)
        );
        assert_eq!(menu_move(MENU_RESUME, input::UP, items), Some(MENU_RESUME));
        assert_eq!(
            menu_move(MENU_RESTART, input::DOWN, items),
            Some(MENU_SAVE_STATES)
        );
        assert_eq!(
            menu_move(MENU_SAVE_STATES, input::UP, items),
            Some(MENU_RESUME)
        );
        assert_eq!(
            menu_move(MENU_SAVE_STATES, input::DOWN, items),
            Some(MENU_LOOK)
        );
        assert_eq!(menu_move(MENU_VOLUME, input::UP, items), Some(MENU_LOOK));
        assert_eq!(
            menu_move(MENU_LOOK, input::UP, items),
            Some(MENU_SAVE_STATES)
        );
        assert_eq!(menu_move(items - 1, input::DOWN, items), Some(items - 1));
        assert_eq!(menu_move(MENU_VOLUME, input::LEFT, items), None);
    }

    #[test]
    fn slot_focus_moves_between_save_and_load_and_stops_at_the_edges() {
        let all = |_: u8| true;
        assert_eq!(slot_button_move(1, false, input::RIGHT, all), (1, true));
        assert_eq!(slot_button_move(1, true, input::RIGHT, all), (2, false));
        assert_eq!(slot_button_move(2, true, input::RIGHT, all), (2, true));
        assert_eq!(slot_button_move(2, false, input::LEFT, all), (1, true));
        assert_eq!(slot_button_move(1, false, input::LEFT, all), (1, false));
        assert_eq!(slot_button_move(2, true, input::DOWN, all), (4, true));
        assert_eq!(slot_button_move(4, false, input::DOWN, all), (4, false));
        assert_eq!(slot_button_move(3, true, input::UP, all), (1, true));
        assert_eq!(slot_button_move(1, true, input::UP, all), (1, true));
    }

    #[test]
    fn slot_focus_skips_load_where_nothing_can_be_loaded() {
        let only_two = |slot: u8| slot == 2;
        assert_eq!(
            slot_button_move(1, false, input::RIGHT, only_two),
            (2, false)
        );
        assert_eq!(
            slot_button_move(2, false, input::RIGHT, only_two),
            (2, true)
        );
        assert_eq!(
            slot_button_move(2, false, input::LEFT, only_two),
            (1, false)
        );
        assert_eq!(slot_button_move(2, true, input::DOWN, only_two), (4, false));
        let none = |_: u8| false;
        assert_eq!(slot_button_move(2, false, input::RIGHT, none), (2, false));
    }

    #[test]
    fn volume_steps_in_tens_and_stays_in_range() {
        assert_eq!(stepped_volume(70, 1), 80);
        assert_eq!(stepped_volume(70, -1), 60);
        assert_eq!(stepped_volume(95, 1), 100);
        assert_eq!(stepped_volume(100, 1), 100);
        assert_eq!(stepped_volume(5, -1), 0);
        assert_eq!(stepped_volume(73, 1), 80, "lands on the next step");
        assert_eq!(stepped_volume(73, -1), 70);
    }

    #[test]
    fn stacked_screens_split_at_half_height() {
        let (w, h) = (2u32, 4u32);
        let rgba: Vec<u8> = (0..(w * h * 4) as u8).collect();
        let (top, bottom, half) = split_frame(&rgba, w, h).unwrap();
        assert_eq!(half, 2);
        assert_eq!(top, &rgba[..16]);
        assert_eq!(bottom, &rgba[16..]);
        assert!(split_frame(&rgba[..4], 1, 1).is_none());
    }

    #[test]
    fn the_3ds_bottom_window_shows_only_the_bottom_screen() {
        let rgba: Vec<u8> = (0..2)
            .flat_map(|_| (0..10u8).flat_map(|x| [x; 4]))
            .collect();
        let (cut, w) = inset_columns(&rgba, 10, 2, 0.1);
        assert_eq!(w, 8);
        assert_eq!(cut.len(), 8 * 2 * 4);
        assert_eq!(&cut[..4], &[1; 4]);
        assert_eq!(&cut[28..32], &[8; 4]);
        assert_eq!(
            &cut[32..36],
            &[1; 4],
            "the second row starts at its own inset"
        );
        let (cut, w) = inset_columns(&rgba, 10, 2, 0.0);
        assert_eq!((cut.as_slice(), w), (rgba.as_slice(), 10));
    }
}
