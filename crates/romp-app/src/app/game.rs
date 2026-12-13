use super::save_sync::{PendingLaunch, Synced};
use super::{on_ui, with_controller, Controller, SCREEN_GAME, SCREEN_LIBRARY, SCREEN_SETTINGS};
use crate::bios;
use crate::cores::{core_for_platform, CoreInfo};
use crate::details;
use crate::download::DownloadError;
use crate::fetch::download_files;
use crate::paths;
use crate::pico8;
use crate::play::{self, CoreIdentity, GameOptions};
use crate::restore::{game_window_key, Placement};
use crate::romm::client::Error;
use crate::romm::types::ServerFile;
use crate::rpcs3;
use crate::store::GameDetail;
use crate::xemu::{self, Xemu};
use crate::{GameCard, Shot};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tr::tr;

const SIMILAR_LIMIT: u32 = 12;
/// How long a game that lost its graphics gets to close before it's started again.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(4);

pub(super) struct GameState {
    detail: GameDetail,
    pub(super) shots: Rc<VecModel<Shot>>,
    similar: Rc<VecModel<GameCard>>,
    versions: Vec<i64>,
    pub(super) playthroughs: Option<super::playthroughs::Choices>,
}

fn load_image(path: &Path) -> Option<Image> {
    Image::load_from_path(path).ok()
}

pub(super) fn playable(platform_slug: &str) -> bool {
    core_for_platform(platform_slug).is_some()
        || platform_slug == xemu::PLATFORM
        || (platform_slug == rpcs3::PLATFORM && rpcs3::available())
}

/// What started a download: the game page's button, or a game sent from RomM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Origin {
    Page,
    Install(String),
    /// A quiet look in RomM's library folder as a game's page opens: nothing is downloaded.
    Library,
}

pub(super) fn downloaded_path(detail: &GameDetail) -> Option<PathBuf> {
    detail
        .local_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

fn download_dir(detail: &GameDetail) -> Option<PathBuf> {
    download_dir_in(&paths::roms_dir(), detail.local_path.as_deref()?, detail.id)
}

/// The folder a game was downloaded into, to delete. Only ever inside RomP's own games folder:
/// a game that plays from RomM's library folder has none.
fn download_dir_in(roms: &Path, local_path: &str, id: i64) -> Option<PathBuf> {
    let roms = roms.canonicalize().ok()?;
    let file = PathBuf::from(local_path).canonicalize().ok()?;
    let parts: Vec<_> = file.strip_prefix(&roms).ok()?.components().collect();
    let id = id.to_string();
    let depth = (1..=2).find(|&i| parts.get(i).is_some_and(|c| c.as_os_str() == id.as_str()))?;
    Some(parts[..=depth].iter().fold(roms, |dir, c| dir.join(c)))
}

impl Controller {
    pub(super) fn downloading_id(&self) -> Option<i64> {
        self.downloading.borrow().as_ref().map(|(id, _, _)| *id)
    }

    /// The folder set as RomM's library on this computer for this server, reachable or not.
    pub(super) fn library_folder_set(&self) -> Option<PathBuf> {
        let server = self.server();
        self.shared.store.lock().unwrap().library_folder(&server)
    }

    /// RomM's library folder, when it's set and can be opened. A folder that's gone, moved or
    /// not mounted counts as not set, until it's back.
    pub(super) fn library_folder(&self) -> Option<PathBuf> {
        self.library_folder_set().filter(|folder| folder.is_dir())
    }

    /// Whether the game plays from RomM's library folder, and not from a copy of RomP's.
    pub(super) fn plays_from_library(&self, detail: &GameDetail) -> bool {
        match (self.library_folder(), downloaded_path(detail)) {
            (Some(folder), Some(path)) => crate::library::contains(&folder, &path),
            _ => false,
        }
    }

    /// Tells each game's cover marks, `(downloaded, in RomM's library)`, looking at the folder once.
    pub(super) fn library_marks(&self) -> impl Fn(&crate::store::GameItem) -> (bool, bool) {
        let set = self.library_folder_set();
        let open = set.as_deref().is_some_and(Path::is_dir);
        move |g| {
            let inside = match (&set, g.local_path.as_deref()) {
                (Some(folder), Some(path)) => crate::library::contains(folder, Path::new(path)),
                _ => false,
            };
            crate::library::marks(g.downloaded, inside, open)
        }
    }

    /// Whether the open game is being looked for in RomM's library folder right now.
    pub(super) fn looking_in_library(&self) -> bool {
        let open = self.current_game().map(|g| g.id);
        matches!(
            &*self.downloading.borrow(),
            Some((id, _, Origin::Library)) if Some(*id) == open
        )
    }

    fn is_in_library(&self, path: Option<&str>) -> bool {
        match (self.library_folder(), path) {
            (Some(folder), Some(path)) => crate::library::contains(&folder, Path::new(path)),
            _ => false,
        }
    }

    /// Looks for the open game in RomM's library folder, so its page says Play without a click.
    pub(super) fn look_in_library(&self) {
        let Some(detail) = self.current_game() else {
            return;
        };
        let (Some(client), Some(folder)) = (self.client.borrow().clone(), self.library_folder())
        else {
            return;
        };
        let worth_it = !self.offline.get()
            && downloaded_path(&detail).is_none()
            && playable(&detail.platform_slug)
            && crate::fetch::plays_in_place(&detail.platform_slug);
        if !worth_it {
            return;
        }
        // Asked apart from downloads, so that a look never holds one up or is dropped for one.
        let id = detail.id;
        let pick = self.shared.store.lock().unwrap().chosen_file(id);
        let roms = paths::server_roms_dir(client.base().as_str());
        self.shared.rt.spawn(async move {
            let folders = crate::fetch::Folders {
                roms: &roms,
                library: Some(crate::fetch::Library {
                    root: &folder,
                    only: true,
                }),
            };
            let pick = pick.map(PathBuf::from);
            let never = AtomicBool::new(false);
            let found = download_files(
                &client,
                id,
                folders,
                None,
                pick.as_deref(),
                &|_, _| {},
                &never,
            );
            if found.await.is_ok() {
                on_ui(move |c| c.found_in_library(id));
            }
        });
    }

    /// Records a game found in RomM's folder, with its cover and BIOS, as a download would.
    fn found_in_library(&self, id: i64) {
        let detail = self.shared.store.lock().unwrap().game(id);
        if let Some(detail) = detail.filter(|d| downloaded_path(d).is_none()) {
            self.start_download(detail, Origin::Library, None);
        }
    }

    pub(super) fn server(&self) -> String {
        self.client
            .borrow()
            .as_ref()
            .map(|c| c.base().to_string())
            .unwrap_or_default()
    }

    fn saved_ports(&self, id: i64) -> Vec<(u8, u32)> {
        self.shared
            .store
            .lock()
            .unwrap()
            .get(&format!("ports:{id}"))
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub(super) fn current_game_id(&self) -> Option<i64> {
        self.game.borrow().as_ref().map(|g| g.detail.id)
    }

    pub(super) fn current_game(&self) -> Option<GameDetail> {
        self.game.borrow().as_ref().map(|g| g.detail.clone())
    }

    pub(super) fn open_game(&self, id: i64) {
        self.clear_conflict();
        let Some(detail) = self.shared.store.lock().unwrap().game(id) else {
            return;
        };
        let local = self.local_shots(id);
        let offset = local.len();
        let shots = Rc::new(VecModel::from(
            local
                .into_iter()
                .chain(detail.screenshots.iter().map(|url| {
                    let image = self
                        .shared
                        .covers
                        .cached_screenshot(id, url)
                        .and_then(|p| load_image(&p));
                    Shot {
                        loaded: image.is_some(),
                        image: image.unwrap_or_default(),
                    }
                }))
                .collect::<Vec<_>>(),
        ));
        let similar = Rc::new(VecModel::default());
        *self.game.borrow_mut() = Some(GameState {
            detail: detail.clone(),
            shots: shots.clone(),
            similar: similar.clone(),
            versions: Vec::new(),
            playthroughs: None,
        });
        self.refresh_game_page(true);
        if let Some(ui) = self.ui() {
            ui.set_game_status("".into());
            ui.set_game_shots(ModelRc::from(shots));
            ui.set_game_similar(ModelRc::from(similar));
            ui.set_big_picture_game_focus(0);
            ui.set_big_picture_game_panel(0);
            ui.set_big_picture_game_panel_focus(0);
            ui.set_screen(SCREEN_GAME);
            self.show_big_picture_game();
        }
        self.load_game_cover(&detail);
        self.load_screenshots(&detail, offset);
        self.load_game_achievements(&detail);
        self.show_save_slots(&detail);
        self.load_play_stats(id);
        self.load_similar(id);
        self.load_file_choices(id);
        self.look_in_library();
        self.ready_dosbox_files();
    }

    /// Puts DOSBox Pure's systems and soundfonts in the folder it now has to itself: what's at
    /// the top of the system folder from before is moved, and once per run of RomP the server's
    /// DOS firmware is checked, so a game downloaded before the change finds them too.
    fn ready_dosbox_files(&self) {
        let Some(detail) = self.current_game() else {
            return;
        };
        if !bios::uses_dosbox(&detail.platform_slug) {
            return;
        }
        let system = paths::system_dir();
        let moved = bios::adopt_dosbox_files(&system);
        if moved > 0 {
            tracing::info!(moved, "moved DOSBox Pure's files into its own folder");
        }
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if self.offline.get() || self.dosbox_firmware_checked.replace(true) {
            return;
        }
        // Nothing is downloaded here: that stays with downloading a game, which shows it.
        self.shared.rt.spawn(async move {
            let moved = bios::move_dos_firmware(
                &client,
                detail.platform_id,
                &detail.platform_slug,
                &system,
            );
            if let Err(e) = moved.await {
                tracing::warn!("checking where DOS firmware is: {e}");
                on_ui(|c| c.dosbox_firmware_checked.set(false));
            }
        });
    }

    pub(super) fn with_game<T>(&self, id: i64, f: impl FnOnce(&GameState) -> T) -> Option<T> {
        self.game
            .borrow()
            .as_ref()
            .filter(|g| g.detail.id == id)
            .map(f)
    }

    fn load_screenshots(&self, detail: &GameDetail, offset: usize) {
        let missing: Vec<(usize, String)> = detail
            .screenshots
            .iter()
            .enumerate()
            .filter(|(_, url)| {
                self.shared
                    .covers
                    .cached_screenshot(detail.id, url)
                    .is_none()
            })
            .map(|(i, url)| (i, url.clone()))
            .collect();
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| !self.offline.get() && !missing.is_empty()) else {
            return;
        };
        let covers = self.shared.covers.clone();
        let id = detail.id;
        let total = detail.screenshots.len();
        self.shared.rt.spawn(async move {
            for (index, url) in missing {
                if let Ok(path) = covers.ensure_screenshot(&client, id, &url).await {
                    on_ui(move |c| {
                        let taken_since = c.shot_count(id).saturating_sub(offset + total);
                        c.show_screenshot(id, offset + taken_since + index, &path);
                    });
                }
            }
        });
    }

    fn show_screenshot(&self, id: i64, index: usize, path: &Path) {
        let Some(image) = load_image(path) else {
            return;
        };
        self.with_game(id, |g| {
            if index < g.shots.row_count() {
                g.shots.set_row_data(
                    index,
                    Shot {
                        image,
                        loaded: true,
                    },
                );
            }
        });
    }

    /// Looks up once which files a multi-file game can start with, for its page's file menu.
    fn load_file_choices(&self, id: i64) {
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| !self.offline.get()) else {
            return;
        };
        if self.shared.store.lock().unwrap().knows_file_choices(id) {
            return;
        }
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let rom = match client.rom_detail(id).await {
                Ok(rom) => rom,
                Err(e) => return tracing::warn!("files of {id}: {e}"),
            };
            super::save_sync::remember_channel_file(&store, &rom);
            let Ok(files) = crate::layout::plan(&rom) else {
                return;
            };
            let choices: Vec<String> = crate::layout::file_choices(&rom, &files)
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect();
            store.lock().unwrap().set_file_choices(id, &choices);
            on_ui(move |c| {
                if c.current_game_id() == Some(id) {
                    c.refresh_file_controls(id);
                }
            });
        });
    }

    fn load_similar(&self, id: i64) {
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| !self.offline.get()) else {
            return;
        };
        self.shared.rt.spawn(async move {
            match client.similar(id, SIMILAR_LIMIT).await {
                Ok(ids) => on_ui(move |c| c.show_similar(id, ids)),
                Err(e) => tracing::warn!("similar games for {id}: {e}"),
            }
        });
    }

    fn show_similar(&self, id: i64, ids: Vec<i64>) {
        let games: Vec<GameDetail> = {
            let store = self.shared.store.lock().unwrap();
            let own = store.group_pick(id).unwrap_or(id);
            let mut seen = HashSet::new();
            ids.iter()
                .filter_map(|&i| store.group_pick(i))
                .filter(|&pick| pick != own && seen.insert(pick))
                .filter_map(|pick| store.game(pick))
                .collect()
        };
        let mut wanted = Vec::new();
        let cards: Vec<GameCard> = games
            .iter()
            .map(|g| {
                let image = g.cover_small.as_deref().and_then(|cover| {
                    let path = self.shared.covers.path_for(g.id, cover);
                    let image = path.exists().then(|| load_image(&path)).flatten();
                    if image.is_none() {
                        wanted.push((g.id, cover.to_string()));
                    }
                    image
                });
                GameCard {
                    id: g.id as i32,
                    title: g.title.clone().into(),
                    platform: g.platform.clone().into(),
                    has_cover: image.is_some(),
                    cover: image.unwrap_or_default(),
                    downloaded: g
                        .local_path
                        .as_deref()
                        .is_some_and(|p| Path::new(p).exists()),
                    in_library: self.is_in_library(g.local_path.as_deref()),
                    focused: false,
                    favorite: false,
                    versions: 1,
                    aspect: details::box_aspect(&g.platform_slug),
                }
            })
            .collect();
        let shelf = details::shelf_height(cards.iter().map(|c| c.aspect));
        if self.with_game(id, |g| g.similar.set_vec(cards)).is_none() {
            return;
        }
        if let Some(ui) = self.ui() {
            ui.set_game_similar_shelf(shelf);
        }
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let covers = self.shared.covers.clone();
        self.shared.rt.spawn(async move {
            for (game, cover) in wanted {
                if let Ok(path) = covers.ensure(&client, game, &cover).await {
                    on_ui(move |c| c.show_similar_cover(id, game, &path));
                }
            }
        });
    }

    fn show_similar_cover(&self, id: i64, game: i64, path: &Path) {
        let Some(image) = load_image(path) else {
            return;
        };
        self.with_game(id, |g| {
            let index = g.similar.iter().position(|c| i64::from(c.id) == game);
            if let Some(index) = index {
                let mut card = g.similar.row_data(index).unwrap();
                card.cover = image;
                card.has_cover = true;
                g.similar.set_row_data(index, card);
            }
        });
    }

    pub(super) fn refresh_game_page(&self, reload: bool) {
        let Some(ui) = self.ui() else { return };
        let Some(mut detail) = self.current_game() else {
            return;
        };
        if reload {
            if let Some(fresh) = self.shared.store.lock().unwrap().game(detail.id) {
                detail = fresh;
                if let Some(state) = self.game.borrow_mut().as_mut() {
                    state.detail = detail.clone();
                }
            }
        }
        let downloaded = downloaded_path(&detail).is_some();
        let on_server = detail.server_file == ServerFile::Present;
        let playable = playable(&detail.platform_slug);
        let busy = matches!(
            self.downloading.borrow().as_ref(),
            Some((id, _, origin)) if *id == detail.id && *origin != Origin::Library
        );
        ui.set_game_title(detail.title.clone().into());
        ui.set_game_category(
            details::category(detail.platform_category.as_deref().unwrap_or_default())
                .to_uppercase()
                .into(),
        );
        ui.set_game_subtitle(details::subtitle(&detail).into());
        let reason = self.shared.store.lock().unwrap().reason(detail.id);
        ui.set_game_reason(reason.unwrap_or_default().into());
        ui.set_game_cover_aspect(details::box_aspect(&detail.platform_slug));
        ui.set_game_summary(detail.summary.clone().unwrap_or_default().into());
        let in_library = self.plays_from_library(&detail);
        let mut facts: Vec<crate::Fact> = details::facts(&detail)
            .into_iter()
            .map(|(label, value)| crate::Fact {
                label: crate::i18n::translate(label).into(),
                value: value.into(),
            })
            .collect();
        // Said beside the size: the game takes no space of RomP's own.
        if in_library {
            facts.push(crate::Fact {
                label: tr!("Plays from").into(),
                value: tr!("RomM's library on this computer").into(),
            });
        }
        ui.set_game_facts(ModelRc::new(VecModel::from(facts)));
        ui.set_game_downloaded(downloaded);
        ui.set_game_in_library(in_library);
        ui.set_game_resumable(self.resumable(&detail));
        ui.set_game_busy(busy);
        if busy {
            ui.set_game_progress(self.download_fraction.get());
        }
        ui.set_game_playable(playable && (on_server || downloaded));
        ui.set_game_installs_systems(
            crate::console_settings::chosen_core(&self.console_choices(), &detail.platform_slug)
                .is_some_and(|core| crate::cores::installs_systems(core.id)),
        );
        self.refresh_collection_controls(detail.id);
        self.refresh_status_controls(detail.id);
        self.refresh_version_controls(detail.id);
        self.refresh_file_controls(detail.id);
        self.refresh_patches(detail.id);
        ui.set_game_can_download(!self.offline.get() && self.downloading_id().is_none());
        if !playable {
            ui.set_game_status(tr!("RomP can't play {} games yet.", detail.platform).into());
        } else if !on_server && !downloaded {
            ui.set_game_status(match detail.server_file {
                ServerFile::Physical => {
                    tr!("This is a physical copy: your server has no file to download.").into()
                }
                _ => tr!("This game's file is missing on your server.").into(),
            });
        } else if self.downloading_id().is_some_and(|d| d != detail.id) {
            ui.set_game_status(tr!("Another download is in progress.").into());
        } else if self.offline.get() && downloaded_path(&detail).is_none() {
            ui.set_game_status(tr!("Connect to your server to download this game.").into());
        }
        self.show_big_picture_game();
    }

    /// Games open full screen from Big Picture mode, above the Big Picture window, whatever the setting says.
    fn launch_prefs(&self) -> crate::prefs::Preferences {
        let mut prefs = self.prefs.get();
        prefs.fullscreen |= self.big_picture.get();
        prefs.split_fullscreen &= !self.big_picture.get();
        prefs
    }

    /// The picture to soften behind a game: a screenshot, else its cover, of those already here.
    fn backdrop_art(&self, detail: &GameDetail) -> Option<PathBuf> {
        let covers = &self.shared.covers;
        let cover = |find: &dyn Fn(&str) -> Option<PathBuf>, cover: &Option<String>| {
            cover.as_deref().and_then(find)
        };
        detail
            .screenshots
            .first()
            .and_then(|url| covers.cached_screenshot(detail.id, url))
            .or_else(|| cover(&|c| covers.cached_large(detail.id, c), &detail.cover_large))
            .or_else(|| {
                cover(
                    &|c| Some(covers.path_for(detail.id, c)).filter(|p| p.exists()),
                    &detail.cover_small,
                )
            })
    }

    pub(super) fn resumable(&self, detail: &GameDetail) -> bool {
        if detail.platform_slug == pico8::PLATFORM
            && downloaded_path(detail).is_some_and(|p| pico8::loads(&p))
            && self.pico8_to_play_in().is_some()
        {
            return false;
        }
        let Some(core) =
            crate::console_settings::chosen_core(&self.console_choices(), &detail.platform_slug)
        else {
            return false;
        };
        // A hardcore launch never loads a state, so there is nothing to resume or start over.
        let hardcore = self.ra_account().is_some() && self.ra_hardcore();
        !hardcore
            && crate::cores::saves_states(core.id)
            && crate::cores::resumes_reliably(core.id)
            && self.prefs.get().resume
            && self
                .game_saves_for(detail, core)
                .states_dir()
                .join(crate::saves::AUTO_STATE)
                .exists()
    }

    pub(super) fn start_over(&self) {
        self.install_run.set(false);
        self.play_game_from(None);
        self.fresh_start.set(self.preparing.get());
    }

    fn load_game_cover(&self, detail: &GameDetail) {
        let Some(ui) = self.ui() else { return };
        ui.set_has_game_cover(false);
        let small = detail
            .cover_small
            .as_deref()
            .map(|c| self.shared.covers.path_for(detail.id, c))
            .filter(|p| p.exists());
        if let Some(image) = small.and_then(|p| Image::load_from_path(&p).ok()) {
            ui.set_game_cover(image);
            ui.set_has_game_cover(true);
        }
        let Some(cover) = detail.cover_large.clone() else {
            return;
        };
        if let Some(cached) = self.shared.covers.cached_large(detail.id, &cover) {
            self.show_game_cover(detail.id, &cached);
            return;
        }
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let covers = self.shared.covers.clone();
        let id = detail.id;
        self.shared.rt.spawn(async move {
            if let Ok(path) = covers.ensure_large(&client, id, &cover).await {
                on_ui(move |c| c.show_game_cover(id, &path));
            }
        });
    }

    fn show_game_cover(&self, id: i64, path: &Path) {
        if self.current_game().map(|g| g.id) != Some(id) {
            return;
        }
        let (Some(ui), Ok(image)) = (self.ui(), Image::load_from_path(path)) else {
            return;
        };
        ui.set_game_cover(image);
        ui.set_has_game_cover(true);
    }

    pub(super) fn leave_page(&self) {
        if self
            .ui()
            .is_some_and(|ui| matches!(ui.get_screen(), SCREEN_GAME | SCREEN_SETTINGS))
        {
            self.back_to_library();
        }
    }

    pub(super) fn back_to_library(&self) {
        self.clear_conflict();
        self.close_settings();
        if let Some(ui) = self.ui() {
            ui.set_screen(SCREEN_LIBRARY);
        }
        self.reload_games();
    }

    pub(super) fn download_game(&self) {
        if let Some(detail) = self.current_game() {
            if detail.server_file != ServerFile::Present {
                return;
            }
            self.start_download(detail, Origin::Page, None);
        }
    }

    /// Downloads a game, with its cover, screenshots and BIOS. `only` names the files to fetch.
    pub(super) fn start_download(
        &self,
        detail: GameDetail,
        origin: Origin,
        only: Option<Vec<i64>>,
    ) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if self.downloading_id().is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.downloading.borrow_mut() = Some((detail.id, cancel.clone(), origin.clone()));
        self.download_fraction.set(0.0);
        let looking = origin == Origin::Library;
        if !looking {
            self.big_picture_downloading(tr!("Downloading {}", detail.title));
        }
        if !looking && self.current_game().map(|g| g.id) == Some(detail.id) {
            if let Some(ui) = self.ui() {
                ui.set_game_progress(0.0);
                ui.set_game_status(tr!("Downloading…").into());
            }
        }
        let library = self.library_folder();
        self.refresh_game_page(false);
        let covers = self.shared.covers.clone();
        let id = detail.id;
        let store = self.shared.store.clone();
        let pick = match origin {
            Origin::Page | Origin::Library => {
                store.lock().unwrap().chosen_file(id).map(PathBuf::from)
            }
            Origin::Install(_) => None,
        };
        self.shared.rt.spawn(async move {
            let last = AtomicU64::new(u64::MAX);
            let progress = |done: u64, total: u64| {
                let permille = done.saturating_mul(1000) / total.max(1);
                if last.swap(permille / 10, Ordering::Relaxed) != permille / 10 {
                    on_ui(move |c| c.download_progress(id, permille as f32 / 1000.0));
                }
            };
            let roms = paths::server_roms_dir(client.base().as_str());
            let downloaded = download_files(
                &client,
                id,
                crate::fetch::Folders {
                    roms: &roms,
                    library: library.as_deref().map(|root| crate::fetch::Library {
                        root,
                        only: looking,
                    }),
                },
                only.as_deref(),
                pick.as_deref(),
                &progress,
                &cancel,
            )
            .await;
            let fetched = downloaded.as_ref().is_ok_and(|d| d.fetched);
            if let Ok(d) = &downloaded {
                let choices: Vec<String> = d
                    .choices
                    .iter()
                    .map(|c| c.to_string_lossy().into_owned())
                    .collect();
                store.lock().unwrap().set_file_choices(id, &choices);
            }
            let mut result = downloaded.map(|d| d.launch);
            if let Ok(path) = &result {
                if detail.platform_slug == rpcs3::PLATFORM && rpcs3::is_archive(path) {
                    on_ui(move |c| c.game_status(id, tr!("Unpacking…")));
                    let archive = path.clone();
                    result = tokio::task::spawn_blocking(move || rpcs3::unpack_game(&archive))
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                        .map_err(DownloadError::Unpack);
                }
            }
            let mut missing = Vec::new();
            if result.is_ok() {
                if let Some(cover) = detail.cover_large.as_deref() {
                    let _ = covers.ensure_large(&client, id, cover).await;
                }
                for url in &detail.screenshots {
                    let _ = covers.ensure_screenshot(&client, id, url).await;
                }
                let system = paths::system_dir();
                missing = match bios::ensure(
                    &client,
                    detail.platform_id,
                    &detail.platform_slug,
                    &system,
                    &cancel,
                )
                .await
                {
                    Ok(missing) => missing,
                    Err(e) => {
                        tracing::warn!("fetching BIOS for {id}: {e}");
                        bios::missing(&detail.platform_slug, &system)
                    }
                };
            }
            on_ui(move |c| c.download_finished(id, result, missing, fetched));
        });
    }

    fn download_progress(&self, id: i64, fraction: f32) {
        self.download_fraction.set(fraction);
        if matches!(
            self.downloading.borrow().as_ref(),
            Some((_, _, Origin::Install(_)))
        ) {
            self.install_progress(fraction);
        }
        if self.current_game().map(|g| g.id) == Some(id) {
            if let Some(ui) = self.ui() {
                ui.set_game_progress(fraction);
            }
            self.show_big_picture_game();
        }
    }

    fn download_finished(
        &self,
        id: i64,
        result: Result<PathBuf, DownloadError>,
        missing: Vec<String>,
        fetched: bool,
    ) {
        let origin = self
            .downloading
            .borrow_mut()
            .take()
            .map_or(Origin::Page, |(_, _, origin)| origin);
        self.big_picture_downloading(String::new());
        let romm_cancelled = match &origin {
            Origin::Install(id) => self.installs.borrow().cancelled_by_romm(id),
            Origin::Page | Origin::Library => false,
        };
        // A look that found nothing leaves the page as it was, Download button and all.
        let nothing_found = origin == Origin::Library && result.is_err();
        let outcome = match &result {
            Ok(_) => Ok(fetched),
            Err(DownloadError::Cancelled) => Err(None),
            Err(e) => Err(Some(e.to_string())),
        };
        let status = match result {
            Ok(path) => {
                self.shared
                    .store
                    .lock()
                    .unwrap()
                    .set_local_path(id, Some(&path.to_string_lossy()));
                if missing.is_empty() {
                    String::new()
                } else {
                    bios::missing_message(&missing)
                }
            }
            // Withdrawn in RomM rather than paused here: there's nothing to continue.
            Err(DownloadError::Cancelled) if romm_cancelled => String::new(),
            Err(DownloadError::Cancelled) => {
                tr!("Download paused. Choose Download to continue.")
            }
            Err(e) => e.to_string(),
        };
        if !nothing_found && self.current_game().map(|g| g.id) == Some(id) {
            if let Some(ui) = self.ui() {
                ui.set_game_status(status.into());
            }
        }
        self.refresh_game_page(true);
        match origin {
            Origin::Install(request_id) => self.install_finished(request_id, outcome),
            Origin::Page | Origin::Library => self.pump_installs(),
        }
    }

    pub(super) fn cancel_download(&self) {
        if let Some((_, cancel, _)) = self.downloading.borrow().as_ref() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    pub(super) fn play_game(&self) {
        self.install_run.set(false);
        self.play_game_from(None);
    }

    /// Plays the current game in a run that may install a system: DOSBox Pure can then create
    /// and change system disks in its own folder.
    pub(super) fn play_game_installing(&self) {
        self.install_run.set(true);
        self.play_game_from(None);
    }

    /// Plays the current game, from a save slot when one is given.
    pub(super) fn play_game_from(&self, slot: Option<u8>) {
        self.fresh_start.set(false);
        self.install_played();
        // Starting from a save is never an install run, whatever was asked for and didn't start.
        if slot.is_some() {
            self.install_run.set(false);
        }
        if self.running.borrow().is_none() && !self.preparing.get() {
            // The player starting a game themselves ends any pending retry.
            self.game_retry.take();
            self.opengl_trial.take();
            self.graphics_notice.take();
        }
        self.prepare_game(slot);
    }

    fn prepare_game(&self, slot: Option<u8>) {
        let Some(ui) = self.ui() else { return };
        let Some(detail) = self.current_game() else {
            return;
        };
        // Taken now, so asking again while this run gets ready can't change what it is.
        let install = self.install_run.take();
        if self.running.borrow().is_some() || self.preparing.get() {
            ui.set_game_status(tr!("A game is already running.").into());
            return;
        }
        if self.update_working.get() {
            ui.set_game_status(tr!("RomP is updating. Play once it has restarted.").into());
            return;
        }
        if self.syncing_game.get() == Some(detail.id) || self.syncs.borrow().syncing(detail.id) {
            ui.set_game_status(tr!("Still syncing your saves. Try again in a moment.").into());
            return;
        }
        let Some(rom) = downloaded_path(&detail) else {
            return;
        };
        if detail.platform_slug == xemu::PLATFORM {
            return self.play_with_xemu(detail, rom);
        }
        if detail.platform_slug == rpcs3::PLATFORM {
            return self.play_with_rpcs3(detail, rom);
        }
        if detail.platform_slug == pico8::PLATFORM && pico8::loads(&rom) {
            if let Some(exe) = self.pico8_to_play_in() {
                return self.play_with_pico8(detail, &rom, &exe);
            }
        }
        let Some(core) =
            crate::console_settings::chosen_core(&self.console_choices(), &detail.platform_slug)
        else {
            return;
        };
        if crate::cores::refuses_file(core.id, &rom) {
            ui.set_game_status(
                tr!("RomP can't play PS Vita .pkg games. It plays them as a .zip or .vpk.").into(),
            );
            return;
        }
        self.requested_slot.set(slot);
        self.install_starting.set(install);
        self.preparing.set(true);
        self.show_update();
        ui.set_game_status(tr!("Getting ready…").into());
        let cores = self.shared.cores.clone();
        let http = self.shared.http.clone();
        let client = self.client.borrow().clone();
        let offline = self.offline.get();
        let patch = {
            let store = self.shared.store.lock().unwrap();
            (self.channels.get() != Some(false) && store.chosen_file(detail.id).is_none())
                .then(|| super::patches::selected(&store, detail.id))
                .flatten()
        };
        let patch_dir = super::patches::cache_dir(&self.server(), detail.id);
        let achievements = patch.is_none() && self.ra_account().is_some();
        if patch.is_some() {
            self.ra_hash.borrow_mut().take();
        }
        let id = detail.id;
        let known = self.channels.get();
        let sync = self
            .sync_device()
            .map(|device| (device, self.game_saves_for(&detail, core)))
            .filter(|_| !offline);
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let rom = if let Some(patch) = patch {
                match patch
                    .prepare(&patch_dir, client.as_ref().filter(|_| !offline))
                    .await
                {
                    Ok(path) => path,
                    Err(message) => {
                        on_ui(move |c| {
                            c.preparing.set(false);
                            c.game_status(id, message);
                        });
                        return;
                    }
                }
            } else {
                rom
            };
            let base = crate::cores::download_base(core);
            let current = match cores.installed(core) {
                Some(path) if offline || !cores.update_available(&http, base, core).await => {
                    Some(path)
                }
                _ => None,
            };
            let core_path = match current {
                Some(path) => Ok(path),
                None => {
                    let name = core.name;
                    on_ui(move |c| c.game_status(id, tr!("Installing {name}…", name)));
                    cores.install(&http, base, core).await
                }
            };
            let system = paths::system_dir();
            let core_path = match core_path {
                Ok(path) if !crate::cores::system_files_present(core, &system) => {
                    let name = core.name;
                    on_ui(move |c| {
                        c.game_status(id, tr!("Installing {name}'s system files…", name));
                    });
                    crate::cores::install_system_files(
                        &http,
                        crate::cores::SYSTEM_FILES,
                        core,
                        &system,
                    )
                    .await
                    .map(|()| path)
                }
                other => other,
            };
            let mut missing = bios::missing(&detail.platform_slug, &system);
            if !missing.is_empty() && !offline {
                if let Some(client) = &client {
                    if let Ok(still) = bios::ensure(
                        client,
                        detail.platform_id,
                        &detail.platform_slug,
                        &system,
                        &AtomicBool::new(false),
                    )
                    .await
                    {
                        missing = still;
                    }
                }
            }
            if let (Some(client), true) = (&client, achievements && !offline) {
                if let Ok(rom) = client.rom_detail(id).await {
                    super::save_sync::remember_channel_file(&store, &rom);
                    if let Some(hash) = rom.ra_hash.filter(|h| !h.is_empty()) {
                        on_ui(move |c| *c.ra_hash.borrow_mut() = Some((id, hash)));
                    }
                }
            }
            let sram = match (&client, sync) {
                (Some(client), Some((device, game))) => {
                    on_ui(move |c| c.game_status(id, tr!("Syncing your save…")));
                    let version = store
                        .lock()
                        .unwrap()
                        .get(&super::save_sync::version_key(&game));
                    let (channels, result) = super::save_sync::sync_before_play(
                        client,
                        &store,
                        &device,
                        &game,
                        known,
                        version.as_deref(),
                    )
                    .await;
                    let base = client.base().clone();
                    on_ui(move |c| {
                        c.heard_channels(&base, channels);
                    });
                    Some(result)
                }
                _ => None,
            };
            on_ui(move |c| c.launch_ready(detail, rom, core, core_path, missing, sram));
        });
    }

    fn play_with_xemu(&self, detail: GameDetail, rom: PathBuf) {
        self.preparing.set(true);
        self.show_update();
        self.game_status(detail.id, tr!("Getting ready…"));
        let http = self.shared.http.clone();
        let client = self.client.borrow().clone();
        let offline = self.offline.get();
        self.shared.rt.spawn(async move {
            let id = detail.id;
            let xemu = Xemu::new(paths::cores_dir().join("xemu"));
            let exe = xemu
                .ensure(&http, offline, |f| fetching_status(id, "xemu", f))
                .await;
            let hdd = match exe {
                Ok(_) => {
                    xemu.ensure_hdd_template(&http, xemu::HDD_IMAGE, xemu::HDD_IMAGE_SHA256)
                        .await
                }
                Err(ref e) => Err(e.clone()),
            };
            let system = paths::system_dir();
            let mut missing = bios::missing(&detail.platform_slug, &system);
            if !missing.is_empty() && !offline {
                if let Some(client) = &client {
                    if let Ok(still) = bios::ensure(
                        client,
                        detail.platform_id,
                        &detail.platform_slug,
                        &system,
                        &AtomicBool::new(false),
                    )
                    .await
                    {
                        missing = still;
                    }
                }
            }
            let ready = exe.and_then(|exe| hdd.map(|hdd| (exe, hdd)));
            on_ui(move |c| c.launch_xemu(detail, rom, ready, missing));
        });
    }

    fn launch_xemu(
        &self,
        detail: GameDetail,
        rom: PathBuf,
        ready: Result<(PathBuf, PathBuf), String>,
        missing: Vec<String>,
    ) {
        self.preparing.set(false);
        self.show_update();
        let (exe, template) = match ready {
            Ok(paths) => paths,
            Err(e) => return self.game_status(detail.id, e),
        };
        if !missing.is_empty() {
            return self.game_status(detail.id, bios::missing_message(&missing));
        }
        let bios = xemu::find_bios(&bios::xbox_dir(&paths::system_dir()));
        let (Some(bootrom), Some(flash)) = (bios.bootrom, bios.flash) else {
            return;
        };
        let save_dir = paths::game_save_dir(&paths::data_dir(), &self.server(), detail.id);
        let hdd = match xemu::prepare_hdd(&template, &save_dir) {
            Ok(hdd) => hdd,
            Err(e) => {
                return self.game_status(
                    detail.id,
                    tr!("Could not set up the Xbox hard disk: {e}", e),
                )
            }
        };
        let prefs = self.launch_prefs();
        let pads = self.gamepads.borrow().connected().len();
        let config = xemu::LaunchConfig {
            bootrom,
            flash,
            eeprom: save_dir.join("eeprom.bin"),
            hdd,
            dvd: rom.clone(),
            screenshots: save_dir.join("screenshots"),
            fullscreen: prefs.fullscreen,
            sharp: self.look_choice(xemu::PLATFORM).look == crate::looks::Look::Sharp,
            volume: prefs.volume,
            ui_scale: prefs.scale_factor(),
            keyboard: xemu::keyboard_map(&self.mappings.borrow().for_console(xemu::PLATFORM)),
            keyboard_port: xemu::keyboard_port(
                self.players.borrow().player(crate::players::KEYBOARD),
                pads,
            ),
        };
        let config_path = save_dir.join("xemu.toml");
        if let Err(e) = std::fs::write(&config_path, xemu::config_toml(&config)) {
            return self.game_status(
                detail.id,
                tr!("Could not write {name}'s settings: {e}", name = "xemu", e),
            );
        }
        let id = detail.id;
        let on_exit = move |code: Option<i32>, log: Vec<String>| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.external_closed(id, "xemu", code, log));
            });
        };
        match xemu::launch(&exe, &config_path, &rom, prefs.fullscreen, on_exit) {
            Ok(running) => {
                *self.running.borrow_mut() = Some(play::RunningGame::External(running));
                self.game_status(detail.id, String::new());
                self.record_play(detail.id);
                *self.playing.borrow_mut() = Some(detail);
                self.show_update();
            }
            Err(e) => self.game_status(
                detail.id,
                tr!("Could not start {name}: {e}", name = "xemu", e),
            ),
        }
    }

    /// Where the player's PICO-8 is: where they said, or else where it is usually installed.
    pub(super) fn pico8_program(&self) -> Option<PathBuf> {
        let set = self.shared.store.lock().unwrap().pico8_program();
        set.or_else(pico8::guess)
    }

    /// The player's PICO-8, when they chose to play in it and it can be started.
    fn pico8_to_play_in(&self) -> Option<PathBuf> {
        if !self.shared.store.lock().unwrap().plays_in_pico8() {
            return None;
        }
        pico8::executable(&self.pico8_program()?)
    }

    fn play_with_pico8(&self, detail: GameDetail, cart: &Path, exe: &Path) {
        let prefs = self.launch_prefs();
        let home = paths::data_dir().join("pico8");
        let config = pico8::LaunchConfig {
            home: &home,
            cart,
            fullscreen: prefs.fullscreen,
            volume: prefs.volume,
        };
        let id = detail.id;
        let on_exit = move |code: Option<i32>, log: Vec<String>| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.pico8_closed(id, code, log));
            });
        };
        match pico8::launch(exe, &config, on_exit) {
            Ok(running) => {
                *self.running.borrow_mut() = Some(play::RunningGame::External(running));
                self.game_status(detail.id, String::new());
                self.record_play(detail.id);
                *self.playing.borrow_mut() = Some(detail);
                self.show_update();
            }
            Err(e) => self.game_status(
                detail.id,
                tr!("Could not start {name}: {e}", name = pico8::NAME, e),
            ),
        }
    }

    fn play_with_rpcs3(&self, detail: GameDetail, rom: PathBuf) {
        self.preparing.set(true);
        self.show_update();
        self.game_status(detail.id, tr!("Getting ready…"));
        let http = self.shared.http.clone();
        let client = self.client.borrow().clone();
        let offline = self.offline.get();
        self.shared.rt.spawn(async move {
            let id = detail.id;
            let emulator = rpcs3::emulator(paths::cores_dir().join("rpcs3"));
            let exe = emulator
                .ensure(
                    &http,
                    rpcs3::releases().as_deref(),
                    offline,
                    std::time::SystemTime::now(),
                    |f| fetching_status(id, "RPCS3", f),
                )
                .await;
            let system = paths::system_dir();
            let mut missing = bios::missing(&detail.platform_slug, &system);
            if !missing.is_empty() && !offline {
                if let Some(client) = &client {
                    if let Ok(still) = bios::ensure(
                        client,
                        detail.platform_id,
                        &detail.platform_slug,
                        &system,
                        &AtomicBool::new(false),
                    )
                    .await
                    {
                        missing = still;
                    }
                }
            }
            let home = rpcs3::Home(paths::data_dir().join("rpcs3"));
            let pup = rpcs3::find_firmware(&bios::ps3_dir(&system));
            let ready = match (exe, pup) {
                (Ok(exe), Some(pup)) if !home.firmware_installed() => {
                    on_ui(move |c| {
                        c.game_status(id, tr!("Installing the PS3 system software…"));
                    });
                    tokio::task::spawn_blocking(move || {
                        home.install_firmware(&exe, &pup).map(|()| exe)
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                }
                (exe, _) => exe,
            };
            on_ui(move |c| c.launch_rpcs3(detail, rom, ready, missing));
        });
    }

    fn launch_rpcs3(
        &self,
        detail: GameDetail,
        rom: PathBuf,
        ready: Result<PathBuf, String>,
        missing: Vec<String>,
    ) {
        self.preparing.set(false);
        self.show_update();
        let exe = match ready {
            Ok(exe) => exe,
            Err(e) => return self.game_status(detail.id, e),
        };
        if !missing.is_empty() {
            return self.game_status(detail.id, bios::missing_message(&missing));
        }
        let boot = match rpcs3::boot_path(&rom) {
            Ok(boot) => boot.to_path_buf(),
            Err(e) => return self.game_status(detail.id, e),
        };
        let home = rpcs3::Home(paths::data_dir().join("rpcs3"));
        let prefs = self.launch_prefs();
        let names: Vec<String> = self
            .gamepads
            .borrow()
            .connected()
            .into_iter()
            .map(|pad| pad.name)
            .collect();
        let keyboard = rpcs3::keyboard_player(
            self.players.borrow().player(crate::players::KEYBOARD),
            names.len(),
        );
        let bindings =
            rpcs3::keyboard_bindings(&self.mappings.borrow().for_console(rpcs3::PLATFORM));
        let input = rpcs3::input_yml(
            &rpcs3::pad_devices(&names),
            keyboard.map(|player| (player, bindings.as_slice())),
        );
        let config = rpcs3::config_yml(&rpcs3::LaunchConfig {
            fullscreen: prefs.fullscreen,
            volume: prefs.volume,
        });
        let config_path = home.0.join("romp.yml");
        let written = std::fs::create_dir_all(&home.0)
            .and_then(|()| std::fs::write(&config_path, config))
            .and_then(|()| home.write_input(&input));
        if let Err(e) = written {
            return self.game_status(
                detail.id,
                tr!("Could not write {name}'s settings: {e}", name = "RPCS3", e),
            );
        }
        let id = detail.id;
        let on_exit = move |code: Option<i32>, log: Vec<String>| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.external_closed(id, "RPCS3", code, log));
            });
        };
        match rpcs3::launch(&exe, &home, &config_path, &boot, prefs.fullscreen, on_exit) {
            Ok(running) => {
                *self.running.borrow_mut() = Some(play::RunningGame::External(running));
                self.game_status(detail.id, String::new());
                self.record_play(detail.id);
                *self.playing.borrow_mut() = Some(detail);
                self.show_update();
            }
            Err(e) => self.game_status(
                detail.id,
                tr!("Could not start {name}: {e}", name = "RPCS3", e),
            ),
        }
    }

    fn pico8_closed(&self, id: i64, code: Option<i32>, log: Vec<String>) {
        // macOS kills a downloaded program it has not been told to trust before it says a word.
        if cfg!(target_os = "macos") && code.is_none() && log.is_empty() {
            self.game_closed(None, None, false);
            return self.game_status(
                id,
                tr!("macOS stopped PICO-8 from starting. Open PICO-8 once yourself, then try again."),
            );
        }
        self.external_closed(id, pico8::NAME, code, log);
    }

    fn external_closed(&self, id: i64, name: &str, code: Option<i32>, log: Vec<String>) {
        self.game_closed(None, None, false);
        if code != Some(0) {
            let detail = log.last().cloned().unwrap_or_default();
            tracing::warn!("{name} exited with {code:?}:\n{}", log.join("\n"));
            self.game_status(
                id,
                format!("{name} stopped unexpectedly. {detail}")
                    .trim()
                    .to_string(),
            );
        }
    }

    fn refresh_version_controls(&self, id: i64) {
        let versions = self.shared.store.lock().unwrap().versions(id);
        let index = versions.iter().position(|v| v.id == id).unwrap_or(0);
        if let Some(ui) = self.ui() {
            let labels: Vec<SharedString> =
                versions.iter().map(|v| v.label.as_str().into()).collect();
            ui.set_game_versions(ModelRc::new(VecModel::from(labels)));
            ui.set_game_version_index(index as i32);
        }
        if let Some(state) = self.game.borrow_mut().as_mut() {
            state.versions = versions.into_iter().map(|v| v.id).collect();
        }
        self.show_big_picture_game();
    }

    /// Where a game's files are downloaded to.
    fn game_files_dir(&self, detail: &GameDetail) -> PathBuf {
        paths::server_roms_dir(&self.server())
            .join(&detail.platform_slug)
            .join(detail.id.to_string())
    }

    fn refresh_file_controls(&self, id: i64) {
        let (files, chosen, detail) = {
            let store = self.shared.store.lock().unwrap();
            (
                store.file_choices(id),
                store.chosen_file(id),
                store.game(id),
            )
        };
        let dir = detail.map(|d| self.game_files_dir(&d));
        let downloaded: Vec<bool> = files
            .iter()
            .map(|f| {
                dir.as_ref()
                    .is_some_and(|dir| crate::layout::ready(dir, Path::new(f)))
            })
            .collect();
        let index = chosen
            .and_then(|chosen| files.iter().position(|f| *f == chosen))
            .unwrap_or(0);
        if let Some(ui) = self.ui() {
            let labels: Vec<SharedString> = files
                .iter()
                .map(|f| {
                    Path::new(f)
                        .file_name()
                        .map_or_else(|| f.clone(), |n| n.to_string_lossy().into_owned())
                        .into()
                })
                .collect();
            ui.set_game_files(ModelRc::new(VecModel::from(labels)));
            ui.set_game_files_downloaded(ModelRc::new(VecModel::from(downloaded)));
            ui.set_game_file_index(index as i32);
        }
        self.show_big_picture_game();
    }

    /// Starts a multi-file game with another of its files from now on, with that file's saves.
    pub(super) fn choose_file(&self, index: usize) {
        let Some(detail) = self.current_game() else {
            return;
        };
        if !self.can_switch_saves(detail.id) {
            self.refresh_file_controls(detail.id);
            return;
        }
        let Some(file) = self
            .shared
            .store
            .lock()
            .unwrap()
            .file_choices(detail.id)
            .get(index)
            .cloned()
        else {
            return;
        };
        let dir = self.game_files_dir(&detail);
        let here = crate::layout::ready(&dir, Path::new(&file)).then(|| dir.join(&file));
        {
            let mut store = self.shared.store.lock().unwrap();
            store.choose_file(detail.id, &file);
            store.set_local_path(
                detail.id,
                here.as_deref().map(|p| p.to_string_lossy()).as_deref(),
            );
        }
        // The page's copy of the game still points at the previous file.
        self.refresh_game_page(true);
        if let Some(detail) = self.current_game() {
            self.show_save_slots(&detail);
        }
        self.look_in_library();
    }

    pub(super) fn choose_version(&self, index: usize) {
        let Some(id) = self
            .game
            .borrow()
            .as_ref()
            .and_then(|g| g.versions.get(index).copied())
        else {
            return;
        };
        if self.current_game_id() == Some(id) {
            return;
        }
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| self.can_edit_status()) else {
            self.open_game(id);
            if self.offline.get() {
                self.game_status(
                    id,
                    tr!("You're offline, so this version doesn't become your main one."),
                );
            }
            return;
        };
        let prev = {
            let mut store = self.shared.store.lock().unwrap();
            let prev = store.group_pick(id);
            store.set_picked(id);
            prev
        };
        self.reload_games();
        self.open_game(id);
        self.shared.rt.spawn(async move {
            let result = client.set_main_version(id).await;
            // RomM clears the old main version's siblings too, which can change what other cards
            // show, so take its picks again rather than guessing.
            let picks = match result {
                Ok(()) => client.picked_rom_ids().await.ok(),
                Err(_) => None,
            };
            on_ui(move |c| {
                if let Some(picks) = picks.filter(|p| !p.is_empty()) {
                    c.shared.store.lock().unwrap().set_picks(&picks);
                    c.reload_games();
                }
                if let Err(e) = result {
                    if let Some(prev) = prev {
                        c.shared.store.lock().unwrap().undo_pick(id, prev);
                    }
                    c.reload_games();
                    if let Some(current) = c.current_game_id() {
                        c.refresh_version_controls(current);
                    }
                    c.game_status(id, tr!("Couldn't make this your main version: {e}.", e));
                }
            });
        });
    }

    pub(super) fn game_status(&self, id: i64, text: String) {
        if self.current_game().map(|g| g.id) == Some(id) {
            if let Some(ui) = self.ui() {
                ui.set_game_status(text.into());
            }
        }
    }

    fn launch_ready(
        &self,
        detail: GameDetail,
        rom: PathBuf,
        core: &'static CoreInfo,
        core_path: Result<PathBuf, String>,
        missing: Vec<String>,
        sram: Option<Result<Synced, Error>>,
    ) {
        let core_path = match core_path {
            Ok(path) => path,
            Err(e) => {
                self.preparing.set(false);
                self.show_update();
                return self.game_status(detail.id, e);
            }
        };
        if !missing.is_empty() {
            self.preparing.set(false);
            self.show_update();
            return self.game_status(detail.id, bios::missing_message(&missing));
        }
        match sram {
            Some(Ok(Synced::Unreadable)) => {
                // Asking again would find the same, and the save here still plays.
                self.shared.store.lock().unwrap().remove_pending(detail.id);
                self.game_status(detail.id, super::save_sync::unreadable_text());
            }
            Some(Ok(synced)) => {
                if let Some(conflict) = synced.conflict() {
                    return self.show_conflict(PendingLaunch {
                        detail,
                        rom,
                        core,
                        core_path,
                        conflict,
                    });
                }
            }
            Some(Err(e)) if super::save_sync::asks_before_playing(&e) => {
                tracing::warn!("save sync before launch: {e}");
                return self.open_dialog(super::collections::DialogAction::PlayUnsynced(Box::new(
                    super::save_sync::Launch {
                        detail,
                        rom,
                        core,
                        core_path,
                    },
                )));
            }
            Some(Err(e)) => tracing::warn!("save sync before launch: {e}"),
            _ => {}
        }
        self.start_game(detail, rom, core, core_path);
    }

    /// How a console's games are drawn: the player's choice, or the console's default.
    pub(super) fn look_choice(&self, platform: &str) -> crate::looks::Choice {
        let saved = self
            .shared
            .store
            .lock()
            .unwrap()
            .get(&crate::looks::store_key(platform));
        saved
            .and_then(|json| serde_json::from_str(&json).ok())
            .map(|choice| crate::looks::offered(choice, platform))
            .unwrap_or_else(|| crate::looks::default_choice(platform))
    }

    pub(super) fn save_look_choice(&self, platform: &str, choice: &crate::looks::Choice) {
        save_look(&self.shared.store, platform, choice);
    }

    fn look_options(&self, platform: &str) -> crate::play::LookOptions {
        let store = self.shared.store.clone();
        let owner = platform.to_string();
        crate::play::LookOptions {
            platform: platform.to_string(),
            choice: self.look_choice(platform),
            shaders: paths::shaders_dir(),
            changed: Box::new(move |choice| save_look(&store, &owner, &choice)),
        }
    }

    pub(super) fn start_game(
        &self,
        detail: GameDetail,
        rom: PathBuf,
        core: &'static CoreInfo,
        core_path: PathBuf,
    ) {
        self.preparing.set(false);
        self.show_update();
        let saves = self.game_saves_for(&detail, core);
        if let Err(e) = crate::saves::make_save_folder(&saves) {
            tracing::warn!("making {}'s save folder: {e}", detail.title);
        }
        let states_dir = saves.states_dir();
        let save_dir = saves.dir;
        let prefs = self.launch_prefs();
        let states = crate::cores::saves_states(core.id);
        let reliable = states && crate::cores::resumes_reliably(core.id);
        let achievements = self.achievements_launch(&detail);
        let hardcore = achievements.as_ref().is_some_and(|a| a.hardcore);
        let requested = self.requested_slot.take().filter(|_| !hardcore && states);
        self.played_slot.set(requested);
        let fresh = self.fresh_start.take();
        self.played_fresh.set(fresh);
        let load_slot = requested.or_else(|| {
            (!fresh
                && reliable
                && prefs.resume
                && !hardcore
                && states_dir.join(crate::saves::AUTO_STATE).exists())
            .then_some(0)
        });
        let game_mappings = Rc::new(RefCell::new(
            self.mappings.borrow().for_console(&detail.platform_slug),
        ));
        // Asked for one run only: the next Play is an ordinary one.
        let install_system =
            self.install_starting.take() && crate::cores::installs_systems(core.id);
        if install_system {
            tracing::info!(
                emulator = core.id,
                "a run that may install a system: its folder is open for writing"
            );
        }
        let mut choices = self.console_choices();
        let trying = self.opengl_trial.take().filter(|id| *id == core.id);
        if trying.is_some() {
            crate::console_settings::use_opengl(&mut choices, core.id);
        }
        let vulkan = crate::console_settings::uses_vulkan(core.id, &choices);
        tracing::info!(
            emulator = core.id,
            graphics = if vulkan { "vulkan" } else { "opengl" },
            reason = if vulkan {
                "Vulkan works here"
            } else if trying.is_some() {
                "trying OpenGL after the game died on Vulkan"
            } else if crate::cores::has_graphics_choice(core.id) {
                "set to OpenGL"
            } else {
                "no Vulkan for this emulator here"
            },
            "graphics chosen"
        );
        let disc_cache = prefs
            .keep_unpacked_discs
            .then(|| paths::unpacked_dir().join(detail.id.to_string()))
            .filter(|dir| match std::fs::create_dir_all(dir) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("making {}: {e}", dir.display());
                    false
                }
            });
        let options = GameOptions {
            missing_key: (core.id == "cemu").then(|| Self::check_disc_key(&detail, rom.clone())),
            core: core_path,
            rom,
            save_dir,
            states_dir,
            title: detail.title.clone(),
            jit: core.jit,
            vulkan,
            install_system,
            disc_cache,
            graphics_failed: (vulkan && crate::cores::has_graphics_choice(core.id)).then(|| {
                Box::new(move |failure| {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_controller(|c| c.graphics_failed(core, failure));
                    });
                }) as play::GraphicsFailed
            }),
            first_frame: Box::new(move || {
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(|c| c.first_frame_shown(core));
                });
            }),
            options: {
                let options = crate::cores::with_platform_options(
                    &detail.platform_slug,
                    crate::console_settings::core_options(core.id, &choices),
                );
                let options = crate::cores::with_bios(
                    options,
                    bios::choice(&detail.platform_slug, &paths::system_dir()),
                );
                if install_system {
                    crate::cores::for_installing(core.id, options)
                } else {
                    options
                }
            },
            split_screens: crate::cores::splits_screens(core.id) && !self.big_picture.get(),
            bottom_inset: crate::cores::bottom_inset(core.id),
            backdrop: crate::cores::splits_screens(core.id)
                .then(|| self.backdrop_art(&detail))
                .flatten(),
            gamepads: self.gamepads.clone(),
            players: self.players.clone(),
            prefs,
            load_slot,
            auto_state: reliable,
            states,
            // A copy resolved for this console, so the game reads one layout;
            // save_mappings refreshes it, as the game menu opens Settings.
            mappings: game_mappings.clone(),
            nintendo: crate::cores::is_nintendo(&detail.platform_slug),
            mouse: crate::cores::uses_mouse(core.id),
            computer: crate::cores::is_computer(core.id),
            port_devices: self.saved_ports(detail.id),
            volume_changed: Box::new(|volume| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(|c| c.set_game_volume(volume));
                });
            }),
            popups_changed: Box::new(|level, corner| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_controller(|c| c.set_game_popups(level, corner));
                });
            }),
            save_ports: {
                let store = self.shared.store.clone();
                let id = detail.id;
                Box::new(move |ports| {
                    let json = serde_json::to_string(&ports).expect("ports serialize");
                    store.lock().unwrap().set(&format!("ports:{id}"), &json);
                })
            },
            placements: {
                let store = self.shared.store.lock().unwrap();
                (0..2)
                    .map(|i| {
                        let key = game_window_key(&detail.platform_slug, i);
                        Placement::from_json(store.get(&key).as_deref())
                    })
                    .collect()
            },
            achievements,
            look: Some(self.look_options(&detail.platform_slug)),
            smoke: None,
            screenshot_taken: {
                let id = detail.id;
                Box::new(move |path| {
                    with_controller(|c| c.screenshot_taken(id, &path));
                })
            },
            save_placement: {
                let store = self.shared.store.clone();
                let slug = detail.platform_slug.clone();
                Box::new(move |i, observed| {
                    let key = game_window_key(&slug, i);
                    let store = store.lock().unwrap();
                    let previous = Placement::from_json(store.get(&key).as_deref());
                    if let Some(placement) = Placement::update(previous, observed) {
                        store.set(&key, &placement.to_json());
                    }
                })
            },
        };
        let on_closed = move |identity, hardcore| {
            let _ = slint::invoke_from_event_loop(move || {
                with_controller(|c| c.game_closed(Some(core), identity, hardcore));
            });
        };
        let open_controllers = || {
            let _ = slint::invoke_from_event_loop(|| with_controller(|c| c.open_players()));
        };
        match play::launch(options, on_closed, open_controllers) {
            Ok(running) => {
                *self.running.borrow_mut() = Some(running);
                *self.game_mappings.borrow_mut() =
                    Some((detail.platform_slug.clone(), game_mappings));
                self.game_status(detail.id, String::new());
                self.record_play(detail.id);
                *self.playing.borrow_mut() = Some(detail);
                self.show_update();
                self.opengl_trying.set(trying);
            }
            Err(e) => {
                self.graphics_notice.take();
                self.game_status(
                    detail.id,
                    tr!("Could not start the game: {e}", e = format!("{e:#}")),
                );
            }
        }
    }

    /// Recheck the disc key and Wii U firmware. The player can close this window
    /// while the request runs, and a new session must never inherit its result.
    fn check_disc_key(detail: &GameDetail, disc: PathBuf) -> play::MissingKey {
        let id = detail.id;
        let platform = detail.platform_id;
        Box::new(move |ui| {
            ui.on_retry_game(move || {
                with_controller(|c| c.game_retry.set(Some((id, None))));
            });
            with_controller(|c| {
                let Some(client) = c.client.borrow().clone().filter(|_| !c.offline.get()) else {
                    ui.set_key_status(
                        tr!("Offline. Add the key locally or reconnect to RomM.").into(),
                    );
                    ui.set_can_retry(true);
                    return;
                };
                ui.set_key_status(tr!("Checking RomM for updated Wii U keys…").into());
                let window = ui.as_weak();
                c.shared.rt.spawn(async move {
                    let result = crate::cemu::refresh(&client, platform, id, &disc, &paths::system_dir()).await;
                    let _ = window.upgrade_in_event_loop(move |ui| {
                        let status = match result {
                            Ok(true) => tr!("New Wii U keys downloaded. Retry to check this disc."),
                            Ok(false) => tr!("No new keys found. Add the disc key to keys.txt in RomM’s Wii U firmware or locally."),
                            Err(_) => tr!("Could not check Wii U keys on RomM. Check your connection or add the key locally."),
                        };
                        ui.set_key_status(status.into());
                        ui.set_can_retry(true);
                    });
                });
            });
        })
    }

    /// Vulkan let the running game down, so it's played again without it once it has closed.
    fn graphics_failed(&self, core: &'static CoreInfo, failure: play::GraphicsFailure) {
        let Some(id) = self.playing.borrow().as_ref().map(|d| d.id) else {
            return;
        };
        match failure {
            play::GraphicsFailure::Reported(reason) => {
                tracing::warn!(
                    emulator = core.id,
                    %reason,
                    "Vulkan failed, so the emulator is set to OpenGL and the game starts again"
                );
                self.keep_on_opengl(core);
                self.game_retry.set(Some((id, None)));
            }
            play::GraphicsFailure::Unconfirmed => {
                tracing::warn!(
                    emulator = core.id,
                    "the emulator died on Vulkan before its first frame, so the game is tried once on OpenGL"
                );
                self.game_retry.set(Some((id, Some(core.id))));
            }
        }
    }

    fn keep_on_opengl(&self, core: &'static CoreInfo) {
        let mut chosen = self.console_choices();
        crate::console_settings::use_opengl(&mut chosen, core.id);
        let json = serde_json::to_string(&chosen).expect("console settings serialize");
        self.shared
            .store
            .lock()
            .unwrap()
            .set(crate::console_settings::STORE_KEY, &json);
        self.show_consoles();
        *self.graphics_notice.borrow_mut() = Some(tr!(
            "{name}'s Vulkan graphics stopped working, so it now uses OpenGL. You can change it back under Graphics in the Consoles part of Settings.",
            name = core.name
        ));
    }

    /// Restarts the game after a graphics or disc key failure, once nothing is still running
    /// or syncing, and only while its page is still the one open.
    pub(super) fn retry_after_close(&self) {
        if self.running.borrow().is_some() || self.syncing_game.get().is_some() {
            return;
        }
        let Some((id, trial)) = self.game_retry.take() else {
            return;
        };
        if self.current_game().map(|g| g.id) != Some(id) {
            self.graphics_notice.take();
            return;
        }
        self.opengl_trial.set(trial);
        self.fresh_start.set(self.played_fresh.get());
        self.prepare_game(self.played_slot.get());
    }

    fn first_frame_shown(&self, core: &'static CoreInfo) {
        if self.opengl_trying.take() == Some(core.id) {
            tracing::info!(
                emulator = core.id,
                "OpenGL showed a picture where Vulkan died, so the emulator stays on OpenGL"
            );
            self.keep_on_opengl(core);
        }
        let Some(notice) = self.graphics_notice.take() else {
            return;
        };
        if let Some(running) = self.running.borrow().as_ref() {
            running.notify(&notice);
        }
        let playing = self.playing.borrow().as_ref().map(|d| d.id);
        if let Some(id) = playing {
            self.game_status(id, notice);
        }
    }

    fn game_closed(
        &self,
        core: Option<&'static CoreInfo>,
        identity: Option<CoreIdentity>,
        hardcore: bool,
    ) {
        let running = self.running.borrow_mut().take();
        self.game_mappings.borrow_mut().take();
        self.opengl_trying.take();
        if let (Some(running), Some(_)) = (&running, self.game_retry.get()) {
            // The game starts again on the same saves, so the old emulator has to be gone first.
            running.wait_exit(RETRY_AFTER);
        }
        // Set when the emulator was moved to OpenGL and its game then never showed a picture.
        let unseen_notice = self
            .game_retry
            .get()
            .is_none()
            .then(|| self.graphics_notice.take())
            .flatten();
        let retrying = self.graphics_retry.get().is_some();
        if let Some(ui) = self.ui().filter(|_| self.big_picture.get() && !retrying) {
            ui.set_big_picture_game_focus(0);
            ui.set_big_picture_game_panel(0);
            ui.window().set_fullscreen(true);
            self.refresh_game_page(false);
            // On macOS the game's full screen is its own Space, and closing it shows the desktop.
            slint::Timer::single_shot(std::time::Duration::from_millis(300), || {
                super::with_controller(|c| {
                    if let Some(ui) = c.ui().filter(|_| c.big_picture.get()) {
                        use slint::winit_030::WinitWindowAccessor;
                        ui.window().with_winit_window(
                            slint::winit_030::winit::window::Window::focus_window,
                        );
                    }
                });
            });
        }
        self.end_session();
        self.drop_unpacked_discs();
        self.pump_installs();
        self.save_players();
        let playing = self.playing.borrow_mut().take();
        self.show_update();
        if let Some(detail) = playing
            .as_ref()
            .filter(|d| self.current_game().map(|g| g.id) == Some(d.id))
        {
            self.show_save_slots(detail);
            self.load_play_stats(detail.id);
        }
        if identity.is_some() {
            self.send_pending_unlocks();
            self.refresh_romm_achievements();
        }
        if let Some(detail) = playing {
            let id = detail.id;
            self.after_play(detail, core, identity, hardcore);
            if let Some(notice) = unseen_notice {
                self.game_status(id, notice);
            }
        }
        self.retry_after_close();
    }

    pub(super) fn delete_game(&self) {
        let Some(detail) = self.current_game() else {
            return;
        };
        if self.running.borrow().is_some() || self.preparing.get() {
            return self.game_status(detail.id, tr!("Close the running game first."));
        }
        // RomM's own files are never RomP's to delete, whatever asked for it.
        if self.plays_from_library(&detail) {
            return;
        }
        if let Some(dir) = download_dir(&detail) {
            let _ = std::fs::remove_dir_all(dir);
        }
        let _ = std::fs::remove_dir_all(super::patches::cache_dir(&self.server(), detail.id));
        let _ = std::fs::remove_dir_all(paths::unpacked_dir().join(detail.id.to_string()));
        crate::azahar_saves::remove_installed_for_game(&paths::game_save_dir(
            &paths::data_dir(),
            &self.server(),
            detail.id,
        ));
        self.shared
            .store
            .lock()
            .unwrap()
            .set_local_path(detail.id, None);
        self.game_status(detail.id, String::new());
        self.refresh_game_page(true);
        self.look_in_library();
    }
}

fn save_look(
    store: &std::sync::Mutex<crate::store::Store>,
    platform: &str,
    choice: &crate::looks::Choice,
) {
    let json = serde_json::to_string(choice).expect("look serializes");
    store
        .lock()
        .unwrap()
        .set(&crate::looks::store_key(platform), &json);
}

/// Says on the game page that a standalone emulator is being installed or updated.
fn fetching_status(id: i64, name: &'static str, fetching: crate::external::Fetch) {
    on_ui(move |c| {
        let text = match fetching {
            crate::external::Fetch::Installing => tr!("Installing {name}…", name),
            crate::external::Fetch::Updating => tr!("Updating {name}…", name),
        };
        c.game_status(id, text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_game_in_romps_own_folder_has_a_download_to_delete() {
        let (romp, romm) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let put = |root: &Path, rel: &str| {
            let file = root.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"game").unwrap();
            file.to_string_lossy().into_owned()
        };
        let own = put(romp.path(), "server-1/snes/7/Game.sfc");
        assert_eq!(
            download_dir_in(romp.path(), &own, 7),
            Some(romp.path().canonicalize().unwrap().join("server-1/snes/7"))
        );
        let romms = put(romm.path(), "roms/snes/7/Game.sfc");
        assert_eq!(download_dir_in(romp.path(), &romms, 7), None);
        assert!(romm.path().join("roms/snes/7/Game.sfc").exists());
    }
}
