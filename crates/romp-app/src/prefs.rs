use crate::achievements::popups;
use serde::{Deserialize, Serialize};

pub const UI_SCALES: [u8; 3] = [100, 150, 200];
pub const BIG_PICTURE_SCALES: [u8; 3] = [100, 150, 200];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub pause_unfocused: bool,
    pub resume: bool,
    pub fullscreen: bool,
    /// In full screen, a game with two screens fills two displays, in place of one with both.
    pub split_fullscreen: bool,
    pub volume: u8,
    pub ui_scale: u8,
    /// How much RetroAchievements shows over games: an index into `popups::LEVELS`.
    pub achievement_popups: u8,
    /// Where it shows it: an index into `popups::CORNERS`.
    pub achievement_corner: u8,
    /// 0 follows the system, then English, then `i18n::LANGUAGES` in order.
    pub language: u8,
    pub check_updates: bool,
    /// Whether RomP offers itself under RomM's "Install on device", and downloads what comes.
    pub accept_installs: bool,
    /// 0 follows the system, 1 is light and 2 is dark.
    pub appearance: u8,
    /// Whether a new version shows what's new in it the first time it runs.
    pub whats_new: bool,
    /// Whether a disc unpacked from a zip or .7z is kept for the next launch.
    pub keep_unpacked_discs: bool,
    /// The sidebar's consoles: 0 by name, 1 oldest first and 2 newest first.
    pub console_order: u8,
    pub big_picture_mode: bool,
    pub big_picture_scale: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            pause_unfocused: true,
            resume: true,
            fullscreen: false,
            split_fullscreen: false,
            volume: 100,
            ui_scale: 100,
            achievement_popups: 1,
            achievement_corner: 0,
            language: 0,
            check_updates: true,
            accept_installs: true,
            appearance: 0,
            whats_new: true,
            keep_unpacked_discs: false,
            console_order: 0,
            big_picture_mode: false,
            big_picture_scale: 150,
        }
    }
}

impl Preferences {
    pub fn from_json(text: Option<&str>) -> Self {
        let mut prefs: Self = text
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        prefs.volume = prefs.volume.min(100);
        if !UI_SCALES.contains(&prefs.ui_scale) {
            prefs.ui_scale = 100;
        }
        if !BIG_PICTURE_SCALES.contains(&prefs.big_picture_scale) {
            prefs.big_picture_scale = 150;
        }
        let last = |list: &[&str]| (list.len() - 1) as u8;
        prefs.achievement_popups = prefs.achievement_popups.min(last(&popups::LEVELS));
        prefs.achievement_corner = prefs.achievement_corner.min(last(&popups::CORNERS));
        if usize::from(prefs.language) > crate::i18n::LANGUAGES.len() + 1 {
            prefs.language = 0;
        }
        if prefs.appearance > 2 {
            prefs.appearance = 0;
        }
        if prefs.console_order > 2 {
            prefs.console_order = 0;
        }
        prefs
    }

    pub fn color_scheme(self) -> slint::language::ColorScheme {
        use slint::language::ColorScheme;
        match self.appearance {
            1 => ColorScheme::Light,
            2 => ColorScheme::Dark,
            _ => ColorScheme::Unknown,
        }
    }

    pub fn scale_factor(self) -> f32 {
        f32::from(self.ui_scale) / 100.0
    }

    pub fn big_picture_scale_factor(self) -> f32 {
        f32::from(self.big_picture_scale) / 100.0
    }

    pub fn to_json(self) -> String {
        serde_json::to_string(&self).expect("preferences serialize")
    }
}

pub fn starts_in_big_picture(flag: bool, prefs: Preferences) -> bool {
    flag || prefs.big_picture_mode
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_favour_a_calm_desktop_setup() {
        let p = Preferences::default();
        assert!(p.pause_unfocused && p.resume);
        assert!(!p.fullscreen);
        assert!(!p.split_fullscreen, "one display is what most people have");
        assert_eq!(p.volume, 100);
        assert!(p.check_updates);
    }

    #[test]
    fn unpacked_discs_are_kept_only_when_turned_on() {
        assert!(!Preferences::default().keep_unpacked_discs);
        assert!(!Preferences::from_json(Some(r#"{"resume":false}"#)).keep_unpacked_discs);
        assert!(
            Preferences::from_json(Some(r#"{"keep_unpacked_discs":true}"#)).keep_unpacked_discs
        );
    }

    #[test]
    fn games_sent_from_romm_are_accepted_unless_turned_off() {
        assert!(Preferences::default().accept_installs);
        assert!(Preferences::from_json(Some("{}")).accept_installs);
        assert!(!Preferences::from_json(Some(r#"{"accept_installs":false}"#)).accept_installs);
    }

    #[test]
    fn saved_choices_round_trip_and_missing_fields_use_defaults() {
        let p = Preferences {
            fullscreen: true,
            volume: 40,
            ..Preferences::default()
        };
        assert_eq!(Preferences::from_json(Some(&p.to_json())), p);
        let partial = Preferences::from_json(Some(r#"{"volume": 70}"#));
        assert_eq!(partial.volume, 70);
        assert!(partial.pause_unfocused && partial.check_updates);
        assert_eq!(
            Preferences::from_json(Some("nonsense")),
            Preferences::default()
        );
        assert!(Preferences::from_json(Some(r#"{"volume": 250}"#)).volume <= 100);
    }

    #[test]
    fn interface_scale_is_one_of_the_offered_sizes() {
        assert_eq!(Preferences::default().ui_scale, 100);
        assert_eq!(Preferences::default().scale_factor(), 1.0);
        let large = Preferences::from_json(Some(r#"{"ui_scale": 150}"#));
        assert_eq!(large.scale_factor(), 1.5);
        assert_eq!(
            Preferences::from_json(Some(r#"{"ui_scale": 200}"#)).scale_factor(),
            2.0
        );
        assert_eq!(
            Preferences::from_json(Some(r#"{"ui_scale": 900}"#)).ui_scale,
            100
        );
        assert_eq!(
            Preferences::from_json(Some(r#"{"ui_scale": 0}"#)).ui_scale,
            100
        );
    }

    #[test]
    fn appearance_follows_the_system_unless_one_is_chosen() {
        use slint::language::ColorScheme;
        assert_eq!(Preferences::default().appearance, 0);
        assert_eq!(Preferences::default().color_scheme(), ColorScheme::Unknown);
        let light = Preferences::from_json(Some(r#"{"appearance": 1}"#));
        assert_eq!(light.color_scheme(), ColorScheme::Light);
        let dark = Preferences::from_json(Some(r#"{"appearance": 2}"#));
        assert_eq!(dark.color_scheme(), ColorScheme::Dark);
        assert_eq!(
            Preferences::from_json(Some(r#"{"appearance": 7}"#)).appearance,
            0
        );
    }

    #[test]
    fn consoles_are_ordered_by_name_unless_another_order_is_chosen() {
        assert_eq!(Preferences::default().console_order, 0);
        assert_eq!(Preferences::from_json(Some("{}")).console_order, 0);
        assert_eq!(
            Preferences::from_json(Some(r#"{"console_order": 2}"#)).console_order,
            2
        );
        assert_eq!(
            Preferences::from_json(Some(r#"{"console_order": 3}"#)).console_order,
            0
        );
    }

    #[test]
    fn whats_new_shows_after_updates_unless_turned_off() {
        assert!(Preferences::default().whats_new);
        assert!(Preferences::from_json(Some("{}")).whats_new);
        assert!(!Preferences::from_json(Some(r#"{"whats_new":false}"#)).whats_new);
    }

    #[test]
    fn big_picture_mode_is_off_and_sized_for_a_room_by_default() {
        let p = Preferences::default();
        assert!(!p.big_picture_mode);
        assert_eq!(p.big_picture_scale, 150);
        assert_eq!(p.big_picture_scale_factor(), 1.5);
        assert_eq!(
            Preferences::from_json(Some(r#"{"big_picture_scale": 7}"#)).big_picture_scale,
            150
        );
        assert!(Preferences::from_json(Some(r#"{"big_picture_mode": true}"#)).big_picture_mode);
    }

    #[test]
    fn the_big_picture_flag_opens_big_picture_mode_whatever_the_setting() {
        let off = Preferences::default();
        let on = Preferences {
            big_picture_mode: true,
            ..off
        };
        assert!(starts_in_big_picture(true, off));
        assert!(starts_in_big_picture(false, on));
        assert!(!starts_in_big_picture(false, off));
    }

    #[test]
    fn an_unknown_saved_language_means_system() {
        let p = Preferences::from_json(Some(r#"{"language": 9}"#));
        assert_eq!(p.language, 0);
        let p = Preferences::from_json(Some(r#"{"language": 2}"#));
        assert_eq!(p.language, 2);
        assert_eq!(Preferences::default().language, 0);
    }
}
