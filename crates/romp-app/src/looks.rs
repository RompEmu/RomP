use crate::gettext_noop;
use crate::shading::Stage;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How a console's picture is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    Sharp,
    Smooth,
    #[serde(alias = "CrtTv", alias = "CrtMonitor")]
    Crt,
    Handheld,
    SmoothedPixelArt,
    Sharpened3d,
    Vhs,
    VectorGlow,
}

pub const LOOKS: [(Look, &str); 8] = [
    (Look::Sharp, gettext_noop!("Sharp pixels")),
    (Look::Smooth, gettext_noop!("Smooth")),
    (Look::SmoothedPixelArt, gettext_noop!("Smoothed pixel art")),
    (Look::Sharpened3d, gettext_noop!("Sharpened 3D")),
    (Look::Crt, "CRT"),
    (Look::Vhs, gettext_noop!("VHS tape")),
    (Look::Handheld, gettext_noop!("Handheld screen")),
    (Look::VectorGlow, gettext_noop!("Vector glow")),
];

pub const SCREEN: [&str; 2] = [gettext_noop!("TV"), gettext_noop!("Monitor")];
pub const CURVATURE: [&str; 3] = [
    gettext_noop!("Off"),
    gettext_noop!("Subtle"),
    gettext_noop!("Strong"),
];
pub const SCANLINES: [&str; 3] = [
    gettext_noop!("Light"),
    gettext_noop!("Medium"),
    gettext_noop!("Strong"),
];
pub const MASK: [&str; 3] = [
    gettext_noop!("Off"),
    gettext_noop!("Light"),
    gettext_noop!("Strong"),
];
pub const MODELS: [&str; 3] = [
    gettext_noop!("Pocket"),
    gettext_noop!("Original green"),
    gettext_noop!("Backlit"),
];
pub const COLOURS: [&str; 2] = [gettext_noop!("Original"), gettext_noop!("Vivid")];
pub const DITHERING: [&str; 2] = [gettext_noop!("Blend"), gettext_noop!("Off")];
pub const GHOSTING: [&str; 2] = [gettext_noop!("Off"), gettext_noop!("On")];
pub const SIGNAL: [&str; 2] = [gettext_noop!("Clean"), gettext_noop!("Composite")];

/// The fine adjustments of a CRT look, each an index into its list of steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuning {
    #[serde(default)]
    pub screen: u8,
    pub curvature: u8,
    pub scanlines: u8,
    pub mask: u8,
    /// How the picture reaches the screen, an index into `SIGNAL`.
    #[serde(default)]
    pub signal: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub look: Look,
    pub tuning: Tuning,
    /// Whether checkerboard dithering is blended into the transparency it stood for on a TV.
    #[serde(default = "yes")]
    pub blend_dithering: bool,
    /// Whether a handheld's colours are shown as stored, instead of as its screen showed them.
    #[serde(default)]
    pub vivid: bool,
    /// Which Game Boy's screen a Game Boy game is shown on, an index into `MODELS`.
    #[serde(default)]
    pub model: u8,
    /// Whether a handheld's screen keeps a fading trace of the frames before, as its LCD did.
    #[serde(default)]
    pub ghosting: bool,
    /// Whether a PSP game's colours are shown as the PSP's screen showed them, instead of as
    /// stored. Apart from `vivid` because the PSP started out showing them as stored.
    #[serde(default)]
    pub psp_screen_colours: bool,
}

fn yes() -> bool {
    true
}

/// A line of the look panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Style,
    Screen,
    Signal,
    Curvature,
    Scanlines,
    Mask,
    Model,
    Colours,
    Ghosting,
    Dithering,
}

// Not the PSP: it draws at several times its screen's resolution, which a pixel grid can't follow.
const HANDHELDS: [&str; 15] = [
    "gb",
    "gbc",
    "sgb",
    "gba",
    "gamegear",
    "neo-geo-pocket",
    "neo-geo-pocket-color",
    "lynx",
    "wonderswan",
    "wonderswan-color",
    "nds",
    "pokemon-mini",
    "g-and-w",
    "supervision",
    "mega-duck-slash-cougar-boy",
];

const TELEVISION: [&str; 28] = [
    "nes",
    "famicom",
    "fds",
    "snes",
    "sfam",
    "genesis",
    "sms",
    "sg1000",
    "segacd",
    "sega32",
    "tg16",
    "supergrafx",
    "turbografx-cd",
    "saturn",
    "atari2600",
    "atari5200",
    "atari7800",
    "colecovision",
    "intellivision",
    "odyssey-2",
    "videopac-g7400",
    "3do",
    "neogeoaes",
    "neo-geo-cd",
    "pc-fx",
    "amiga-cd32",
    "commodore-cdtv",
    "fairchild-channel-f",
];

/// Consoles drawn in 3D, which emulators render above their native resolution: edge smoothing
/// made for pixel art would find no pixels to follow.
const THREE_D: [&str; 17] = [
    "psx",
    "n64",
    "ps2",
    "ngc",
    "wii",
    "wiiu",
    "dc",
    "naomi",
    "naomi2",
    "naomigd",
    "atomiswave",
    "saturn",
    "psp",
    "nds",
    "3ds",
    "new-nintendo-3ds",
    "psvita",
];

const PSP: &str = "psp";

/// Consoles whose games drew transparency as a checkerboard a TV blurred together.
const DITHERED: [&str; 4] = ["genesis", "segacd", "sega32", "saturn"];

const MONITOR: [&str; 28] = [
    "arcade",
    "neogeomvs",
    "cps1",
    "cps2",
    "cps3",
    "fbneo",
    "fba",
    "mame",
    "mame-advmame",
    "naomi",
    "naomi2",
    "naomigd",
    "atomiswave",
    "amiga",
    "c64",
    "vic-20",
    "c-plus-4",
    "c16",
    "c128",
    "atari800",
    "atari8bit",
    "atari-st",
    "acpc",
    "atari-xegs",
    "msx",
    "msx2",
    "msx2plus",
    "zxs",
];

pub fn label(look: Look) -> &'static str {
    LOOKS
        .iter()
        .find(|(l, _)| *l == look)
        .map_or("", |(_, name)| name)
}

pub fn is_handheld(platform: &str) -> bool {
    HANDHELDS.contains(&platform)
}

/// The looks offered for a console: a handheld screen only for handhelds, smoothing made for
/// pixel art only for consoles drawn in pixels, sharpening only for 3D, a vector glow only for
/// the Vectrex, and only sharp or smooth scaling for the Xbox, which its own emulator draws.
pub fn available(platform: &str) -> Vec<Look> {
    if platform == crate::xemu::PLATFORM {
        return vec![Look::Sharp, Look::Smooth];
    }
    let three_d = THREE_D.contains(&platform);
    LOOKS
        .iter()
        .map(|(look, _)| *look)
        .filter(|look| match look {
            Look::Handheld => is_handheld(platform),
            Look::SmoothedPixelArt => !three_d,
            Look::Sharpened3d => three_d,
            Look::VectorGlow => platform == "vectrex",
            Look::Sharp | Look::Smooth | Look::Crt | Look::Vhs => true,
        })
        .collect()
}

/// A stored choice with its look kept only if the console still offers it.
pub fn offered(mut choice: Choice, platform: &str) -> Choice {
    if !available(platform).contains(&choice.look) {
        choice.look = default_choice(platform).look;
    }
    choice
}

/// A TV for home consoles, and a flat monitor for arcade boards and computers.
pub fn default_tuning(platform: &str) -> Tuning {
    let monitor = MONITOR.contains(&platform);
    Tuning {
        screen: u8::from(monitor),
        curvature: u8::from(!monitor),
        scanlines: 1,
        mask: 1,
        signal: 0,
    }
}

/// What a console looks like until the player picks something else.
pub fn default_choice(platform: &str) -> Choice {
    let look = if is_handheld(platform) {
        Look::Handheld
    } else if platform == "vectrex" {
        Look::VectorGlow
    } else if TELEVISION.contains(&platform) || MONITOR.contains(&platform) {
        Look::Crt
    } else {
        Look::Sharp
    };
    Choice {
        look,
        tuning: default_tuning(platform),
        blend_dithering: true,
        vivid: false,
        model: 0,
        ghosting: false,
        psp_screen_colours: false,
    }
}

pub fn has_tuning(look: Look) -> bool {
    look == Look::Crt
}

/// The shader preset for a look on a console, relative to the bundled shaders, or None for no shader.
pub fn preset(look: Look, platform: &str) -> Option<&'static str> {
    match look {
        Look::Sharp => Some("pixel-art-scaling/sharp-shimmerless.slangp"),
        Look::Smooth => None,
        Look::Crt => Some("crt/crt-guest-advanced.slangp"),
        Look::Handheld => Some(match platform {
            "gb" => "handheld/gameboy-pocket.slangp",
            "gbc" => "handheld/gameboy-color-dot-matrix-white-bg.slangp",
            "gba" => "handheld/gameboy-advance-dot-matrix.slangp",
            _ => "handheld/lcd-grid-v2.slangp",
        }),
        Look::SmoothedPixelArt => Some("edge-smoothing/xbrz/xbrz-freescale-multipass.slangp"),
        Look::Sharpened3d => Some("edge-smoothing/fsr/smaa+fsr.slangp"),
        Look::Vhs => Some("vhs/gristleVHS.slangp"),
        Look::VectorGlow => Some("crt/crt-effects/vector-glow.slangp"),
    }
}

/// The pass that turns a handheld's stored colours into the ones its screen showed.
fn colours_preset(platform: &str) -> Option<&'static str> {
    match platform {
        "gba" => Some("handheld/color-mod/gba-color.slangp"),
        "gbc" => Some("handheld/color-mod/gbc-color.slangp"),
        "nds" => Some("handheld/color-mod/nds-color.slangp"),
        _ => None,
    }
}

/// The look panel's lines for this choice on this console.
pub fn rows(choice: &Choice, platform: &str) -> Vec<Row> {
    let mut rows = vec![Row::Style];
    if has_tuning(choice.look) {
        rows.extend([
            Row::Screen,
            Row::Signal,
            Row::Curvature,
            Row::Scanlines,
            Row::Mask,
        ]);
    }
    if choice.look == Look::Handheld && platform == "gb" {
        rows.push(Row::Model);
    }
    if choice.look == Look::Handheld && colours_preset(platform).is_some() || platform == PSP {
        rows.push(Row::Colours);
    }
    if choice.look == Look::Handheld {
        rows.push(Row::Ghosting);
    }
    if DITHERED.contains(&platform) {
        rows.push(Row::Dithering);
    }
    rows
}

pub fn row_label(row: Row) -> &'static str {
    match row {
        Row::Style => gettext_noop!("Style"),
        Row::Screen => gettext_noop!("Screen"),
        Row::Signal => gettext_noop!("Signal"),
        Row::Curvature => gettext_noop!("Curvature"),
        Row::Scanlines => gettext_noop!("Scanlines"),
        Row::Mask => gettext_noop!("Mask"),
        Row::Model => gettext_noop!("Model"),
        Row::Colours => gettext_noop!("Colours"),
        Row::Ghosting => gettext_noop!("Ghosting"),
        Row::Dithering => gettext_noop!("Dithering"),
    }
}

pub fn row_value(choice: &Choice, platform: &str, row: Row) -> &'static str {
    let t = choice.tuning;
    let pick = |steps: &[&'static str], i: u8| steps.get(usize::from(i)).copied().unwrap_or("");
    match row {
        Row::Style => label(choice.look),
        Row::Screen => pick(&SCREEN, t.screen),
        Row::Signal => pick(&SIGNAL, t.signal),
        Row::Curvature => pick(&CURVATURE, t.curvature),
        Row::Scanlines => pick(&SCANLINES, t.scanlines),
        Row::Mask => pick(&MASK, t.mask),
        Row::Model => pick(&MODELS, choice.model),
        Row::Colours if platform == PSP => pick(&COLOURS, u8::from(!choice.psp_screen_colours)),
        Row::Colours => pick(&COLOURS, u8::from(choice.vivid)),
        Row::Ghosting => pick(&GHOSTING, u8::from(choice.ghosting)),
        Row::Dithering => pick(&DITHERING, u8::from(!choice.blend_dithering)),
    }
}

/// The choices a line of the look panel offers, in order.
pub fn row_choices(row: Row, platform: &str) -> Vec<&'static str> {
    match row {
        Row::Style => available(platform).into_iter().map(label).collect(),
        Row::Screen => SCREEN.to_vec(),
        Row::Signal => SIGNAL.to_vec(),
        Row::Curvature => CURVATURE.to_vec(),
        Row::Scanlines => SCANLINES.to_vec(),
        Row::Mask => MASK.to_vec(),
        Row::Model => MODELS.to_vec(),
        Row::Colours => COLOURS.to_vec(),
        Row::Ghosting => GHOSTING.to_vec(),
        Row::Dithering => DITHERING.to_vec(),
    }
}

/// Which of `row_choices` the choice has.
pub fn row_selected(choice: &Choice, platform: &str, row: Row) -> usize {
    let value = row_value(choice, platform, row);
    row_choices(row, platform)
        .iter()
        .position(|c| *c == value)
        .unwrap_or(0)
}

/// Picks one of `row_choices` for a line.
pub fn select(choice: &mut Choice, platform: &str, row: Row, index: usize) {
    let current = row_selected(choice, platform, row) as i32;
    let last = row_choices(row, platform).len().saturating_sub(1);
    step(choice, platform, row, index.min(last) as i32 - current);
}

/// Moves a line of the look panel one step left or right.
pub fn step(choice: &mut Choice, platform: &str, row: Row, delta: i32) {
    let turn =
        |value: u8, steps: usize| (i32::from(value) + delta).clamp(0, steps as i32 - 1) as u8;
    let t = &mut choice.tuning;
    match row {
        Row::Style => {
            let styles = available(platform);
            let here = styles.iter().position(|l| *l == choice.look).unwrap_or(0) as i32;
            choice.look = styles[(here + delta).rem_euclid(styles.len() as i32) as usize];
        }
        Row::Screen => t.screen = turn(t.screen, SCREEN.len()),
        Row::Signal => t.signal = turn(t.signal, SIGNAL.len()),
        Row::Curvature => t.curvature = turn(t.curvature, CURVATURE.len()),
        Row::Scanlines => t.scanlines = turn(t.scanlines, SCANLINES.len()),
        Row::Mask => t.mask = turn(t.mask, MASK.len()),
        Row::Model => choice.model = turn(choice.model, MODELS.len()),
        Row::Colours if platform == PSP => {
            choice.psp_screen_colours =
                turn(u8::from(!choice.psp_screen_colours), COLOURS.len()) == 0;
        }
        Row::Colours => choice.vivid = turn(u8::from(choice.vivid), COLOURS.len()) == 1,
        Row::Ghosting => choice.ghosting = turn(u8::from(choice.ghosting), GHOSTING.len()) == 1,
        Row::Dithering => {
            choice.blend_dithering = turn(u8::from(!choice.blend_dithering), DITHERING.len()) == 0;
        }
    }
}

/// What sets a TV apart from a monitor, before the player's curvature, scanline and mask steps.
/// Both set the same parameters: a shader keeps its values while its look is switched.
fn character(tv: bool) -> &'static [(&'static str, f32)] {
    if tv {
        // A home TV over composite: soft, glowing, with a slot mask and darker edges.
        &[
            ("h_sharp", 2.0),
            ("s_sharp", 0.2),
            ("glow", 0.12),
            ("halation", 0.15),
            ("shadowMask", 0.0),
            ("vigstr", 0.25),
            ("gsl", 0.0),
            ("brightboost", 1.5),
            ("brightboost1", 1.1),
        ]
    } else {
        // A studio monitor over RGB: sharp, with an aperture grille and no glow.
        &[
            ("h_sharp", 8.0),
            ("s_sharp", 1.0),
            ("glow", 0.0),
            ("halation", 0.0),
            ("shadowMask", 6.0),
            ("vigstr", 0.0),
            ("gsl", 1.0),
            ("brightboost", 1.8),
            ("brightboost1", 1.2),
        ]
    }
}

/// The shader's own settings for a look's screen and its curvature, scanline and mask steps.
pub fn params(choice: &Choice) -> Vec<(String, f32)> {
    if choice.look == Look::Sharpened3d {
        // The preset adds film grain over the sharpened picture.
        return vec![("FSR_FILMGRAIN".to_string(), 0.0)];
    }
    if !has_tuning(choice.look) {
        return Vec::new();
    }
    let tv = choice.tuning.screen == 0;
    let t = choice.tuning;
    let (warp_x, warp_y, corner) = match t.curvature {
        0 => (0.0, 0.0, 0.0),
        1 => (0.03, 0.04, 0.02),
        _ => (0.06, 0.08, 0.04),
    };
    let (beam_min, beam_max) = match (tv, t.scanlines) {
        (true, 0) => (1.0, 0.8),
        (true, 1) => (1.2, 0.9),
        (true, _) => (1.6, 1.1),
        (false, 0) => (1.3, 1.0),
        (false, 1) => (1.6, 1.2),
        (false, _) => (2.2, 1.4),
    };
    let mask = match (tv, t.mask) {
        (_, 0) => 0.0,
        (true, 1) => 0.3,
        (true, _) => 0.5,
        (false, 1) => 0.45,
        (false, _) => 0.7,
    };
    let composite = t.signal == 1;
    let mut params: Vec<(String, f32)> = character(tv)
        .iter()
        // The composite passes filter horizontally themselves and have no sharpness of their own.
        .filter(|(name, _)| !composite || !name.ends_with("_sharp"))
        .map(|(name, value)| ((*name).to_string(), *value))
        .collect();
    let slot = if tv {
        f32::from(t.mask.min(2)) * 0.3
    } else {
        0.0
    };
    params.extend(
        [
            ("warpX", warp_x),
            ("warpY", warp_y),
            ("csize", corner),
            ("beam_min", beam_min),
            ("beam_max", beam_max),
            ("maskstr", mask),
            ("slotmask", slot),
            ("slotmask1", slot),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value)),
    );
    params
}

/// The shaders to draw a console with under this choice, from `shaders`, in order.
pub fn stages(choice: &Choice, platform: &str, shaders: &Path) -> Vec<Stage> {
    let before = |preset: &str| Stage {
        preset: shaders.join(preset),
        params: Vec::new(),
        to_screen: false,
    };
    let mut stages = Vec::new();
    if DITHERED.contains(&platform) && choice.blend_dithering {
        stages.push(before("dithering/mdapt.slangp"));
    }
    if choice.look == Look::Handheld && !choice.vivid {
        stages.extend(colours_preset(platform).map(before));
    }
    if platform == PSP && choice.psp_screen_colours {
        stages.push(before("handheld/color-mod/psp-color.slangp"));
    }
    if choice.look == Look::Handheld && choice.ghosting {
        stages.push(before("motionblur/response-time.slangp"));
    }
    stages.extend(screen_preset(choice, platform).map(|(p, params)| Stage {
        preset: shaders.join(p),
        params,
        to_screen: true,
    }));
    stages
}

/// The look's own shader for this console, with its settings.
fn screen_preset(choice: &Choice, platform: &str) -> Option<(&'static str, Vec<(String, f32)>)> {
    if choice.look == Look::Crt && choice.tuning.signal == 1 {
        return Some(("crt/crt-guest-advanced-ntsc.slangp", params(choice)));
    }
    if choice.look != Look::Handheld || platform != "gb" {
        return preset(choice.look, platform).map(|p| (p, params(choice)));
    }
    // The dot matrix shader's own palettes: 1 is the Pocket's, 4 the original's green.
    let palette = match choice.model {
        0 => 1.0,
        1 => 4.0,
        _ => return Some(("handheld/dot.slangp", Vec::new())),
    };
    let params = [
        ("palette", palette),
        ("screen_light", 1.05),
        ("contrast", 0.95),
        ("pixel_size", 0.9),
        ("baseline_alpha", 0.05),
    ];
    Some((
        "handheld/gameboy-pocket.slangp",
        params.iter().map(|(n, v)| ((*n).to_string(), *v)).collect(),
    ))
}

pub fn store_key(platform: &str) -> String {
    format!("look:{platform}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consoles_start_with_the_screen_they_were_played_on() {
        assert_eq!(default_choice("snes").look, Look::Crt);
        assert_eq!(default_choice("odyssey-2").look, Look::Crt);
        assert_eq!(default_choice("videopac-g7400").look, Look::Crt);
        assert_eq!(default_choice("snes").tuning.screen, 0);
        assert_eq!(default_choice("arcade").look, Look::Crt);
        assert_eq!(default_choice("arcade").tuning.screen, 1);
        assert_eq!(default_choice("arcade").tuning.curvature, 0);
        assert_eq!(default_choice("gb").look, Look::Handheld);
        assert_eq!(
            default_choice("psx").look,
            Look::Sharp,
            "upscaled 3D would get twice the scanlines"
        );
    }

    #[test]
    fn handheld_screens_are_only_offered_for_handhelds() {
        assert!(available("gba").contains(&Look::Handheld));
        assert!(!available("snes").contains(&Look::Handheld));
        assert!(
            !available("psp").contains(&Look::Handheld),
            "the PSP draws upscaled"
        );
        assert_eq!(
            preset(Look::Handheld, "gb"),
            Some("handheld/gameboy-pocket.slangp")
        );
        assert_eq!(
            preset(Look::Handheld, "lynx"),
            Some("handheld/lcd-grid-v2.slangp")
        );
        assert_eq!(preset(Look::Smooth, "snes"), None);
    }

    #[test]
    fn crt_steps_set_the_shader_parameters() {
        let flat = Choice {
            look: Look::Crt,
            tuning: Tuning {
                screen: 1,
                curvature: 0,
                scanlines: 2,
                mask: 0,
                signal: 0,
            },
            ..default_choice("arcade")
        };
        let monitor = params(&flat);
        let get = |name: &str| monitor.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
        assert_eq!(get("warpX"), Some(0.0));
        assert_eq!(get("beam_min"), Some(2.2));
        assert_eq!(get("maskstr"), Some(0.0));
        assert_eq!(
            get("shadowMask"),
            Some(6.0),
            "a monitor has an aperture grille"
        );
        let tv = params(&default_choice("snes"));
        let tv_get = |name: &str| tv.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
        assert_eq!(tv_get("slotmask"), Some(0.3), "a TV has a slot mask");
        assert!(tv_get("glow").unwrap() > get("glow").unwrap());
        assert!(params(&default_choice("ps2")).is_empty());
    }

    #[test]
    fn looks_saved_before_screens_were_a_setting_still_load() {
        let saved = r#"{"look":"CrtMonitor","tuning":{"curvature":0,"scanlines":2,"mask":1}}"#;
        let choice: Choice = serde_json::from_str(saved).unwrap();
        assert_eq!(choice.look, Look::Crt);
        assert_eq!(choice.tuning.scanlines, 2);
    }

    #[test]
    fn a_crt_can_be_fed_a_composite_signal() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("snes");
        assert_eq!(
            rows(&choice, "snes"),
            [
                Row::Style,
                Row::Screen,
                Row::Signal,
                Row::Curvature,
                Row::Scanlines,
                Row::Mask
            ]
        );
        assert_eq!(row_value(&choice, "snes", Row::Signal), "Clean");
        let screen = |choice: &Choice| stages(choice, "snes", shaders).pop().unwrap();
        assert_eq!(
            screen(&choice).preset,
            shaders.join("crt/crt-guest-advanced.slangp")
        );
        step(&mut choice, "snes", Row::Signal, 1);
        assert_eq!(row_value(&choice, "snes", Row::Signal), "Composite");
        let composite = screen(&choice);
        assert_eq!(
            composite.preset,
            shaders.join("crt/crt-guest-advanced-ntsc.slangp")
        );
        assert!(
            !composite.params.iter().any(|(n, _)| n == "h_sharp"),
            "the composite passes do their own horizontal filtering"
        );
        assert!(composite.params.contains(&("warpX".into(), 0.03)));
        choice.look = Look::Sharp;
        assert!(!rows(&choice, "snes").contains(&Row::Signal));
    }

    #[test]
    fn crt_looks_saved_before_the_signal_was_a_setting_stay_clean() {
        let saved = r#"{"look":"Crt","tuning":{"screen":0,"curvature":1,"scanlines":1,"mask":1},"blend_dithering":true,"vivid":false,"model":0}"#;
        let choice: Choice = serde_json::from_str(saved).unwrap();
        assert_eq!(choice.tuning.signal, 0);
        assert_eq!(choice, default_choice("snes"));
    }

    const THREE_D_CONSOLES: [&str; 17] = [
        "psx",
        "n64",
        "ps2",
        "ngc",
        "wii",
        "wiiu",
        "dc",
        "naomi",
        "naomi2",
        "naomigd",
        "atomiswave",
        "saturn",
        "psp",
        "nds",
        "3ds",
        "new-nintendo-3ds",
        "psvita",
    ];

    fn screen_stage(choice: &Choice, platform: &str) -> Stage {
        stages(choice, platform, Path::new("shaders"))
            .pop()
            .expect("a screen stage")
    }

    #[test]
    fn pixel_art_can_be_smoothed_on_consoles_drawn_in_pixels() {
        for platform in ["snes", "gba", "genesis", "arcade", "c64", "vectrex"] {
            assert!(
                available(platform).contains(&Look::SmoothedPixelArt),
                "{platform}"
            );
        }
        for platform in THREE_D_CONSOLES.into_iter().chain(["xbox"]) {
            assert!(
                !available(platform).contains(&Look::SmoothedPixelArt),
                "{platform}"
            );
        }
        let choice = Choice {
            look: Look::SmoothedPixelArt,
            ..default_choice("snes")
        };
        let stage = screen_stage(&choice, "snes");
        assert_eq!(
            stage.preset,
            Path::new("shaders/edge-smoothing/xbrz/xbrz-freescale-multipass.slangp")
        );
        assert!(stage.to_screen);
        assert_eq!(rows(&choice, "snes"), [Row::Style]);
    }

    #[test]
    fn three_d_games_can_be_sharpened() {
        for platform in THREE_D_CONSOLES {
            assert!(
                available(platform).contains(&Look::Sharpened3d),
                "{platform}"
            );
        }
        for platform in ["snes", "gba", "arcade", "vectrex", "xbox"] {
            assert!(
                !available(platform).contains(&Look::Sharpened3d),
                "{platform}"
            );
        }
        assert_eq!(default_choice("psx").look, Look::Sharp);
        assert_eq!(default_choice("n64").look, Look::Sharp);
        let choice = Choice {
            look: Look::Sharpened3d,
            ..default_choice("n64")
        };
        let stage = screen_stage(&choice, "n64");
        assert_eq!(
            stage.preset,
            Path::new("shaders/edge-smoothing/fsr/smaa+fsr.slangp")
        );
        assert!(
            stage.params.contains(&("FSR_FILMGRAIN".into(), 0.0)),
            "sharpened, not grainy"
        );
        assert_eq!(rows(&choice, "n64"), [Row::Style]);
    }

    #[test]
    fn a_vhs_tape_is_offered_wherever_a_crt_is() {
        for platform in crate::cores::all_platforms().chain(["xbox"]) {
            assert_eq!(
                available(platform).contains(&Look::Vhs),
                available(platform).contains(&Look::Crt),
                "{platform}"
            );
        }
        let choice = Choice {
            look: Look::Vhs,
            ..default_choice("snes")
        };
        assert_eq!(
            screen_stage(&choice, "snes").preset,
            Path::new("shaders/vhs/gristleVHS.slangp")
        );
        assert_eq!(rows(&choice, "snes"), [Row::Style]);
    }

    #[test]
    fn the_vectrex_glows() {
        assert_eq!(default_choice("vectrex").look, Look::VectorGlow);
        assert!(!available("snes").contains(&Look::VectorGlow));
        assert!(!available("xbox").contains(&Look::VectorGlow));
        assert_eq!(
            screen_stage(&default_choice("vectrex"), "vectrex").preset,
            Path::new("shaders/crt/crt-effects/vector-glow.slangp")
        );
        assert_eq!(rows(&default_choice("vectrex"), "vectrex"), [Row::Style]);
    }

    #[test]
    fn stepping_through_styles_stays_on_the_consoles_own() {
        for platform in crate::cores::all_platforms().chain(["xbox"]) {
            let offered = available(platform);
            let mut choice = default_choice(platform);
            assert!(offered.contains(&choice.look), "{platform}");
            let mut seen = Vec::new();
            for _ in 0..offered.len() {
                step(&mut choice, platform, Row::Style, 1);
                assert!(offered.contains(&choice.look), "{platform}");
                seen.push(choice.look);
            }
            seen.sort_by_key(|l| format!("{l:?}"));
            seen.dedup();
            assert_eq!(seen.len(), offered.len(), "{platform}");
        }
    }

    #[test]
    fn a_stored_look_the_console_no_longer_offers_falls_back_to_its_default() {
        let stored = Choice {
            look: Look::VectorGlow,
            ..default_choice("snes")
        };
        let choice = offered(stored, "snes");
        assert_eq!(choice.look, Look::Crt);
        assert_eq!(choice.tuning, stored.tuning);
        let stored = Choice {
            look: Look::Crt,
            ..default_choice("xbox")
        };
        assert_eq!(offered(stored, "xbox").look, Look::Sharp);
        let kept = Choice {
            look: Look::Vhs,
            ..default_choice("snes")
        };
        assert_eq!(offered(kept, "snes"), kept);
    }

    #[test]
    fn handheld_screens_can_ghost_like_their_lcds() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("gba");
        assert_eq!(
            rows(&choice, "gba"),
            [Row::Style, Row::Colours, Row::Ghosting]
        );
        assert_eq!(row_value(&choice, "gba", Row::Ghosting), "Off");
        assert_eq!(stages(&choice, "gba", shaders).len(), 2);
        step(&mut choice, "gba", Row::Ghosting, 1);
        assert_eq!(row_value(&choice, "gba", Row::Ghosting), "On");
        let order: Vec<_> = stages(&choice, "gba", shaders)
            .into_iter()
            .map(|s| (s.preset, s.to_screen))
            .collect();
        assert_eq!(
            order,
            [
                (shaders.join("handheld/color-mod/gba-color.slangp"), false),
                (shaders.join("motionblur/response-time.slangp"), false),
                (
                    shaders.join("handheld/gameboy-advance-dot-matrix.slangp"),
                    true
                ),
            ]
        );
        choice.look = Look::Sharp;
        assert!(!rows(&choice, "gba").contains(&Row::Ghosting));
        assert_eq!(
            stages(&choice, "gba", shaders).len(),
            1,
            "only on a handheld screen"
        );
        let lynx = Choice {
            ghosting: true,
            ..default_choice("lynx")
        };
        assert_eq!(rows(&lynx, "lynx"), [Row::Style, Row::Ghosting]);
        assert_eq!(
            stages(&lynx, "lynx", shaders)[0].preset,
            shaders.join("motionblur/response-time.slangp")
        );
    }

    #[test]
    fn psp_games_keep_their_stored_colours_unless_asked() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("psp");
        assert_eq!(rows(&choice, "psp"), [Row::Style, Row::Colours]);
        assert_eq!(row_value(&choice, "psp", Row::Colours), "Vivid");
        assert_eq!(stages(&choice, "psp", shaders).len(), 1);
        step(&mut choice, "psp", Row::Colours, -1);
        assert_eq!(row_value(&choice, "psp", Row::Colours), "Original");
        assert_eq!(row_selected(&choice, "psp", Row::Colours), 0);
        let order: Vec<_> = stages(&choice, "psp", shaders)
            .into_iter()
            .map(|s| (s.preset, s.to_screen))
            .collect();
        assert_eq!(
            order,
            [
                (shaders.join("handheld/color-mod/psp-color.slangp"), false),
                (
                    shaders.join("pixel-art-scaling/sharp-shimmerless.slangp"),
                    true
                ),
            ]
        );
        choice.look = Look::Smooth;
        assert_eq!(rows(&choice, "psp"), [Row::Style, Row::Colours]);
        assert_eq!(stages(&choice, "psp", shaders).len(), 1, "under every look");
        select(&mut choice, "psp", Row::Colours, 1);
        assert_eq!(row_value(&choice, "psp", Row::Colours), "Vivid");
        assert!(stages(&choice, "psp", shaders).is_empty());
        assert!(!rows(&default_choice("ps2"), "ps2").contains(&Row::Colours));
    }

    #[test]
    fn psp_looks_stored_before_its_colours_were_a_setting_keep_stored_colours() {
        let saved = r#"{"look":"Sharp","tuning":{"screen":0,"curvature":1,"scanlines":1,"mask":1},"blend_dithering":true,"vivid":false,"model":0}"#;
        let choice: Choice = serde_json::from_str(saved).unwrap();
        assert_eq!(choice, default_choice("psp"));
        assert_eq!(row_value(&choice, "psp", Row::Colours), "Vivid");
        assert_eq!(stages(&choice, "psp", Path::new("shaders")).len(), 1);
        let handheld = r#"{"look":"Handheld","tuning":{"screen":0,"curvature":1,"scanlines":1,"mask":1},"blend_dithering":true,"vivid":false,"model":0}"#;
        let choice: Choice = serde_json::from_str(handheld).unwrap();
        assert_eq!(choice, default_choice("gba"));
        assert!(!choice.ghosting);
    }

    /// Every choice the look panel can reach on a console.
    fn reachable(platform: &str) -> Vec<Choice> {
        let mut choices = vec![default_choice(platform)];
        for row in [
            Row::Style,
            Row::Screen,
            Row::Signal,
            Row::Curvature,
            Row::Scanlines,
            Row::Mask,
            Row::Model,
            Row::Colours,
            Row::Ghosting,
            Row::Dithering,
        ] {
            let mut more = Vec::new();
            for choice in &choices {
                for index in 0..row_choices(row, platform).len() {
                    let mut next = *choice;
                    select(&mut next, platform, row, index);
                    more.push(next);
                }
            }
            choices.extend(more);
            choices.sort_by_key(|c| format!("{c:?}"));
            choices.dedup();
        }
        choices
    }

    #[test]
    fn every_preset_romp_can_draw_is_bundled_whole() {
        use librashader::preprocess::ShaderSource;
        use librashader::presets::{get_parameter_meta, ShaderFeatures, ShaderPreset};
        let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
        let mut checked = std::collections::HashMap::new();
        let platforms = crate::cores::all_platforms().chain([crate::xemu::PLATFORM]);
        for platform in platforms {
            for choice in reachable(platform) {
                for stage in stages(&choice, platform, &shaders) {
                    let known = checked.entry(stage.preset.clone()).or_insert_with(|| {
                        let name = stage.preset.display().to_string();
                        assert!(stage.preset.is_file(), "{name} is not bundled");
                        let preset = ShaderPreset::try_parse(&stage.preset, ShaderFeatures::NONE)
                            .unwrap_or_else(|e| panic!("{name} does not parse: {e}"));
                        for pass in &preset.passes {
                            ShaderSource::load(&pass.path, preset.features).unwrap_or_else(|e| {
                                panic!("{} in {name} does not load: {e}", pass.path.display())
                            });
                        }
                        for texture in &preset.textures {
                            assert!(
                                texture.path.is_file(),
                                "{} in {name} is not bundled",
                                texture.path.display()
                            );
                        }
                        get_parameter_meta(&preset)
                            .unwrap()
                            .map(|p| p.id.to_string())
                            .collect::<Vec<_>>()
                    });
                    for (param, _) in &stage.params {
                        assert!(
                            known.contains(param),
                            "{} has no parameter {param}",
                            stage.preset.display()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn dithering_is_blended_before_the_look_on_consoles_that_used_it() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("genesis");
        let names = |choice: &Choice, platform| {
            stages(choice, platform, shaders)
                .into_iter()
                .map(|s| (s.preset, s.to_screen))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&choice, "genesis"),
            [
                (shaders.join("dithering/mdapt.slangp"), false),
                (shaders.join("crt/crt-guest-advanced.slangp"), true),
            ]
        );
        assert!(rows(&choice, "genesis").contains(&Row::Dithering));
        assert!(!rows(&default_choice("snes"), "snes").contains(&Row::Dithering));
        step(&mut choice, "genesis", Row::Dithering, 1);
        assert_eq!(row_value(&choice, "genesis", Row::Dithering), "Off");
        assert_eq!(names(&choice, "genesis").len(), 1);
    }

    #[test]
    fn handhelds_show_the_colours_their_screens_did() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("gba");
        assert_eq!(
            rows(&choice, "gba"),
            [Row::Style, Row::Colours, Row::Ghosting]
        );
        assert_eq!(row_value(&choice, "gba", Row::Colours), "Original");
        assert_eq!(stages(&choice, "gba", shaders).len(), 2);
        step(&mut choice, "gba", Row::Colours, 1);
        assert_eq!(row_value(&choice, "gba", Row::Colours), "Vivid");
        assert_eq!(stages(&choice, "gba", shaders).len(), 1);
    }

    #[test]
    fn game_boy_games_pick_which_game_boy_screen() {
        let shaders = Path::new("shaders");
        let mut choice = default_choice("gb");
        assert_eq!(rows(&choice, "gb"), [Row::Style, Row::Model, Row::Ghosting]);
        assert_eq!(row_value(&choice, "gb", Row::Model), "Pocket");
        let screen = |choice: &Choice| stages(choice, "gb", shaders).pop().unwrap();
        assert!(screen(&choice).params.contains(&("palette".into(), 1.0)));
        step(&mut choice, "gb", Row::Model, 1);
        assert!(screen(&choice).params.contains(&("palette".into(), 4.0)));
        step(&mut choice, "gb", Row::Model, 1);
        assert_eq!(screen(&choice).preset, shaders.join("handheld/dot.slangp"));
        assert!(!rows(&default_choice("gbc"), "gbc").contains(&Row::Model));
    }

    #[test]
    fn tv_and_monitor_set_the_same_parameters() {
        let names = |screen| {
            let choice = Choice {
                tuning: Tuning {
                    screen,
                    ..default_tuning("snes")
                },
                ..default_choice("snes")
            };
            let mut names: Vec<String> = params(&choice).into_iter().map(|(n, _)| n).collect();
            names.sort();
            names
        };
        assert_eq!(names(0), names(1));
    }

    #[test]
    fn settings_pick_from_each_lines_choices() {
        let mut choice = default_choice("snes");
        assert_eq!(
            row_choices(Row::Style, "snes"),
            [
                "Sharp pixels",
                "Smooth",
                "Smoothed pixel art",
                "CRT",
                "VHS tape"
            ]
        );
        assert_eq!(row_selected(&choice, "snes", Row::Style), 3);
        select(&mut choice, "snes", Row::Mask, 2);
        assert_eq!(row_value(&choice, "snes", Row::Mask), "Strong");
        select(&mut choice, "snes", Row::Style, 0);
        assert_eq!(choice.look, Look::Sharp);
        select(&mut choice, "snes", Row::Dithering, 1);
        assert_eq!(row_value(&choice, "snes", Row::Dithering), "Off");
        assert_eq!(available("xbox"), [Look::Sharp, Look::Smooth]);
    }

    #[test]
    fn smooth_pixels_with_no_passes_are_drawn_plainly() {
        let choice = Choice {
            look: Look::Smooth,
            ..default_choice("ps2")
        };
        assert!(stages(&choice, "ps2", Path::new("shaders")).is_empty());
    }
}
