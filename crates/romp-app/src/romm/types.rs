use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct Heartbeat {
    #[serde(rename = "SYSTEM")]
    pub system: SystemInfo,
    #[serde(rename = "ROM_PATCHER", default)]
    pub rom_patcher: Option<RomPatcher>,
    /// From RomM 5.4: whether games can be sent to devices.
    #[serde(rename = "DEVICE_INSTALL", default)]
    pub device_install: Option<DeviceInstall>,
    /// From RomM 5.5, which converts saves between emulators.
    #[serde(rename = "SAVE_SYNC", default)]
    pub save_sync: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RomPatcher {
    #[serde(rename = "SUPPORTED_EXTENSIONS", default)]
    pub supported_extensions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DeviceInstall {
    #[serde(rename = "ENABLED", default)]
    pub enabled: bool,
}

/// A game sent to this device from RomM's "Install on device".
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InstallRequest {
    pub id: String,
    pub rom_id: i64,
    #[serde(default)]
    pub file_ids: Vec<i64>,
    pub status: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SystemInfo {
    #[serde(rename = "VERSION")]
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceAuth {
    pub device_code: String,
    pub user_code: String,
    pub verification_path_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    Pending,
    SlowDown,
    Denied,
    Expired,
    Approved { token: String, scopes: Vec<String> },
}

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    #[serde(default)]
    pub id: Option<i64>,
    pub username: String,
    pub current_device_id: Option<String>,
    #[serde(default)]
    pub avatar_path: Option<String>,
    #[serde(default)]
    pub ra_username: Option<String>,
    #[serde(default)]
    pub ra_progression: Option<RaProgression>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RaProgression {
    #[serde(default)]
    pub results: Vec<RaGameProgress>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RaGameProgress {
    pub rom_ra_id: Option<i64>,
    #[serde(default)]
    pub earned_achievements: Vec<RaEarned>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RaEarned {
    pub id: serde_json::Value,
}

impl RaEarned {
    pub fn achievement_id(&self) -> Option<u32> {
        match &self.id {
            serde_json::Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
            serde_json::Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
}

impl User {
    pub fn has_avatar(&self) -> bool {
        self.avatar_path
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
    }
}

/// One of the player's notifications in RomM 5.4's inbox. A known `kind` comes without a
/// title for the client to word it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RemoteNotification {
    pub id: i64,
    pub kind: String,
    pub level: String,
    pub title: Option<String>,
    pub body: Option<String>,
    pub read_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Platform {
    pub id: i64,
    pub slug: String,
    pub display_name: String,
    pub rom_count: i64,
    #[serde(default)]
    pub category: Option<String>,
    /// From RomM 5.4: a short name such as "MD", and others the console goes by.
    #[serde(default)]
    pub abbreviation: String,
    #[serde(default)]
    pub alternative_names: Vec<String>,
    /// From RomM 5.5.
    #[serde(default)]
    pub first_release_year: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RomMetadata {
    pub genres: Vec<String>,
    pub franchises: Vec<String>,
    pub companies: Vec<String>,
    pub publishers: Vec<String>,
    pub developers: Vec<String>,
    pub player_count: Option<String>,
    pub first_release_date: Option<i64>,
    pub average_rating: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum CollectionId {
    Number(i64),
    Text(String),
}

impl std::fmt::Display for CollectionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::Text(t) => f.write_str(t),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteCollection {
    pub id: CollectionId,
    pub name: String,
    #[serde(default)]
    pub rom_ids: Vec<i64>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub is_smart: bool,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub owner_username: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rom {
    pub id: i64,
    pub platform_id: i64,
    pub name: Option<String>,
    pub fs_name: String,
    pub summary: Option<String>,
    pub updated_at: String,
    pub path_cover_small: Option<String>,
    pub path_cover_large: Option<String>,
    pub fs_size_bytes: i64,
    #[serde(default)]
    pub metadatum: Option<RomMetadata>,
    #[serde(default)]
    pub merged_screenshots: Vec<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub rom_user: Option<RomUser>,
    #[serde(default)]
    pub sibling_roms: Vec<SiblingRom>,
    #[serde(default)]
    pub is_physical: bool,
    #[serde(default)]
    pub missing_from_fs: bool,
    #[serde(flatten)]
    pub match_ids: MatchIds,
}

/// Whether RomM holds a file for a game: one added as a physical copy never had one, and
/// one whose file left the server's disk stays listed until RomM is asked to clean up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerFile {
    #[default]
    Present,
    Physical,
    Missing,
}

impl ServerFile {
    pub fn code(self) -> i64 {
        match self {
            Self::Present => 0,
            Self::Physical => 1,
            Self::Missing => 2,
        }
    }

    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Physical,
            2 => Self::Missing,
            _ => Self::Present,
        }
    }
}

/// The ids metadata providers know a ROM's game by, which RomM groups versions with.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct MatchIds {
    #[serde(default)]
    pub igdb_id: Option<i64>,
    #[serde(default)]
    pub ss_id: Option<i64>,
    #[serde(default)]
    pub moby_id: Option<i64>,
    #[serde(default)]
    pub ra_id: Option<i64>,
    #[serde(default)]
    pub hasheous_id: Option<i64>,
    #[serde(default)]
    pub launchbox_id: Option<i64>,
    #[serde(default)]
    pub tgdb_id: Option<i64>,
    #[serde(default)]
    pub flashpoint_id: Option<String>,
    #[serde(default)]
    pub steam_id: Option<i64>,
}

impl MatchIds {
    /// The card RomM's grouped gallery puts the ROM on: the first id it has, in RomM's order, on
    /// its platform, or the ROM alone when it has none.
    pub fn card(&self, platform_id: i64, rom_id: i64) -> String {
        let numbers = [
            ("igdb", self.igdb_id),
            ("ss", self.ss_id),
            ("moby", self.moby_id),
            ("ra", self.ra_id),
            ("hasheous", self.hasheous_id),
            ("launchbox", self.launchbox_id),
            ("tgdb", self.tgdb_id),
        ];
        let first = numbers
            .into_iter()
            .find_map(|(source, id)| Some((source, id?.to_string())))
            .or_else(|| Some(("flashpoint", self.flashpoint_id.clone()?)))
            .or_else(|| Some(("steam", self.steam_id?.to_string())))
            .unwrap_or(("romm", rom_id.to_string()));
        format!("{}-{platform_id}-{}", first.0, first.1)
    }
}

/// Another version of the same game, as RomM lists it on a ROM.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SiblingRom {
    pub id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct RomUser {
    #[serde(default)]
    pub last_played: Option<String>,
    #[serde(default)]
    pub now_playing: bool,
    #[serde(default)]
    pub backlogged: bool,
    #[serde(default)]
    pub status: Option<String>,
}

/// How far the user got with a game, as RomM names it. At most one is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Incomplete,
    Finished,
    Completed100,
    Retired,
    NeverPlaying,
}

impl Progress {
    pub const ALL: [Self; 5] = [
        Self::Incomplete,
        Self::Finished,
        Self::Completed100,
        Self::Retired,
        Self::NeverPlaying,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incomplete => "incomplete",
            Self::Finished => "finished",
            Self::Completed100 => "completed_100",
            Self::Retired => "retired",
            Self::NeverPlaying => "never_playing",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// The user's own marks on a game in RomM: playing it now, saving it for later, and how far they got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayStatus {
    pub now_playing: bool,
    pub backlogged: bool,
    pub progress: Option<Progress>,
}

impl Rom {
    pub fn server_file(&self) -> ServerFile {
        if self.is_physical {
            ServerFile::Physical
        } else if self.missing_from_fs {
            ServerFile::Missing
        } else {
            ServerFile::Present
        }
    }

    pub fn added_at(&self) -> Option<i64> {
        crate::sync::parse_iso(self.created_at.as_deref()?)
    }

    pub fn last_played(&self) -> Option<i64> {
        crate::sync::parse_iso(self.rom_user.as_ref()?.last_played.as_deref()?)
    }

    pub fn play_status(&self) -> PlayStatus {
        self.rom_user
            .as_ref()
            .map_or_else(PlayStatus::default, |u| PlayStatus {
                now_playing: u.now_playing,
                backlogged: u.backlogged,
                progress: u.status.as_deref().and_then(Progress::parse),
            })
    }

    pub fn title(&self) -> &str {
        match self.name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name,
            _ => self
                .fs_name
                .rsplit_once('.')
                .map_or(self.fs_name.as_str(), |(stem, _)| stem),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RomPage {
    pub items: Vec<Rom>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RomFile {
    pub id: i64,
    pub file_name: String,
    pub file_path: String,
    pub file_size_bytes: i64,
    pub sha1_hash: Option<String>,
    #[serde(default)]
    pub missing_from_fs: bool,
    /// What RomM filed the file as inside a game's folder: "hack", "manual", "patch"…
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RomDetail {
    pub id: i64,
    pub platform_slug: String,
    pub fs_name: String,
    pub fs_path: String,
    pub has_multiple_files: bool,
    pub files: Vec<RomFile>,
    #[serde(default)]
    pub ra_hash: Option<String>,
    #[serde(default)]
    pub ra_id: Option<i64>,
    #[serde(default)]
    pub merged_ra_metadata: Option<RaMetadata>,
    #[serde(default)]
    pub steam_metadata: Option<SteamMetadata>,
    /// The file RomM keys this game's channels to, which is not always the first.
    #[serde(default)]
    pub channel_file_id: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SteamMetadata {
    #[serde(default, deserialize_with = "steam_achievements")]
    pub achievements: Vec<SteamAchievement>,
}

// Older servers and manually supplied Steam metadata may store only a total here.
fn steam_achievements<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<SteamAchievement>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect(),
        _ => Vec::new(),
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct SteamAchievement {
    pub title: String,
    pub description: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    pub global_percent: Option<f64>,
    pub icon_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RaMetadata {
    #[serde(default)]
    pub achievements: Vec<RaAchievement>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RaAchievement {
    pub ra_id: Option<i64>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub points: Option<i64>,
    #[serde(default)]
    pub badge_url: Option<String>,
    #[serde(default)]
    pub badge_url_lock: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Firmware {
    pub id: i64,
    pub file_name: String,
    pub sha1_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteSave {
    pub id: i64,
    pub rom_id: i64,
    pub file_name: String,
    pub slot: Option<String>,
    pub updated_at: String,
    pub content_hash: Option<String>,
    #[serde(default)]
    pub emulator: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteState {
    pub id: i64,
    pub rom_id: i64,
    pub file_name: String,
    pub updated_at: String,
    /// The core that wrote it, as RomM's clients name cores (`snes9x`).
    #[serde(default)]
    pub emulator: Option<String>,
    #[serde(default)]
    pub screenshot: Option<RemoteScreenshot>,
    /// RomM 5.5's save-state channel; absent on older servers.
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    /// RomM 5.5's MD5 of the state's bytes; absent on older servers.
    pub content_hash: Option<String>,
    /// The device that put it on RomM 5.5; absent on older servers.
    #[serde(default)]
    pub origin_device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RemoteScreenshot {
    pub id: i64,
}

#[cfg(test)]
pub(crate) fn rom(id: i64, platform_id: i64, name: &str, updated_at: &str) -> Rom {
    Rom {
        id,
        platform_id,
        name: Some(name.into()),
        fs_name: format!("{name}.bin"),
        summary: None,
        updated_at: updated_at.into(),
        path_cover_small: Some(format!(
            "/assets/romm/resources/roms/{platform_id}/{id}/cover/small.png"
        )),
        path_cover_large: None,
        fs_size_bytes: 1024,
        metadatum: None,
        merged_screenshots: Vec::new(),
        created_at: None,
        rom_user: None,
        sibling_roms: Vec::new(),
        is_physical: false,
        missing_from_fs: false,
        match_ids: MatchIds::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_steam_totals_and_partial_metadata_do_not_hide_the_game() {
        let mut rom = serde_json::json!({"id": 1, "platform_slug": "nes", "fs_name": "A", "fs_path":"roms/nes", "has_multiple_files":false,"files":[]});
        for data in [
            serde_json::Value::Null,
            serde_json::json!({"achievements":{"total":3}}),
        ] {
            rom["steam_metadata"] = data;
            let detail: RomDetail = serde_json::from_value(rom.clone()).unwrap();
            assert!(detail
                .steam_metadata
                .is_none_or(|m| m.achievements.is_empty()));
        }
        rom["steam_metadata"] = serde_json::json!({"achievements":[{}, {"title":"Secret", "hidden": true, "global_percent":1.5}]});
        let detail: RomDetail = serde_json::from_value(rom).unwrap();
        let items = detail.steam_metadata.unwrap().achievements;
        assert_eq!(items.len(), 1);
        assert!(items[0].hidden);
        assert_eq!(items[0].global_percent, Some(1.5));
    }

    #[test]
    fn rom_detail_reads_the_channel_file() {
        let mut json = serde_json::json!({
            "id": 1, "platform_slug": "psx", "fs_name": "A", "fs_path": "roms/psx",
            "has_multiple_files": false, "files": [], "channel_file_id": 12
        });
        let with: RomDetail = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(with.channel_file_id, Some(12));
        json.as_object_mut().unwrap().remove("channel_file_id");
        let without: RomDetail = serde_json::from_value(json).unwrap();
        assert_eq!(without.channel_file_id, None);
    }

    #[test]
    fn a_state_reads_its_channel_and_hash_from_romm_5_5_and_does_without_before() {
        let new: RemoteState = serde_json::from_value(serde_json::json!({
            "id": 3, "rom_id": 5, "file_name": "Z [2026-12-06_10-00-00-000].state",
            "updated_at": "2026-12-06T10:00:00+00:00", "emulator": "snes9x",
            "channel_id": "0193a1c2-0000-7000-8000-000000000001", "content_hash": "abc",
            "origin_device_id": "dev"
        }))
        .unwrap();
        assert_eq!(
            new.channel_id.as_deref(),
            Some("0193a1c2-0000-7000-8000-000000000001")
        );
        assert_eq!(new.content_hash.as_deref(), Some("abc"));
        assert_eq!(new.origin_device_id.as_deref(), Some("dev"));
        let old: RemoteState = serde_json::from_value(serde_json::json!({
            "id": 3, "rom_id": 5, "file_name": "Z.state", "updated_at": "t"
        }))
        .unwrap();
        assert_eq!(
            (old.channel_id, old.content_hash, old.origin_device_id),
            (None, None, None)
        );
    }

    #[test]
    fn a_card_is_the_first_match_in_romms_order() {
        let ids = MatchIds {
            ss_id: Some(4),
            ra_id: Some(9),
            ..MatchIds::default()
        };
        assert_eq!(ids.card(2, 100), "ss-2-4");
        let ids = MatchIds {
            igdb_id: Some(1),
            ..ids
        };
        assert_eq!(ids.card(2, 100), "igdb-2-1");
    }

    #[test]
    fn flashpoint_comes_before_steam() {
        let ids = MatchIds {
            flashpoint_id: Some("f".into()),
            steam_id: Some(3),
            ..MatchIds::default()
        };
        assert_eq!(ids.card(1, 7), "flashpoint-1-f");
    }

    #[test]
    fn an_unmatched_rom_is_its_own_card() {
        assert_eq!(MatchIds::default().card(1, 7), "romm-1-7");
    }

    #[test]
    fn rom_metadata_and_screenshots_parse() {
        let rom: Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "Alien Soldier", "fs_name": "a.md",
            "summary": null, "updated_at": "t", "path_cover_small": null,
            "path_cover_large": null, "fs_size_bytes": 5,
            "metadatum": {"rom_id": 1, "genres": ["Shooter"], "developers": ["Treasure"],
                "player_count": "1", "first_release_date": 761961600000_i64,
                "average_rating": 81.5, "age_ratings": []},
            "merged_screenshots": ["/assets/romm/resources/roms/2/1/screenshots/0.jpg"]
        }))
        .unwrap();
        let meta = rom.metadatum.unwrap();
        assert_eq!(meta.genres, ["Shooter"]);
        assert_eq!(meta.first_release_date, Some(761_961_600_000));
        assert_eq!(meta.average_rating, Some(81.5));
        assert!(meta.publishers.is_empty());
        assert_eq!(rom.merged_screenshots.len(), 1);
    }

    #[test]
    fn rom_carries_when_it_was_added_and_last_played() {
        let rom: Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "A", "fs_name": "a.md", "summary": null,
            "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
            "fs_size_bytes": 5, "created_at": "2026-01-02T03:04:05+00:00",
            "rom_user": {"id": 9, "last_played": "2026-09-01T10:00:00+00:00", "rating": 0}
        }))
        .unwrap();
        assert_eq!(
            rom.added_at(),
            crate::sync::parse_iso("2026-01-02T03:04:05+00:00")
        );
        assert_eq!(
            rom.last_played(),
            crate::sync::parse_iso("2026-09-01T10:00:00Z")
        );
        let bare: Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "A", "fs_name": "a.md", "summary": null,
            "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
            "fs_size_bytes": 5, "rom_user": null
        }))
        .unwrap();
        assert_eq!(bare.added_at(), None);
        assert_eq!(bare.last_played(), None);
    }

    #[test]
    fn rom_carries_its_play_status() {
        let rom: Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "A", "fs_name": "a.md", "summary": null,
            "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
            "fs_size_bytes": 5,
            "rom_user": {"now_playing": true, "backlogged": false, "status": "completed_100"}
        }))
        .unwrap();
        assert_eq!(
            rom.play_status(),
            PlayStatus {
                now_playing: true,
                backlogged: false,
                progress: Some(Progress::Completed100)
            }
        );
    }

    #[test]
    fn an_unknown_play_status_reads_as_none() {
        let rom: Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "A", "fs_name": "a.md", "summary": null,
            "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
            "fs_size_bytes": 5, "rom_user": {"backlogged": true, "status": "speedrunning"}
        }))
        .unwrap();
        assert_eq!(
            rom.play_status(),
            PlayStatus {
                backlogged: true,
                ..PlayStatus::default()
            }
        );
    }

    #[test]
    fn progress_names_round_trip_as_romm_spells_them() {
        for p in Progress::ALL {
            assert_eq!(Progress::parse(p.as_str()), Some(p));
        }
        assert_eq!(Progress::Completed100.as_str(), "completed_100");
        assert_eq!(Progress::NeverPlaying.as_str(), "never_playing");
    }

    #[test]
    fn users_with_a_profile_picture_say_so() {
        let user: User = serde_json::from_value(serde_json::json!({
            "id": 1, "username": "beshr", "current_device_id": null,
            "avatar_path": "users/1/avatar.png"
        }))
        .unwrap();
        assert!(user.has_avatar());
        let plain: User = serde_json::from_value(serde_json::json!({
            "id": 1, "username": "beshr", "current_device_id": null, "avatar_path": ""
        }))
        .unwrap();
        assert!(!plain.has_avatar());
        let older: User = serde_json::from_value(serde_json::json!({
            "username": "beshr", "current_device_id": null
        }))
        .unwrap();
        assert!(!older.has_avatar());
    }

    #[test]
    fn collections_parse_numeric_and_virtual_ids() {
        let list: Vec<RemoteCollection> = serde_json::from_value(serde_json::json!([
            {"id": 3, "name": "Favourites", "rom_ids": [1, 2], "is_favorite": true,
             "user_id": 1, "owner_username": "me", "description": "", "rom_count": 2},
            {"id": "eyJuYW1lIjoiWmVsZGEifQ==", "name": "Zelda", "type": "franchise",
             "rom_ids": [5], "is_virtual": true}
        ]))
        .unwrap();
        assert_eq!(list[0].id.to_string(), "3");
        assert!(list[0].is_favorite);
        assert_eq!(
            list[1].id,
            CollectionId::Text("eyJuYW1lIjoiWmVsZGEifQ==".into())
        );
        assert_eq!(list[1].kind.as_deref(), Some("franchise"));
        assert_eq!(list[1].user_id, None);
    }

    #[test]
    fn platform_category_is_optional() {
        let p: Platform = serde_json::from_value(serde_json::json!({
            "id": 1, "slug": "snes", "display_name": "SNES", "rom_count": 3, "category": "Console"
        }))
        .unwrap();
        assert_eq!(p.category.as_deref(), Some("Console"));
        let p: Platform = serde_json::from_value(serde_json::json!({
            "id": 1, "slug": "snes", "display_name": "SNES", "rom_count": 3
        }))
        .unwrap();
        assert_eq!(p.category, None);
    }

    #[test]
    fn title_falls_back_to_file_name_without_extension() {
        let mut r = rom(1, 1, "Tir Na Nog", "t");
        assert_eq!(r.title(), "Tir Na Nog");
        r.name = Some("  ".into());
        r.fs_name = "Tir Na Nog (1984).tzx".into();
        assert_eq!(r.title(), "Tir Na Nog (1984)");
        r.name = None;
        assert_eq!(r.title(), "Tir Na Nog (1984)");
    }
}
