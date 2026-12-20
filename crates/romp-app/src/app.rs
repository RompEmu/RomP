mod achievements;
mod activity;
mod big_picture;
mod big_picture_features;
mod big_picture_settings;
mod collections;
mod find;
mod game;
mod history;
mod installs;
mod navigation;
mod notifications;
mod osk;
mod pad_keys;
mod patches;
mod play_status;
mod playthroughs;
mod save_sync;
mod screenshots;
mod settings;
mod slots;
mod surprise;
mod updates;
mod whats_new;

use crate::cores::Cores;
use crate::covers::Covers;
use crate::credentials::{FileSecrets, Keychain, SignIns, TokenStore, WithFileFallback};
use crate::grid::{row_count, row_range, CoverSlots, RecentRows, RECENT_ROWS};
use crate::restore::{LastView, Observed, Placement, Sidebar, SIDEBAR_KEY, VIEW_KEY, WINDOW_KEY};
use crate::romm::client::{check_version, server_candidates, Client, Error, Hello};
use crate::romm::pairing::{PollStep, Poller};
use crate::romm::types::{DeviceAuth, PollOutcome, User};
use crate::store::{GameFilter, GameItem, SortOrder, Store};
use crate::sync::{sync_library, SyncReport, PAGE_SIZE};
use crate::{identity, paths, qr, AppWindow, GameCard, GameRow};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode,
    VecModel, Weak,
};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;
use tr::tr;

const PARALLEL_DOWNLOADS: usize = 6;
const OFFLINE_RETRY: Duration = Duration::from_secs(60);
const SAVE_RETRY: Duration = Duration::from_secs(5 * 60);
const RESTORE_SCROLL_FOR: Duration = Duration::from_secs(3);
const SORT_KEY: &str = "sort";

pub(crate) const SCREEN_CONNECT: i32 = 0;
pub(crate) const SCREEN_PAIRING: i32 = 1;
pub(crate) const SCREEN_LIBRARY: i32 = 2;
pub(crate) const SCREEN_GAME: i32 = 3;
pub(crate) const SCREEN_SETTINGS: i32 = 4;
pub(crate) const SCREEN_WELCOME: i32 = 5;
pub(crate) const SCREEN_FIND: i32 = 6;

struct Shared {
    rt: Runtime,
    store: Arc<Mutex<Store>>,
    tokens: Arc<dyn TokenStore>,
    ra_tokens: Arc<dyn TokenStore>,
    covers: Arc<Covers>,
    downloads: Arc<Semaphore>,
    cores: Arc<Cores>,
    http: reqwest::Client,
}

struct Library {
    filter: GameFilter,
    columns: usize,
    games: Vec<GameItem>,
    rows: Rc<VecModel<GameRow>>,
    shelves: Vec<f32>,
    covers: CoverSlots,
    loading: HashSet<i64>,
    recent: RecentRows,
    wanted: Arc<Mutex<HashSet<i64>>>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            filter: GameFilter::default(),
            columns: 1,
            games: Vec::new(),
            rows: Rc::new(VecModel::default()),
            shelves: Vec::new(),
            covers: CoverSlots::with_default_capacity(),
            loading: HashSet::new(),
            recent: RecentRows::new(RECENT_ROWS),
            wanted: Arc::default(),
        }
    }
}

#[derive(Default)]
struct Pairing {
    client: Option<Client>,
    task: Option<AbortHandle>,
    countdown: Option<Timer>,
}

struct Controller {
    shared: Shared,
    ui: Weak<AppWindow>,
    pairing: RefCell<Pairing>,
    client: RefCell<Option<Client>>,
    library: RefCell<Library>,
    sync_generation: Cell<u64>,
    sync_cancel: RefCell<Arc<AtomicBool>>,
    game: RefCell<Option<game::GameState>>,
    downloading: RefCell<Option<(i64, Arc<AtomicBool>, game::Origin)>>,
    device_socket: RefCell<Option<crate::romm::device_socket::DeviceSocket>>,
    installs: RefCell<crate::installs::Queue>,
    install_awaiting_sync: RefCell<Option<String>>,
    install_card_rom: Cell<Option<i64>>,
    install_card_timer: RefCell<Option<Timer>>,
    preparing: Cell<bool>,
    download_fraction: Cell<f32>,
    pending_launch: RefCell<Option<save_sync::PendingLaunch>>,
    /// The game and another emulator's save its page offers to use.
    other_save: RefCell<Option<(i64, crate::saves::OtherSave)>>,
    /// The game whose history its page shows, with the rows.
    history: RefCell<Option<(i64, Vec<crate::channels::HistoryRow>, String)>>,
    history_generation: Cell<u64>,
    playing: RefCell<Option<crate::store::GameDetail>>,
    syncing_game: Cell<Option<i64>>,
    syncs: RefCell<save_sync::Syncs>,
    /// Quit was asked for while saves were syncing: RomP quits once they're done.
    quitting: Cell<bool>,
    save_retry: Timer,
    /// The game to play again once it has closed, and the emulator when OpenGL
    /// is only being tried.
    game_retry: Cell<Option<(i64, Option<&'static str>)>>,
    /// The save slot the running game was started from, for starting it the same way again.
    played_slot: Cell<Option<u8>>,
    /// Whether the last launch started over, so a restart on OpenGL starts over too.
    played_fresh: Cell<bool>,
    /// The emulator whose next launch tries OpenGL without the choice being saved.
    opengl_trial: Cell<Option<&'static str>>,
    /// The emulator running on such a trial, kept on OpenGL once it shows a frame.
    opengl_trying: Cell<Option<&'static str>>,
    /// What to tell the player once the game is back on OpenGL.
    graphics_notice: RefCell<Option<String>>,
    /// Whether the folder last offered as RomM's library was turned down, to say so once.
    library_folder_refused: Cell<bool>,
    /// Whether the run being started may install a system, asked for from the Play menu.
    install_run: Cell<bool>,
    /// The same, for the run being prepared now.
    install_starting: Cell<bool>,
    dosbox_firmware_checked: Cell<bool>,
    choosing_library_folder: Cell<bool>,
    choosing_pico8: Cell<bool>,
    downloaded_choice: Cell<bool>,
    icon_requests: RefCell<HashSet<String>>,
    running: RefCell<Option<crate::play::RunningGame>>,
    session: RefCell<Option<activity::Session>>,
    notifications: RefCell<Vec<crate::romm::types::RemoteNotification>>,
    notifications_timer: RefCell<Option<Timer>>,
    ra_hash: RefCell<Option<(i64, String)>>,
    requested_slot: Cell<Option<u8>>,
    offline: Cell<bool>,
    offline_retry: RefCell<Option<Timer>>,
    /// Whether the server syncs saves by channel (RomM 5.5), once its heartbeat has said.
    channels: Cell<Option<bool>>,
    asking_channels: Cell<bool>,
    selected: RefCell<String>,
    surprise_last: Cell<Option<i64>>,
    expanded: RefCell<HashSet<String>>,
    platform_filter: RefCell<String>,
    sidebar_names: RefCell<Vec<(String, String)>>,
    gamepads: Rc<RefCell<crate::gamepads::Gamepads>>,
    players: Rc<RefCell<crate::players::Assignments>>,
    settings_timer: RefCell<Option<Timer>>,
    dialog: RefCell<Option<collections::DialogAction>>,
    prefs: Cell<crate::prefs::Preferences>,
    mappings: Rc<RefCell<crate::mapping::Mappings>>,
    /// The running game's console and the layout it reads, kept so Settings
    /// changes reach it while it plays.
    game_mappings: RefCell<Option<(String, Rc<RefCell<crate::mapping::Mappings>>)>>,
    remap_device: RefCell<Option<String>>,
    remap_waiting: Cell<Option<u32>>,
    menu_combo_capture: RefCell<settings::MenuComboCapture>,
    remap_console: RefCell<Option<String>>,
    remap_consoles: RefCell<Vec<(String, String)>>,
    remap_console_query: RefCell<String>,
    osk: RefCell<osk::OskState>,
    pressing: Cell<bool>,
    finding: RefCell<find::Finding>,
    nav_card: Cell<Option<usize>>,
    nav_repeat: RefCell<crate::navigation::Repeater>,
    pad_hints: RefCell<Vec<navigation::Hint>>,
    nav_timer: RefCell<Option<Timer>>,
    restore_view: RefCell<Option<LastView>>,
    pending_top: Cell<Option<(i64, Instant)>>,
    update_dismissed: Cell<bool>,
    update_install: Option<crate::self_update::Install>,
    update_working: Cell<bool>,
    update_failed: RefCell<Option<String>>,
    restart_into: RefCell<Option<std::path::PathBuf>>,
    fresh_start: Cell<bool>,
    big_picture: Cell<bool>,
    big_picture_state: RefCell<big_picture::BigPictureState>,
    big_picture_settings: RefCell<big_picture_settings::BigPictureSettings>,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Rc<Controller>>> = const { RefCell::new(None) };
}

fn with_controller(f: impl FnOnce(&Rc<Controller>)) {
    let controller = CONTROLLER.with(|c| c.borrow().clone());
    if let Some(c) = controller {
        f(&c);
    }
}

fn on_ui(f: impl FnOnce(&Rc<Controller>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_controller(f));
}

fn open_store() -> rusqlite::Result<Store> {
    let store = Store::open(&paths::db_path())?;
    let data = paths::data_dir();
    let prefix = |dir: &Path| format!("{}/", dir.to_string_lossy());
    store.rebase_local_paths(&prefix(&paths::legacy_data_dir(&data)), &prefix(&data));
    Ok(store)
}

/// Runs RomP until it quits, returning the updated RomP to start when it quit to update.
pub fn run(big_picture: bool) -> anyhow::Result<Option<std::path::PathBuf>> {
    crate::vulkan::start_probe();
    let sign_ins = SignIns::new(WithFileFallback::new(
        Keychain,
        FileSecrets::new(paths::data_dir().join("sign-ins.json")),
    ));
    let shared = Shared {
        rt: Runtime::new()?,
        store: Arc::new(Mutex::new(open_store()?)),
        tokens: sign_ins.romm(),
        ra_tokens: sign_ins.retro_achievements(),
        covers: Arc::new(Covers::new(paths::covers_dir())),
        downloads: Arc::new(Semaphore::new(PARALLEL_DOWNLOADS)),
        cores: Arc::new(Cores::new(paths::cores_dir())),
        http: reqwest::Client::builder()
            .user_agent(concat!("Romp/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()?,
    };
    let ui = AppWindow::new()?;
    let players = crate::players::Assignments::from_json(
        shared.store.lock().unwrap().get("players").as_deref(),
    );
    let prefs =
        crate::prefs::Preferences::from_json(shared.store.lock().unwrap().get("prefs").as_deref());
    crate::i18n::apply(crate::i18n::pick(prefs.language));
    ui.global::<crate::Locale>().set_rtl(crate::i18n::rtl());
    ui.global::<crate::Palette>()
        .set_color_scheme(prefs.color_scheme());
    let placement = Placement::from_json(shared.store.lock().unwrap().get(WINDOW_KEY).as_deref());
    let last_view = LastView::from_json(shared.store.lock().unwrap().get(VIEW_KEY).as_deref());
    let sidebar = Sidebar::from_json(shared.store.lock().unwrap().get(SIDEBAR_KEY).as_deref());
    ui.set_sidebar_width(sidebar.width);
    ui.set_sidebar_collapsed(sidebar.collapsed);
    let mappings = crate::mapping::Mappings::from_json(
        shared.store.lock().unwrap().get("mappings").as_deref(),
    );
    let controller = Rc::new(Controller {
        shared,
        ui: ui.as_weak(),
        pairing: RefCell::default(),
        client: RefCell::new(None),
        library: RefCell::default(),
        sync_generation: Cell::new(0),
        sync_cancel: RefCell::default(),
        game: RefCell::new(None),
        downloading: RefCell::new(None),
        device_socket: RefCell::new(None),
        installs: RefCell::default(),
        install_awaiting_sync: RefCell::new(None),
        install_card_rom: Cell::new(None),
        install_card_timer: RefCell::new(None),
        preparing: Cell::new(false),
        download_fraction: Cell::new(0.0),
        pending_launch: RefCell::new(None),
        other_save: RefCell::new(None),
        history: RefCell::new(None),
        history_generation: Cell::new(0),
        playing: RefCell::new(None),
        syncing_game: Cell::new(None),
        syncs: RefCell::default(),
        quitting: Cell::new(false),
        save_retry: Timer::default(),
        game_retry: Cell::new(None),
        played_slot: Cell::new(None),
        played_fresh: Cell::new(false),
        opengl_trial: Cell::new(None),
        opengl_trying: Cell::new(None),
        graphics_notice: RefCell::new(None),
        library_folder_refused: Cell::new(false),
        install_run: Cell::new(false),
        install_starting: Cell::new(false),
        dosbox_firmware_checked: Cell::new(false),
        choosing_library_folder: Cell::new(false),
        choosing_pico8: Cell::new(false),
        downloaded_choice: Cell::new(false),
        icon_requests: RefCell::default(),
        running: RefCell::new(None),
        session: RefCell::new(None),
        notifications: RefCell::default(),
        notifications_timer: RefCell::new(None),
        ra_hash: RefCell::new(None),
        requested_slot: Cell::new(None),
        offline: Cell::new(false),
        offline_retry: RefCell::new(None),
        channels: Cell::new(None),
        asking_channels: Cell::new(false),
        selected: RefCell::new("all".into()),
        surprise_last: Cell::new(None),
        platform_filter: RefCell::default(),
        sidebar_names: RefCell::default(),
        expanded: RefCell::new(
            ["platforms", "collections"]
                .into_iter()
                .map(String::from)
                .collect(),
        ),
        dialog: RefCell::new(None),
        gamepads: Rc::new(RefCell::new(crate::gamepads::Gamepads::new())),
        players: Rc::new(RefCell::new(players)),
        settings_timer: RefCell::new(None),
        prefs: Cell::new(prefs),
        mappings: Rc::new(RefCell::new(mappings)),
        game_mappings: RefCell::new(None),
        remap_device: RefCell::new(None),
        remap_waiting: Cell::new(None),
        menu_combo_capture: RefCell::default(),
        remap_console: RefCell::new(None),
        remap_consoles: RefCell::new(Vec::new()),
        remap_console_query: RefCell::new(String::new()),
        osk: RefCell::default(),
        pressing: Cell::new(false),
        finding: RefCell::default(),
        nav_card: Cell::new(None),
        nav_repeat: RefCell::default(),
        pad_hints: RefCell::default(),
        nav_timer: RefCell::new(None),
        restore_view: RefCell::new(last_view),
        pending_top: Cell::new(None),
        update_dismissed: Cell::new(false),
        update_install: crate::self_update::here(),
        update_working: Cell::new(false),
        update_failed: RefCell::new(None),
        restart_into: RefCell::new(None),
        fresh_start: Cell::new(false),
        big_picture: Cell::new(false),
        big_picture_state: RefCell::default(),
        big_picture_settings: RefCell::default(),
    });
    ui.set_rows(ModelRc::from(controller.library.borrow().rows.clone()));
    CONTROLLER.with(|c| *c.borrow_mut() = Some(controller.clone()));
    controller.wire(&ui);
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_about_licenses(ModelRc::new(VecModel::from(
        crate::licenses::notices()
            .into_iter()
            .map(|n| crate::LicenseRow {
                name: n.name.into(),
                license: n.license.into(),
                url: n.url.into(),
            })
            .collect::<Vec<_>>(),
    )));
    controller.start_navigation();
    controller.start();
    crate::scale::set_factor(prefs.scale_factor());
    if let Some(p) = placement {
        p.apply(ui.window());
    }
    ui.window().on_close_requested(|| {
        let mut may_quit = true;
        with_controller(|c| may_quit = c.may_quit());
        if !may_quit {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        with_controller(|c| c.save_session());
        slint::CloseRequestResponse::HideWindow
    });
    fn quit_asked() -> bool {
        let mut quits = true;
        with_controller(|c| {
            quits = c.may_quit();
            if quits {
                c.save_session();
            }
        });
        quits
    }
    ui.on_quit_now(|| {
        let _ = slint::quit_event_loop();
    });
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        let Some(ui) = weak.upgrade() else { return };
        crate::dock::set_icon();
        crate::dock::route_quit(quit_asked);
        // Cover the very first frame, before the native full-screen transition.
        let start_fullscreen = crate::prefs::starts_in_big_picture(big_picture, prefs);
        ui.set_big_picture_intro(start_fullscreen);
        match ui.show() {
            Ok(()) => {
                crate::scale::track(&ui);
                if start_fullscreen {
                    with_controller(|c| c.enter_big_picture());
                }
            }
            Err(e) => {
                tracing::error!("could not open the window: {e}");
                let _ = slint::quit_event_loop();
            }
        }
    });
    slint::run_event_loop()?;
    controller.save_session();
    ui.hide()?;
    CONTROLLER.with(|c| c.borrow_mut().take());
    Ok(controller.restart_into.take())
}

impl Controller {
    fn ui(&self) -> Option<AppWindow> {
        self.ui.upgrade()
    }

    fn wire(&self, ui: &AppWindow) {
        ui.on_connect(|| with_controller(|c| c.connect()));
        ui.on_copy_link(|| with_controller(|c| c.copy_link()));
        ui.on_open_link(|| with_controller(|c| c.open_link()));
        ui.on_open_url(|url| {
            if let Err(e) = open::that(url.as_str()) {
                tracing::warn!("opening {url}: {e}");
            }
        });
        ui.on_cancel_pairing(|| with_controller(|c| c.cancel_pairing()));
        ui.on_retry_pairing(|| with_controller(|c| c.connect()));
        ui.on_sign_out(|| with_controller(|c| c.sign_out()));
        ui.on_update_download(|| with_controller(|c| c.download_update()));
        ui.on_update_install(|| with_controller(|c| c.install_update()));
        ui.on_update_notes(|| with_controller(|c| c.open_update_notes()));
        ui.on_update_skip(|| with_controller(|c| c.skip_update()));
        ui.on_update_dismiss(|| with_controller(|c| c.dismiss_update()));
        ui.on_open_settings(|| with_controller(|c| c.open_settings()));
        ui.on_settings_section_changed(|i| with_controller(|c| c.settings_section_changed(i)));
        ui.on_console_option_changed(|key, index| {
            with_controller(|c| c.console_option_changed(key.to_string(), index));
        });
        ui.on_look_setting_changed(|platform, row, index| {
            with_controller(|c| c.look_setting_changed(platform.to_string(), row, index));
        });
        ui.on_assign_player(|key, player| {
            with_controller(|c| c.assign_player(key.to_string(), player));
        });
        ui.on_clear_images(|| with_controller(|c| c.clear_images()));
        ui.on_set_library_folder(|folder| {
            let folder = folder.trim().to_string();
            with_controller(move |c| {
                c.set_library_folder((!folder.is_empty()).then(|| Path::new(&folder)));
            });
        });
        ui.on_choose_library_folder(|| with_controller(|c| c.choose_library_folder()));
        ui.on_clear_library_folder(|| with_controller(|c| c.set_library_folder(None)));
        ui.on_set_pico8_program(|program| {
            let program = program.trim().to_string();
            with_controller(move |c| {
                c.set_pico8_program((!program.is_empty()).then(|| Path::new(&program)));
            });
        });
        ui.on_choose_pico8_program(|| with_controller(|c| c.choose_pico8_program()));
        ui.on_clear_pico8_program(|| with_controller(|c| c.set_pico8_program(None)));
        ui.on_pico8_emulator_changed(|index| with_controller(|c| c.set_plays_in_pico8(index == 1)));
        ui.on_prefs_changed(|| with_controller(|c| c.prefs_changed()));
        ui.on_controller_options_changed(|| with_controller(|c| c.controller_options_changed()));
        ui.on_customize(|device| with_controller(|c| c.customize(device.to_string())));
        ui.on_remap_pick(|i| with_controller(|c| c.remap_pick(i)));
        ui.on_remap_key(|text, m| {
            let mods = crate::mapping::Mods {
                ctrl: m.control,
                alt: m.alt,
                shift: m.shift,
                meta: m.meta,
            };
            with_controller(|c| c.remap_key(text.to_string(), mods));
        });
        ui.on_remap_reset(|| with_controller(|c| c.remap_reset()));
        ui.on_remap_labels_chosen(|i| with_controller(|c| c.remap_labels_chosen(i)));
        ui.on_remap_console_chosen(|i| with_controller(|c| c.remap_console_chosen(i)));
        ui.on_remap_console_search(|q| with_controller(|c| c.remap_console_search(q.to_string())));
        ui.on_remap_close(|| with_controller(|c| c.remap_close()));
        ui.on_show_folder(|| with_controller(|c| c.show_folder()));
        ui.on_show_log(|| with_controller(|c| c.show_log()));
        ui.on_open_whats_new(|| with_controller(|c| c.show_whats_new()));
        ui.on_whats_new_after_updates_toggled(|on| {
            with_controller(|c| c.set_whats_new_after_updates(on));
        });
        ui.on_copy_log(|| with_controller(|c| c.copy_log()));
        ui.on_select(|key| {
            with_controller(|c| {
                c.select(key.to_string());
                c.leave_page();
            });
        });
        ui.on_toggle_section(|key| with_controller(|c| c.toggle_section(key.to_string())));
        ui.on_new_collection(|| with_controller(|c| c.new_collection(None)));
        ui.on_rename_collection(|key| with_controller(|c| c.rename_collection(key.to_string())));
        ui.on_delete_collection(|key| with_controller(|c| c.delete_collection(key.to_string())));
        ui.on_toggle_favorite(|| with_controller(|c| c.toggle_favorite()));
        ui.on_toggle_membership(|key, on| {
            with_controller(|c| c.toggle_membership(key.to_string(), on));
        });
        ui.on_new_collection_with_game(|| {
            with_controller(|c| c.new_collection(c.current_game_id()));
        });
        ui.on_toggle_status(|index, on| {
            if let Ok(index) = usize::try_from(index) {
                with_controller(|c| c.toggle_status(index, on));
            }
        });
        ui.on_choose_game_version(|index| {
            if let Ok(index) = usize::try_from(index) {
                with_controller(|c| c.choose_version(index));
            }
        });
        ui.on_choose_game_file(|index| {
            if let Ok(index) = usize::try_from(index) {
                with_controller(|c| c.choose_file(index));
            }
        });
        ui.on_dialog_accepted(|value| with_controller(|c| c.dialog_accepted(value.to_string())));
        ui.on_dialog_cancelled(|| with_controller(|c| c.close_dialog()));
        ui.on_search_edited(|text| with_controller(|c| c.set_search(text.to_string())));
        ui.on_platform_filter_edited(|text| {
            with_controller(|c| c.set_platform_filter(text.to_string()));
        });
        ui.on_sort_changed(|index| with_controller(|c| c.set_sort(SortOrder::from_index(index))));
        ui.on_players_changed(|index| {
            with_controller(|c| {
                c.library.borrow_mut().filter.min_players = match index {
                    1 => 2,
                    2 => 4,
                    _ => 0,
                };
                c.reload_games();
                if let Some(ui) = c.ui() {
                    ui.set_grid_scroll(0.0);
                }
            });
        });
        ui.on_columns_changed(|n| with_controller(|c| c.set_columns(n)));
        ui.on_row_shown(|i| with_controller(|c| c.row_shown(i.max(0) as usize)));
        ui.on_refresh(|| with_controller(|c| c.sync()));
        ui.on_surprise_me(|| with_controller(|c| c.surprise()));
        ui.on_open_game(|id| with_controller(|c| c.open_game(i64::from(id))));
        ui.on_back_to_library(|| with_controller(|c| c.back_to_library()));
        crate::mouse::on_back_button(|id| with_controller(|c| c.mouse_back(id)));
        crate::mouse::on_exit(|| with_controller(|c| c.save_session()));
        ui.on_download_game(|| with_controller(|c| c.download_game()));
        ui.on_cancel_download(|| with_controller(|c| c.cancel_download()));
        ui.on_play_game(|| with_controller(|c| c.play_game()));
        ui.on_play_game_installing(|| with_controller(|c| c.play_game_installing()));
        ui.on_big_picture_start_over(|| with_controller(|c| c.start_over()));
        ui.on_enter_big_picture(|| with_controller(|c| c.enter_big_picture()));
        ui.on_find_servers(|| with_controller(|c| c.find_servers()));
        ui.on_server_chosen(|i| with_controller(|c| c.server_chosen(i as usize)));
        ui.on_type_address(|| with_controller(|c| c.type_address()));
        ui.on_big_picture_leave_search_field(|step| {
            with_controller(|c| c.big_picture_leave_search_field(step))
        });
        ui.on_osk_key_clicked(|row, column| {
            with_controller(|c| c.osk_key_clicked(row.max(0) as usize, column.max(0) as usize));
        });
        ui.on_find_back(|| with_controller(|c| c.find_back()));
        let pad = ui.global::<crate::Pad>();
        pad.on_step(|step| with_controller(|c| c.pad_step(step)));
        pad.on_field(|focused, opens, password| {
            with_controller(|c| c.osk_field(focused, opens, password));
        });
        pad.on_field_text(|text| with_controller(|c| c.osk_field_text(text.to_string())));
        ui.on_big_picture_shelf_clicked(|row, i| {
            with_controller(|c| {
                c.big_picture_shelf_clicked(row.max(0) as usize, i.max(0) as usize)
            });
        });
        ui.on_big_picture_tile_clicked(|key| with_controller(|c| c.big_picture_tile_clicked(&key)));
        ui.on_big_picture_bar_clicked(|item| with_controller(|c| c.big_picture_bar_clicked(item)));
        ui.on_big_picture_power_closed(|| with_controller(|c| c.close_power()));
        ui.on_big_picture_power_clicked(|i| with_controller(|c| c.power_clicked(i)));
        ui.on_big_picture_settings_row_clicked(|i| {
            with_controller(|c| c.big_picture_settings_row_clicked(i.max(0) as usize));
        });
        ui.on_big_picture_settings_step_clicked(|i, by| {
            with_controller(|c| c.big_picture_settings_step_clicked(i.max(0) as usize, by));
        });
        ui.on_big_picture_settings_section_clicked(|i| {
            with_controller(|c| c.big_picture_settings_section_clicked(i.max(0) as usize));
        });
        ui.on_big_picture_settings_choice_clicked(|i| {
            with_controller(|c| c.big_picture_settings_choice_clicked(i.max(0) as usize));
        });
        ui.on_big_picture_settings_choices_closed(|| {
            with_controller(|c| c.big_picture_settings_choices_closed())
        });
        ui.on_big_picture_settings_text(|_, text| {
            with_controller(|c| c.big_picture_settings_text(text.to_string()));
        });
        ui.on_big_picture_settings_editing_closed(|| {
            with_controller(|c| c.big_picture_settings_editing_closed())
        });
        ui.on_big_picture_key(|text| {
            let mut handled = false;
            with_controller(|c| handled = c.big_picture_key_pressed(&text));
            handled
        });
        ui.on_big_picture_game_button(|id| with_controller(|c| c.big_picture_game_button(id)));
        ui.on_big_picture_game_panel_closed(|| {
            with_controller(|c| c.big_picture_game_panel_closed())
        });
        ui.on_big_picture_game_panel_clicked(|i| {
            with_controller(|c| c.big_picture_game_panel_clicked(i.max(0) as usize));
        });
        ui.on_delete_game(|| with_controller(|c| c.delete_game()));
        ui.on_keep_local_save(|| with_controller(|c| c.keep_save(crate::saves::Keep::Local)));
        ui.on_keep_server_save(|| with_controller(|c| c.keep_save(crate::saves::Keep::Server)));
        ui.on_pair_again(|| with_controller(|c| c.pair_again()));
        ui.on_ra_sign_in(|user, password| {
            with_controller(|c| c.ra_sign_in(user.to_string(), password.to_string()));
        });
        ui.on_ra_sign_out(|| with_controller(|c| c.ra_sign_out()));
        ui.on_ra_hardcore_changed(|| with_controller(|c| c.ra_hardcore_changed()));
        ui.on_show_all_achievements(|| with_controller(|c| c.show_all_achievements()));
        ui.on_play_slot(|slot| with_controller(|c| c.play_slot(slot)));
        ui.on_delete_slot(|slot| with_controller(|c| c.delete_slot(slot)));
        ui.on_use_other_save(|| with_controller(|c| c.use_other_save()));
        ui.on_choose_playthrough(|index| with_controller(|c| c.choose_playthrough(index)));
        ui.on_create_playthrough(|name| with_controller(|c| c.create_playthrough(name.trim())));
        ui.on_choose_patch(|index| with_controller(|c| c.choose_patch(index)));
        ui.on_restore_snapshot(|id| with_controller(|c| c.ask_restore_snapshot(id)));
        ui.on_pin_snapshot(|id, pinned| with_controller(|c| c.pin_snapshot(id, pinned)));
        ui.on_downloaded_only_toggled(|on| with_controller(|c| c.set_downloaded_only(on)));
        ui.on_open_notifications(|| with_controller(|c| c.open_notifications()));
        ui.on_dismiss_notification(|id| {
            with_controller(|c| c.dismiss_notification(i64::from(id)));
        });
        ui.on_dismiss_all_notifications(|| with_controller(|c| c.dismiss_all_notifications()));
        ui.on_clear_filters(|| {
            with_controller(|c| {
                c.clear_filters();
                c.leave_page();
            });
        });
        ui.on_install_card_open(|| with_controller(|c| c.install_card_open()));
        ui.on_install_card_play(|| with_controller(|c| c.install_card_play()));
        ui.on_install_card_cancel(|| with_controller(|c| c.cancel_download()));
        ui.on_install_card_dismiss(|| with_controller(|c| c.hide_install_card()));
        ui.on_big_picture_inbox_clicked(|row| {
            with_controller(|c| c.big_picture_inbox_clicked(row.max(0) as usize));
        });
    }

    fn start(&self) {
        self.save_retry.start(TimerMode::Repeated, SAVE_RETRY, || {
            with_controller(|c| {
                if !c.offline.get() {
                    c.sync_pending();
                }
            });
        });
        self.send_pending_unlocks();
        if let Some(install) = self.update_install.clone() {
            self.shared
                .rt
                .spawn_blocking(move || crate::self_update::clean_up(&install));
        }
        self.check_for_updates();
        self.start_notifications();
        let server = self.shared.store.lock().unwrap().get("server");
        let token = server.as_deref().and_then(|s| self.shared.tokens.load(s));
        match (server.as_deref().map(url::Url::parse), token) {
            (Some(Ok(base)), Some(token)) => {
                self.enter_library(Client::new(base).with_token(token));
            }
            _ => {
                if let Some(ui) = self.ui() {
                    ui.set_first_run(server.is_none());
                    ui.set_screen(if server.is_none() {
                        SCREEN_WELCOME
                    } else {
                        SCREEN_CONNECT
                    });
                    let shown = server.unwrap_or_default();
                    ui.set_server_url(shown.trim_end_matches('/').into());
                    self.check_keychain();
                }
            }
        }
    }

    /// Asked off the UI thread: with no keychain service running, the answer can take a while.
    fn check_keychain(&self) {
        let tokens = self.shared.tokens.clone();
        self.shared.rt.spawn(async move {
            let available = tokio::task::spawn_blocking(move || tokens.keychain_available())
                .await
                .unwrap_or(true);
            on_ui(move |c| {
                if let Some(ui) = c.ui() {
                    ui.set_keychain_missing(!available);
                }
            });
        });
    }

    pub(super) fn connect(&self) {
        let Some(ui) = self.ui() else { return };
        let candidates = match server_candidates(&ui.get_server_url()) {
            Ok(c) => c,
            Err(e) => return ui.set_connect_error(e.into()),
        };
        ui.set_connect_error("".into());
        ui.set_busy(true);
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let result = begin_pairing(candidates, &store).await;
            on_ui(move |c| c.pairing_started(result));
        });
    }

    fn pairing_started(&self, result: Result<(Client, DeviceAuth), String>) {
        let Some(ui) = self.ui() else { return };
        ui.set_busy(false);
        let (client, auth) = match result {
            Ok(ok) => ok,
            Err(e) => {
                ui.set_connect_error(e.into());
                ui.set_screen(SCREEN_CONNECT);
                return;
            }
        };
        let link = client.url(&auth.verification_path_complete).to_string();
        if let Ok((pixels, side)) = qr::qr_pixels(&link, 8) {
            ui.set_qr(Image::from_rgba8(
                SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, side, side),
            ));
        }
        ui.set_pair_link(link.into());
        ui.set_user_code(auth.user_code.clone().into());
        ui.set_seconds_left(auth.expires_in as i32);
        ui.set_pair_status("".into());
        ui.set_pair_failed(false);
        ui.set_screen(SCREEN_PAIRING);

        let countdown = Timer::default();
        let weak = self.ui.clone();
        countdown.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_seconds_left((ui.get_seconds_left() - 1).max(0));
            }
        });

        let task = self.shared.rt.spawn(poll_until_done(client.clone(), auth));
        let mut pairing = self.pairing.borrow_mut();
        if let Some(old) = pairing.task.take() {
            old.abort();
        }
        *pairing = Pairing {
            client: Some(client),
            task: Some(task.abort_handle()),
            countdown: Some(countdown),
        };
    }

    fn pairing_finished(&self, outcome: PollOutcome) {
        let Some(ui) = self.ui() else { return };
        let client = {
            let mut pairing = self.pairing.borrow_mut();
            pairing.countdown = None;
            pairing.task = None;
            pairing.client.take()
        };
        let message = match (outcome, client) {
            (PollOutcome::Approved { token, scopes }, Some(client)) => {
                let server = client.base().to_string();
                if let Err(e) = self.shared.tokens.save(&server, &token) {
                    ui.set_pair_failed(true);
                    ui.set_pair_status(e.into());
                    return;
                }
                self.stop_sync();
                {
                    let mut store = self.shared.store.lock().unwrap();
                    store.switch_server(&server);
                    self.dosbox_firmware_checked.set(false);
                    store.set("scopes", &scopes.join(" "));
                    store.remove("device_uuid");
                    let saves = paths::data_dir()
                        .join("saves")
                        .join(paths::server_key(&server));
                    for id in crate::saves::games_with_saves(&saves) {
                        if store.game(id).is_some() {
                            store.add_pending(id);
                        }
                    }
                }
                self.enter_library(client.with_token(token));
                return;
            }
            (PollOutcome::Denied, _) => tr!("The request was declined."),
            _ => tr!("The code expired."),
        };
        ui.set_pair_failed(true);
        ui.set_pair_status(message.into());
    }

    fn copy_link(&self) {
        if let Some(ui) = self.ui() {
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(ui.get_pair_link().to_string());
            }
        }
    }

    fn open_link(&self) {
        if let Some(ui) = self.ui() {
            let _ = open::that_detached(ui.get_pair_link().as_str());
        }
    }

    fn cancel_pairing(&self) {
        let mut pairing = self.pairing.borrow_mut();
        if let Some(task) = pairing.task.take() {
            task.abort();
        }
        *pairing = Pairing::default();
        if let Some(ui) = self.ui() {
            ui.set_screen(if self.big_picture.get() {
                SCREEN_FIND
            } else {
                SCREEN_CONNECT
            });
        }
    }

    fn enter_library(&self, client: Client) {
        // A socket opened with the previous token would be refused once that token is revoked.
        self.close_installs();
        if let Some(ui) = self.ui() {
            ui.set_server_label(client.base().host_str().unwrap_or_default().into());
        }
        *self.client.borrow_mut() = Some(client.clone());
        self.channels.set(None);
        self.forget_history();
        self.set_offline(false);
        let restore = self.restore_view.borrow_mut().take();
        let selected = restore
            .as_ref()
            .map_or_else(|| "all".to_string(), |v| v.selected.clone());
        let sort = self
            .shared
            .store
            .lock()
            .unwrap()
            .get(SORT_KEY)
            .and_then(|s| s.parse().ok())
            .map_or_else(SortOrder::default, SortOrder::from_index);
        self.library.borrow_mut().filter = GameFilter {
            scope: collections::scope_for(&selected),
            sort,
            ..GameFilter::default()
        };
        if let Some(ui) = self.ui() {
            ui.set_sort_index(sort.index());
            ui.set_players_index(0);
        }
        *self.selected.borrow_mut() = selected.clone();
        self.apply_download_filter();
        if let Some(ui) = self.ui() {
            ui.set_selected_key(selected.into());
            ui.set_search("".into());
            ui.set_screen(SCREEN_LIBRARY);
        }
        self.reload_sidebar();
        self.reload_games();
        if let Some(top) = restore.as_ref().and_then(|v| v.top_game) {
            self.pending_top
                .set(Some((top, Instant::now() + RESTORE_SCROLL_FOR)));
            self.scroll_to_game(top);
        }
        if let Some(id) = restore.and_then(|v| v.game) {
            self.open_game(id);
        }
        self.show_whats_new_if_due();
        self.sync();
        self.shared.rt.spawn(async move {
            let me = client.me().await;
            on_ui(move |c| c.signed_in(me));
        });
    }

    fn save_session(&self) {
        let Some(ui) = self.ui() else { return };
        if let Some(game) = self.running.borrow().as_ref() {
            game.save_placements();
        }
        let observed = Observed::of(ui.window());
        let store = self.shared.store.lock().unwrap();
        let previous = Placement::from_json(store.get(WINDOW_KEY).as_deref());
        if let Some(placement) = Placement::update(previous, &observed) {
            store.set(WINDOW_KEY, &placement.to_json());
        }
        let sidebar = Sidebar {
            width: ui.get_sidebar_width(),
            collapsed: ui.get_sidebar_collapsed(),
        };
        store.set(SIDEBAR_KEY, &sidebar.to_json());
        if self.client.borrow().is_some() {
            let view = LastView {
                selected: self.selected.borrow().clone(),
                game: (ui.get_screen() == SCREEN_GAME)
                    .then(|| self.current_game_id())
                    .flatten(),
                top_game: self.top_visible_game(),
            };
            store.set(VIEW_KEY, &view.to_json());
        }
    }

    fn signed_in(&self, me: Result<User, Error>) {
        let Some(ui) = self.ui() else { return };
        match me {
            Ok(user) => {
                if let Some(user_id) = user.id {
                    self.shared
                        .store
                        .lock()
                        .unwrap()
                        .set("romm_user_id", &user_id.to_string());
                }
                if let Some(ra) = user.ra_username.as_deref().filter(|n| !n.is_empty()) {
                    self.shared
                        .store
                        .lock()
                        .unwrap()
                        .set("romm_ra_username", ra);
                }
                let initial = user
                    .username
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_default();
                ui.set_user_initial(initial.into());
                self.load_avatar(&user);
                ui.set_user_label(user.username.into());
                if let Some(device) = user.current_device_id {
                    self.shared
                        .store
                        .lock()
                        .unwrap()
                        .set("device_uuid", &device);
                    self.sync_pending();
                }
            }
            Err(Error::Unauthorized) => self.needs_repair(),
            Err(_) => {}
        }
        self.update_pairing_prompt();
    }

    fn load_avatar(&self, user: &User) {
        let path = crate::avatar::cache_path(&paths::data_dir(), &self.server());
        if !user.has_avatar() {
            let _ = std::fs::remove_file(&path);
            if let Some(ui) = self.ui() {
                ui.set_has_user_avatar(false);
            }
            return;
        }
        let client = self.client.borrow().clone();
        let id = user.id;
        let offline = self.offline.get();
        self.shared.rt.spawn(async move {
            if let Some(picture) = std::fs::read(&path)
                .ok()
                .and_then(|b| crate::avatar::decode(&b))
            {
                on_ui(move |c| c.show_avatar(picture));
            }
            let (Some(client), Some(id)) = (client.filter(|_| !offline), id) else {
                return;
            };
            match client.avatar(id).await {
                Ok(bytes) => {
                    if let Some(picture) = crate::avatar::decode(&bytes) {
                        let _ = std::fs::write(&path, &bytes);
                        on_ui(move |c| c.show_avatar(picture));
                    }
                }
                Err(e) => tracing::warn!("fetching the profile picture: {e}"),
            }
        });
    }

    fn show_avatar(&self, picture: slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
        if let Some(ui) = self.ui() {
            ui.set_user_avatar(Image::from_rgba8(picture));
            ui.set_has_user_avatar(true);
        }
    }

    fn needs_repair(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_connect_error(
            tr!("This device was signed out by the server. Pair it again to continue.").into(),
        );
        ui.set_screen(SCREEN_CONNECT);
    }

    fn stop_sync(&self) {
        self.sync_cancel.borrow().store(true, Ordering::SeqCst);
        self.sync_generation.set(self.sync_generation.get() + 1);
        if let Some(ui) = self.ui() {
            ui.set_syncing(false);
            ui.set_sync_status("".into());
        }
    }

    fn set_downloaded_only(&self, on: bool) {
        self.downloaded_choice.set(on);
        self.apply_download_filter();
        self.reload_sidebar();
        self.reload_games();
    }

    fn apply_download_filter(&self) {
        let offline = self.offline.get();
        let only = offline || self.downloaded_choice.get();
        self.library.borrow_mut().filter.downloaded_only = only;
        if let Some(ui) = self.ui() {
            ui.set_downloaded_only(only);
            ui.set_offline(offline);
        }
    }

    fn set_offline(&self, offline: bool) {
        let changed = self.offline.replace(offline) != offline;
        self.apply_download_filter();
        if !changed {
            return;
        }
        if offline {
            self.close_installs();
        }
        *self.offline_retry.borrow_mut() = offline.then(|| {
            let timer = Timer::default();
            timer.start(TimerMode::Repeated, OFFLINE_RETRY, || {
                with_controller(|c| c.sync());
            });
            timer
        });
        if self.game.borrow().is_some() {
            self.refresh_game_page(false);
        }
    }

    fn sign_out(&self) {
        self.close_installs();
        self.clear_conflict();
        self.stop_sync();
        self.set_offline(false);
        self.channels.set(None);
        self.forget_history();
        let server = self
            .client
            .borrow_mut()
            .take()
            .map(|c| c.base().to_string());
        if let Some(server) = server {
            self.shared.tokens.delete(&server);
        }
        {
            let mut store = self.shared.store.lock().unwrap();
            store.clear_library();
            store.remove("server");
        }
        self.library.borrow_mut().games.clear();
        self.rebuild_rows();
        self.reload_sidebar();
        if let Some(ui) = self.ui() {
            ui.set_user_label("".into());
            ui.set_user_initial("".into());
            ui.set_has_user_avatar(false);
            ui.set_connect_error("".into());
            ui.set_sync_status("".into());
            ui.set_screen(SCREEN_CONNECT);
        }
    }

    fn set_sort(&self, sort: SortOrder) {
        self.library.borrow_mut().filter.sort = sort;
        self.shared
            .store
            .lock()
            .unwrap()
            .set(SORT_KEY, &sort.index().to_string());
        self.reload_games();
        if let Some(ui) = self.ui() {
            ui.set_grid_scroll(0.0);
        }
    }

    pub(super) fn record_play(&self, id: i64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        self.shared.store.lock().unwrap().mark_played(id, now);
        self.start_session(id);
        self.reload_sidebar();
        self.reload_games();
        let client = self.client.borrow().clone();
        if let Some(client) =
            client.filter(|_| !self.offline.get() && self.has_scope("roms.user.write"))
        {
            self.shared.rt.spawn(async move {
                if let Err(e) = client.mark_played(id).await {
                    tracing::warn!("marking {id} as played on the server: {e}");
                }
            });
        }
    }

    pub(super) fn set_search(&self, text: String) {
        self.library.borrow_mut().filter.search = text;
        self.reload_games();
    }

    fn set_columns(&self, columns: i32) {
        let columns = columns.max(1) as usize;
        if self.library.borrow().columns == columns {
            return;
        }
        let pending = self
            .pending_top
            .get()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(id, _)| id);
        let anchor = pending.or_else(|| self.top_visible_game());
        self.library.borrow_mut().columns = columns;
        self.rebuild_rows();
        if let Some(id) = anchor {
            self.scroll_to_game(id);
        }
    }

    fn top_visible_game(&self) -> Option<i64> {
        let ui = self.ui()?;
        let lib = self.library.borrow();
        let row = crate::grid::row_at(&lib.shelves, -ui.get_grid_scroll())?;
        lib.games.get(row * lib.columns.max(1)).map(|g| g.id)
    }

    fn scroll_to_game(&self, id: i64) {
        let Some(ui) = self.ui() else { return };
        let lib = self.library.borrow();
        let Some(index) = lib.games.iter().position(|g| g.id == id) else {
            return;
        };
        if let Some((top, _)) = crate::grid::row_span(&lib.shelves, index / lib.columns.max(1)) {
            ui.set_grid_scroll(-top);
        }
    }

    fn fetch_icons(&self, slugs: Vec<String>) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if slugs.is_empty() || self.offline.get() {
            return;
        }
        let covers = self.shared.covers.clone();
        self.shared.rt.spawn(async move {
            let mut fetched = false;
            for slug in slugs {
                fetched |= covers.ensure_icon(&client, &slug).await.is_ok();
            }
            if fetched {
                on_ui(|c| c.reload_sidebar());
            }
        });
    }

    fn reload_games(&self) {
        let filter = self.library.borrow().filter.clone();
        let games = self.shared.store.lock().unwrap().games(&filter);
        if self.library.borrow().games == games {
            self.update_heading();
            return;
        }
        if let Some(i) = self.nav_card.get() {
            self.nav_card
                .set((!games.is_empty()).then(|| i.min(games.len() - 1)));
        }
        self.library.borrow_mut().games = games;
        self.rebuild_rows();
        self.update_heading();
        if let Some((id, until)) = self.pending_top.get() {
            if Instant::now() < until {
                self.scroll_to_game(id);
            }
        }
    }

    pub(super) fn rebuild_rows(&self) {
        let focus = self.nav_card.get();
        let mut lib = self.library.borrow_mut();
        lib.covers.clear();
        lib.recent.clear();
        lib.wanted.lock().unwrap().clear();
        let total = lib.games.len();
        let marks = self.library_marks();
        let rows: Vec<GameRow> = (0..row_count(total, lib.columns))
            .map(|r| {
                let range = row_range(r, total, lib.columns);
                let start = range.start;
                let mut cards: Vec<GameCard> = lib.games[range]
                    .iter()
                    .enumerate()
                    .map(|(j, g)| {
                        let (downloaded, in_library) = marks(g);
                        GameCard {
                            id: g.id as i32,
                            title: g.title.clone().into(),
                            platform: g.platform.clone().into(),
                            cover: Image::default(),
                            has_cover: false,
                            downloaded,
                            in_library,
                            focused: focus == Some(start + j),
                            favorite: g.favorite,
                            versions: g.versions as i32,
                            aspect: crate::details::box_aspect(&g.platform_slug),
                        }
                    })
                    .collect();
                if crate::i18n::rtl() {
                    cards.reverse();
                }
                GameRow {
                    shelf: crate::details::shelf_height(cards.iter().map(|c| c.aspect)),
                    cards: ModelRc::new(VecModel::from(cards)),
                }
            })
            .collect();
        lib.shelves = rows.iter().map(|r| r.shelf).collect();
        lib.rows.set_vec(rows);
    }

    fn row_shown(&self, row: usize) {
        let (games, wanted) = {
            let mut lib = self.library.borrow_mut();
            let total = lib.games.len();
            lib.recent.push(row);
            let visible: HashSet<i64> = lib
                .recent
                .rows()
                .flat_map(|r| {
                    lib.games[row_range(r, total, lib.columns)]
                        .iter()
                        .map(|g| g.id)
                })
                .collect();
            *lib.wanted.lock().unwrap() = visible;
            let games: Vec<(i64, String)> = lib.games[row_range(row, total, lib.columns)]
                .iter()
                .filter_map(|g| Some((g.id, g.cover.clone()?)))
                .collect();
            (games, lib.wanted.clone())
        };
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        for (id, cover) in games {
            let cached = self.shared.covers.path_for(id, &cover);
            if cached.exists() {
                self.show_cover(id, &cached);
                continue;
            }
            if !self.library.borrow_mut().loading.insert(id) {
                continue;
            }
            let covers = self.shared.covers.clone();
            let downloads = self.shared.downloads.clone();
            let wanted = wanted.clone();
            let client = client.clone();
            self.shared.rt.spawn(async move {
                let _permit = downloads.acquire_owned().await;
                let result = if wanted.lock().unwrap().contains(&id) {
                    covers.ensure(&client, id, &cover).await.map(Some)
                } else {
                    Ok(None)
                };
                on_ui(move |c| {
                    c.library.borrow_mut().loading.remove(&id);
                    match result {
                        Ok(Some(path)) => c.show_cover(id, &path),
                        Ok(None) => {}
                        Err(e) => tracing::debug!("cover {id}: {e}"),
                    }
                });
            });
        }
    }

    fn position_of(&self, id: i64) -> Option<(usize, usize)> {
        let lib = self.library.borrow();
        let index = lib.games.iter().position(|g| g.id == id)?;
        let columns = lib.columns.max(1);
        let row = index / columns;
        let row_len = crate::grid::row_range(row, lib.games.len(), columns).len();
        let column = crate::grid::shown_column(index % columns, row_len, crate::i18n::rtl());
        Some((row, column))
    }

    fn set_card_cover(&self, id: i64, image: Option<Image>) {
        let Some((row, col)) = self.position_of(id) else {
            return;
        };
        let rows = self.library.borrow().rows.clone();
        let Some(row_data) = rows.row_data(row) else {
            return;
        };
        let Some(mut card) = row_data.cards.row_data(col) else {
            return;
        };
        card.has_cover = image.is_some();
        card.cover = image.unwrap_or_default();
        row_data.cards.set_row_data(col, card);
    }

    fn set_card_focused(&self, id: i64, focused: bool) {
        let Some((row, col)) = self.position_of(id) else {
            return;
        };
        let rows = self.library.borrow().rows.clone();
        let Some(row_data) = rows.row_data(row) else {
            return;
        };
        let Some(mut card) = row_data.cards.row_data(col) else {
            return;
        };
        card.focused = focused;
        row_data.cards.set_row_data(col, card);
    }

    fn show_cover(&self, id: i64, path: &Path) {
        {
            let lib = self.library.borrow();
            if lib.covers.contains(id) || !lib.wanted.lock().unwrap().contains(&id) {
                return;
            }
        }
        let Ok(image) = Image::load_from_path(path) else {
            return;
        };
        self.set_card_cover(id, Some(image));
        let evicted = self.library.borrow_mut().covers.touch(id);
        for old in evicted {
            self.set_card_cover(old, None);
        }
    }

    fn sync(&self) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let Some(ui) = self.ui() else { return };
        if ui.get_syncing() {
            return;
        }
        ui.set_syncing(true);
        ui.set_sync_status(tr!("Syncing…").into());
        let generation = self.sync_generation.get() + 1;
        self.sync_generation.set(generation);
        let cancel = Arc::new(AtomicBool::new(false));
        *self.sync_cancel.borrow_mut() = cancel.clone();
        let store = self.shared.store.clone();
        let collections = self.has_scope("collections.read");
        let statuses = self.has_scope("roms.user.read");
        self.shared.rt.spawn(async move {
            let result = sync_library(&client, &store, PAGE_SIZE, &cancel).await;
            if result.is_ok() && collections && !cancel.load(Ordering::SeqCst) {
                if let Err(e) = crate::collections::sync_collections(&client, &store).await {
                    tracing::warn!("syncing collections: {e}");
                }
            }
            if result.is_ok() && !cancel.load(Ordering::SeqCst) {
                if let Err(e) = crate::sync::sync_played(&client, &store, PAGE_SIZE, &cancel).await
                {
                    tracing::warn!("syncing recently played games: {e}");
                }
            }
            if result.is_ok() && statuses && !cancel.load(Ordering::SeqCst) {
                if let Err(e) =
                    crate::sync::sync_statuses(&client, &store, PAGE_SIZE, &cancel).await
                {
                    tracing::warn!("syncing play statuses: {e}");
                }
            }
            on_ui(move |c| c.sync_finished(generation, result));
        });
    }

    fn sync_finished(&self, generation: u64, result: Result<SyncReport, Error>) {
        if generation != self.sync_generation.get() {
            return;
        }
        let Some(ui) = self.ui() else { return };
        ui.set_syncing(false);
        match result {
            Ok(_) => {
                self.set_offline(false);
                ui.set_sync_status("".into());
                self.sync_pending();
                self.upload_play_sessions();
                self.upload_screenshots();
                self.send_pending_unlocks();
                self.refresh_recommendations();
                self.refresh_notifications();
                self.refresh_installs();
                self.pump_installs();
            }
            Err(Error::Cancelled) => return,
            Err(Error::Unauthorized) => return self.needs_repair(),
            Err(Error::Unreachable) => {
                self.set_offline(true);
                ui.set_sync_status(tr!("Offline: showing downloaded games").into());
            }
            Err(e) => ui.set_sync_status(tr!("Sync failed: {e}", e).into()),
        }
        self.reload_sidebar();
        self.reload_games();
        if let Some(id) = self.current_game_id() {
            self.refresh_status_controls(id);
        }
    }
}

async fn begin_pairing(
    candidates: Vec<url::Url>,
    store: &Mutex<Store>,
) -> Result<(Client, DeviceAuth), String> {
    let (device_id, name) = {
        let store = store.lock().unwrap();
        (identity::device_id(&store), identity::device_name())
    };
    let mut last_error =
        tr!("Could not reach the server. Check the address and that RomM is running.");
    let mut untrusted = false;
    for base in candidates {
        let client = Client::new(base);
        match client.hello().await {
            Ok(hb) => {
                check_version(&hb.system.version)?;
                return match client.device_init(&device_id, &name).await {
                    Ok(auth) => Ok((client, auth)),
                    Err(Error::Status(404)) => Err(tr!(
                        "This server does not support device sign-in. Update RomM to 5.0 or newer."
                    )),
                    Err(e) => Err(tr!("Could not start sign-in: {e}.", e)),
                };
            }
            Err(Hello::Untrusted) => untrusted = true,
            Err(Hello::Other(Error::Unreachable)) => {}
            Err(Hello::Other(e)) => {
                last_error = tr!("That doesn't look like a RomM server ({e}).", e);
            }
        }
    }
    // The address is right and a server is there, which no other failure says as much about.
    if untrusted {
        return Err(tr!(
            "This computer doesn't trust the server's certificate. If the server signed it itself, add it to this computer's trusted certificates."
        ));
    }
    Err(last_error)
}

async fn poll_until_done(client: Client, auth: DeviceAuth) {
    let mut poller = Poller::new(auth.interval, auth.expires_in, Instant::now());
    let mut wait = Duration::from_secs(auth.interval.max(1));
    loop {
        tokio::time::sleep(wait).await;
        let outcome = client
            .device_token(&auth.device_code)
            .await
            .unwrap_or(PollOutcome::Pending);
        match poller.next(&outcome, Instant::now()) {
            PollStep::Wait(next) => wait = next,
            PollStep::Done => {
                let outcome = match outcome {
                    PollOutcome::Pending | PollOutcome::SlowDown => PollOutcome::Expired,
                    o => o,
                };
                on_ui(move |c| c.pairing_finished(outcome));
                return;
            }
        }
    }
}
