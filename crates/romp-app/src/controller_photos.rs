//! Physical button centres in the bundled 960-pixel-wide controller photographs.
use crate::input::*;

pub struct Photo {
    bytes: &'static [u8],
    points: &'static [(u32, i32, i32)],
}

impl Photo {
    pub fn image(&self) -> slint::Image {
        let pixels = image::load_from_memory_with_format(self.bytes, image::ImageFormat::Jpeg)
            .expect("valid bundled controller photograph")
            .to_rgb8();
        let buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
        );
        slint::Image::from_rgb8(buffer)
    }

    pub fn point(&self, button: u32) -> Option<(i32, i32)> {
        self.points
            .iter()
            .find(|p| p.0 == button)
            .map(|p| (p.1, p.2))
    }
}

macro_rules! photo {
    ($file:literal, $( $button:ident: ($x:literal, $y:literal) ),+ $(,)?) => {
        &Photo {
            bytes: include_bytes!(concat!("../ui/controllers/", $file, ".jpg")),
            points: &[$(($button, $x, $y)),+],
        }
    };
}

pub fn for_console(console: &str) -> Option<&'static Photo> {
    Some(match console {
        "nes" => photo!("nes",
            UP: (184, 243),
            DOWN: (184, 345),
            LEFT: (132, 294),
            RIGHT: (236, 294),
            SELECT: (387, 339),
            START: (505, 339),
            B: (662, 340),
            A: (780, 340),
        ),
        "snes" => photo!("snes",
            UP: (250, 201),
            DOWN: (222, 291),
            LEFT: (191, 235),
            RIGHT: (278, 256),
            SELECT: (385, 310),
            START: (472, 334),
            Y: (623, 343),
            X: (721, 302),
            B: (684, 421),
            A: (782, 380),
            L: (249, 90),
            R: (759, 220),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn photographs_place_distinct_targets_inside_the_image() {
        for slug in
            crate::cores::all_platforms().chain([crate::rpcs3::PLATFORM, crate::xemu::PLATFORM])
        {
            let Some(photo) = for_console(slug) else {
                continue;
            };
            let pixels = image::load_from_memory(photo.bytes).unwrap();
            let buttons = crate::controllers::buttons(slug);
            let mut used = HashSet::new();
            for &(id, x, y) in photo.points {
                assert!(
                    buttons.iter().any(|b| b.0 == id),
                    "{slug}: unknown button {id}"
                );
                assert!(used.insert((x, y)), "{slug}: duplicate position");
                assert_eq!(photo.point(id), Some((x, y)), "{slug}: duplicate button");
                assert!(
                    (0..pixels.width() as i32).contains(&x)
                        && (0..pixels.height() as i32).contains(&y),
                    "{slug}: point outside photo"
                );
            }
        }
    }
}
