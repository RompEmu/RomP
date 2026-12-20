use super::{
    on_ui, with_controller, Controller, SCREEN_CONNECT, SCREEN_FIND, SCREEN_GAME, SCREEN_LIBRARY,
    SCREEN_SETTINGS,
};
use crate::big_picture::{self, MainAction, MoreItem, MoreState, PageState, Sources};
use crate::i18n::translate;
use crate::restore::{Observed, Placement, WINDOW_KEY};
use crate::store::{CollectionKind, GameFilter, Scope, SortOrder};
use crate::{gettext_noop, BigPictureListRow, BigPictureShelf, BigPictureTile, GameCard};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel};
use std::rc::Rc;
use std::time::{Duration, SystemTime};
use tr::tr;

pub(super) const TILE_COLUMNS: usize = 5;

/// A tile's covers in order; one not loaded yet is an empty image, so the others keep their place.
fn tile_images(
    covers: &[(i64, String)],
    loaded: &std::collections::HashMap<i64, Image>,
) -> ModelRc<Image> {
    let images: Vec<Image> = covers
        .iter()
        .map(|(id, _)| loaded.get(id).cloned().unwrap_or_default())
        .collect();
    ModelRc::from(Rc::new(VecModel::from(images)))
}
pub(super) const TAB_SEARCH: i32 = 3;
pub(super) const BIG_PICTURE_TABS: i32 = 4;
pub(super) const BAR_ITEMS: i32 = 8;
const HERO_DELAY: Duration = Duration::from_millis(250);
const SAY_FOR: Duration = Duration::from_secs(10);
const BIG_PICTURE_MONITOR_KEY: &str = "big_picture_monitor";
/// Keeps the focused tile this many tiles from the start of its shelf while scrolling.
const SCROLL_LEAD: usize = 2;

pub(super) const BUTTON_MAIN: i32 = 0;
pub(super) const BUTTON_START_OVER: i32 = 1;
pub(super) const BUTTON_SLOTS: i32 = 2;
pub(super) const BUTTON_ACHIEVEMENTS: i32 = 3;
pub(super) const BUTTON_MORE: i32 = 4;
pub(super) const PANEL_SLOTS: i32 = 1;
pub(super) const PANEL_ACHIEVEMENTS: i32 = 2;
pub(super) const PANEL_MORE: i32 = 3;
pub(super) const PANEL_CONFLICT: i32 = 4;
pub(super) const PANEL_VERSIONS: i32 = 5;
pub(super) const PANEL_FILES: i32 = 6;
pub(super) const PANEL_PATCHES: i32 = 8;
pub(super) const PANEL_PLAYTHROUGH: i32 = 9;
pub(super) const PANEL_HISTORY: i32 = 10;
pub(super) const PANEL_STEAM: i32 = 11;
pub(super) const PANEL_STATUS: i32 = 7;

#[derive(Default)]
pub(super) struct BigPictureState {
    pub shelves: Vec<big_picture::Shelf>,
    pub focus: crate::navigation::ShelfFocus,
    pub cards: Vec<Rc<VecModel<GameCard>>>,
    pub model: Rc<VecModel<BigPictureShelf>>,
    pub tiles: Vec<String>,
    pub tile_names: Vec<String>,
    /// The games on each tile's square of covers, for collections.
    /// `None` until the tile has come near the focus: there can be hundreds of collections.
    pub tile_covers: Vec<Option<Vec<(i64, String)>>>,
    pub tile_focus: usize,
    pub tiles_model: Rc<VecModel<BigPictureTile>>,
    pub covers: std::collections::HashMap<i64, Image>,
    pub desktop: Option<Placement>,
    /// The list and search the desktop was on, which Big Picture mode's grids and Search change.
    pub desktop_view: Option<(String, String)>,
    pub clock: Option<Timer>,
    pub hero: Option<Timer>,
    pub guide_held: bool,
    pub pointer_hidden: bool,
    pub feature_actions: Vec<super::big_picture_features::Action>,
    pub revealed: std::collections::HashSet<(usize, String)>,
    pub more: Vec<big_picture::MoreItem>,
    pub pointer: crate::pointer::StickPointer,
    pub pointer_at: Option<std::time::Instant>,
    pub pointer_clicks: [bool; 2],
    pub said: Option<(String, Timer)>,
    pub downloading: String,
    /// The row of the notifications panel that has the focus, and what it was when last looked
    /// at, to follow it when rows come and go.
    pub inbox_focus: usize,
    pub inbox_row: Option<big_picture::InboxRow>,
}

impl Controller {
    pub(super) fn enter_big_picture(&self) {
        let Some(ui) = self.ui() else { return };
        if self.running.borrow().is_some() || self.big_picture.replace(true) {
            return;
        }
        ui.set_big_picture_intro(true);
        self.nav_repeat.borrow_mut().suspend();
        self.hold_whats_new();
        let saved =
            || Placement::from_json(self.shared.store.lock().unwrap().get(WINDOW_KEY).as_deref());
        self.big_picture_state.borrow_mut().desktop = if ui.window().is_visible() {
            Placement::update(saved(), &Observed::of(ui.window()))
        } else {
            saved()
        };
        let search = ui.get_search().to_string();
        self.big_picture_state.borrow_mut().desktop_view =
            Some((self.selected.borrow().clone(), search.clone()));
        if !search.is_empty() {
            ui.set_search("".into());
            self.set_search(String::new());
        }
        crate::scale::set_factor(self.prefs.get().big_picture_scale_factor());
        self.move_to_big_picture_monitor(&ui);
        ui.window().set_fullscreen(true);
        crate::mouse::pointer_moved();
        self.show_pointer(&ui, false);
        {
            let state = self.big_picture_state.borrow();
            ui.set_big_picture_shelves(ModelRc::from(state.model.clone()));
            ui.set_big_picture_tiles(ModelRc::from(state.tiles_model.clone()));
        }
        ui.set_big_picture(true);
        ui.global::<crate::Pad>().set_big_picture(true);
        ui.set_big_picture_tab(0);
        ui.set_big_picture_grid_open(false);
        ui.set_big_picture_row(-1);
        ui.set_big_picture_in_bar(false);
        ui.set_big_picture_bar_item(0);
        if ui.get_screen() == SCREEN_SETTINGS {
            self.back_to_library();
        }
        self.start_big_picture_clock();
        self.refresh_big_picture();
        if self.big_picture_state.borrow().focus.current().is_none() {
            self.big_picture_move_home(crate::navigation::Dir::Down);
        }
        self.show_big_picture_game();
    }

    pub(super) fn leave_big_picture(&self) {
        let Some(ui) = self.ui() else { return };
        if !self.big_picture.replace(false) {
            return;
        }
        self.big_picture_pointer_rest();
        ui.set_big_picture_intro(false);
        ui.set_big_picture(false);
        ui.global::<crate::Pad>().set_big_picture(false);
        self.osk_close();
        if ui.get_big_picture_tab() == TAB_SEARCH {
            self.clear_big_picture_search();
        }
        // In Big Picture mode a game that is ready stays in the notifications panel until it is dealt
        // with there. The desktop's card has no such place and goes after a while, so it goes now.
        if ui.get_install_card_done() {
            self.hide_install_card();
        }
        // The desktop's Settings has no About section: it has a window for that.
        if ui.get_settings_section() >= crate::pad_keys::SETTINGS_SECTIONS {
            ui.set_settings_section(0);
            self.settings_section_changed(0);
        }
        let view = self.big_picture_state.borrow_mut().desktop_view.take();
        if let Some((selected, search)) = view {
            ui.set_search(search.as_str().into());
            self.library.borrow_mut().filter.search = search;
            self.select(selected);
        }
        if ui.get_screen() == SCREEN_FIND {
            self.stop_finding();
            ui.set_screen(SCREEN_CONNECT);
        }
        ui.set_big_picture_power_open(false);
        if matches!(
            ui.get_screen(),
            SCREEN_LIBRARY | SCREEN_GAME | SCREEN_SETTINGS
        ) {
            self.show_whats_new_if_due();
        }
        self.show_pointer(&ui, true);
        ui.window().set_fullscreen(false);
        crate::scale::set_factor(self.prefs.get().scale_factor());
        let mut state = self.big_picture_state.borrow_mut();
        state.clock = None;
        state.hero = None;
        if let Some(placement) = state.desktop.take() {
            placement.apply(ui.window());
        }
    }

    fn move_to_big_picture_monitor(&self, ui: &crate::AppWindow) {
        let saved = self
            .shared
            .store
            .lock()
            .unwrap()
            .get(BIG_PICTURE_MONITOR_KEY);
        let current = ui.window().with_winit_window(|w| {
            let monitors: Vec<_> = w.available_monitors().collect();
            let names: Vec<String> = monitors
                .iter()
                .map(|m| m.name().unwrap_or_default())
                .collect();
            let target = match big_picture::monitor_to_use(saved.as_deref(), &names) {
                Some(i) => Some(monitors[i].clone()),
                None if saved.is_some() => w.primary_monitor(),
                None => None,
            };
            if let Some(monitor) = target {
                w.set_outer_position(monitor.position());
            }
            w.current_monitor().and_then(|m| m.name())
        });
        if let Some(name) = current.flatten() {
            self.shared
                .store
                .lock()
                .unwrap()
                .set(BIG_PICTURE_MONITOR_KEY, &name);
        }
    }

    /// Hides the system pointer while it rests, as nothing on a TV needs it.
    pub(super) fn update_big_picture_pointer(&self) {
        let Some(ui) = self.ui() else { return };
        let visible = !crate::mouse::pointer_resting();
        if self.big_picture_state.borrow().pointer_hidden == visible {
            self.show_pointer(&ui, visible);
        }
    }

    fn show_pointer(&self, ui: &crate::AppWindow, visible: bool) {
        self.big_picture_state.borrow_mut().pointer_hidden = !visible;
        ui.window()
            .with_winit_window(|w| w.set_cursor_visible(visible));
    }

    pub(super) fn refresh_big_picture(&self) {
        if !self.big_picture.get() {
            return;
        }
        let downloaded_only = self.library.borrow().filter.downloaded_only || self.offline.get();
        let library_sort = self.library.borrow().filter.sort;
        let show_collections = self.has_scope("collections.read");
        let sources = {
            let store = self.shared.store.lock().unwrap();
            let list = |scope: Scope, sort: SortOrder| {
                store.games(&GameFilter {
                    scope,
                    search: String::new(),
                    downloaded_only,
                    min_players: self.library.borrow().filter.min_players,
                    sort,
                })
            };
            Sources {
                played: list(Scope::Recent, SortOrder::LastPlayed),
                now_playing: list(Scope::NowPlaying, SortOrder::LastPlayed),
                backlog: list(Scope::Backlog, SortOrder::Added),
                added: list(Scope::All, SortOrder::Added),
                consoles: super::collections::order_platforms(
                    store.platforms(downloaded_only),
                    self.prefs.get().console_order,
                )
                .into_iter()
                .map(|p| {
                    let games = list(Scope::Platform(p.id), library_sort);
                    (p, games)
                })
                .collect(),
                collections: if show_collections {
                    store
                        .collections(downloaded_only)
                        .into_iter()
                        .filter(|c| big_picture::on_home(c.kind))
                        .map(|c| {
                            let games = list(Scope::Collection(c.key.clone()), library_sort);
                            (c, games)
                        })
                        .collect()
                } else {
                    Vec::new()
                },
            }
        };
        let shelves = big_picture::shelves(sources);
        {
            let mut state = self.big_picture_state.borrow_mut();
            let focused = focused_game(&state);
            if let (Some(id), Some(near)) = (focused, state.focus.current()) {
                match big_picture::find(&shelves, id, near) {
                    Some((row, col)) => state.focus.set(row, col),
                    None if shelves.is_empty() => state.focus = Default::default(),
                    None => state.focus.set(near.0.min(shelves.len() - 1), 0),
                }
            }
            state.shelves = shelves;
        }
        self.rebuild_big_picture_shelves();
        self.show_big_picture_tiles();
        self.big_picture_focus_changed();
    }

    fn rebuild_big_picture_shelves(&self) {
        let marks = self.library_marks();
        let mut state = self.big_picture_state.borrow_mut();
        let current = state.focus.current();
        let cards: Vec<Rc<VecModel<GameCard>>> = state
            .shelves
            .iter()
            .enumerate()
            .map(|(row, shelf)| {
                Rc::new(VecModel::from(
                    shelf
                        .games
                        .iter()
                        .enumerate()
                        .map(|(i, g)| {
                            let cover = state.covers.get(&g.id).cloned();
                            let (downloaded, in_library) = marks(g);
                            GameCard {
                                id: g.id as i32,
                                title: g.title.clone().into(),
                                platform: g.platform.clone().into(),
                                has_cover: cover.is_some(),
                                cover: cover.unwrap_or_default(),
                                downloaded,
                                in_library,
                                focused: current == Some((row, i)),
                                favorite: g.favorite,
                                versions: g.versions as i32,
                                aspect: crate::details::box_aspect(&g.platform_slug),
                            }
                        })
                        .collect::<Vec<_>>(),
                ))
            })
            .collect();
        let rows: Vec<BigPictureShelf> = state
            .shelves
            .iter()
            .zip(&cards)
            .enumerate()
            .map(|(row, (shelf, cards))| shelf_row(shelf, cards, &state.focus, row))
            .collect();
        state.model.set_vec(rows);
        state.cards = cards;
    }

    /// Updates focus marks, scroll and the hero after focus moved, without rebuilding the shelves.
    pub(super) fn big_picture_focus_changed(&self) {
        let Some(ui) = self.ui() else { return };
        {
            let state = self.big_picture_state.borrow();
            let current = state.focus.current();
            for (row, (shelf, cards)) in state.shelves.iter().zip(&state.cards).enumerate() {
                for i in 0..cards.row_count() {
                    let Some(mut card) = cards.row_data(i) else {
                        continue;
                    };
                    let focused = current == Some((row, i));
                    if card.focused != focused {
                        card.focused = focused;
                        cards.set_row_data(i, card);
                    }
                }
                let wanted = shelf_row(shelf, cards, &state.focus, row);
                if state.model.row_data(row).is_none_or(|r| {
                    r.scroll != wanted.scroll || r.see_all_focused != wanted.see_all_focused
                }) {
                    state.model.set_row_data(row, wanted);
                }
            }
            ui.set_big_picture_row(current.map_or(-1, |(row, _)| row as i32));
        }
        self.big_picture_request_covers();
        self.schedule_big_picture_hero();
    }

    fn big_picture_request_covers(&self) {
        let wanted: Vec<(i64, String)> = {
            let state = self.big_picture_state.borrow();
            let row = state.focus.row.unwrap_or(0);
            state
                .shelves
                .iter()
                .skip(row.saturating_sub(1))
                .take(4)
                .flat_map(|s| s.games.iter())
                .filter(|g| !state.covers.contains_key(&g.id))
                .filter_map(|g| Some((g.id, g.cover.clone()?)))
                .collect()
        };
        self.big_picture_load_covers(wanted);
    }

    fn big_picture_load_covers(&self, wanted: Vec<(i64, String)>) {
        let client = self.client.borrow().clone();
        for (id, cover) in wanted {
            let cached = self.shared.covers.path_for(id, &cover);
            if cached.exists() {
                if let Ok(image) = Image::load_from_path(&cached) {
                    self.set_big_picture_cover(id, image);
                }
                continue;
            }
            let Some(client) = client.clone() else {
                continue;
            };
            if !self.library.borrow_mut().loading.insert(id) {
                continue;
            }
            let covers = self.shared.covers.clone();
            let downloads = self.shared.downloads.clone();
            self.shared.rt.spawn(async move {
                let _permit = downloads.acquire_owned().await;
                let result = covers.ensure(&client, id, &cover).await;
                on_ui(move |c| {
                    c.library.borrow_mut().loading.remove(&id);
                    match result {
                        Ok(path) => {
                            if let Ok(image) = Image::load_from_path(&path) {
                                c.set_big_picture_cover(id, image);
                            }
                        }
                        Err(e) => tracing::debug!("cover {id}: {e}"),
                    }
                });
            });
        }
    }

    fn set_big_picture_cover(&self, id: i64, image: Image) {
        let mut state = self.big_picture_state.borrow_mut();
        state.covers.insert(id, image.clone());
        for cards in &state.cards {
            for i in 0..cards.row_count() {
                if let Some(mut card) = cards.row_data(i).filter(|c| i64::from(c.id) == id) {
                    card.cover = image.clone();
                    card.has_cover = true;
                    cards.set_row_data(i, card);
                }
            }
        }
        for (i, covers) in state.tile_covers.iter().enumerate() {
            let Some(covers) = covers.as_ref().filter(|c| c.iter().any(|(g, _)| *g == id)) else {
                continue;
            };
            if let Some(mut tile) = state.tiles_model.row_data(i) {
                tile.covers = tile_images(covers, &state.covers);
                state.tiles_model.set_row_data(i, tile);
            }
        }
    }

    fn schedule_big_picture_hero(&self) {
        let Some(id) = focused_game(&self.big_picture_state.borrow()) else {
            if let Some(ui) = self.ui() {
                ui.set_big_picture_hero_title("".into());
                ui.set_big_picture_hero_detail("".into());
                ui.set_big_picture_has_hero_art(false);
            }
            return;
        };
        if let Some(ui) = self.ui() {
            ui.set_big_picture_has_hero_art(false);
        }
        let timer = Timer::default();
        timer.start(TimerMode::SingleShot, HERO_DELAY, move || {
            with_controller(|c| c.show_big_picture_hero(id));
        });
        self.big_picture_state.borrow_mut().hero = Some(timer);
    }

    fn show_big_picture_hero(&self, id: i64) {
        let Some(ui) = self.ui() else { return };
        let Some(detail) = self.shared.store.lock().unwrap().game(id) else {
            return;
        };
        let stats = crate::play_stats::describe(&self.known_play_stats(id), SystemTime::now());
        let detail_line = [crate::details::subtitle(&detail), stats]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        ui.set_big_picture_hero_title(detail.title.clone().into());
        ui.set_big_picture_hero_detail(detail_line.into());
        let covers = &self.shared.covers;
        let cached = detail
            .screenshots
            .first()
            .and_then(|url| covers.cached_screenshot(id, url))
            .or_else(|| {
                detail
                    .cover_large
                    .as_deref()
                    .and_then(|c| covers.cached_large(id, c))
            });
        if let Some(image) = cached.and_then(|p| Image::load_from_path(&p).ok()) {
            ui.set_big_picture_hero_art(image);
            ui.set_big_picture_has_hero_art(true);
            return;
        }
        let (Some(client), Some(url)) = (
            self.client.borrow().clone().filter(|_| !self.offline.get()),
            detail.screenshots.first().cloned(),
        ) else {
            return;
        };
        let covers = self.shared.covers.clone();
        self.shared.rt.spawn(async move {
            let Ok(path) = covers.ensure_screenshot(&client, id, &url).await else {
                return;
            };
            on_ui(move |c| {
                if focused_game(&c.big_picture_state.borrow()) != Some(id) {
                    return;
                }
                if let (Some(ui), Ok(image)) = (c.ui(), Image::load_from_path(&path)) {
                    ui.set_big_picture_hero_art(image);
                    ui.set_big_picture_has_hero_art(true);
                }
            });
        });
    }

    pub(super) fn show_big_picture_tiles(&self) {
        let Some(ui) = self.ui() else { return };
        let tab = ui.get_big_picture_tab();
        let downloaded_only = self.library.borrow().filter.downloaded_only || self.offline.get();
        let show_collections = self.has_scope("collections.read");
        let entries: Vec<(String, String, String, Option<Image>)> = {
            let store = self.shared.store.lock().unwrap();
            if tab == 1 {
                super::collections::order_platforms(
                    store.platforms(downloaded_only),
                    self.prefs.get().console_order,
                )
                .into_iter()
                .map(|p| {
                    let icon = self
                        .shared
                        .covers
                        .cached_icon(&p.slug)
                        .and_then(|path| Image::load_from_path(&path).ok());
                    let count = tr!("{n} game" | "{n} games" % p.count);
                    (format!("p:{}", p.id), p.name, count, icon)
                })
                .collect()
            } else if show_collections {
                store
                    .collections(downloaded_only)
                    .into_iter()
                    .map(|c| {
                        let name = if c.kind == CollectionKind::Favorites {
                            tr!("Favorites")
                        } else {
                            c.name
                        };
                        let count = tr!("{n} game" | "{n} games" % c.count);
                        (c.key, name, count, None)
                    })
                    .collect()
            } else {
                Vec::new()
            }
        };
        let mut state = self.big_picture_state.borrow_mut();
        state.tile_focus = state.tile_focus.min(entries.len().saturating_sub(1));
        let focus = state.tile_focus;
        state.tiles = entries.iter().map(|e| e.0.clone()).collect();
        state.tile_names = entries.iter().map(|e| e.1.clone()).collect();
        state.tile_covers = vec![None; if tab == 2 { entries.len() } else { 0 }];
        let tiles: Vec<BigPictureTile> = entries
            .into_iter()
            .enumerate()
            .map(|(i, (key, name, detail, image))| BigPictureTile {
                key: key.into(),
                name: name.into(),
                detail: detail.into(),
                has_image: image.is_some(),
                image: image.unwrap_or_default(),
                covers: ModelRc::default(),
                focused: i == focus,
            })
            .collect();
        state.tiles_model.set_vec(tiles);
        ui.set_big_picture_tiles_row((focus / TILE_COLUMNS) as i32);
        ui.set_big_picture_tiles_covers(tab == 2);
        drop(state);
        self.big_picture_tile_covers();
    }

    /// Fills in the covers on the tiles around the focused one.
    fn big_picture_tile_covers(&self) {
        let downloaded_only = self.library.borrow().filter.downloaded_only || self.offline.get();
        let mut cached = Vec::new();
        let mut missing = Vec::new();
        {
            let mut state = self.big_picture_state.borrow_mut();
            let state = &mut *state;
            let first = (state.tile_focus / TILE_COLUMNS).saturating_sub(1) * TILE_COLUMNS;
            let last = (first + 4 * TILE_COLUMNS).min(state.tile_covers.len());
            let store = self.shared.store.lock().unwrap();
            let mut library = self.library.borrow_mut();
            for i in first..last {
                if state.tile_covers[i].is_some() {
                    continue;
                }
                let side = big_picture::MOSAIC_SIDE * big_picture::MOSAIC_SIDE;
                let covers = big_picture::mosaic(store.collection_covers(
                    &state.tiles[i],
                    downloaded_only,
                    side,
                ));
                if let Some(mut tile) = state.tiles_model.row_data(i) {
                    tile.covers = tile_images(&covers, &state.covers);
                    state.tiles_model.set_row_data(i, tile);
                }
                for (id, cover) in &covers {
                    if state.covers.contains_key(id) {
                        continue;
                    }
                    let path = self.shared.covers.path_for(*id, cover);
                    if !path.exists() {
                        missing.push((*id, cover.clone()));
                    } else if library.loading.insert(*id) {
                        cached.push((*id, path));
                    }
                }
                state.tile_covers[i] = Some(covers);
            }
        }
        self.big_picture_load_covers(missing);
        if cached.is_empty() {
            return;
        }
        // Hundreds of small pictures: decoding them here would hold up the whole screen.
        self.shared.rt.spawn_blocking(move || {
            for (id, path) in cached {
                let pixels = image::open(&path).ok().map(|picture| {
                    let rgba = picture.to_rgba8();
                    slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        rgba.as_raw(),
                        rgba.width(),
                        rgba.height(),
                    )
                });
                on_ui(move |c| {
                    c.library.borrow_mut().loading.remove(&id);
                    if let Some(pixels) = pixels {
                        c.set_big_picture_cover(id, Image::from_rgba8(pixels));
                    }
                });
            }
        });
    }

    pub(super) fn focus_big_picture_tile(&self, index: usize) {
        let Some(ui) = self.ui() else { return };
        let mut state = self.big_picture_state.borrow_mut();
        let previous = state.tile_focus;
        state.tile_focus = index;
        for (i, focused) in [(previous, false), (index, true)] {
            if let Some(mut tile) = state.tiles_model.row_data(i) {
                tile.focused = focused;
                state.tiles_model.set_row_data(i, tile);
            }
        }
        ui.set_big_picture_tiles_row((index / TILE_COLUMNS) as i32);
        drop(state);
        self.big_picture_tile_covers();
    }

    fn start_big_picture_clock(&self) {
        let tick = || {
            with_controller(|c| {
                if let Some(ui) = c.ui() {
                    ui.set_big_picture_clock(clock_text().into());
                    ui.set_big_picture_battery(big_picture::battery());
                }
            });
        };
        tick();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_secs(10), tick);
        self.big_picture_state.borrow_mut().clock = Some(timer);
    }

    pub(super) fn big_picture_move_home(&self, dir: crate::navigation::Dir) {
        let lens: Vec<usize> = self
            .big_picture_state
            .borrow()
            .shelves
            .iter()
            .map(|s| s.games.len() + usize::from(s.more))
            .collect();
        let moved = self.big_picture_state.borrow_mut().focus.step(dir, &lens);
        if let Some(ui) = self.ui() {
            if moved == crate::navigation::ShelfMove::TopBar {
                ui.set_big_picture_in_bar(true);
                ui.set_big_picture_bar_item(ui.get_big_picture_tab());
            } else if moved == crate::navigation::ShelfMove::Moved {
                ui.set_big_picture_in_bar(false);
            }
        }
        if moved != crate::navigation::ShelfMove::Stayed {
            self.big_picture_focus_changed();
        }
    }

    pub(super) fn open_power(&self) {
        let Some(ui) = self.ui() else { return };
        let items: Vec<crate::BigPicturePowerItem> = power_labels()
            .iter()
            .map(|(label, danger)| crate::BigPicturePowerItem {
                label: translate(label).into(),
                danger: *danger,
            })
            .collect();
        ui.set_big_picture_power_items(ModelRc::new(VecModel::from(items)));
        ui.set_big_picture_power_focus(0);
        ui.set_big_picture_power_confirm(-1);
        ui.set_big_picture_power_error("".into());
        ui.set_big_picture_power_open(true);
    }

    pub(super) fn power_clicked(&self, index: i32) {
        let Some(ui) = self.ui() else { return };
        ui.set_big_picture_power_focus(index);
        let action = match index {
            0 => {
                self.close_power();
                return self.leave_big_picture();
            }
            1 => {
                self.close_power();
                self.save_session();
                if !self.may_quit() {
                    return;
                }
                let _ = slint::quit_event_loop();
                return;
            }
            2 => crate::power::Action::Sleep,
            3 => crate::power::Action::Restart,
            _ => crate::power::Action::ShutDown,
        };
        if action != crate::power::Action::Sleep && ui.get_big_picture_power_confirm() != index {
            ui.set_big_picture_power_confirm(index);
            return;
        }
        ui.set_big_picture_power_confirm(-1);
        if self.running.borrow().is_some() {
            ui.set_big_picture_power_error(tr!("Quit the game first.").into());
            return;
        }
        if !self.syncs.borrow().is_empty() {
            ui.set_big_picture_power_error(tr!("Wait for saves to finish syncing.").into());
            return;
        }
        self.save_session();
        ui.set_big_picture_power_error("".into());
        self.shared.rt.spawn_blocking(move || {
            if let Err(reason) = crate::power::run(action) {
                tracing::warn!("power: {reason}");
                on_ui(move |c| {
                    if let Some(ui) = c.ui() {
                        ui.set_big_picture_power_error(tr!("Couldn't do that: {}", reason).into());
                    }
                });
            }
        });
    }

    pub(super) fn close_power(&self) {
        if let Some(ui) = self.ui() {
            ui.set_big_picture_power_open(false);
            ui.set_big_picture_power_confirm(-1);
        }
    }

    pub(super) fn big_picture_shelf_clicked(&self, row: usize, index: usize) {
        let (kind, title, id) = {
            let state = self.big_picture_state.borrow();
            let Some(shelf) = state.shelves.get(row) else {
                return;
            };
            (
                shelf.kind.clone(),
                shelf.title.clone(),
                shelf.games.get(index).map(|g| g.id),
            )
        };
        self.big_picture_state.borrow_mut().focus.set(row, index);
        self.big_picture_focus_changed();
        match id {
            Some(id) => self.open_game(id),
            None => self.open_big_picture_grid(&kind.key(), title),
        }
    }

    pub(super) fn big_picture_tile_clicked(&self, key: &str) {
        let name = {
            let state = self.big_picture_state.borrow();
            let Some(i) = state.tiles.iter().position(|k| k == key) else {
                return;
            };
            state.tile_names[i].clone()
        };
        self.open_big_picture_grid(key, name);
    }

    pub(super) fn open_big_picture_grid(&self, key: &str, title: String) {
        let Some(ui) = self.ui() else { return };
        self.nav_card.set(None);
        self.select(key.to_string());
        ui.set_big_picture_grid_title(title.into());
        ui.set_big_picture_grid_consoles(crate::big_picture::mixes_consoles(key));
        ui.set_big_picture_grid_open(true);
        ui.set_big_picture_in_bar(false);
        self.focus_card(Some(0));
        self.big_picture_grid_covers();
    }

    pub(super) fn close_big_picture_grid(&self) {
        if let Some(ui) = self.ui() {
            ui.set_big_picture_grid_open(false);
            ui.set_big_picture_in_bar(false);
        }
        self.big_picture_focus_changed();
    }

    pub(super) fn big_picture_grid_covers(&self) {
        let (row, rows) = {
            let lib = self.library.borrow();
            let columns = lib.columns.max(1);
            (
                self.nav_card.get().unwrap_or(0) / columns,
                crate::grid::row_count(lib.games.len(), columns),
            )
        };
        for r in row.saturating_sub(1)..(row + 4).min(rows) {
            self.row_shown(r);
        }
    }

    pub(super) fn big_picture_tab_clicked(&self, tab: i32) {
        let Some(ui) = self.ui() else { return };
        // The tabs stay in reach above a game's page: choosing one there, by the shoulder
        // buttons, the bar or the pointer, leaves the page for it.
        if ui.get_screen() == SCREEN_GAME {
            self.big_picture_back_from_game();
        }
        ui.set_big_picture_search_typing(false);
        if clears_search(ui.get_big_picture_tab(), tab) {
            self.clear_big_picture_search();
        }
        ui.set_big_picture_tab(tab);
        ui.set_big_picture_grid_open(false);
        ui.set_big_picture_bar_item(tab);
        match tab {
            0 => self.big_picture_focus_changed(),
            TAB_SEARCH => self.open_big_picture_search(),
            _ => self.show_big_picture_tiles(),
        }
    }

    /// Search, with the keyboard up. Passing through the tab leaves the keyboard closed, since it
    /// would take the buttons that switch tabs.
    pub(super) fn big_picture_type_search(&self) {
        self.big_picture_tab_clicked(TAB_SEARCH);
        if let Some(ui) = self.ui() {
            ui.set_big_picture_search_typing(true);
        }
        self.osk_open();
    }

    fn open_big_picture_search(&self) {
        let Some(ui) = self.ui() else { return };
        self.nav_card.set(None);
        self.select("all".into());
        ui.set_big_picture_in_bar(false);
        ui.set_big_picture_search_field(true);
    }

    pub(super) fn clear_big_picture_search(&self) {
        if let Some(ui) = self.ui() {
            ui.set_search("".into());
            ui.set_big_picture_search_field(false);
        }
        self.set_search(String::new());
    }

    /// Up from the search field goes to the bar, Down to the results.
    pub(super) fn big_picture_leave_search_field(&self, step: i32) {
        if let Some(ui) = self.ui() {
            ui.set_big_picture_search_typing(false);
        }
        if step > 0 {
            return self.big_picture_search_results();
        }
        if let Some(ui) = self.ui() {
            ui.set_big_picture_search_field(false);
            ui.set_big_picture_in_bar(true);
            ui.set_big_picture_bar_item(TAB_SEARCH);
        }
    }

    /// From the search field to the first result, when there are any.
    pub(super) fn big_picture_search_results(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_big_picture_search_typing(false);
        if self.library.borrow().games.is_empty() || ui.get_search().is_empty() {
            return;
        }
        ui.set_big_picture_search_field(false);
        self.focus_card(Some(0));
        self.big_picture_grid_covers();
    }

    pub(super) fn big_picture_bar_clicked(&self, item: i32) {
        match item {
            0..=TAB_SEARCH => self.big_picture_tab_clicked(item),
            4 => self.open_big_picture_filters(),
            5 => self.open_notifications(),
            6 => self.open_settings(),
            _ => self.open_power(),
        }
    }

    pub(super) fn big_picture_back_from_game(&self) {
        let Some(ui) = self.ui() else { return };
        self.clear_conflict();
        ui.set_screen(SCREEN_LIBRARY);
        if !ui.get_big_picture_grid_open() {
            self.refresh_big_picture();
        }
    }

    /// The Big Picture game page's buttons, in order, and what the first one says.
    pub(super) fn show_big_picture_game(&self) {
        let Some(ui) = self.ui() else { return };
        if !self.big_picture.get() || ui.get_screen() != SCREEN_GAME {
            return;
        }
        let state = PageState {
            downloaded: ui.get_game_downloaded(),
            busy: ui.get_game_busy(),
            playable: ui.get_game_playable(),
            can_download: ui.get_game_can_download(),
            resumable: ui.get_game_resumable(),
            looking: self.looking_in_library(),
        };
        let action = big_picture::main_action(state);
        let label = match action {
            MainAction::Resume => tr!("Resume"),
            MainAction::Play => tr!("Play"),
            MainAction::Download => tr!("Download"),
            MainAction::Downloading => {
                tr!(
                    "Cancel download ({}%)",
                    (ui.get_game_progress() * 100.0).round() as i32
                )
            }
            MainAction::Looking => tr!("Download"),
            MainAction::Unavailable => tr!("Not available"),
        };
        if ui.get_save_conflict() {
            if ui.get_big_picture_game_panel() != PANEL_CONFLICT {
                ui.set_big_picture_game_panel(PANEL_CONFLICT);
                ui.set_big_picture_game_panel_focus(0);
            }
        } else if ui.get_big_picture_game_panel() == PANEL_CONFLICT {
            ui.set_big_picture_game_panel(0);
        }
        ui.set_big_picture_game_main(label.into());
        ui.set_big_picture_game_main_enabled(!matches!(
            action,
            MainAction::Unavailable | MainAction::Looking
        ));
        let mut buttons = vec![BUTTON_MAIN];
        if action == MainAction::Resume {
            buttons.push(BUTTON_START_OVER);
        }
        if ui.get_game_save_slots().row_count() > 0 {
            buttons.push(BUTTON_SLOTS);
        }
        if ui.get_game_achievements().row_count() > 0 {
            buttons.push(BUTTON_ACHIEVEMENTS);
        }
        let more = big_picture::more_items(MoreState {
            patches: ui.get_game_patches().row_count() > 0,
            playthrough: ui.get_game_playthroughs().row_count() > 0,
            history: ui.get_game_history().row_count() > 0
                || !ui.get_game_history_note().is_empty(),
            steam: ui.get_game_steam_achievements().row_count() > 0,
            versions: ui.get_game_versions().row_count(),
            files: ui.get_game_files().row_count(),
            can_edit_status: ui.get_can_edit_status(),
            installs_systems: ui.get_game_installs_systems(),
            can_favorite: ui.get_can_edit_collections(),
            downloaded: state.downloaded,
            in_library: ui.get_game_in_library(),
            busy: state.busy,
        });
        if !more.is_empty() {
            buttons.push(BUTTON_MORE);
        }
        if ui.get_big_picture_game_panel() == PANEL_SLOTS {
            let shown = buttons.contains(&BUTTON_SLOTS);
            let count = ui.get_game_save_slots().row_count();
            match big_picture::panel_focus(ui.get_big_picture_game_panel_focus(), count)
                .filter(|_| shown)
            {
                Some(focus) => ui.set_big_picture_game_panel_focus(focus),
                None => ui.set_big_picture_game_panel(0),
            }
        }
        let focus = (ui.get_big_picture_game_focus() as usize).min(buttons.len() - 1);
        ui.set_big_picture_game_focus(focus as i32);
        ui.set_big_picture_game_buttons(ModelRc::new(VecModel::from(buttons)));
        let current = |list: ModelRc<slint::SharedString>, index: i32| {
            list.row_data(index.max(0) as usize).unwrap_or_default()
        };
        let status_set = ui.get_game_status_options().iter().any(|o| o.checked);
        let labels: Vec<slint::SharedString> = more
            .iter()
            .map(|item| match item {
                MoreItem::Patches => tr!("Translation patches and hacks"),
                MoreItem::Playthrough => tr!("Playthrough"),
                MoreItem::History => tr!("History"),
                MoreItem::Steam => tr!("Steam achievements"),
                MoreItem::Version => tr!(
                    "Version: {}",
                    current(ui.get_game_versions(), ui.get_game_version_index())
                ),
                MoreItem::File => tr!(
                    "File: {}",
                    current(ui.get_game_files(), ui.get_game_file_index())
                ),
                MoreItem::Status if !status_set => tr!("Status"),
                MoreItem::Status => tr!("Status: {}", ui.get_game_status_label()),
                MoreItem::InstallSystem => tr!("Play and install a system"),
                MoreItem::Favorite if ui.get_game_favorite() => tr!("Remove from favorites"),
                MoreItem::Favorite => tr!("Add to favorites"),
                MoreItem::RemoveDownload => tr!("Remove download"),
            })
            .map(Into::into)
            .collect();
        if ui.get_big_picture_game_panel() == PANEL_MORE {
            if labels.is_empty() {
                ui.set_big_picture_game_panel(0);
            } else {
                let last = labels.len() as i32 - 1;
                ui.set_big_picture_game_panel_focus(
                    ui.get_big_picture_game_panel_focus().min(last),
                );
            }
        }
        ui.set_big_picture_game_more(ModelRc::new(VecModel::from(labels)));
        self.big_picture_state.borrow_mut().more = more;
        self.show_big_picture_game_text(&ui);
        self.show_big_picture_game_list(&ui);
    }

    /// The lines around the title: how many versions there are, which one this is, and its status.
    fn show_big_picture_game_text(&self, ui: &crate::AppWindow) {
        let versions = ui.get_game_versions();
        let mut category = ui.get_game_category().to_string();
        let mut subtitle = Vec::new();
        if versions.row_count() > 1 {
            let n = versions.row_count();
            let count = tr!("{n} version" | "{n} versions" % n);
            category = if category.is_empty() {
                count
            } else {
                format!("{category} · {count}")
            };
            let index = ui.get_game_version_index().max(0) as usize;
            subtitle.extend(versions.row_data(index).map(|v| v.to_string()));
        }
        if !ui.get_game_subtitle().is_empty() {
            subtitle.push(ui.get_game_subtitle().to_string());
        }
        if ui.get_game_status_options().iter().any(|o| o.checked) {
            subtitle.push(ui.get_game_status_label().to_string());
        }
        ui.set_big_picture_game_category(category.into());
        ui.set_big_picture_game_subtitle(subtitle.join(" · ").into());
    }

    /// The open list panel's rows, always read from what the page itself shows.
    fn show_big_picture_game_list(&self, ui: &crate::AppWindow) {
        let row = |label: slint::SharedString, checked: bool, detail: String| BigPictureListRow {
            label,
            checked,
            detail: detail.into(),
        };
        let (title, rows): (String, Vec<BigPictureListRow>) = match ui.get_big_picture_game_panel()
        {
            PANEL_VERSIONS => (
                tr!("Version"),
                ui.get_game_versions()
                    .iter()
                    .enumerate()
                    .map(|(i, v)| row(v, i as i32 == ui.get_game_version_index(), String::new()))
                    .collect(),
            ),
            PANEL_FILES => {
                let downloaded = ui.get_game_files_downloaded();
                (
                    tr!("File"),
                    ui.get_game_files()
                        .iter()
                        .enumerate()
                        .map(|(i, f)| {
                            let here = downloaded.row_data(i).unwrap_or(false);
                            let detail = if here {
                                tr!("Downloaded")
                            } else {
                                String::new()
                            };
                            row(f, i as i32 == ui.get_game_file_index(), detail)
                        })
                        .collect(),
                )
            }
            PANEL_STATUS => (
                tr!("Status"),
                ui.get_game_status_options()
                    .iter()
                    .map(|o| row(o.label, o.checked, String::new()))
                    .collect(),
            ),
            panel if panel >= PANEL_PATCHES => {
                self.big_picture_state.borrow_mut().feature_rows(ui, panel)
            }
            _ => return,
        };
        if rows.is_empty() {
            ui.set_big_picture_game_panel(0);
            return;
        }
        let last = rows.len() as i32 - 1;
        ui.set_big_picture_game_panel_focus(ui.get_big_picture_game_panel_focus().clamp(0, last));
        ui.set_big_picture_game_list_title(title.into());
        ui.set_big_picture_game_list(ModelRc::new(VecModel::from(rows)));
    }

    fn open_big_picture_game_list(&self, ui: &crate::AppWindow, panel: i32, focus: i32) {
        self.big_picture_state.borrow_mut().revealed.clear();
        ui.set_big_picture_game_panel(panel);
        ui.set_big_picture_game_panel_focus(focus.max(0));
        self.show_big_picture_game_list(ui);
    }

    /// Moves and clicks the pointer the right stick drives, and tells the window as a mouse would.
    pub(super) fn big_picture_pointer_tick(
        &self,
        inputs: &[crate::gamepads::PadInput],
        dpad: bool,
    ) {
        use crate::input::{L2, R2, R3};
        use crate::pointer::{Click, Event};
        use slint::platform::{PointerEventButton, WindowEvent};
        const RIGHT_X: usize = 2;
        const RIGHT_Y: usize = 3;
        const LEFT_TRIGGER: usize = 4;
        const RIGHT_TRIGGER: usize = 5;
        let Some(ui) = self.ui() else { return };
        let now = std::time::Instant::now();
        // The stick pushed furthest wins, so a second controller lying still doesn't hold it back.
        let axis = |at: usize| {
            inputs
                .iter()
                .map(|p| f32::from(p.menu.axes[at]) / f32::from(i16::MAX))
                .fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a })
        };
        let held = |button: u32| inputs.iter().any(|p| p.menu.buttons & (1 << button) != 0);
        let pulled = |at: usize| inputs.iter().any(|p| p.menu.axes[at] > i16::MAX / 2);
        let clicks = [
            held(R2) || held(R3) || pulled(RIGHT_TRIGGER),
            held(L2) || pulled(LEFT_TRIGGER),
        ];
        if clicks != self.big_picture_state.borrow().pointer_clicks {
            tracing::debug!(?clicks, "the stick pointer's click buttons changed");
            self.big_picture_state.borrow_mut().pointer_clicks = clicks;
        }
        let size = ui.window().size().to_logical(ui.window().scale_factor());
        let (events, x, y, visible) = {
            let mut state = self.big_picture_state.borrow_mut();
            let elapsed = state
                .pointer_at
                .replace(now)
                .map_or(Duration::ZERO, |t| now.duration_since(t))
                .min(Duration::from_millis(100));
            let events = state.pointer.tick(
                (axis(RIGHT_X), axis(RIGHT_Y)),
                clicks,
                dpad,
                elapsed,
                (size.width, size.height),
                now,
            );
            let p = &state.pointer;
            (events, p.x, p.y, p.visible(now))
        };
        let position = slint::LogicalPosition::new(x, y);
        let button = |click| match click {
            Click::Left => PointerEventButton::Left,
            Click::Right => PointerEventButton::Right,
        };
        for event in events {
            if event != Event::Moved {
                tracing::debug!(?event, x, y, visible, "the stick pointer tells the window");
            }
            // Every Big Picture list follows its selection, so moving that on is what scrolls it.
            if let Event::Scrolled { down } = event {
                self.big_picture_pointer_scrolled(down);
                continue;
            }
            ui.window().dispatch_event(match event {
                Event::Moved => WindowEvent::PointerMoved { position },
                Event::Pressed(click) => WindowEvent::PointerPressed {
                    position,
                    button: button(click),
                },
                Event::Released(click) => WindowEvent::PointerReleased {
                    position,
                    button: button(click),
                },
                Event::Left => WindowEvent::PointerExited,
                Event::Scrolled { .. } => continue,
            });
        }
        if visible {
            ui.set_big_picture_pointer_x(x);
            ui.set_big_picture_pointer_y(y);
        }
        if ui.get_big_picture_pointer_shown() != visible {
            ui.set_big_picture_pointer_shown(visible);
        }
    }

    /// Takes the pointer away while a game plays, letting go of anything it held.
    pub(super) fn big_picture_pointer_rest(&self) {
        if self
            .ui()
            .is_some_and(|ui| ui.get_big_picture_pointer_shown())
        {
            self.big_picture_pointer_tick(&[], true);
        }
    }

    /// Says something in the Big Picture bar for a while, ahead of any download it names.
    pub(super) fn big_picture_say(&self, text: String) {
        let timer = Timer::default();
        timer.start(TimerMode::SingleShot, SAY_FOR, || {
            with_controller(|c| {
                c.big_picture_state.borrow_mut().said = None;
                c.show_big_picture_activity();
            });
        });
        self.big_picture_state.borrow_mut().said = Some((text, timer));
        self.show_big_picture_activity();
    }

    fn big_picture_inbox_rows(&self, ui: &crate::AppWindow) -> Vec<big_picture::InboxRow> {
        let install = ui
            .get_install_card_shown()
            .then(|| big_picture::InboxRow::Install {
                downloading: ui.get_install_card_progress() >= 0.0,
                done: ui.get_install_card_done(),
                failed: ui.get_install_card_failed(),
            });
        let notes: Vec<i64> = ui
            .get_notifications()
            .iter()
            .map(|n| i64::from(n.id))
            .collect();
        big_picture::inbox_rows(install, &notes)
    }

    /// The row of the notifications panel in focus, kept on a row while rows come and go.
    pub(super) fn big_picture_inbox_row(
        &self,
        ui: &crate::AppWindow,
    ) -> Option<big_picture::InboxRow> {
        let rows = self.big_picture_inbox_rows(ui);
        let mut state = self.big_picture_state.borrow_mut();
        let focus = big_picture::inbox_focus(state.inbox_row, state.inbox_focus, &rows);
        state.inbox_focus = focus;
        state.inbox_row = rows.get(focus).copied();
        ui.set_big_picture_inbox_focus(focus as i32);
        state.inbox_row
    }

    pub(super) fn big_picture_inbox_opened(&self) {
        {
            let mut state = self.big_picture_state.borrow_mut();
            state.inbox_focus = 0;
            state.inbox_row = None;
        }
        if let Some(ui) = self.ui() {
            ui.set_big_picture_inbox_focus(0);
        }
    }

    pub(super) fn big_picture_inbox_button(&self, button: u32) {
        let Some(ui) = self.ui() else { return };
        // The rows may have changed since the focus was last shown: it is settled on them first.
        self.big_picture_inbox_row(&ui);
        let rows = self.big_picture_inbox_rows(&ui);
        let focus = self.big_picture_state.borrow().inbox_focus;
        match big_picture::inbox_button(button, focus, &rows) {
            big_picture::InboxPress::Focus(row) => {
                let mut state = self.big_picture_state.borrow_mut();
                state.inbox_focus = row;
                state.inbox_row = rows.get(row).copied();
            }
            big_picture::InboxPress::OpenGame => {
                ui.set_notifications_open(false);
                self.install_card_open();
            }
            big_picture::InboxPress::Play => {
                ui.set_notifications_open(false);
                self.install_card_play();
            }
            big_picture::InboxPress::CancelInstall => self.cancel_download(),
            big_picture::InboxPress::DismissInstall => self.hide_install_card(),
            big_picture::InboxPress::DismissNote(id) => self.dismiss_notification(id),
            big_picture::InboxPress::Close => ui.set_notifications_open(false),
            big_picture::InboxPress::Nothing => {}
        }
        self.big_picture_inbox_row(&ui);
    }

    /// A click on a row puts the focus there and does what the confirm button does.
    pub(super) fn big_picture_inbox_clicked(&self, row: usize) {
        if let Some(ui) = self.ui() {
            let rows = self.big_picture_inbox_rows(&ui);
            let mut state = self.big_picture_state.borrow_mut();
            state.inbox_focus = row;
            state.inbox_row = rows.get(row).copied();
        }
        self.big_picture_inbox_button(crate::input::A);
    }

    /// Names the download under way in the Big Picture bar, or nothing once it has ended.
    pub(super) fn big_picture_downloading(&self, text: String) {
        self.big_picture_state.borrow_mut().downloading = text;
        self.show_big_picture_activity();
    }

    fn show_big_picture_activity(&self) {
        let Some(ui) = self.ui() else { return };
        let state = self.big_picture_state.borrow();
        let text = state
            .said
            .as_ref()
            .map_or(&state.downloading, |(text, _)| text);
        ui.set_big_picture_activity(text.as_str().into());
    }

    /// The games of the Home shelf in focus, while the focus is on one of them and not on its
    /// "see all" tile.
    pub(super) fn big_picture_shelf_in_focus(&self) -> Vec<i64> {
        let state = self.big_picture_state.borrow();
        let Some((row, col)) = state.focus.current() else {
            return Vec::new();
        };
        match state.shelves.get(row) {
            Some(shelf) if col < shelf.games.len() => shelf.games.iter().map(|g| g.id).collect(),
            _ => Vec::new(),
        }
    }

    /// Asks to delete the save state in focus, where the desktop page offers its trash button.
    pub(super) fn big_picture_delete_slot(&self) {
        let Some(ui) = self.ui() else { return };
        let focus = ui.get_big_picture_game_panel_focus().max(0) as usize;
        let slot = ui.get_game_save_slots().row_data(focus);
        if let Some(slot) = slot.filter(|s| !s.in_game && !ui.get_game_busy()) {
            self.delete_slot(slot.slot);
        }
    }

    /// Back one step from a panel: a list to the more menu, anything else to the page.
    pub(super) fn big_picture_game_panel_closed(&self) {
        let Some(ui) = self.ui() else { return };
        match ui.get_big_picture_game_panel() {
            PANEL_CONFLICT => self.big_picture_back_from_game(),
            panel if panel >= PANEL_VERSIONS => self.close_big_picture_game_list(),
            _ => ui.set_big_picture_game_panel(0),
        }
    }

    /// Back from a list panel to the more list, on the entry the panel was opened from.
    pub(super) fn close_big_picture_game_list(&self) {
        let Some(ui) = self.ui() else { return };
        let item = match ui.get_big_picture_game_panel() {
            PANEL_VERSIONS => MoreItem::Version,
            PANEL_PATCHES => MoreItem::Patches,
            PANEL_PLAYTHROUGH => MoreItem::Playthrough,
            PANEL_HISTORY => MoreItem::History,
            PANEL_STEAM => MoreItem::Steam,
            PANEL_FILES => MoreItem::File,
            _ => MoreItem::Status,
        };
        let focus = self
            .big_picture_state
            .borrow()
            .more
            .iter()
            .position(|m| *m == item);
        ui.set_big_picture_game_panel(PANEL_MORE);
        ui.set_big_picture_game_panel_focus(focus.unwrap_or(0) as i32);
        self.show_big_picture_game();
    }
}

impl Controller {
    pub(super) fn big_picture_game_button(&self, id: i32) {
        let Some(ui) = self.ui() else { return };
        match id {
            BUTTON_MAIN => {
                if ui.get_game_downloaded() {
                    self.play_game();
                } else if ui.get_game_busy() {
                    self.cancel_download();
                } else if ui.get_big_picture_game_main_enabled() {
                    self.download_game();
                }
            }
            BUTTON_START_OVER => self.start_over(),
            BUTTON_SLOTS | BUTTON_ACHIEVEMENTS | BUTTON_MORE => {
                ui.set_big_picture_game_panel(id - 1);
                ui.set_big_picture_game_panel_focus(0);
            }
            _ => {}
        }
    }

    pub(super) fn big_picture_game_panel_clicked(&self, index: usize) {
        let Some(ui) = self.ui() else { return };
        match ui.get_big_picture_game_panel() {
            PANEL_SLOTS => {
                // A hardcore game never starts from a save state, as on the desktop page.
                let slot = ui.get_game_save_slots().row_data(index);
                if let Some(slot) = slot.filter(|_| !ui.get_game_busy()) {
                    if slot.offer {
                        self.use_other_save();
                    } else if !slot.in_game
                        && ui.get_game_downloaded()
                        && !ui.get_game_slots_hardcore()
                    {
                        self.play_slot(slot.slot);
                    }
                }
            }
            PANEL_CONFLICT => self.keep_save(if index == 0 {
                crate::saves::Keep::Local
            } else {
                crate::saves::Keep::Server
            }),
            PANEL_MORE => {
                let item = self.big_picture_state.borrow().more.get(index).copied();
                match item {
                    Some(MoreItem::Version) => {
                        return self.open_big_picture_game_list(
                            &ui,
                            PANEL_VERSIONS,
                            ui.get_game_version_index(),
                        );
                    }
                    Some(MoreItem::File) => {
                        return self.open_big_picture_game_list(
                            &ui,
                            PANEL_FILES,
                            ui.get_game_file_index(),
                        );
                    }
                    Some(MoreItem::Patches) => {
                        return self.open_big_picture_game_list(
                            &ui,
                            PANEL_PATCHES,
                            ui.get_game_patch_index(),
                        )
                    }
                    Some(MoreItem::Playthrough) => {
                        return self.open_big_picture_game_list(
                            &ui,
                            PANEL_PLAYTHROUGH,
                            ui.get_game_playthrough_index(),
                        )
                    }
                    Some(MoreItem::History) => {
                        return self.open_big_picture_game_list(&ui, PANEL_HISTORY, 0)
                    }
                    Some(MoreItem::Steam) => {
                        return self.open_big_picture_game_list(&ui, PANEL_STEAM, 0)
                    }
                    Some(MoreItem::Status) => {
                        return self.open_big_picture_game_list(&ui, PANEL_STATUS, 0)
                    }
                    _ => {}
                }
                ui.set_big_picture_game_panel(0);
                match item {
                    Some(MoreItem::InstallSystem) => self.play_game_installing(),
                    Some(MoreItem::Favorite) => self.toggle_favorite(),
                    Some(MoreItem::RemoveDownload) => self.delete_game(),
                    _ => {}
                }
                self.show_big_picture_game();
            }
            panel if panel >= PANEL_PATCHES => self.big_picture_feature_clicked(&ui, index),
            PANEL_VERSIONS | PANEL_FILES => {
                let versions = ui.get_big_picture_game_panel() == PANEL_VERSIONS;
                ui.set_big_picture_game_panel(0);
                ui.set_big_picture_game_focus(0);
                if versions {
                    self.choose_version(index);
                } else {
                    self.choose_file(index);
                }
                self.show_big_picture_game();
            }
            PANEL_STATUS => {
                let checked = ui
                    .get_game_status_options()
                    .row_data(index)
                    .is_some_and(|o| o.checked);
                self.toggle_status(index, !checked);
            }
            _ => {}
        }
    }
}

fn focused_game(state: &BigPictureState) -> Option<i64> {
    let (row, col) = state.focus.current()?;
    state.shelves.get(row)?.games.get(col).map(|g| g.id)
}

fn shelf_row(
    shelf: &big_picture::Shelf,
    cards: &Rc<VecModel<GameCard>>,
    focus: &crate::navigation::ShelfFocus,
    row: usize,
) -> BigPictureShelf {
    let column = focus.column(row);
    BigPictureShelf {
        title: shelf.title.clone().into(),
        cards: ModelRc::from(cards.clone()),
        more: shelf.more,
        scroll: column.saturating_sub(SCROLL_LEAD) as i32,
        see_all_focused: focus.current() == Some((row, shelf.games.len())),
    }
}

#[cfg(unix)]
fn clock_text() -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return String::new();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

#[cfg(windows)]
fn clock_text() -> String {
    let mut time = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    format!("{:02}:{:02}", time.wHour, time.wMinute)
}

fn clears_search(from: i32, to: i32) -> bool {
    from == TAB_SEARCH && to != TAB_SEARCH
}

fn power_labels() -> [(&'static str, bool); 5] {
    [
        (gettext_noop!("Switch to desktop mode"), false),
        (gettext_noop!("Quit RomP"), false),
        (gettext_noop!("Sleep"), false),
        (gettext_noop!("Restart"), true),
        (gettext_noop!("Shut down"), true),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_search_clears_the_query() {
        assert!(clears_search(TAB_SEARCH, 0));
        assert!(clears_search(TAB_SEARCH, 1));
        assert!(!clears_search(TAB_SEARCH, TAB_SEARCH));
        assert!(!clears_search(0, 1));
    }

    #[test]
    fn the_power_menu_offers_desktop_mode_first() {
        let labels: Vec<_> = power_labels().iter().map(|(l, _)| *l).collect();
        assert_eq!(
            labels,
            [
                "Switch to desktop mode",
                "Quit RomP",
                "Sleep",
                "Restart",
                "Shut down"
            ]
        );
        assert!(power_labels()[3].1 && power_labels()[4].1);
    }
}
