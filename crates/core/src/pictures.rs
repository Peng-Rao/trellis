//! Pictures the user puts in a question to the assistant, made small enough
//! to send and to keep with the chat.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage};

/// The longest side a picture is sent with. Models scale larger ones down.
const MAX_EDGE: u32 = 2000;
/// The most bytes of one picture: providers refuse those of 5 MB, which they
/// are sooner once written as text.
const MAX_BYTES: usize = 3_500_000;
/// The largest file worth reading.
const MAX_FILE: u64 = 100_000_000;
/// The most pictures in one question.
pub const MAX: usize = 10;

#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// `image/png` or `image/jpeg`.
    pub mime: String,
    pub data: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h, bytes) = (self.width, self.height, self.data.len());
        write!(f, "Picture({}, {w}×{h}, {bytes} bytes)", self.mime)
    }
}

impl Picture {
    /// A picture from a PNG, JPEG, WebP or GIF (its first frame). A PNG that
    /// is small enough stays as it is; others are written anew, without what
    /// else a camera noted in them, like the place. Slow.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let format = reader.format()?;
        let mut decoder = reader.into_decoder().ok()?;
        let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(turn);
        let large = image.width().max(image.height()) > MAX_EDGE;
        if format == ImageFormat::Png && !large && bytes.len() <= MAX_BYTES {
            return Some(Self::of("image/png", bytes.into(), &image));
        }
        if large {
            image = image.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Triangle);
        }
        if format != ImageFormat::Jpeg {
            let mut png = Vec::new();
            DynamicImage::from(image.to_rgba8())
                .write_to(Cursor::new(&mut png), ImageFormat::Png)
                .ok()?;
            if png.len() <= MAX_BYTES {
                return Some(Self::of("image/png", png, &image));
            }
        }
        let paper = on_white(&image);
        let jpeg = [90, 75, 50].into_iter().find_map(|quality| {
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, quality)
                .encode_image(&paper)
                .ok()?;
            (jpeg.len() <= MAX_BYTES).then_some(jpeg)
        })?;
        Some(Self::of("image/jpeg", jpeg, &image))
    }

    /// The picture in a file.
    pub fn open(path: &Path) -> Option<Self> {
        let size = std::fs::metadata(path).ok()?.len();
        if size > MAX_FILE {
            return None;
        }
        Self::new(&std::fs::read(path).ok()?)
    }

    /// Whether a file is a picture [`Picture::open`] can read, by its name.
    pub fn is_one(path: &Path) -> bool {
        let extension = path.extension().and_then(|e| e.to_str());
        extension.is_some_and(|e| {
            ["png", "jpg", "jpeg", "webp", "gif"]
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
    }

    fn of(mime: &str, data: Vec<u8>, image: &DynamicImage) -> Self {
        Self {
            mime: mime.into(),
            data: data.into(),
            width: image.width(),
            height: image.height(),
        }
    }

    /// Its width, height and RGBA pixels, no side longer than `edge`. Slow.
    pub fn pixels(&self, edge: u32) -> Option<(u32, u32, Vec<u8>)> {
        let mut image = image::load_from_memory(&self.data).ok()?;
        if image.width().max(image.height()) > edge {
            image = image.thumbnail(edge, edge);
        }
        let rgba = image.into_rgba8();
        Some((rgba.width(), rgba.height(), rgba.into_raw()))
    }

    pub(crate) fn base64(&self) -> String {
        STANDARD.encode(&self.data)
    }
}

/// An image without its transparency, which JPEG has none of.
fn on_white(image: &DynamicImage) -> RgbImage {
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over = |c: u8| {
            let (c, a) = (u32::from(c), u32::from(a));
            ((c * a + 255 * (255 - a)) / 255) as u8
        };
        Rgb([over(r), over(g), over(b)])
    })
}

/// Whether what is copied along with a picture is only its address, as
/// browsers do, and no text of its own.
pub fn is_address(text: &str) -> bool {
    let text = text.trim();
    let schemes = ["http://", "https://", "file://", "data:image/"];
    !text.contains(char::is_whitespace) && schemes.iter().any(|s| text.starts_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn encoded(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        let image = DynamicImage::from(image.clone());
        let image = match format {
            ImageFormat::Jpeg => DynamicImage::from(image.to_rgb8()),
            _ => image,
        };
        image
            .write_to(Cursor::new(&mut out), format)
            .expect("an encoded picture");
        out
    }

    #[test]
    fn a_small_png_stays_as_it_is() {
        let png = encoded(
            &RgbaImage::from_pixel(30, 20, Rgba([1, 2, 3, 255])),
            ImageFormat::Png,
        );
        let p = Picture::new(&png).unwrap();
        assert_eq!((p.mime.as_str(), p.width, p.height), ("image/png", 30, 20));
        assert_eq!(&*p.data, &png[..]);
        assert_eq!(p.pixels(15).unwrap().0, 15);
        assert_eq!(p.pixels(99).unwrap().2.len(), 30 * 20 * 4);
        assert_eq!(Picture::new(b"no picture"), None);
    }

    #[test]
    fn large_pictures_are_made_smaller() {
        let wide = RgbaImage::from_pixel(5000, 100, Rgba([9, 9, 9, 255]));
        let p = Picture::new(&encoded(&wide, ImageFormat::Png)).unwrap();
        assert_eq!((p.width, p.height), (MAX_EDGE, 40));
        assert_eq!(p.pixels(MAX_EDGE).unwrap().0, MAX_EDGE);
        // Noise, which PNG can't make small.
        let mut seed = 1u32;
        let noise = RgbaImage::from_fn(1600, 1200, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [r, g, b, _] = seed.to_be_bytes();
            Rgba([r, g, b, 255])
        });
        let p = Picture::new(&encoded(&noise, ImageFormat::Png)).unwrap();
        assert_eq!(p.mime, "image/jpeg");
        assert!(p.data.len() <= MAX_BYTES);
    }

    #[test]
    fn a_photo_stays_a_jpeg_and_others_become_png() {
        let image = RgbaImage::from_pixel(40, 40, Rgba([200, 10, 10, 255]));
        let kind = |format| Picture::new(&encoded(&image, format)).unwrap().mime;
        assert_eq!(kind(ImageFormat::Jpeg), "image/jpeg");
        assert_eq!(kind(ImageFormat::WebP), "image/png");
        assert_eq!(kind(ImageFormat::Gif), "image/png");
        // Clear parts come out white, not black.
        let clear = DynamicImage::from(RgbaImage::new(1, 1));
        assert_eq!(on_white(&clear).get_pixel(0, 0).0, [255; 3]);
    }

    #[test]
    fn tells_pictures_and_their_addresses_from_others() {
        assert!(Picture::is_one(Path::new("/a/Figure 1.PNG")));
        assert!(!Picture::is_one(Path::new("/a/paper.pdf")));
        assert!(is_address(" https://example.org/a.png\n"));
        assert!(!is_address("see https://example.org/a.png"));
        assert!(!is_address("Table 1"));
    }
}
