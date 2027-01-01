//! Accent colour from album art. The rule is in `halo_backend::looks`; the
//! theme turns it into `primary` (see `theme::t`), clamping lightness for the
//! light / dark background.

use halo_backend::looks;
use iced::Color;

/// Load `path`, shrink it and pick its accent. `None`: unreadable, or no
/// vivid colour (the caller falls back to Halo's default accent).
pub fn from_path(path: &str) -> Option<Color> {
    let img = image::open(crate::thumbs::ensure(path, crate::thumbs::SMALL)).ok()?;
    from_image(&img.thumbnail(64, 64).into_rgba8())
}

pub fn from_image(img: &image::RgbaImage) -> Option<Color> {
    looks::vivid(img).map(|[r, g, b]| Color::from_rgb(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn solid(w: u32, h: u32, c: [u8; 3]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([c[0], c[1], c[2], 255]))
    }

    fn hue(c: Color) -> f32 {
        crate::theme::to_hsl(c).0
    }

    #[test]
    fn red_cover_gives_red() {
        let c = from_image(&solid(64, 64, [200, 30, 40])).unwrap();
        assert!(hue(c) < 10.0 || hue(c) > 350.0, "{c:?}");
    }

    #[test]
    fn grey_and_black_covers_give_none() {
        assert_eq!(from_image(&solid(64, 64, [128, 128, 128])), None);
        assert_eq!(from_image(&solid(64, 64, [5, 5, 8])), None);
        assert_eq!(from_image(&solid(64, 64, [250, 250, 250])), None);
        assert_eq!(from_image(&RgbaImage::new(8, 8)), None); // fully transparent
    }

    #[test]
    fn vivid_patch_beats_dull_background() {
        // Mostly dark grey-brown with a bright blue square.
        let mut img = solid(64, 64, [60, 55, 50]);
        for y in 20..36 {
            for x in 20..36 {
                img.put_pixel(x, y, Rgba([30, 120, 230, 255]));
            }
        }
        let c = from_image(&img).unwrap();
        assert!((200.0..230.0).contains(&hue(c)), "{c:?}");
    }

    #[test]
    fn tiny_speck_of_colour_is_ignored() {
        let mut img = solid(64, 64, [128, 128, 128]);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        assert_eq!(from_image(&img), None);
    }

    #[test]
    fn readable_and_on_keep_contrast() {
        use crate::theme::{on, readable, to_hsl, WHITE};
        let navy = Color::from_rgb8(10, 20, 90);
        let (h0, _, _) = to_hsl(navy);
        // On dark: lifted to a readable lightness, hue kept.
        let d = readable(navy, true);
        let (h1, _, l1) = to_hsl(d);
        assert!((0.549..=0.721).contains(&l1), "{l1}"); // float round trip
        assert!((h0 - h1).abs() < 1.0);
        // On light: a pale yellow gets darkened.
        let (_, _, l2) = to_hsl(readable(Color::from_rgb8(255, 250, 180), false));
        assert!((0.359..=0.481).contains(&l2), "{l2}");
        // Button text: white on dark fills, black on light ones.
        assert_eq!(on(Color::from_rgb8(20, 40, 120)), WHITE);
        assert_ne!(on(Color::from_rgb8(250, 230, 120)), WHITE);
    }
}
