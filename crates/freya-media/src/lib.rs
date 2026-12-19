//! Music files and what is in and around them, for Freya and Freya Server alike: finding
//! playable files, their tags and CUE sheets, playlist entries and files, covers, and pictures
//! of artists, found online and kept with their thumbnails.

pub mod artist_image;
pub mod cover;
pub mod cue;
pub mod entry;
pub mod files;
pub mod pictures;
pub mod playlist_file;
pub mod tags;
pub mod thumbnails;

pub use entry::Entry;
pub use tags::{TagInfo, TagLoader, read_tags};

/// A picture in `bytes`, a JPEG or a PNG, decoded within bounds: no wider or higher than
/// 12,000 pixels, of at most 40 million in all, nor needing more than 256 MB for what it gives.
/// Pictures come from files others may have written, from servers and from the internet: one
/// small as a file and huge decoded cannot take the memory. Only a few are decoded at once,
/// whoever asks: many asked for together, each as large as the bounds allow, cannot take it
/// either.
pub fn decode_picture(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    // Its size from its head first, before anything is set aside for it.
    picture_dimensions(bytes)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(picture_limits());
    let _decoding = DECODES.enter();
    reader.decode()
}

/// Crops `picture` into a `size × size` square framed for portraits: horizontally centered on
/// landscape images, and top-aligned on tall portrait images so heads and faces are not clipped.
pub fn crop_portrait(
    picture: &image::DynamicImage,
    size: u32,
    filter: image::imageops::FilterType,
) -> image::DynamicImage {
    let (w, h) = (picture.width(), picture.height());
    if w == 0 || h == 0 {
        return picture.resize_exact(size, size, filter);
    }
    let side = w.min(h);
    let x = (w - side) / 2;
    picture
        .crop_imm(x, 0, side, side)
        .resize_exact(size, size, filter)
}

/// The most pixels a picture has: a cover scanned at 6,000 by 6,000 fits. The bound on what
/// decoding gives does not count what a decoder sets aside for itself while it works, which
/// for a JPEG is twice the picture again; this bounds both.
const MOST_PIXELS: u64 = 40_000_000;

/// How many pictures are decoded at once at most, in all: each may take 256 MB.
const DECODES_AT_ONCE: usize = 6;

static DECODES: Gate = Gate::new(DECODES_AT_ONCE);

/// Lets so many through at once; the rest wait their turn.
struct Gate {
    free: std::sync::Mutex<usize>,
    changed: std::sync::Condvar,
}

impl Gate {
    const fn new(at_once: usize) -> Self {
        Self {
            free: std::sync::Mutex::new(at_once),
            changed: std::sync::Condvar::new(),
        }
    }

    /// Waits for a place, held until what is returned is dropped.
    fn enter(&self) -> Through<'_> {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while *free == 0 {
            free = self.changed.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        *free -= 1;
        Through(self)
    }
}

/// A place through a [`Gate`], given back when dropped.
struct Through<'a>(&'a Gate);

impl Drop for Through<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.0.changed.notify_one();
    }
}

/// How wide and high the picture in `bytes` is, read from its head alone: an error for what is
/// not a picture Freya decodes, or one beyond the bounds [`decode_picture`] decodes within. So
/// bytes can be checked to be a picture before they are kept, without decoding them.
pub fn picture_dimensions(bytes: &[u8]) -> image::ImageResult<(u32, u32)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    // What a program built with other decoders too could read is still not a picture here:
    // the bounds were made for these two.
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Jpeg | image::ImageFormat::Png)
    ) {
        return Err(image::ImageError::Unsupported(
            image::error::UnsupportedError::from_format_and_kind(
                image::error::ImageFormatHint::Unknown,
                image::error::UnsupportedErrorKind::Format(image::error::ImageFormatHint::Unknown),
            ),
        ));
    }
    let limits = picture_limits();
    reader.limits(limits.clone());
    let (width, height) = reader.into_dimensions()?;
    limits.check_dimensions(width, height)?;
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(image::error::LimitErrorKind::DimensionError),
        ));
    }
    Ok((width, height))
}

/// The bounds a picture is decoded within.
fn picture_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_portrait_keeps_top_of_tall_images_and_center_of_wide_images() {
        // Tall portrait: top half red, bottom half blue -> square crop must be all red.
        let mut tall = image::RgbImage::new(20, 40);
        for (x, y, p) in tall.enumerate_pixels_mut() {
            let _ = x;
            *p = if y < 20 {
                image::Rgb([220, 20, 20])
            } else {
                image::Rgb([20, 20, 220])
            };
        }
        let cropped = crop_portrait(
            &image::DynamicImage::ImageRgb8(tall),
            10,
            image::imageops::FilterType::Nearest,
        )
        .to_rgb8();
        assert_eq!(cropped.dimensions(), (10, 10));
        assert_eq!(cropped.get_pixel(5, 5), &image::Rgb([220, 20, 20]));

        // Wide landscape: left/right blue, middle square green -> crop must be all green.
        let mut wide = image::RgbImage::new(40, 20);
        for (x, _y, p) in wide.enumerate_pixels_mut() {
            *p = if (10..30).contains(&x) {
                image::Rgb([20, 220, 20])
            } else {
                image::Rgb([20, 20, 220])
            };
        }
        let cropped = crop_portrait(
            &image::DynamicImage::ImageRgb8(wide),
            10,
            image::imageops::FilterType::Nearest,
        )
        .to_rgb8();
        assert_eq!(cropped.dimensions(), (10, 10));
        assert_eq!(cropped.get_pixel(5, 5), &image::Rgb([20, 220, 20]));
    }

    #[test]
    fn only_pictures_within_bounds_have_dimensions() {
        let mut png = Vec::new();
        image::RgbImage::from_pixel(30, 20, image::Rgb([1, 2, 3]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(picture_dimensions(&png).unwrap(), (30, 20));
        assert!(picture_dimensions(b"not a picture").is_err());
        assert!(picture_dimensions(b"").is_err());
        // A head that says it is huge, read without decoding it.
        let mut huge = png.clone();
        // PNG's IHDR: width and height are the 4 bytes each at 16 and 20.
        huge[16..20].copy_from_slice(&30_000u32.to_be_bytes());
        assert!(picture_dimensions(&huge).is_err());
        // Each side within bounds, but too many pixels in all: 10,000 by 10,000.
        let mut large = png.clone();
        large[16..20].copy_from_slice(&10_000u32.to_be_bytes());
        large[20..24].copy_from_slice(&10_000u32.to_be_bytes());
        assert!(picture_dimensions(&large).is_err());
        assert!(decode_picture(&large).is_err());
        assert!(decode_picture(&png).is_ok());
        // A picture of another kind is none, whatever decoders the program was built with:
        // a GIF's head.
        assert!(picture_dimensions(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;").is_err());
    }

    #[test]
    fn a_gate_lets_so_many_through_at_once() {
        let gate = Gate::new(2);
        let first = gate.enter();
        let second = gate.enter();
        assert_eq!(*gate.free.lock().unwrap(), 0);
        let (tell, told) = std::sync::mpsc::channel();
        let waiting = std::thread::scope(|threads| {
            threads.spawn(|| {
                let _third = gate.enter();
                tell.send(()).unwrap();
            });
            // Held up until a place is given back.
            let early = told.recv_timeout(std::time::Duration::from_millis(200));
            drop(first);
            let late = told.recv_timeout(std::time::Duration::from_secs(5));
            (early.is_err(), late.is_ok())
        });
        assert_eq!(waiting, (true, true));
        drop(second);
        assert_eq!(*gate.free.lock().unwrap(), 2);
    }
}
