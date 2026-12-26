//! Preparing pictures for a page: small enough to send, turned, or cropped.
use image::{DynamicImage, ImageFormat, codecs::jpeg::JpegEncoder};
use std::io::Cursor;

/// The service takes about 4 MB at a time; this leaves room for more pictures.
pub const LIMIT: usize = 1_500_000;
const LONGEST: u32 = 2200;

fn load(data: &[u8]) -> Option<DynamicImage> {
    // Refuse pictures that would fill the memory.
    let mut r = image::ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
    let mut l = image::Limits::default();
    l.max_alloc = Some(600 << 20);
    r.limits(l);
    r.decode().ok()
}

/// PNG where that is small or has see-through parts, JPEG otherwise.
fn save(p: &DynamicImage) -> Option<Vec<u8>> {
    let clear = p.color().has_alpha() && p.to_rgba8().pixels().any(|p| p.0[3] < 250);
    let mut png = Cursor::new(vec![]);
    p.write_to(&mut png, ImageFormat::Png).ok()?;
    let png = png.into_inner();
    if png.len() < 300_000 || (clear && png.len() <= LIMIT) {
        return Some(png);
    }
    // See-through parts become white paper.
    let mut flat = image::RgbaImage::from_pixel(p.width(), p.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &p.to_rgba8(), 0, 0);
    let mut jpg = vec![];
    let flat = DynamicImage::from(flat).to_rgb8();
    JpegEncoder::new_with_quality(&mut jpg, 86).encode_image(&flat).ok()?;
    Some(if clear || jpg.len() < png.len() { jpg } else { png })
}

/// The picture itself when it can be sent as it is, or a smaller one.
/// Nothing if this is not a picture.
pub fn fit(data: Vec<u8>) -> Option<Vec<u8>> {
    let known = matches!(image::guess_format(&data).ok()?, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif);
    if known && data.len() <= LIMIT {
        return Some(data);
    }
    let mut p = load(&data)?;
    loop {
        if p.width().max(p.height()) > LONGEST {
            p = p.resize(LONGEST, LONGEST, image::imageops::FilterType::CatmullRom);
        }
        let out = save(&p)?;
        if out.len() <= LIMIT || p.width().max(p.height()) < 400 {
            return Some(out);
        }
        p = p.resize(p.width() * 3 / 4, p.height() * 3 / 4, image::imageops::FilterType::CatmullRom);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Left,
    Right,
    /// Left, top, right and bottom as parts of the whole, 0 to 1.
    Crop(f32, f32, f32, f32),
}

pub fn change(data: &[u8], c: Change) -> Option<Vec<u8>> {
    let p = load(data)?;
    let p = match c {
        Change::Left => p.rotate270(),
        Change::Right => p.rotate90(),
        Change::Crop(l, t, r, b) => {
            let at = |v: f32, n: u32| (v.clamp(0.0, 1.0) * n as f32).round() as u32;
            let (x, y) = (at(l, p.width()), at(t, p.height()));
            let (w, h) = (at(r, p.width()).saturating_sub(x), at(b, p.height()).saturating_sub(y));
            if w == 0 || h == 0 {
                return None;
            }
            p.crop_imm(x, y, w, h)
        }
    };
    fit(save(&p)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(p: DynamicImage) -> Vec<u8> {
        let mut c = Cursor::new(vec![]);
        p.write_to(&mut c, ImageFormat::Png).unwrap();
        c.into_inner()
    }
    /// Noise, which does not compress.
    fn noise(w: u32, h: u32) -> Vec<u8> {
        let mut n = 1u32;
        png(image::RgbImage::from_fn(w, h, |_, _| {
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            image::Rgb([(n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8])
        })
        .into())
    }

    #[test]
    fn small_pictures_are_left_alone_and_large_ones_shrink() {
        let small = png(DynamicImage::new_rgb8(20, 10));
        assert_eq!(fit(small.clone()), Some(small));
        let large = noise(1400, 900);
        assert!(large.len() > LIMIT);
        let out = fit(large).unwrap();
        assert!(out.len() <= LIMIT, "{}", out.len());
        let p = load(&out).unwrap();
        assert!((p.width() as f32 / p.height() as f32 - 1400.0 / 900.0).abs() < 0.02);
        assert_eq!(fit(b"no picture".to_vec()), None);
    }

    #[test]
    fn pictures_turn_and_crop() {
        let mut p = image::RgbImage::new(40, 20);
        p.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        let data = png(p.into());
        let right = load(&change(&data, Change::Right).unwrap()).unwrap().to_rgb8();
        assert_eq!((right.dimensions(), right.get_pixel(19, 0).0), ((20, 40), [255, 0, 0]));
        let left = load(&change(&data, Change::Left).unwrap()).unwrap().to_rgb8();
        assert_eq!((left.dimensions(), left.get_pixel(0, 39).0), ((20, 40), [255, 0, 0]));
        let part = load(&change(&data, Change::Crop(0.0, 0.0, 0.5, 0.25)).unwrap()).unwrap();
        assert_eq!((part.width(), part.height(), part.to_rgb8().get_pixel(0, 0).0), (20, 5, [255, 0, 0]));
        assert_eq!(change(&data, Change::Crop(0.5, 0.0, 0.5, 1.0)), None);
    }
}
