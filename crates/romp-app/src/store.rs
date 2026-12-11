mod collections;

pub use collections::{CollectionItem, CollectionKind, CollectionRecord};

use crate::romm::types::{Platform, PlayStatus, Progress, Rom, RomMetadata, ServerFile};
use crate::versions;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformItem {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub count: i64,
    /// RomM's short name for the console and the others it goes by.
    pub aliases: Vec<String>,
    pub release_year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameItem {
    pub id: i64,
    pub title: String,
    pub platform: String,
    pub platform_slug: String,
    pub cover: Option<String>,
    pub downloaded: bool,
    pub favorite: bool,
    /// How many ROMs are versions of this game, itself included.
    pub versions: i64,
    /// Where the game is on this computer: RomP's download, or RomM's own library folder.
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: i64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaySession {
    pub id: i64,
    pub rom_id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameDetail {
    pub id: i64,
    pub title: String,
    pub platform_id: i64,
    pub platform_slug: String,
    pub platform: String,
    pub platform_category: Option<String>,
    pub summary: Option<String>,
    pub size_bytes: i64,
    pub cover_small: Option<String>,
    pub cover_large: Option<String>,
    pub local_path: Option<String>,
    pub meta: RomMetadata,
    pub screenshots: Vec<String>,
    /// The file name, when the game has other versions to tell it from.
    pub version_file: Option<String>,
    pub server_file: ServerFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateRecord {
    pub local_md5: String,
    pub remote_id: Option<i64>,
    pub remote_updated_at: Option<String>,
}

/// The in-game save as it was when it last matched RomM's, and when that was, in Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InGameSaveRecord {
    pub md5: String,
    pub synced_at: i64,
}

/// What this device holds of a game's RomM channel, so the next sync can tell which side moved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChannelRecord {
    pub channel_id: String,
    pub held_snapshot_id: Option<i64>,
    pub held_save_hash: Option<String>,
    pub local_save_hash: Option<String>,
    /// core, then slot, to content hash.
    pub states: BTreeMap<String, BTreeMap<String, String>>,
    pub adopted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Platform(i64),
    Collection(String),
    Recent,
    ForYou,
    NowPlaying,
    Backlog,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Name,
    Added,
    LastPlayed,
}

impl SortOrder {
    const ALL: [Self; 3] = [Self::Name, Self::Added, Self::LastPlayed];

    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    pub fn index(self) -> i32 {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as i32
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFilter {
    pub scope: Scope,
    pub search: String,
    pub downloaded_only: bool,
    pub min_players: i32,
    pub sort: SortOrder,
}

pub struct Store {
    conn: Connection,
}

/// Whether any version of `g`'s game is downloaded, for counts under "downloaded only".
/// How many entries each group puts in the game list: every RomM pick, or one row when it has
/// none; under "downloaded only" (`?1`), one when any version is downloaded.
const SHOWN: &str = "shown AS (
   SELECT card,
          CASE WHEN ?1 THEN MAX(local_path IS NOT NULL) ELSE MAX(SUM(picked), 1) END AS entries
   FROM games GROUP BY card)";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS platforms (id INTEGER PRIMARY KEY, slug TEXT NOT NULL, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS games (
    id INTEGER PRIMARY KEY,
    platform_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    summary TEXT,
    updated_at TEXT NOT NULL,
    cover_small TEXT,
    cover_large TEXT,
    size_bytes INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS games_platform ON games(platform_id);
";

fn write_play_status(conn: &Connection, id: i64, status: PlayStatus) {
    conn.execute(
        "UPDATE games SET now_playing = ?2, backlogged = ?3, progress = ?4 WHERE id = ?1",
        params![
            id,
            status.now_playing,
            status.backlogged,
            status.progress.map(Progress::as_str)
        ],
    )
    .expect("write play status");
}

/// The ROMs RomM lists as versions of the ROM `id` names, which RomP has. RomM works them out
/// live, but a ROM's `updated_at` doesn't move when another ROM becomes or stops being its
/// version, so of the two lists that could name the pair, the more recently updated one decides.
fn versions_of(id: &str) -> String {
    format!(
        "SELECT s.sibling_id FROM siblings s JOIN games o ON o.id = s.sibling_id
           WHERE s.rom_id = {id} AND o.updated_at <= (SELECT updated_at FROM games WHERE id = {id})
         UNION
         SELECT s.rom_id FROM siblings s JOIN games o ON o.id = s.rom_id
           WHERE s.sibling_id = {id} AND o.updated_at >= (SELECT updated_at FROM games WHERE id = {id})"
    )
}

fn json_column<T: serde::de::DeserializeOwned + Default>(text: Option<String>) -> T {
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

fn library_folder_key(server: &str) -> String {
    format!("library_folder:{}", crate::paths::server_key(server))
}

/// RomM reports counts as numbers or ranges, and may leave a count unknown.
fn player_capacity(count: &str) -> Option<u32> {
    let count = count.trim().trim_end_matches('+');
    let upper = count.rsplit(['-', '–']).next()?;
    upper.trim().parse().ok()
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.create_scalar_function(
            "player_capacity",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| {
                Ok(ctx
                    .get::<Option<String>>(0)?
                    .as_deref()
                    .and_then(player_capacity))
            },
        )?;
        conn.execute_batch(SCHEMA)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(
                "BEGIN; ALTER TABLE games ADD COLUMN local_path TEXT; PRAGMA user_version = 1; COMMIT;",
            )?;
        }
        if version < 2 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS state_sync (rom_id INTEGER NOT NULL, file TEXT NOT NULL,
                   local_md5 TEXT NOT NULL, remote_id INTEGER, remote_updated_at TEXT,
                   PRIMARY KEY (rom_id, file));
                 CREATE TABLE IF NOT EXISTS pending_saves (rom_id INTEGER PRIMARY KEY);
                 PRAGMA user_version = 2;
                 COMMIT;",
            )?;
        }
        if version < 3 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN meta TEXT;
                 ALTER TABLE games ADD COLUMN screenshots TEXT;
                 ALTER TABLE platforms ADD COLUMN category TEXT;
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?;
        }
        if version < 4 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS collections (key TEXT PRIMARY KEY, kind INTEGER NOT NULL,
                   remote_id TEXT NOT NULL, name TEXT NOT NULL, owner TEXT, position INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS collection_roms (key TEXT NOT NULL, rom_id INTEGER NOT NULL,
                   PRIMARY KEY (key, rom_id));
                 CREATE INDEX IF NOT EXISTS collection_roms_rom ON collection_roms(rom_id);
                 PRAGMA user_version = 4;
                 COMMIT;",
            )?;
        }
        if version < 5 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN added_at INTEGER;
                 ALTER TABLE games ADD COLUMN last_played INTEGER;
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 PRAGMA user_version = 5;
                 COMMIT;",
            )?;
        }
        if version < 6 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS play_sessions (id INTEGER PRIMARY KEY AUTOINCREMENT,
                   rom_id INTEGER NOT NULL, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL);
                 PRAGMA user_version = 6;
                 COMMIT;",
            )?;
        }
        if version < 7 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS recommendations (rom_id INTEGER PRIMARY KEY,
                   rank INTEGER NOT NULL, reason TEXT NOT NULL);
                 PRAGMA user_version = 7;
                 COMMIT;",
            )?;
        }
        if version < 8 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS pending_screenshots (path TEXT PRIMARY KEY,
                   rom_id INTEGER NOT NULL);
                 PRAGMA user_version = 8;
                 COMMIT;",
            )?;
        }
        if version < 9 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS pending_unlocks (username TEXT NOT NULL,
                   achievement_id INTEGER NOT NULL, hardcore INTEGER NOT NULL, hash TEXT NOT NULL,
                   unlocked_at INTEGER NOT NULL, PRIMARY KEY (username, achievement_id, hardcore));
                 PRAGMA user_version = 9;
                 COMMIT;",
            )?;
        }
        if version < 10 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS in_game_save_sync (rom_id INTEGER PRIMARY KEY,
                   md5 TEXT NOT NULL, synced_at INTEGER NOT NULL);
                 PRAGMA user_version = 10;
                 COMMIT;",
            )?;
        }
        if version < 11 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE platforms ADD COLUMN aliases TEXT;
                 PRAGMA user_version = 11;
                 COMMIT;",
            )?;
        }
        if version < 12 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN now_playing INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE games ADD COLUMN backlogged INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE games ADD COLUMN progress TEXT;
                 PRAGMA user_version = 12;
                 COMMIT;",
            )?;
        }
        if version < 13 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN group_id INTEGER;
                 ALTER TABLE games ADD COLUMN fs_name TEXT;
                 ALTER TABLE games ADD COLUMN picked INTEGER NOT NULL DEFAULT 0;
                 UPDATE games SET group_id = id;
                 CREATE INDEX games_group ON games(group_id);
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 PRAGMA user_version = 13;
                 COMMIT;",
            )?;
        }
        if version < 14 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS siblings (rom_id INTEGER NOT NULL, sibling_id INTEGER NOT NULL,
                                        PRIMARY KEY (rom_id, sibling_id));
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 PRAGMA user_version = 14;
                 COMMIT;",
            )?;
        }
        if version < 15 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN card TEXT;
                 UPDATE games SET card = 'romm-' || platform_id || '-' || id;
                 CREATE INDEX games_card ON games(card);
                 CREATE INDEX IF NOT EXISTS siblings_reverse ON siblings(sibling_id);
                 DROP INDEX games_group;
                 ALTER TABLE games DROP COLUMN group_id;
                 DELETE FROM kv WHERE key IN ('last_sync_at', 'versions_repaired');
                 PRAGMA user_version = 15;
                 COMMIT;",
            )?;
        }
        if version < 16 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE in_game_save_sync_new (rom_id INTEGER NOT NULL,
                   variant TEXT NOT NULL DEFAULT '', md5 TEXT NOT NULL, synced_at INTEGER NOT NULL,
                   PRIMARY KEY (rom_id, variant));
                 INSERT INTO in_game_save_sync_new (rom_id, md5, synced_at)
                   SELECT rom_id, md5, synced_at FROM in_game_save_sync;
                 DROP TABLE in_game_save_sync;
                 ALTER TABLE in_game_save_sync_new RENAME TO in_game_save_sync;
                 PRAGMA user_version = 16;
                 COMMIT;",
            )?;
        }
        if version < 17 {
            // Looked up while games with files in sub-folders were wrongly found to have none.
            conn.execute_batch(
                "BEGIN;
                 DELETE FROM kv WHERE key LIKE 'file_choices:%';
                 PRAGMA user_version = 17;
                 COMMIT;",
            )?;
        }
        if version < 18 {
            // Looked up while a game's playlists were left out and their discs offered one by one.
            conn.execute_batch(
                "BEGIN;
                 DELETE FROM kv WHERE key LIKE 'file_choices:%';
                 PRAGMA user_version = 18;
                 COMMIT;",
            )?;
        }
        if version < 19 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS channel_sync (rom_id INTEGER NOT NULL,
                   variant TEXT NOT NULL DEFAULT '', emulator TEXT NOT NULL,
                   channel_id TEXT NOT NULL, held_snapshot_id INTEGER, held_save_hash TEXT,
                   local_save_hash TEXT, states TEXT NOT NULL DEFAULT '{}',
                   adopted INTEGER NOT NULL DEFAULT 0,
                   PRIMARY KEY (rom_id, variant, emulator));
                 PRAGMA user_version = 19;
                 COMMIT;",
            )?;
        }
        if version < 20 {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE platforms ADD COLUMN release_year INTEGER;
                 PRAGMA user_version = 20;
                 COMMIT;",
            )?;
        }
        if version < 21 {
            // Every game is asked for again, to learn which ones the server has no file for.
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE games ADD COLUMN server_file INTEGER NOT NULL DEFAULT 0;
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 PRAGMA user_version = 21;
                 COMMIT;",
            )?;
        }
        Ok(Self { conn })
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .ok()
    }

    pub fn set(&self, key: &str, value: &str) {
        self.conn
            .execute(
                "INSERT INTO kv (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .expect("write kv");
    }

    pub fn remove(&self, key: &str) {
        self.conn
            .execute("DELETE FROM kv WHERE key = ?1", [key])
            .expect("delete kv");
    }

    /// The files a multi-file game can start with, the one RomP starts by itself first; empty
    /// when it has no choice.
    pub fn file_choices(&self, id: i64) -> Vec<String> {
        json_column(self.get(&format!("file_choices:{id}")))
    }

    /// Whether the files a game can start with were ever looked up.
    pub fn knows_file_choices(&self, id: i64) -> bool {
        self.get(&format!("file_choices:{id}")).is_some()
    }

    pub fn set_file_choices(&self, id: i64, files: &[String]) {
        let files = if files.len() < 2 { &[] } else { files };
        self.set(
            &format!("file_choices:{id}"),
            &serde_json::to_string(files).expect("file list"),
        );
    }

    /// The file the player chose to start a game with, when it isn't the one RomP would.
    pub fn chosen_file(&self, id: i64) -> Option<String> {
        let chosen = self.get(&format!("chosen_file:{id}"))?;
        let choices = self.file_choices(id);
        choices[1.min(choices.len())..]
            .contains(&chosen)
            .then_some(chosen)
    }

    pub fn choose_file(&self, id: i64, file: &str) {
        let key = format!("chosen_file:{id}");
        if self.file_choices(id).first().is_some_and(|f| f == file) {
            self.remove(&key);
        } else {
            self.set(&key, file);
        }
    }

    pub fn replace_platforms(&mut self, platforms: &[Platform]) {
        fn aliases_json(p: &Platform) -> String {
            let aliases: Vec<&String> = std::iter::once(&p.abbreviation)
                .filter(|a| !a.is_empty())
                .chain(&p.alternative_names)
                .collect();
            serde_json::to_string(&aliases).expect("aliases serialize")
        }
        let tx = self.conn.transaction().expect("tx");
        tx.execute("DELETE FROM platforms", [])
            .expect("clear platforms");
        for p in platforms {
            tx.execute(
                "INSERT INTO platforms (id, slug, name, category, aliases, release_year)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    p.id,
                    p.slug,
                    p.display_name,
                    p.category,
                    aliases_json(p),
                    p.first_release_year
                ],
            )
            .expect("insert platform");
        }
        tx.commit().expect("commit");
    }

    pub fn upsert_games(&mut self, roms: &[Rom]) {
        let tx = self.conn.transaction().expect("tx");
        for r in roms {
            let fs_name = (!r.sibling_roms.is_empty()).then_some(r.fs_name.as_str());
            tx.execute(
                "INSERT INTO games
                 (id, platform_id, title, summary, updated_at, cover_small, cover_large, size_bytes,
                  meta, screenshots, added_at, last_played, card, fs_name, server_file)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(id) DO UPDATE SET
                   platform_id = excluded.platform_id, title = excluded.title,
                   summary = excluded.summary, updated_at = excluded.updated_at,
                   cover_small = excluded.cover_small, cover_large = excluded.cover_large,
                   size_bytes = excluded.size_bytes, meta = excluded.meta,
                   screenshots = excluded.screenshots, added_at = excluded.added_at,
                   card = excluded.card, fs_name = excluded.fs_name,
                   server_file = excluded.server_file,
                   last_played = NULLIF(MAX(COALESCE(last_played, 0),
                                            COALESCE(excluded.last_played, 0)), 0)",
                params![
                    r.id,
                    r.platform_id,
                    r.title(),
                    r.summary,
                    r.updated_at,
                    non_empty(&r.path_cover_small),
                    non_empty(&r.path_cover_large),
                    r.fs_size_bytes,
                    r.metadatum
                        .as_ref()
                        .and_then(|m| serde_json::to_string(m).ok()),
                    serde_json::to_string(&r.merged_screenshots).ok(),
                    r.added_at(),
                    r.last_played(),
                    r.match_ids.card(r.platform_id, r.id),
                    fs_name,
                    r.server_file().code()
                ],
            )
            .expect("upsert game");
            tx.execute("DELETE FROM siblings WHERE rom_id = ?1", [r.id])
                .expect("clear siblings");
            for sibling in &r.sibling_roms {
                tx.execute(
                    "INSERT OR IGNORE INTO siblings (rom_id, sibling_id) VALUES (?1, ?2)",
                    [r.id, sibling.id],
                )
                .expect("add sibling");
            }
        }
        tx.commit().expect("commit");
    }

    pub fn set_picks(&mut self, ids: &[i64]) {
        let tx = self.conn.transaction().expect("tx");
        tx.execute(
            "CREATE TEMP TABLE IF NOT EXISTS keep (id INTEGER PRIMARY KEY)",
            [],
        )
        .expect("temp table");
        tx.execute("DELETE FROM keep", []).expect("clear keep");
        for id in ids {
            tx.execute("INSERT OR IGNORE INTO keep (id) VALUES (?1)", [id])
                .expect("keep id");
        }
        tx.execute("UPDATE games SET picked = id IN (SELECT id FROM keep)", [])
            .expect("set picks");
        tx.commit().expect("commit");
    }

    pub fn set_picked(&mut self, id: i64) {
        let tx = self.conn.transaction().expect("tx");
        tx.execute(
            "UPDATE games SET picked = (id = ?1)
             WHERE card = (SELECT card FROM games WHERE id = ?1)",
            [id],
        )
        .expect("set picked");
        tx.commit().expect("commit");
    }

    /// Puts `prev` back as the pick when `failed` still is, so a pick made since stays.
    pub fn undo_pick(&mut self, failed: i64, prev: i64) {
        if self.group_pick(failed) == Some(failed) {
            self.set_picked(prev);
        }
    }

    pub fn retain_games(&mut self, ids: &[i64]) -> usize {
        let tx = self.conn.transaction().expect("tx");
        tx.execute(
            "CREATE TEMP TABLE IF NOT EXISTS keep (id INTEGER PRIMARY KEY)",
            [],
        )
        .expect("temp table");
        tx.execute("DELETE FROM keep", []).expect("clear keep");
        for id in ids {
            tx.execute("INSERT OR IGNORE INTO keep (id) VALUES (?1)", [id])
                .expect("keep id");
        }
        let removed = tx
            .execute(
                "DELETE FROM games WHERE id NOT IN (SELECT id FROM keep) AND local_path IS NULL",
                [],
            )
            .expect("retain");
        tx.execute(
            "DELETE FROM siblings WHERE rom_id NOT IN (SELECT id FROM games)",
            [],
        )
        .expect("retain siblings");
        tx.commit().expect("commit");
        removed
    }

    pub fn platforms(&self, downloaded_only: bool) -> Vec<PlatformItem> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "WITH {SHOWN}
                 SELECT p.id, p.slug, p.name, SUM(s.entries), p.aliases, p.release_year
                 FROM platforms p
                 JOIN (SELECT DISTINCT platform_id, card FROM games) g ON g.platform_id = p.id
                 JOIN shown s ON s.card = g.card
                 GROUP BY p.id HAVING SUM(s.entries) > 0 ORDER BY p.name COLLATE NOCASE",
            ))
            .expect("prepare");
        stmt.query_map([downloaded_only], |r| {
            Ok(PlatformItem {
                id: r.get(0)?,
                slug: r.get(1)?,
                name: r.get(2)?,
                count: r.get(3)?,
                aliases: json_column(r.get(4)?),
                release_year: r.get(5)?,
            })
        })
        .expect("query")
        .filter_map(Result::ok)
        .collect()
    }

    pub fn games(&self, filter: &GameFilter) -> Vec<GameItem> {
        let pattern = format!(
            "%{}%",
            filter
                .search
                .trim()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let sort = if filter.scope == Scope::Recent {
            SortOrder::LastPlayed
        } else {
            filter.sort
        };
        let order = match sort {
            _ if filter.scope == Scope::ForYou => "g.group_rank",
            SortOrder::Name => "g.title COLLATE NOCASE, g.id",
            SortOrder::Added => {
                "g.group_added IS NULL, g.group_added DESC, g.title COLLATE NOCASE, g.id"
            }
            SortOrder::LastPlayed => {
                "g.group_played IS NULL, g.group_played DESC, g.title COLLATE NOCASE, g.id"
            }
        };
        let linked = versions_of("g.id");
        let mut stmt = self
            .conn
            .prepare(&format!(
                "WITH members AS (
                   SELECT DISTINCT g.card FROM games g
                     LEFT JOIN recommendations r ON r.rom_id = g.id
                   WHERE (?1 IS NULL OR g.platform_id = ?1)
                     AND (g.title LIKE ?2 ESCAPE '\\' OR g.fs_name LIKE ?2 ESCAPE '\\')
                     AND (?4 IS NULL OR g.id IN (SELECT rom_id FROM collection_roms WHERE key = ?4))
                     AND (?5 = 0 OR g.last_played IS NOT NULL)
                     AND (?6 = 0 OR r.rom_id IS NOT NULL)
                     AND (?7 = 0 OR g.now_playing = 1)
                     AND (?8 = 0 OR g.backlogged = 1)
                     AND (?9 = 0 OR player_capacity(json_extract(g.meta, '$.player_count')) >= ?9)
                 ),
                 favorites AS (
                   SELECT DISTINCT m.rom_id FROM collection_roms m
                     JOIN collections c ON c.key = m.key
                   WHERE c.kind = 0
                 ),
                 ranked AS (
                   SELECT g.*,
                          ROW_NUMBER() OVER (PARTITION BY g.card
                            ORDER BY (?3 AND g.local_path IS NULL), g.picked DESC,
                                     g.last_played IS NULL, g.last_played DESC, g.id) AS n,
                          MAX(g.last_played) OVER grp AS group_played,
                          MIN(g.added_at) OVER grp AS group_added,
                          MIN(r.rank) OVER grp AS group_rank,
                          MAX(f.rom_id IS NOT NULL) OVER grp AS group_favorite
                   FROM games g LEFT JOIN recommendations r ON r.rom_id = g.id
                     LEFT JOIN favorites f ON f.rom_id = g.id
                   WHERE g.card IN (SELECT card FROM members)
                   WINDOW grp AS (PARTITION BY g.card)
                 )
                 SELECT g.id, g.title, COALESCE(p.name, ''), g.cover_small, g.local_path IS NOT NULL,
                        g.group_favorite, COALESCE(p.slug, ''),
                        1 + (SELECT COUNT(*) FROM ({linked})), g.local_path
                 FROM ranked g LEFT JOIN platforms p ON p.id = g.platform_id
                 WHERE (g.n = 1 OR (?3 = 0 AND g.picked = 1))
                   AND (?3 = 0 OR g.local_path IS NOT NULL)
                 ORDER BY {order}",
            ))
            .expect("prepare");
        let (platform, collection) = match &filter.scope {
            Scope::All | Scope::Recent | Scope::ForYou | Scope::NowPlaying | Scope::Backlog => {
                (None, None)
            }
            Scope::Platform(id) => (Some(*id), None),
            Scope::Collection(key) => (None, Some(key.as_str())),
        };
        let recent = filter.scope == Scope::Recent;
        let for_you = filter.scope == Scope::ForYou;
        let now_playing = filter.scope == Scope::NowPlaying;
        let backlog = filter.scope == Scope::Backlog;
        stmt.query_map(
            params![
                platform,
                pattern,
                filter.downloaded_only,
                collection,
                recent,
                for_you,
                now_playing,
                backlog,
                filter.min_players
            ],
            |r| {
                Ok(GameItem {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    platform: r.get(2)?,
                    cover: r.get(3)?,
                    downloaded: r.get(4)?,
                    favorite: r.get(5)?,
                    platform_slug: r.get(6)?,
                    versions: r.get(7)?,
                    local_path: r.get(8)?,
                })
            },
        )
        .expect("query")
        .filter_map(Result::ok)
        .collect()
    }

    /// Every id in `id`'s group, `id` alone when it has no versions.
    pub fn group_members(&self, id: i64) -> Vec<i64> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT g.id FROM games g
                 WHERE g.card = (SELECT card FROM games WHERE id = ?1)",
            )
            .expect("prepare");
        let ids: Vec<i64> = stmt
            .query_map([id], |r| r.get(0))
            .expect("query")
            .filter_map(Result::ok)
            .collect();
        if ids.is_empty() {
            vec![id]
        } else {
            ids
        }
    }

    /// `id` and the versions RomM lists for it, the one its card shows first; empty when it has
    /// none.
    pub fn versions(&self, id: i64) -> Vec<Version> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT g.id, COALESCE(g.fs_name, g.title) FROM games g
                 WHERE g.id = ?1 OR g.id IN ({})",
                versions_of("?1")
            ))
            .expect("prepare");
        let rows: Vec<(i64, String)> = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("query")
            .filter_map(Result::ok)
            .collect();
        if rows.len() < 2 {
            return Vec::new();
        }
        let tags: Vec<String> = rows.iter().map(|(_, name)| versions::label(name)).collect();
        let pick = self.group_pick(id);
        let mut list: Vec<Version> = rows
            .iter()
            .zip(&tags)
            .map(|((id, name), label)| Version {
                id: *id,
                label: if tags.iter().filter(|t| *t == label).count() > 1 {
                    versions::stem(name).to_string()
                } else {
                    label.clone()
                },
            })
            .collect();
        list.sort_by_cached_key(|v| (Some(v.id) != pick, v.label.to_lowercase(), v.id));
        list
    }

    /// The version the library shows for `id`'s game, leaving "downloaded only" aside.
    pub fn group_pick(&self, id: i64) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT g.id FROM games g
                 WHERE g.card = (SELECT card FROM games WHERE id = ?1)
                 ORDER BY g.picked DESC, g.last_played IS NULL, g.last_played DESC, g.id
                 LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .ok()
    }

    /// The player's own copy of PICO-8, as they chose it.
    pub fn pico8_program(&self) -> Option<PathBuf> {
        self.get("pico8_program").map(PathBuf::from)
    }

    pub fn set_pico8_program(&self, program: Option<&Path>) {
        match program {
            Some(program) => self.set("pico8_program", &program.to_string_lossy()),
            None => self.remove("pico8_program"),
        }
    }

    /// Whether PICO-8 games are to start in the player's own PICO-8 rather than FAKE-08.
    pub fn plays_in_pico8(&self) -> bool {
        self.get("pico8_plays").is_some()
    }

    pub fn set_plays_in_pico8(&self, plays: bool) {
        if plays {
            self.set("pico8_plays", "1");
        } else {
            self.remove("pico8_plays");
        }
    }

    /// RomM's library folder on this computer, for one server: games found in it play from it.
    pub fn library_folder(&self, server: &str) -> Option<PathBuf> {
        self.get(&library_folder_key(server)).map(PathBuf::from)
    }

    /// Sets or clears RomM's library folder for a server. Games recorded as being in the folder
    /// it was before are no longer anywhere, until they're looked for again.
    pub fn set_library_folder(&self, server: &str, folder: Option<&Path>) {
        let key = library_folder_key(server);
        if let Some(old) = self.get(&key) {
            let inside = format!(
                "{}{}",
                old.trim_end_matches(['/', '\\']),
                std::path::MAIN_SEPARATOR
            );
            self.conn
                .execute(
                    "UPDATE games SET local_path = NULL
                     WHERE substr(local_path, 1, length(?1)) = ?1",
                    [&inside],
                )
                .expect("forget library paths");
        }
        match folder {
            Some(folder) => self.set(&key, &folder.to_string_lossy()),
            None => self.remove(&key),
        }
    }

    pub fn rebase_local_paths(&self, old: &str, new: &str) -> usize {
        self.conn
            .execute(
                "UPDATE games SET local_path = ?2 || substr(local_path, length(?1) + 1)
                 WHERE substr(local_path, 1, length(?1)) = ?1",
                params![old, new],
            )
            .expect("rebase local paths")
    }

    pub fn recent_count(&self, downloaded_only: bool) -> i64 {
        self.conn
            .query_row(
                &format!(
                    "WITH {SHOWN} SELECT COALESCE(SUM(entries), 0) FROM shown
                     WHERE card IN (SELECT card FROM games WHERE last_played IS NOT NULL)"
                ),
                [downloaded_only],
                |r| r.get(0),
            )
            .expect("count recent")
    }

    pub fn add_pending_screenshot(&self, rom_id: i64, path: &str) {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO pending_screenshots (path, rom_id) VALUES (?1, ?2)",
                params![path, rom_id],
            )
            .expect("add pending screenshot");
    }

    pub fn pending_screenshots(&self) -> Vec<(i64, String)> {
        let mut stmt = self
            .conn
            .prepare("SELECT rom_id, path FROM pending_screenshots ORDER BY rowid")
            .expect("prepare");
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("query")
            .filter_map(Result::ok)
            .collect()
    }

    pub fn remove_pending_screenshot(&self, path: &str) {
        self.conn
            .execute("DELETE FROM pending_screenshots WHERE path = ?1", [path])
            .expect("remove pending screenshot");
    }

    /// Keeps an unlock RetroAchievements has not recorded yet; the first time it was earned stays.
    pub fn add_pending_unlock(
        &self,
        username: &str,
        unlock: &romp_cheevos::Unlock,
        unlocked_at: i64,
    ) {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO pending_unlocks (username, achievement_id, hardcore, hash, unlocked_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    username,
                    unlock.achievement_id,
                    unlock.hardcore,
                    unlock.hash,
                    unlocked_at
                ],
            )
            .expect("add pending unlock");
    }

    pub fn pending_unlocks(&self, username: &str) -> Vec<(romp_cheevos::Unlock, i64)> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT achievement_id, hardcore, hash, unlocked_at FROM pending_unlocks
                 WHERE username = ?1 ORDER BY unlocked_at",
            )
            .expect("prepare");
        stmt.query_map([username], |r| {
            Ok((
                romp_cheevos::Unlock {
                    achievement_id: r.get(0)?,
                    hardcore: r.get(1)?,
                    hash: r.get(2)?,
                },
                r.get(3)?,
            ))
        })
        .expect("query")
        .filter_map(Result::ok)
        .collect()
    }

    pub fn remove_pending_unlock(&self, username: &str, unlock: &romp_cheevos::Unlock) {
        self.conn
            .execute(
                "DELETE FROM pending_unlocks WHERE username = ?1 AND achievement_id = ?2 AND hardcore = ?3",
                params![username, unlock.achievement_id, unlock.hardcore],
            )
            .expect("remove pending unlock");
    }

    pub fn replace_recommendations(&mut self, picks: &[(i64, String)]) {
        let tx = self.conn.transaction().expect("tx");
        tx.execute("DELETE FROM recommendations", [])
            .expect("clear recommendations");
        for (rank, (rom_id, reason)) in picks.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO recommendations (rom_id, rank, reason) VALUES (?1, ?2, ?3)",
                params![rom_id, rank as i64, reason],
            )
            .expect("add recommendation");
        }
        tx.commit().expect("commit");
    }

    pub fn recommended_count(&self, downloaded_only: bool) -> i64 {
        self.conn
            .query_row(
                &format!(
                    "WITH {SHOWN} SELECT COALESCE(SUM(entries), 0) FROM shown
                     WHERE card IN (SELECT g.card FROM recommendations r
                                          JOIN games g ON g.id = r.rom_id)"
                ),
                [downloaded_only],
                |r| r.get(0),
            )
            .expect("count recommendations")
    }

    pub fn reason(&self, rom_id: i64) -> Option<String> {
        self.conn
            .query_row(
                "SELECT reason FROM recommendations WHERE rom_id = ?1",
                [rom_id],
                |r| r.get(0),
            )
            .ok()
    }

    #[cfg(test)]
    pub fn last_played(&self, id: i64) -> Option<i64> {
        self.conn
            .query_row("SELECT last_played FROM games WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .ok()
            .flatten()
    }

    pub fn mark_played(&mut self, id: i64, when: i64) {
        self.merge_last_played(&[(id, when)]);
    }

    /// Takes RomM's statuses as the whole truth: games it didn't list have none.
    pub fn replace_play_statuses(&mut self, statuses: &[(i64, PlayStatus)]) {
        let tx = self.conn.transaction().expect("tx");
        tx.execute(
            "UPDATE games SET now_playing = 0, backlogged = 0, progress = NULL",
            [],
        )
        .expect("clear play statuses");
        for (id, status) in statuses {
            write_play_status(&tx, *id, *status);
        }
        tx.commit().expect("commit");
    }

    pub fn set_play_status(&self, id: i64, status: PlayStatus) {
        write_play_status(&self.conn, id, status);
    }

    pub fn play_status(&self, id: i64) -> PlayStatus {
        self.conn
            .query_row(
                "SELECT now_playing, backlogged, progress FROM games WHERE id = ?1",
                [id],
                |r| {
                    Ok(PlayStatus {
                        now_playing: r.get(0)?,
                        backlogged: r.get(1)?,
                        progress: r
                            .get::<_, Option<String>>(2)?
                            .as_deref()
                            .and_then(Progress::parse),
                    })
                },
            )
            .unwrap_or_default()
    }

    /// How many games are now playing and how many are in the backlog.
    pub fn status_counts(&self, downloaded_only: bool) -> (i64, i64) {
        self.conn
            .query_row(
                &format!(
                    "WITH {SHOWN}
                     SELECT COALESCE(SUM(CASE WHEN card IN (SELECT card FROM games
                                                WHERE now_playing = 1) THEN entries END), 0),
                            COALESCE(SUM(CASE WHEN card IN (SELECT card FROM games
                                                WHERE backlogged = 1) THEN entries END), 0)
                     FROM shown"
                ),
                [downloaded_only],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("count play statuses")
    }

    pub fn merge_last_played(&mut self, plays: &[(i64, i64)]) {
        let tx = self.conn.transaction().expect("tx");
        for (id, when) in plays {
            tx.execute(
                "UPDATE games SET last_played = MAX(COALESCE(last_played, 0), ?2) WHERE id = ?1",
                params![id, when],
            )
            .expect("mark played");
        }
        tx.commit().expect("commit");
    }

    pub fn game(&self, id: i64) -> Option<GameDetail> {
        let linked = versions_of("g.id");
        self.conn
            .query_row(
                &format!(
                "SELECT g.id, g.title, g.platform_id, COALESCE(p.slug, ''), COALESCE(p.name, ''),
                        g.summary, g.size_bytes, g.cover_small, g.cover_large, g.local_path,
                        p.category, g.meta, g.screenshots,
                        CASE WHEN EXISTS ({linked}) THEN g.fs_name END, g.server_file
                 FROM games g LEFT JOIN platforms p ON p.id = g.platform_id WHERE g.id = ?1"),
                [id],
                |r| {
                    Ok(GameDetail {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        platform_id: r.get(2)?,
                        platform_slug: r.get(3)?,
                        platform: r.get(4)?,
                        summary: r.get(5)?,
                        size_bytes: r.get(6)?,
                        cover_small: r.get(7)?,
                        cover_large: r.get(8)?,
                        local_path: r.get(9)?,
                        platform_category: r.get(10)?,
                        meta: json_column(r.get(11)?),
                        screenshots: json_column(r.get(12)?),
                        version_file: r.get(13)?,
                        server_file: ServerFile::from_code(r.get(14)?),
                    })
                },
            )
            .ok()
    }

    pub fn set_local_path(&mut self, id: i64, path: Option<&str>) {
        self.conn
            .execute(
                "UPDATE games SET local_path = ?2 WHERE id = ?1",
                params![id, path],
            )
            .expect("set local path");
    }

    pub fn state_record(&self, rom_id: i64, file: &str) -> Option<StateRecord> {
        self.conn
            .query_row(
                "SELECT local_md5, remote_id, remote_updated_at FROM state_sync
                 WHERE rom_id = ?1 AND file = ?2",
                params![rom_id, file],
                |r| {
                    Ok(StateRecord {
                        local_md5: r.get(0)?,
                        remote_id: r.get(1)?,
                        remote_updated_at: r.get(2)?,
                    })
                },
            )
            .ok()
    }

    pub fn set_state_record(&mut self, rom_id: i64, file: &str, record: &StateRecord) {
        self.conn
            .execute(
                "INSERT INTO state_sync (rom_id, file, local_md5, remote_id, remote_updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(rom_id, file) DO UPDATE SET local_md5 = excluded.local_md5,
                   remote_id = excluded.remote_id, remote_updated_at = excluded.remote_updated_at",
                params![
                    rom_id,
                    file,
                    record.local_md5,
                    record.remote_id,
                    record.remote_updated_at
                ],
            )
            .expect("write state record");
    }

    pub fn delete_state_record(&mut self, rom_id: i64, file: &str) {
        self.conn
            .execute(
                "DELETE FROM state_sync WHERE rom_id = ?1 AND file = ?2",
                params![rom_id, file],
            )
            .expect("delete state record");
    }

    /// The in-game save last synced for a game, or for one of its files (`variant`, "" for the
    /// game itself).
    pub fn in_game_save_record(&self, rom_id: i64, variant: &str) -> Option<InGameSaveRecord> {
        self.conn
            .query_row(
                "SELECT md5, synced_at FROM in_game_save_sync WHERE rom_id = ?1 AND variant = ?2",
                params![rom_id, variant],
                |r| {
                    Ok(InGameSaveRecord {
                        md5: r.get(0)?,
                        synced_at: r.get(1)?,
                    })
                },
            )
            .ok()
    }

    pub fn set_in_game_save_record(
        &mut self,
        rom_id: i64,
        variant: &str,
        md5: &str,
        synced_at: i64,
    ) {
        self.conn
            .execute(
                "INSERT INTO in_game_save_sync (rom_id, variant, md5, synced_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(rom_id, variant) DO UPDATE SET md5 = excluded.md5,
                   synced_at = excluded.synced_at",
                params![rom_id, variant, md5, synced_at],
            )
            .expect("write in-game save record");
    }

    pub fn channel_record(
        &self,
        rom_id: i64,
        variant: &str,
        emulator: &str,
    ) -> Option<ChannelRecord> {
        self.conn
            .query_row(
                "SELECT channel_id, held_snapshot_id, held_save_hash, local_save_hash, states, adopted
                 FROM channel_sync WHERE rom_id = ?1 AND variant = ?2 AND emulator = ?3",
                params![rom_id, variant, emulator],
                |r| {
                    let states: String = r.get(4)?;
                    Ok(ChannelRecord {
                        channel_id: r.get(0)?,
                        held_snapshot_id: r.get(1)?,
                        held_save_hash: r.get(2)?,
                        local_save_hash: r.get(3)?,
                        states: serde_json::from_str(&states).unwrap_or_default(),
                        adopted: r.get::<_, i64>(5)? != 0,
                    })
                },
            )
            .ok()
    }

    pub fn set_channel_record(
        &mut self,
        rom_id: i64,
        variant: &str,
        emulator: &str,
        record: &ChannelRecord,
    ) {
        let states = serde_json::to_string(&record.states).expect("encode channel states");
        self.conn
            .execute(
                "INSERT INTO channel_sync (rom_id, variant, emulator, channel_id, held_snapshot_id,
                   held_save_hash, local_save_hash, states, adopted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(rom_id, variant, emulator) DO UPDATE SET
                   channel_id = excluded.channel_id,
                   held_snapshot_id = excluded.held_snapshot_id,
                   held_save_hash = excluded.held_save_hash,
                   local_save_hash = excluded.local_save_hash,
                   states = excluded.states, adopted = excluded.adopted",
                params![
                    rom_id,
                    variant,
                    emulator,
                    record.channel_id,
                    record.held_snapshot_id,
                    record.held_save_hash,
                    record.local_save_hash,
                    states,
                    i64::from(record.adopted)
                ],
            )
            .expect("write channel record");
    }

    pub fn delete_channel_record(&mut self, rom_id: i64, variant: &str, emulator: &str) {
        self.conn
            .execute(
                "DELETE FROM channel_sync WHERE rom_id = ?1 AND variant = ?2 AND emulator = ?3",
                params![rom_id, variant, emulator],
            )
            .expect("delete channel record");
    }

    pub fn add_pending(&mut self, rom_id: i64) {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO pending_saves (rom_id) VALUES (?1)",
                [rom_id],
            )
            .expect("add pending");
    }

    pub fn remove_pending(&mut self, rom_id: i64) {
        self.conn
            .execute("DELETE FROM pending_saves WHERE rom_id = ?1", [rom_id])
            .expect("remove pending");
    }

    pub fn pending(&self) -> Vec<i64> {
        let mut stmt = self
            .conn
            .prepare("SELECT rom_id FROM pending_saves ORDER BY rom_id")
            .expect("prepare");
        stmt.query_map([], |r| r.get(0))
            .expect("query")
            .filter_map(Result::ok)
            .collect()
    }

    pub fn add_play_session(&self, rom_id: i64, start_ms: i64, end_ms: i64) {
        self.conn
            .execute(
                "INSERT INTO play_sessions (rom_id, start_ms, end_ms) VALUES (?1, ?2, ?3)",
                [rom_id, start_ms, end_ms],
            )
            .expect("add play session");
    }

    pub fn play_sessions(&self) -> Vec<PlaySession> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, rom_id, start_ms, end_ms FROM play_sessions ORDER BY id")
            .expect("prepare");
        stmt.query_map([], |r| {
            Ok(PlaySession {
                id: r.get(0)?,
                rom_id: r.get(1)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
            })
        })
        .expect("query")
        .filter_map(Result::ok)
        .collect()
    }

    pub fn remove_play_sessions(&mut self, ids: &[i64]) {
        let tx = self.conn.transaction().expect("tx");
        for id in ids {
            tx.execute("DELETE FROM play_sessions WHERE id = ?1", [id])
                .expect("remove play session");
        }
        tx.commit().expect("commit");
    }

    pub fn switch_server(&mut self, server: &str) {
        if self.get("server").as_deref() != Some(server) {
            self.clear_library();
            self.set("server", server);
        }
    }

    pub fn game_count(&self) -> usize {
        self.conn
            .query_row("SELECT COUNT(*) FROM games", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as usize
    }

    pub fn clear_library(&mut self) {
        self.conn
            .execute_batch(
                "DELETE FROM games; DELETE FROM platforms; DELETE FROM state_sync; DELETE FROM channel_sync; DELETE FROM pending_saves;
                 DELETE FROM play_sessions; DELETE FROM recommendations;
                 DELETE FROM pending_screenshots;
                 DELETE FROM collections; DELETE FROM collection_roms; DELETE FROM siblings;
                 DELETE FROM kv WHERE key = 'last_sync_at';
                 DELETE FROM kv WHERE key GLOB 'playthrough:*' OR key GLOB 'patch:*' OR key GLOB 'patches:*';
                 DELETE FROM kv WHERE key LIKE 'channel\\_file:%' ESCAPE '\\';",
            )
            .expect("clear library");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::types::rom;
    use crate::romm::types::{MatchIds, SiblingRom};

    fn platform(id: i64, name: &str) -> Platform {
        Platform {
            id,
            slug: name.to_lowercase(),
            display_name: name.into(),
            rom_count: 0,
            category: None,
            abbreviation: String::new(),
            alternative_names: Vec::new(),
            first_release_year: None,
        }
    }

    fn seeded() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[
            platform(1, "SNES"),
            platform(2, "Game Boy"),
            platform(3, "Empty"),
        ]);
        s.upsert_games(&[
            rom(10, 1, "zelda", "2026-01-01T00:00:00+00:00"),
            rom(11, 1, "Chrono Trigger", "2026-01-01T00:00:00+00:00"),
            rom(12, 2, "Tetris", "2026-01-01T00:00:00+00:00"),
        ]);
        s
    }

    fn ids(s: &Store, f: GameFilter) -> Vec<i64> {
        s.games(&f).into_iter().map(|g| g.id).collect()
    }

    #[test]
    fn a_chosen_file_is_kept_only_while_the_game_still_offers_it() {
        let s = Store::open_in_memory().unwrap();
        let files = [
            "Hyper.smc".to_string(),
            "Advent.smc".into(),
            "Original.zip".into(),
        ];
        s.set_file_choices(7, &files);
        assert_eq!(s.file_choices(7), files);
        assert_eq!(s.chosen_file(7), None);
        s.choose_file(7, "Advent.smc");
        assert_eq!(s.chosen_file(7).as_deref(), Some("Advent.smc"));
        s.choose_file(7, "Hyper.smc");
        assert_eq!(s.chosen_file(7), None);
        s.choose_file(7, "Original.zip");
        s.set_file_choices(7, &files[..2]);
        assert_eq!(s.chosen_file(7), None);
        assert!(!s.knows_file_choices(8));
        s.set_file_choices(7, &files[..1]);
        assert!(s.file_choices(7).is_empty());
        assert!(s.knows_file_choices(7));
    }

    #[test]
    fn changing_romms_library_folder_forgets_the_games_found_in_the_old_one() {
        let mut s = seeded();
        let sep = std::path::MAIN_SEPARATOR;
        let old = format!("{sep}mnt{sep}romm");
        s.set_library_folder("https://a.example", Some(Path::new(&old)));
        assert_eq!(
            s.library_folder("https://a.example"),
            Some(PathBuf::from(&old))
        );
        assert_eq!(s.library_folder("https://b.example"), None);
        s.set_local_path(10, Some(&format!("{old}{sep}roms{sep}snes{sep}Zelda.sfc")));
        s.set_local_path(11, Some(&format!("{old}-copy{sep}Chrono.sfc")));
        s.set_library_folder("https://a.example", None);
        assert_eq!(s.library_folder("https://a.example"), None);
        assert_eq!(s.game(10).unwrap().local_path, None);
        assert!(s.game(11).unwrap().local_path.is_some());
    }

    #[test]
    fn kv_round_trip() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.get("server"), None);
        s.set("server", "http://a/");
        s.set("server", "http://b/");
        assert_eq!(s.get("server").as_deref(), Some("http://b/"));
        s.remove("server");
        assert_eq!(s.get("server"), None);
    }

    #[test]
    fn games_sorted_case_insensitively_with_platform_names() {
        let titles: Vec<_> = seeded()
            .games(&GameFilter::default())
            .into_iter()
            .map(|g| (g.title, g.platform))
            .collect();
        assert_eq!(
            titles,
            [
                ("Chrono Trigger".to_string(), "SNES".to_string()),
                ("Tetris".to_string(), "Game Boy".to_string()),
                ("zelda".to_string(), "SNES".to_string())
            ]
        );
    }

    #[test]
    fn filter_by_platform_and_search() {
        let s = seeded();
        let f = |platform: Option<i64>, search: &str| GameFilter {
            scope: platform.map_or(Scope::All, Scope::Platform),
            search: search.into(),
            ..GameFilter::default()
        };
        assert_eq!(ids(&s, f(Some(1), "")), [11, 10]);
        assert_eq!(ids(&s, f(None, "TRI")), [11, 12]);
        assert_eq!(ids(&s, f(Some(2), "zel")), Vec::<i64>::new());
        assert_eq!(ids(&s, f(None, "50%_")), Vec::<i64>::new());
    }

    #[test]
    fn player_filter_uses_the_upper_count_and_skips_unknowns() {
        let mut store = Store::open_in_memory().unwrap();
        for (id, count) in [(1, Some("1")), (2, Some("1-2")), (3, Some("4")), (4, None)] {
            let mut game = rom(id, 1, &id.to_string(), "t");
            game.metadatum = Some(RomMetadata {
                player_count: count.map(str::to_owned),
                ..Default::default()
            });
            store.upsert_games(&[game]);
        }
        let filter = |min_players| GameFilter {
            min_players,
            ..Default::default()
        };
        assert_eq!(ids(&store, filter(0)), [1, 2, 3, 4]);
        assert_eq!(ids(&store, filter(2)), [2, 3]);
        assert_eq!(ids(&store, filter(4)), [3]);
    }

    fn played(id: i64, platform: i64, name: &str, added: &str, last: Option<&str>) -> Rom {
        let mut r = rom(id, platform, name, "t");
        r.created_at = Some(added.into());
        r.rom_user = Some(crate::romm::types::RomUser {
            last_played: last.map(String::from),
            ..Default::default()
        });
        r
    }

    fn sorted(s: &Store, scope: Scope, sort: SortOrder) -> Vec<i64> {
        ids(
            s,
            GameFilter {
                scope,
                sort,
                ..GameFilter::default()
            },
        )
    }

    #[test]
    fn sort_order_round_trips_through_its_index() {
        for sort in [SortOrder::Name, SortOrder::Added, SortOrder::LastPlayed] {
            assert_eq!(SortOrder::from_index(sort.index()), sort);
        }
        assert_eq!(SortOrder::from_index(7), SortOrder::Name);
        assert_eq!(SortOrder::from_index(-1), SortOrder::Name);
    }

    #[test]
    fn games_sort_by_name_date_added_or_last_played() {
        let mut s = Store::open_in_memory().unwrap();
        s.upsert_games(&[
            played(1, 1, "Banjo", "2026-03-01T00:00:00Z", None),
            played(
                2,
                1,
                "Aladdin",
                "2026-01-01T00:00:00Z",
                Some("2026-09-01T00:00:00Z"),
            ),
            played(
                3,
                1,
                "Castlevania",
                "2026-02-01T00:00:00Z",
                Some("2026-09-05T00:00:00Z"),
            ),
        ]);
        assert_eq!(sorted(&s, Scope::All, SortOrder::Name), [2, 1, 3]);
        assert_eq!(sorted(&s, Scope::All, SortOrder::Added), [1, 3, 2]);
        assert_eq!(sorted(&s, Scope::All, SortOrder::LastPlayed), [3, 2, 1]);
        assert_eq!(
            sorted(&s, Scope::Recent, SortOrder::Name),
            [3, 2],
            "recent is newest first"
        );
        assert_eq!(s.recent_count(false), 2);
        assert_eq!(s.recent_count(true), 0);
    }

    #[test]
    fn play_statuses_are_replaced_by_the_servers_and_list_their_games() {
        use crate::romm::types::{PlayStatus, Progress};
        let mut s = Store::open_in_memory().unwrap();
        s.upsert_games(&[
            rom(1, 1, "Aladdin", "t"),
            rom(2, 1, "Banjo", "t"),
            rom(3, 1, "Castlevania", "t"),
        ]);
        let playing = PlayStatus {
            now_playing: true,
            ..PlayStatus::default()
        };
        let finished_backlog = PlayStatus {
            backlogged: true,
            progress: Some(Progress::Finished),
            ..PlayStatus::default()
        };
        s.replace_play_statuses(&[(1, playing), (2, finished_backlog), (99, playing)]);
        assert_eq!(s.play_status(2), finished_backlog);
        assert_eq!(s.play_status(3), PlayStatus::default());
        assert_eq!(sorted(&s, Scope::NowPlaying, SortOrder::Name), [1]);
        assert_eq!(sorted(&s, Scope::Backlog, SortOrder::Name), [2]);
        assert_eq!(s.status_counts(false), (1, 1));
        assert_eq!(s.status_counts(true), (0, 0));

        s.replace_play_statuses(&[(3, finished_backlog)]);
        assert_eq!(s.play_status(1), PlayStatus::default());
        assert_eq!(sorted(&s, Scope::Backlog, SortOrder::Name), [3]);

        s.set_play_status(1, playing);
        assert_eq!(s.play_status(1), playing);
        assert_eq!(s.status_counts(false), (1, 1));
    }

    #[test]
    fn recommendations_keep_the_servers_order_and_reasons() {
        let mut s = Store::open_in_memory().unwrap();
        s.upsert_games(&[
            rom(1, 1, "Aladdin", "t"),
            rom(2, 1, "Banjo", "t"),
            rom(3, 1, "Castlevania", "t"),
        ]);
        assert_eq!(s.recommended_count(false), 0);
        s.replace_recommendations(&[
            (3, "Because you played Contra".into()),
            (1, "Because you played Bomberman".into()),
            (99, "Not in the library".into()),
        ]);
        assert_eq!(sorted(&s, Scope::ForYou, SortOrder::Name), [3, 1]);
        assert_eq!(s.recommended_count(false), 2);
        assert_eq!(s.recommended_count(true), 0);
        assert_eq!(s.reason(1).as_deref(), Some("Because you played Bomberman"));
        assert_eq!(s.reason(2), None);
        s.replace_recommendations(&[(2, "New".into())]);
        assert_eq!(sorted(&s, Scope::ForYou, SortOrder::Name), [2]);
        s.clear_library();
        assert_eq!(s.reason(2), None);
    }

    #[test]
    fn a_play_here_or_on_the_server_only_moves_last_played_forward() {
        let mut s = Store::open_in_memory().unwrap();
        s.upsert_games(&[played(
            1,
            1,
            "A",
            "2026-01-01T00:00:00Z",
            Some("2026-09-01T00:00:00Z"),
        )]);
        let later = crate::sync::parse_iso("2026-09-10T00:00:00Z").unwrap();
        s.mark_played(1, later);
        s.upsert_games(&[played(
            1,
            1,
            "A",
            "2026-01-01T00:00:00Z",
            Some("2026-09-01T00:00:00Z"),
        )]);
        assert_eq!(s.last_played(1), Some(later));
        s.merge_last_played(&[(1, later + 5)]);
        assert_eq!(s.last_played(1), Some(later + 5));
        s.merge_last_played(&[(1, later - 5)]);
        assert_eq!(s.last_played(1), Some(later + 5));
    }

    #[test]
    fn upsert_replaces_existing_rows() {
        let mut s = seeded();
        s.upsert_games(&[rom(12, 2, "Tetris DX", "2026-02-01T00:00:00+00:00")]);
        let g = s.games(&GameFilter {
            scope: Scope::Platform(2),
            ..GameFilter::default()
        });
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].title, "Tetris DX");
    }

    #[test]
    fn platforms_list_only_non_empty_with_counts() {
        assert_eq!(
            seeded().platforms(false),
            [
                PlatformItem {
                    id: 2,
                    slug: "game boy".into(),
                    name: "Game Boy".into(),
                    count: 1,
                    aliases: Vec::new(),
                    release_year: None,
                },
                PlatformItem {
                    id: 1,
                    slug: "snes".into(),
                    name: "SNES".into(),
                    count: 2,
                    aliases: Vec::new(),
                    release_year: None,
                }
            ]
        );
    }

    #[test]
    fn retain_removes_missing_games() {
        let mut s = seeded();
        assert_eq!(s.retain_games(&[10, 12]), 1);
        assert_eq!(ids(&s, GameFilter::default()), [12, 10]);
    }

    #[test]
    fn empty_cover_path_is_none() {
        let mut s = Store::open_in_memory().unwrap();
        let mut r = rom(1, 1, "A", "t");
        r.path_cover_small = Some(String::new());
        s.upsert_games(&[r]);
        assert_eq!(s.games(&GameFilter::default())[0].cover, None);
    }

    #[test]
    fn clear_library_drops_games_and_platforms_but_keeps_kv() {
        let mut s = seeded();
        s.set("device_id", "x");
        s.clear_library();
        assert!(s.games(&GameFilter::default()).is_empty());
        assert!(s.platforms(false).is_empty());
        assert_eq!(s.get("device_id").as_deref(), Some("x"));
    }

    #[test]
    fn reopening_a_file_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        Store::open(&path).unwrap().set("k", "v");
        assert_eq!(Store::open(&path).unwrap().get("k").as_deref(), Some("v"));
    }

    #[test]
    fn switching_server_clears_the_library_only_when_it_changes() {
        let mut s = seeded();
        s.set("last_sync_at", "t");
        s.switch_server("http://a/");
        assert_eq!(s.game_count(), 0);
        assert_eq!(s.get("server").as_deref(), Some("http://a/"));
        assert_eq!(s.get("last_sync_at"), None);
        s.upsert_games(&[rom(1, 1, "A", "x")]);
        s.set("last_sync_at", "t");
        s.switch_server("http://a/");
        assert_eq!(s.game_count(), 1);
        assert_eq!(s.get("last_sync_at").as_deref(), Some("t"));
    }

    #[test]
    fn downloaded_paths_follow_a_moved_data_folder() {
        let mut s = seeded();
        s.set_local_path(10, Some("/data/Cartridge/roms/10/Zelda.sfc"));
        s.set_local_path(11, Some("/elsewhere/Chrono.sfc"));
        s.set_local_path(12, Some("/data/Cartridge2/roms/12/Tetris.gb"));
        assert_eq!(s.rebase_local_paths("/data/Cartridge/", "/data/Romp/"), 1);
        let path = |id| s.game(id).unwrap().local_path.unwrap();
        assert_eq!(path(10), "/data/Romp/roms/10/Zelda.sfc");
        assert_eq!(path(11), "/elsewhere/Chrono.sfc");
        assert_eq!(path(12), "/data/Cartridge2/roms/12/Tetris.gb");
        assert_eq!(s.rebase_local_paths("/data/Cartridge/", "/data/Romp/"), 0);
    }

    #[test]
    fn upsert_keeps_local_path() {
        let mut s = seeded();
        s.set_local_path(12, Some("/roms/gb/12/Tetris.gb"));
        s.upsert_games(&[rom(12, 2, "Tetris DX", "2026-02-01T00:00:00+00:00")]);
        let g = s.game(12).unwrap();
        assert_eq!(g.title, "Tetris DX");
        assert_eq!(g.local_path.as_deref(), Some("/roms/gb/12/Tetris.gb"));
    }

    #[test]
    fn retain_keeps_downloaded_games() {
        let mut s = seeded();
        s.set_local_path(11, Some("/x"));
        assert_eq!(s.retain_games(&[10]), 1);
        assert_eq!(ids(&s, GameFilter::default()), [11, 10]);
    }

    #[test]
    fn downloaded_only_filter_and_flag() {
        let mut s = seeded();
        s.set_local_path(10, Some("/x"));
        let f = GameFilter {
            downloaded_only: true,
            ..GameFilter::default()
        };
        let games = s.games(&f);
        assert_eq!(games.len(), 1);
        assert!(games[0].downloaded);
        s.set_local_path(10, None);
        assert!(s.games(&f).is_empty());
    }

    #[test]
    fn game_detail_joins_platform() {
        let s = seeded();
        let g = s.game(12).unwrap();
        assert_eq!(
            (g.platform_slug.as_str(), g.platform.as_str(), g.size_bytes),
            ("game boy", "Game Boy", 1024)
        );
        assert!(s.game(999).is_none());
    }

    #[test]
    fn migrating_a_v0_database_adds_local_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE games (id INTEGER PRIMARY KEY, platform_id INTEGER NOT NULL, title TEXT NOT NULL,
                 summary TEXT, updated_at TEXT NOT NULL, cover_small TEXT, cover_large TEXT, size_bytes INTEGER NOT NULL);
                 INSERT INTO games VALUES (1, 1, 'A', NULL, 't', NULL, NULL, 5);",
            )
            .unwrap();
        let mut s = Store::open(&path).unwrap();
        s.set_local_path(1, Some("/x"));
        assert_eq!(s.game(1).unwrap().local_path.as_deref(), Some("/x"));
        drop(s);
        Store::open(&path).unwrap();
    }

    #[test]
    fn downloaded_only_platform_counts() {
        let mut s = seeded();
        s.set_local_path(10, Some("/x"));
        assert_eq!(
            s.platforms(true),
            [PlatformItem {
                id: 1,
                slug: "snes".into(),
                name: "SNES".into(),
                count: 1,
                aliases: Vec::new(),
                release_year: None,
            }]
        );
    }

    #[test]
    fn state_records_round_trip() {
        let mut s = seeded();
        assert_eq!(s.state_record(10, "slot-1"), None);
        let record = StateRecord {
            local_md5: "abc".into(),
            remote_id: Some(3),
            remote_updated_at: Some("t".into()),
        };
        s.set_state_record(10, "slot-1", &record);
        assert_eq!(s.state_record(10, "slot-1"), Some(record.clone()));
        let newer = StateRecord {
            local_md5: "def".into(),
            ..record
        };
        s.set_state_record(10, "slot-1", &newer);
        assert_eq!(s.state_record(10, "slot-1"), Some(newer));
    }

    #[test]
    fn play_sessions_wait_until_uploaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        {
            let s = Store::open(&path).unwrap();
            s.add_play_session(7, 1_000, 61_000);
            s.add_play_session(3, 5_000, 95_000);
        }
        let mut s = Store::open(&path).unwrap();
        let sessions = s.play_sessions();
        assert_eq!(
            sessions
                .iter()
                .map(|p| (p.rom_id, p.start_ms, p.end_ms))
                .collect::<Vec<_>>(),
            [(7, 1_000, 61_000), (3, 5_000, 95_000)]
        );
        s.remove_play_sessions(&[sessions[0].id]);
        assert_eq!(s.play_sessions().len(), 1);
        s.clear_library();
        assert!(s.play_sessions().is_empty());
    }

    #[test]
    fn screenshots_wait_to_upload() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_pending_screenshot(7, "/shots/b.png");
        s.add_pending_screenshot(3, "/shots/a.png");
        s.add_pending_screenshot(3, "/shots/a.png");
        assert_eq!(
            s.pending_screenshots(),
            [(7, "/shots/b.png".into()), (3, "/shots/a.png".into())]
        );
        s.remove_pending_screenshot("/shots/b.png");
        assert_eq!(s.pending_screenshots().len(), 1);
        s.clear_library();
        assert!(s.pending_screenshots().is_empty());
    }

    #[test]
    fn unlocks_wait_for_retroachievements_and_keep_their_first_time() {
        let mut s = Store::open_in_memory().unwrap();
        let unlock = |id| romp_cheevos::Unlock {
            achievement_id: id,
            hardcore: false,
            hash: "abc".into(),
        };
        s.add_pending_unlock("player", &unlock(7), 2_000);
        s.add_pending_unlock("player", &unlock(7), 9_000);
        s.add_pending_unlock("player", &unlock(3), 1_000);
        s.add_pending_unlock("someone", &unlock(5), 1_000);
        assert_eq!(
            s.pending_unlocks("player"),
            [(unlock(3), 1_000), (unlock(7), 2_000)]
        );
        s.remove_pending_unlock("player", &unlock(3));
        s.clear_library();
        assert_eq!(s.pending_unlocks("player"), [(unlock(7), 2_000)]);
    }

    #[test]
    fn the_last_synced_in_game_save_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        {
            let mut s = Store::open(&path).unwrap();
            assert_eq!(s.in_game_save_record(7, ""), None);
            s.set_in_game_save_record(7, "", "aaa", 100);
            s.set_in_game_save_record(7, "", "bbb", 200);
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(
            s.in_game_save_record(7, ""),
            Some(InGameSaveRecord {
                md5: "bbb".into(),
                synced_at: 200
            })
        );
        assert_eq!(s.in_game_save_record(8, ""), None);
    }

    #[test]
    fn pending_saves_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.add_pending(7);
            s.add_pending(7);
            s.add_pending(3);
        }
        let mut s = Store::open(&path).unwrap();
        assert_eq!(s.pending(), [3, 7]);
        s.remove_pending(3);
        assert_eq!(s.pending(), [7]);
        s.clear_library();
        assert!(s.pending().is_empty());
    }

    #[test]
    fn platforms_keep_romms_short_and_other_names() {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[Platform {
            abbreviation: "MD".into(),
            alternative_names: vec!["Mega Drive".into(), "Genesis".into()],
            ..platform(1, "Sega Genesis")
        }]);
        s.upsert_games(&[rom(5, 1, "Comix Zone", "t")]);
        assert_eq!(
            s.platforms(false)[0].aliases,
            ["MD", "Mega Drive", "Genesis"]
        );
    }

    #[test]
    fn platforms_carry_their_release_year() {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[
            Platform {
                first_release_year: Some(1990),
                ..platform(1, "SNES")
            },
            platform(2, "Game Boy"),
        ]);
        s.upsert_games(&[rom(5, 1, "Chrono Trigger", "t"), rom(6, 2, "Tetris", "t")]);
        let years: Vec<_> = s
            .platforms(false)
            .into_iter()
            .map(|p| (p.name, p.release_year))
            .collect();
        assert_eq!(
            years,
            [
                ("Game Boy".to_string(), None),
                ("SNES".to_string(), Some(1990))
            ]
        );
    }

    #[test]
    fn a_version_19_database_gains_platform_release_years() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v19.db");
        {
            let s = Store::open(&path).unwrap();
            s.conn
                .execute_batch(
                    "ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file; PRAGMA user_version = 19;",
                )
                .unwrap();
        }
        let mut s = Store::open(&path).unwrap();
        s.replace_platforms(&[Platform {
            first_release_year: Some(1990),
            ..platform(1, "SNES")
        }]);
        s.upsert_games(&[rom(5, 1, "Chrono Trigger", "t")]);
        assert_eq!(s.platforms(false)[0].release_year, Some(1990));
    }

    #[test]
    fn the_players_pico8_is_remembered_until_cleared() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.pico8_program(), None);
        s.set_pico8_program(Some(Path::new("/Applications/PICO-8.app")));
        assert_eq!(
            s.pico8_program(),
            Some(PathBuf::from("/Applications/PICO-8.app"))
        );
        s.set_pico8_program(None);
        assert_eq!(s.pico8_program(), None);
        assert!(!s.plays_in_pico8());
        s.set_plays_in_pico8(true);
        assert!(s.plays_in_pico8());
        s.set_plays_in_pico8(false);
        assert!(!s.plays_in_pico8());
    }

    #[test]
    fn a_game_says_whether_the_server_has_its_file() {
        let mut s = seeded();
        s.upsert_games(&[
            Rom {
                is_physical: true,
                ..rom(30, 1, "On the shelf", "t")
            },
            Rom {
                missing_from_fs: true,
                ..rom(31, 1, "Lost", "t")
            },
            rom(32, 1, "Here", "t"),
        ]);
        let file = |id| s.game(id).unwrap().server_file;
        assert_eq!(file(30), ServerFile::Physical);
        assert_eq!(file(31), ServerFile::Missing);
        assert_eq!(file(32), ServerFile::Present);
        s.upsert_games(&[rom(31, 1, "Lost", "t2")]);
        assert_eq!(s.game(31).unwrap().server_file, ServerFile::Present);
    }

    #[test]
    fn a_version_20_database_asks_for_every_game_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v20.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.replace_platforms(&[platform(1, "SNES")]);
            s.upsert_games(&[rom(5, 1, "Chrono Trigger", "t")]);
            s.set("last_sync_at", "2026-01-01T00:00:00+00:00");
            s.conn
                .execute_batch(
                    "ALTER TABLE games DROP COLUMN server_file; PRAGMA user_version = 20;",
                )
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get("last_sync_at"), None);
        assert_eq!(s.game(5).unwrap().server_file, ServerFile::Present);
    }

    #[test]
    fn game_detail_carries_metadata_screenshots_and_category() {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[Platform {
            category: Some("Console".into()),
            ..platform(1, "SNES")
        }]);
        let mut r = rom(5, 1, "Chrono Trigger", "t");
        r.metadatum = Some(RomMetadata {
            genres: vec!["Role-playing (RPG)".into()],
            player_count: Some("1".into()),
            first_release_date: Some(795_052_800_000),
            ..RomMetadata::default()
        });
        r.merged_screenshots = vec!["/a.jpg".into(), "/b.jpg".into()];
        s.upsert_games(&[r]);
        let g = s.game(5).unwrap();
        assert_eq!(g.platform_category.as_deref(), Some("Console"));
        assert_eq!(g.meta.genres, ["Role-playing (RPG)"]);
        assert_eq!(g.meta.first_release_date, Some(795_052_800_000));
        assert_eq!(g.screenshots, ["/a.jpg", "/b.jpg"]);
        s.upsert_games(&[rom(6, 1, "Plain", "t")]);
        let plain = s.game(6).unwrap();
        assert_eq!(plain.meta, RomMetadata::default());
        assert!(plain.screenshots.is_empty());
    }

    fn card_of(s: &Store, id: i64) -> String {
        s.conn
            .query_row("SELECT card FROM games WHERE id = ?1", [id], |r| r.get(0))
            .unwrap()
    }

    fn picked_ids(s: &Store) -> Vec<i64> {
        let mut stmt = s
            .conn
            .prepare("SELECT id FROM games WHERE picked = 1 ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn matched(id: i64, igdb: Option<i64>, siblings: &[i64]) -> Rom {
        Rom {
            sibling_roms: siblings.iter().map(|&id| SiblingRom { id }).collect(),
            match_ids: MatchIds {
                igdb_id: igdb,
                ..MatchIds::default()
            },
            ..rom(id, 1, "Game", "t")
        }
    }

    fn grouped() -> Store {
        let mut s = seeded();
        s.upsert_games(&[
            matched(19, Some(7), &[20, 21]),
            matched(20, Some(7), &[19, 21]),
            matched(21, Some(7), &[19, 20]),
        ]);
        s
    }

    #[test]
    fn v12_database_migrates_to_v13_and_forgets_the_sync_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v12.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.set("last_sync_at", "t");
            s.upsert_games(&[rom(5, 1, "A", "t")]);
            s.conn
                .execute_batch(
                    "DROP INDEX games_card; ALTER TABLE games DROP COLUMN card;
                     ALTER TABLE games DROP COLUMN fs_name; ALTER TABLE games DROP COLUMN picked;
                     ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     PRAGMA user_version = 12;",
                )
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get("last_sync_at"), None);
        assert_eq!(card_of(&s, 5), "romm-1-5");
    }

    #[test]
    fn v13_database_migrates_to_v14_and_forgets_the_sync_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v13.db");
        {
            let s = Store::open(&path).unwrap();
            s.set("last_sync_at", "t");
            s.conn
                .execute_batch(
                    "DROP TABLE siblings; DROP INDEX games_card; ALTER TABLE games DROP COLUMN card;
                     ALTER TABLE games ADD COLUMN group_id INTEGER;
                     CREATE INDEX games_group ON games(group_id);
                     ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     PRAGMA user_version = 13;",
                )
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get("last_sync_at"), None);
        assert!(s
            .conn
            .prepare("SELECT rom_id, sibling_id FROM siblings")
            .is_ok());
    }

    #[test]
    fn v14_database_migrates_to_v15_and_forgets_the_sync_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v14.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.set("last_sync_at", "t");
            s.set("versions_repaired", "1");
            s.upsert_games(&[rom(5, 1, "A", "t")]);
            s.conn
                .execute_batch(
                    "DROP INDEX games_card; ALTER TABLE games DROP COLUMN card;
                     ALTER TABLE games ADD COLUMN group_id INTEGER;
                     CREATE INDEX games_group ON games(group_id);
                     ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     PRAGMA user_version = 14;",
                )
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get("last_sync_at"), None);
        assert_eq!(s.get("versions_repaired"), None);
        assert_eq!(card_of(&s, 5), "romm-1-5");
    }

    #[test]
    fn v15_database_keeps_its_save_records_for_each_game_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v15.db");
        {
            let s = Store::open(&path).unwrap();
            s.conn
                .execute_batch(
                    "DROP TABLE in_game_save_sync;
                     CREATE TABLE in_game_save_sync (rom_id INTEGER PRIMARY KEY,
                       md5 TEXT NOT NULL, synced_at INTEGER NOT NULL);
                     INSERT INTO in_game_save_sync VALUES (5, 'abc', 100);
                     ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     PRAGMA user_version = 15;",
                )
                .unwrap();
        }
        let mut s = Store::open(&path).unwrap();
        assert_eq!(s.in_game_save_record(5, "").unwrap().md5, "abc");
        s.set_in_game_save_record(5, "Advent", "def", 200);
        assert_eq!(s.in_game_save_record(5, "").unwrap().md5, "abc");
        assert_eq!(s.in_game_save_record(5, "Advent").unwrap().md5, "def");
    }

    #[test]
    fn v16_database_looks_up_every_games_files_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v16.db");
        {
            let s = Store::open(&path).unwrap();
            s.set_file_choices(5, &[]);
            s.conn
                .execute_batch(
                    "ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file; PRAGMA user_version = 16;",
                )
                .unwrap();
        }
        assert!(!Store::open(&path).unwrap().knows_file_choices(5));
    }

    fn full_channel_record() -> ChannelRecord {
        let mut states = BTreeMap::new();
        states.insert(
            "snes9x".to_string(),
            BTreeMap::from([
                ("1".to_string(), "h1".to_string()),
                ("2".to_string(), "h2".to_string()),
            ]),
        );
        states.insert(
            "mgba".to_string(),
            BTreeMap::from([("1".to_string(), "h3".to_string())]),
        );
        ChannelRecord {
            channel_id: "chan-1".into(),
            held_snapshot_id: Some(42),
            held_save_hash: Some("sh".into()),
            local_save_hash: Some("lh".into()),
            states,
            adopted: true,
        }
    }

    #[test]
    fn a_channel_record_round_trips() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.channel_record(7, "", "retroarch"), None);
        let record = full_channel_record();
        s.set_channel_record(7, "", "retroarch", &record);
        assert_eq!(s.channel_record(7, "", "retroarch"), Some(record));
        let bare = ChannelRecord {
            channel_id: "c".into(),
            ..ChannelRecord::default()
        };
        s.set_channel_record(7, "", "retroarch", &bare);
        assert_eq!(s.channel_record(7, "", "retroarch"), Some(bare));
        s.delete_channel_record(7, "", "retroarch");
        assert_eq!(s.channel_record(7, "", "retroarch"), None);
    }

    #[test]
    fn clear_library_forgets_channel_files() {
        let mut s = Store::open_in_memory().unwrap();
        s.set("channel_file:7", r#"{"id":9,"name":null}"#);
        s.set("channelXfile:7", "kept");
        s.clear_library();
        assert_eq!(s.get("channel_file:7"), None);
        assert_eq!(s.get("channelXfile:7").as_deref(), Some("kept"));
    }

    #[test]
    fn channel_records_are_kept_apart_by_variant_and_emulator() {
        let mut s = Store::open_in_memory().unwrap();
        let a = ChannelRecord {
            channel_id: "a".into(),
            ..ChannelRecord::default()
        };
        let b = ChannelRecord {
            channel_id: "b".into(),
            ..ChannelRecord::default()
        };
        let c = ChannelRecord {
            channel_id: "c".into(),
            ..ChannelRecord::default()
        };
        s.set_channel_record(7, "", "retroarch", &a);
        s.set_channel_record(7, "Advent", "retroarch", &b);
        s.set_channel_record(7, "", "dolphin", &c);
        assert_eq!(s.channel_record(7, "", "retroarch"), Some(a));
        assert_eq!(s.channel_record(7, "Advent", "retroarch"), Some(b));
        assert_eq!(s.channel_record(7, "", "dolphin"), Some(c));
        s.delete_channel_record(7, "Advent", "retroarch");
        assert!(s.channel_record(7, "", "retroarch").is_some());
        assert_eq!(s.channel_record(7, "Advent", "retroarch"), None);
    }

    #[test]
    fn clear_library_forgets_channel_records() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_channel_record(7, "", "retroarch", &full_channel_record());
        s.clear_library();
        assert_eq!(s.channel_record(7, "", "retroarch"), None);
    }

    #[test]
    fn a_version_18_database_gains_channel_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v18.db");
        {
            let s = Store::open(&path).unwrap();
            s.conn
                .execute_batch(
                    "DROP TABLE channel_sync; ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     PRAGMA user_version = 18;",
                )
                .unwrap();
        }
        let mut s = Store::open(&path).unwrap();
        s.set_channel_record(5, "", "retroarch", &full_channel_record());
        assert_eq!(
            s.channel_record(5, "", "retroarch"),
            Some(full_channel_record())
        );
    }

    #[test]
    fn games_share_a_card_by_their_first_match() {
        let mut s = seeded();
        s.upsert_games(&[
            matched(20, Some(7), &[21]),
            matched(21, Some(7), &[20]),
            matched(22, None, &[20]),
        ]);
        assert_eq!(card_of(&s, 20), "igdb-1-7");
        assert_eq!(card_of(&s, 21), "igdb-1-7");
        assert_eq!(card_of(&s, 22), "romm-1-22");
        s.upsert_games(&[matched(22, Some(7), &[20])]);
        assert_eq!(card_of(&s, 22), "igdb-1-7");
    }

    #[test]
    fn set_picked_moves_the_pick_within_the_group() {
        let mut s = grouped();
        s.set_picks(&[21]);
        s.set_picked(20);
        assert_eq!(picked_ids(&s), [20]);
    }

    fn versioned(
        s: &mut Store,
        id: i64,
        platform: i64,
        title: &str,
        fs_name: &str,
        siblings: &[i64],
    ) {
        let igdb = (!siblings.is_empty()).then(|| siblings.iter().copied().chain([id]).min());
        s.upsert_games(&[Rom {
            fs_name: fs_name.into(),
            sibling_roms: siblings.iter().map(|&id| SiblingRom { id }).collect(),
            match_ids: MatchIds {
                igdb_id: igdb.flatten(),
                ..MatchIds::default()
            },
            ..rom(id, platform, title, "t")
        }]);
    }

    fn with_versions() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[platform(1, "PlayStation"), platform(2, "Game Boy")]);
        let ff = "Final Fantasy VII";
        versioned(
            &mut s,
            30,
            1,
            ff,
            "Final Fantasy VII (Japan).chd",
            &[31, 32],
        );
        versioned(&mut s, 31, 1, ff, "Final Fantasy VII (USA).chd", &[30, 32]);
        versioned(
            &mut s,
            32,
            1,
            ff,
            "Final Fantasy VII (Europe) (Demo).chd",
            &[30, 31],
        );
        versioned(&mut s, 40, 2, "Tetris", "g40.gb", &[]);
        s
    }

    fn item(s: &Store, f: GameFilter, id: i64) -> GameItem {
        s.games(&f).into_iter().find(|g| g.id == id).unwrap()
    }

    fn scoped(scope: Scope) -> GameFilter {
        GameFilter {
            scope,
            ..GameFilter::default()
        }
    }

    #[test]
    fn a_game_with_versions_shows_once_as_the_pick() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        assert_eq!(ids(&s, GameFilter::default()), [31, 40]);
        assert_eq!(item(&s, GameFilter::default(), 31).versions, 3);
        assert_eq!(item(&s, GameFilter::default(), 40).versions, 1);
    }

    #[test]
    fn a_group_without_a_pick_shows_once() {
        let mut s = with_versions();
        s.set_picks(&[40]);
        assert_eq!(ids(&s, GameFilter::default()), [30, 40]);
    }

    /// Zelda's three versions match on IGDB and RetroAchievements; a hack with a lower id matches
    /// on RetroAchievements alone, so RomM shows it as a card of its own.
    fn with_a_hack() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[platform(1, "NES")]);
        let zelda = |id, fs_name: &str, igdb, siblings: &[i64]| Rom {
            fs_name: fs_name.into(),
            sibling_roms: siblings.iter().map(|&id| SiblingRom { id }).collect(),
            match_ids: MatchIds {
                igdb_id: igdb,
                ra_id: Some(1),
                ..MatchIds::default()
            },
            ..rom(id, 1, "The Legend of Zelda", "t")
        };
        s.upsert_games(&[
            zelda(5, "Zelda Outlands.nes", None, &[10, 11, 12]),
            zelda(
                10,
                "Legend of Zelda, The (USA).nes",
                Some(1022),
                &[5, 11, 12],
            ),
            zelda(
                11,
                "Legend of Zelda, The (Europe).nes",
                Some(1022),
                &[5, 10, 12],
            ),
            zelda(
                12,
                "Legend of Zelda, The (USA) (Rev A).nes",
                Some(1022),
                &[5, 10, 11],
            ),
        ]);
        s.set_picks(&[5, 10]);
        s
    }

    #[test]
    fn a_hack_is_its_own_card_and_still_a_version_as_in_romm() {
        let s = with_a_hack();
        assert_eq!(ids(&s, GameFilter::default()), [5, 10]);
        assert_eq!(item(&s, GameFilter::default(), 10).versions, 4);
        assert_eq!(item(&s, GameFilter::default(), 5).versions, 4);
        let mut zelda: Vec<_> = s.versions(10).into_iter().map(|v| v.id).collect();
        assert_eq!(zelda.remove(0), 10);
        zelda.sort_unstable();
        assert_eq!(zelda, [5, 11, 12]);
        let counts: Vec<_> = s
            .platforms(false)
            .into_iter()
            .map(|p| (p.id, p.count))
            .collect();
        assert_eq!(counts, [(1, 2)]);
    }

    #[test]
    fn the_more_recently_updated_rom_decides_whether_two_are_versions() {
        let mut s = Store::open_in_memory().unwrap();
        let at = |id, updated: &str, siblings: &[i64]| Rom {
            sibling_roms: siblings.iter().map(|&id| SiblingRom { id }).collect(),
            ..rom(id, 1, "Game", updated)
        };
        s.upsert_games(&[at(1, "2026-01-01", &[2]), at(2, "2026-01-01", &[1])]);
        s.upsert_games(&[at(3, "2026-02-01", &[1])]);
        assert_eq!(item(&s, GameFilter::default(), 1).versions, 3);
        s.upsert_games(&[at(2, "2026-03-01", &[])]);
        assert_eq!(item(&s, GameFilter::default(), 1).versions, 2);
        assert!(s.game(2).unwrap().version_file.is_none());
    }

    #[test]
    fn lists_follow_the_card() {
        let mut s = with_a_hack();
        s.mark_played(12, 1_000);
        s.set_play_status(
            12,
            PlayStatus {
                backlogged: true,
                ..PlayStatus::default()
            },
        );
        s.replace_collections(&[CollectionRecord {
            key: "c:5".into(),
            kind: CollectionKind::Mine,
            remote_id: "5".into(),
            name: "Couch".into(),
            owner: None,
            rom_ids: vec![12],
        }]);
        s.replace_recommendations(&[(12, "Because".into())]);
        assert_eq!(ids(&s, scoped(Scope::Recent)), [10]);
        assert_eq!(s.recent_count(false), 1);
        assert_eq!(s.recommended_count(false), 1);
        assert_eq!(s.status_counts(false), (0, 1));
        assert_eq!(s.collection("c:5").unwrap().count, 1);
        s.set_local_path(11, Some("/roms/zelda-europe.nes"));
        let downloaded = GameFilter {
            downloaded_only: true,
            ..GameFilter::default()
        };
        assert_eq!(ids(&s, downloaded), [11]);
        assert_eq!(s.recent_count(true), 1);
        assert_eq!(s.platforms(true)[0].count, 1);
    }

    #[test]
    fn games_tied_by_one_wrong_match_stay_apart_when_their_first_matches_differ() {
        let mut s = Store::open_in_memory().unwrap();
        s.replace_platforms(&[platform(1, "Plus/4")]);
        for (id, title) in [(1, "Atomic Mission"), (2, "Jack Attack"), (3, "Logo")] {
            let siblings: Vec<i64> = [1, 2, 3].into_iter().filter(|&o| o != id).collect();
            s.upsert_games(&[Rom {
                fs_name: format!("{title} (USA).bin"),
                sibling_roms: siblings.iter().map(|&id| SiblingRom { id }).collect(),
                match_ids: MatchIds {
                    igdb_id: Some(id),
                    ra_id: Some(9),
                    ..MatchIds::default()
                },
                ..rom(id, 1, title, "t")
            }]);
        }
        s.set_picks(&[1, 2, 3]);
        assert_eq!(ids(&s, GameFilter::default()), [1, 2, 3]);
    }

    #[test]
    fn choosing_a_version_takes_its_siblings_along() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        s.set_picked(32);
        assert_eq!(ids(&s, GameFilter::default()), [32, 40]);
        assert_eq!(item(&s, GameFilter::default(), 32).versions, 3);
    }

    #[test]
    fn search_finds_a_game_by_another_versions_file_name() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        let search = |text: &str| GameFilter {
            search: text.into(),
            ..GameFilter::default()
        };
        assert_eq!(ids(&s, search("Demo")), [31]);
        assert_eq!(ids(&s, search("Japan")), [31]);
        assert_eq!(ids(&s, search("g40")), Vec::<i64>::new());
    }

    #[test]
    fn lists_show_the_game_when_any_version_belongs() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        s.set_play_status(
            30,
            PlayStatus {
                now_playing: true,
                ..PlayStatus::default()
            },
        );
        s.replace_collections(&[CollectionRecord {
            key: "c:5".into(),
            kind: CollectionKind::Mine,
            remote_id: "5".into(),
            name: "Couch".into(),
            owner: None,
            rom_ids: vec![32],
        }]);
        s.mark_played(30, 1_000);
        assert_eq!(ids(&s, scoped(Scope::NowPlaying)), [31]);
        assert_eq!(ids(&s, scoped(Scope::Collection("c:5".into()))), [31]);
        assert_eq!(ids(&s, scoped(Scope::Recent)), [31]);
        assert_eq!(s.status_counts(false), (1, 0));
        assert_eq!(s.recent_count(false), 1);
        assert_eq!(s.collection("c:5").unwrap().count, 1);
    }

    #[test]
    fn unfavoriting_clears_every_version() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        s.replace_collections(&[CollectionRecord {
            key: "c:1".into(),
            kind: CollectionKind::Favorites,
            remote_id: "1".into(),
            name: "Favorites".into(),
            owner: None,
            rom_ids: vec![30],
        }]);
        assert!(item(&s, GameFilter::default(), 31).favorite);
        for member in s.group_members(31) {
            s.set_member("c:1", member, false);
        }
        assert!(!item(&s, GameFilter::default(), 31).favorite);
    }

    #[test]
    fn sorting_by_last_played_uses_the_latest_version() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        let day = 86_400;
        let now = 100 * day;
        s.mark_played(30, now - day);
        s.mark_played(40, now - 7 * day);
        assert_eq!(sorted(&s, Scope::All, SortOrder::LastPlayed), [31, 40]);
    }

    #[test]
    fn downloaded_only_shows_a_downloaded_version() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        let downloaded = GameFilter {
            downloaded_only: true,
            ..GameFilter::default()
        };
        s.set_local_path(30, Some("/roms/ff7-japan.chd"));
        assert_eq!(ids(&s, downloaded.clone()), [30]);
        assert!(item(&s, downloaded.clone(), 30).downloaded);
        s.set_local_path(31, Some("/roms/ff7-usa.chd"));
        assert_eq!(ids(&s, downloaded), [31]);
        let counts: Vec<_> = s
            .platforms(true)
            .into_iter()
            .map(|p| (p.id, p.count))
            .collect();
        assert_eq!(counts, [(1, 1)]);
    }

    #[test]
    fn a_removed_version_leaves_the_group() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        s.retain_games(&[30, 31, 40]);
        assert_eq!(s.versions(31).len(), 2);
        assert_eq!(item(&s, GameFilter::default(), 31).versions, 2);
    }

    #[test]
    fn only_a_game_with_versions_names_its_file() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        assert_eq!(
            s.game(32).unwrap().version_file.as_deref(),
            Some("Final Fantasy VII (Europe) (Demo).chd")
        );
        assert_eq!(s.game(40).unwrap().version_file, None);
    }

    #[test]
    fn versions_list_the_pick_first_with_labels() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        let versions = s.versions(30);
        let ids: Vec<_> = versions.iter().map(|v| v.id).collect();
        let labels: Vec<_> = versions.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(ids, [31, 32, 30]);
        assert_eq!(labels, ["USA", "Europe, Demo", "Japan"]);
        assert!(s.versions(40).is_empty());
    }

    #[test]
    fn versions_with_the_same_tags_are_told_apart_by_file_name() {
        let mut s = Store::open_in_memory().unwrap();
        versioned(&mut s, 50, 1, "Doom", "Doom (USA).zip", &[51]);
        versioned(&mut s, 51, 1, "Doom", "Doom II (USA).zip", &[50]);
        s.set_picks(&[50]);
        let labels: Vec<_> = s.versions(50).into_iter().map(|v| v.label).collect();
        assert_eq!(labels, ["Doom (USA)", "Doom II (USA)"]);
    }

    #[test]
    fn set_picked_then_restoring_the_previous_pick_round_trips() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        let before = ids(&s, GameFilter::default());
        let prev = s.group_pick(30).unwrap();
        s.set_picked(32);
        assert_ne!(ids(&s, GameFilter::default()), before);
        s.set_picked(prev);
        assert_eq!(ids(&s, GameFilter::default()), before);
    }

    #[test]
    fn undoing_a_pick_leaves_a_newer_one_alone() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        s.set_picked(32);
        s.undo_pick(32, 31);
        assert_eq!(s.group_pick(30), Some(31));
        s.set_picked(32);
        s.set_picked(30);
        s.undo_pick(32, 31);
        assert_eq!(s.group_pick(30), Some(30));
    }

    #[test]
    fn group_pick_follows_the_pick() {
        let mut s = with_versions();
        s.set_picks(&[31, 40]);
        assert_eq!(s.group_pick(30), Some(31));
        assert_eq!(s.group_pick(40), Some(40));
        assert_eq!(s.group_pick(99), None);
    }

    #[test]
    fn v2_database_migrates_to_v3_and_forgets_the_sync_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.db");
        {
            let s = Store::open(&path).unwrap();
            s.set("last_sync_at", "t");
            s.conn
                .execute_batch(
                    "ALTER TABLE games DROP COLUMN meta; ALTER TABLE games DROP COLUMN screenshots;
                     ALTER TABLE games DROP COLUMN added_at; ALTER TABLE games DROP COLUMN last_played;
                     ALTER TABLE platforms DROP COLUMN category;
                     ALTER TABLE platforms DROP COLUMN aliases;
                     ALTER TABLE platforms DROP COLUMN release_year;
                     ALTER TABLE games DROP COLUMN server_file;
                     ALTER TABLE games DROP COLUMN now_playing; ALTER TABLE games DROP COLUMN backlogged;
                     ALTER TABLE games DROP COLUMN progress;
                     DROP INDEX games_card; ALTER TABLE games DROP COLUMN card;
                     ALTER TABLE games DROP COLUMN fs_name; ALTER TABLE games DROP COLUMN picked;
                     PRAGMA user_version = 2;",
                )
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get("last_sync_at"), None);
        s.set("last_sync_at", "u");
        drop(s);
        assert_eq!(
            Store::open(&path).unwrap().get("last_sync_at").as_deref(),
            Some("u")
        );
    }

    #[test]
    fn v1_database_migrates_to_v2() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v1.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE games (id INTEGER PRIMARY KEY, platform_id INTEGER NOT NULL, title TEXT NOT NULL,
                 summary TEXT, updated_at TEXT NOT NULL, cover_small TEXT, cover_large TEXT, size_bytes INTEGER NOT NULL,
                 local_path TEXT);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        let mut s = Store::open(&path).unwrap();
        s.add_pending(1);
        assert_eq!(s.pending(), [1]);
    }
}
