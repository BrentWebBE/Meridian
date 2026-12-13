//! Icons that apps give as a file path, loaded off the GTK thread.
//!
//! A notification may name any path as its icon. Opening a FIFO blocks
//! forever, `/dev/zero` never ends, and a small compressed image can unpack
//! to gigabytes. So the file is read on a worker thread, only if it is a
//! regular file of modest size, and decoded only if its pixel size is
//! modest too (issue #28). The GTK thread gets back a small RGBA image.

use std::{
    fs::File,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::mpsc,
};

use gtk::{gdk, gdk_pixbuf, glib, prelude::*};

/// Larger icon files are not read.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// Larger images (width or height in pixels) are not decoded.
const MAX_SIDE: i32 = 4096;
/// The most memory one decode may use.
const MAX_DECODED_BYTES: u64 = 4096 * 4096 * 4;
/// Decoded icons are scaled to fit this square (enough for the 20 px tile
/// at scale 3).
const ICON_PX: i32 = 64;
/// Requests waiting for the worker; more are dropped.
const QUEUE: usize = 32;
/// `O_NONBLOCK` on Linux: opening a FIFO must not wait for a writer.
const O_NONBLOCK: i32 = 0o4000;

/// A decoded icon, ready to become a texture on the GTK thread.
/// (`gdk_pixbuf::Pixbuf` may not cross threads; these plain bytes may.)
pub struct Pixels {
    width: i32,
    height: i32,
    stride: usize,
    has_alpha: bool,
    bytes: glib::Bytes,
}

impl Pixels {
    pub fn texture(&self) -> gdk::Texture {
        let format = if self.has_alpha { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride).upcast()
    }
}

/// The loader thread. `load` queues a path; the answer comes back on the
/// channel given to `start`, tagged with the notification id and path.
pub struct Loader {
    requests: mpsc::SyncSender<(u32, String)>,
}

impl Loader {
    pub fn start(results: async_channel::Sender<(u32, String, Option<Pixels>)>) -> Self {
        let (requests, queue) = mpsc::sync_channel::<(u32, String)>(QUEUE);
        std::thread::Builder::new()
            .name("notify-icons".into())
            .spawn(move || {
                for (id, path) in queue {
                    let pixels = load(Path::new(&path));
                    if results.send_blocking((id, path, pixels)).is_err() {
                        break; // the GTK side is gone
                    }
                }
            })
            .ok();
        Self { requests }
    }

    /// Ask for an icon. Returns false if the queue is full.
    pub fn load(&self, id: u32, path: &str) -> bool {
        self.requests.try_send((id, path.to_string())).is_ok()
    }
}

/// Read and decode one icon file, or `None` if it is not a usable image.
fn load(path: &Path) -> Option<Pixels> {
    let bytes = read_small_file(path)?;
    decode(&bytes)
}

fn read_small_file(path: &Path) -> Option<Vec<u8>> {
    let file = File::options().read(true).custom_flags(O_NONBLOCK).open(path).ok()?;
    // Check the file we opened, not the path: it could have been swapped.
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    // `take` stops at the limit even if the file grows while we read.
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes)
}

/// Decode an icon. PNG and JPEG go through the `image` crate, which reads
/// the pixel size from the header first and refuses huge images before
/// unpacking them. SVG goes to gdk-pixbuf, rendered straight at icon size.
/// Other formats are not shown.
///
/// Not gdk-pixbuf for raster images: since 2.44 it decodes through glycin,
/// which aborts the whole process on a large image (a 30000 x 30000 PNG,
/// "GBytes is too small to fit the pixbuf's declared width and height"),
/// before the `size-prepared` signal lets us say no.
fn decode(bytes: &[u8]) -> Option<Pixels> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    match reader.format() {
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg) => decode_raster(reader),
        _ if looks_like_svg(bytes) => decode_svg(bytes),
        _ => None,
    }
}

fn decode_raster(mut reader: image::ImageReader<std::io::Cursor<&[u8]>>) -> Option<Pixels> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE as u32);
    limits.max_image_height = Some(MAX_SIDE as u32);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let max = ICON_PX as u32;
    let image = if image.width() > max || image.height() > max { image.thumbnail(max, max) } else { image };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Pixels {
        width: i32::try_from(width).ok()?,
        height: i32::try_from(height).ok()?,
        stride: width as usize * 4,
        has_alpha: true,
        bytes: glib::Bytes::from_owned(rgba.into_raw()),
    })
}

/// An SVG file starts with an XML declaration, a comment or `<svg`.
fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    (text.starts_with("<?xml") || text.starts_with("<!--") || text.starts_with("<svg")) && text.contains("<svg")
}

fn decode_svg(bytes: &[u8]) -> Option<Pixels> {
    let loader = gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
    // A vector image is drawn at the size we ask for, whatever it declares.
    loader.connect_size_prepared(|loader, width, height| {
        let (width, height) = fit(width.max(1), height.max(1), ICON_PX);
        let (width, height) = if width < ICON_PX && height < ICON_PX { fit_up(width, height) } else { (width, height) };
        loader.set_size(width, height);
    });
    loader.write(bytes).ok()?;
    loader.close().ok()?;
    let pixbuf = loader.pixbuf()?;
    Some(Pixels {
        width: pixbuf.width(),
        height: pixbuf.height(),
        stride: usize::try_from(pixbuf.rowstride()).ok()?,
        has_alpha: pixbuf.has_alpha(),
        bytes: pixbuf.read_pixel_bytes(),
    })
}

/// Scale a small vector image up so its larger side is `ICON_PX`.
fn fit_up(width: i32, height: i32) -> (i32, i32) {
    let scale = f64::from(ICON_PX) / f64::from(width.max(height));
    let scaled = |side: i32| ((f64::from(side) * scale).round() as i32).clamp(1, ICON_PX);
    (scaled(width), scaled(height))
}

/// Scale (width, height) down to fit a `max` square, keeping the shape.
fn fit(width: i32, height: i32, max: i32) -> (i32, i32) {
    if width <= max && height <= max {
        return (width, height);
    }
    let scale = f64::from(max) / f64::from(width.max(height));
    let scaled = |side: i32| ((f64::from(side) * scale).round() as i32).max(1);
    (scaled(width), scaled(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_scaled_to_fit() {
        assert_eq!(fit(16, 16, 64), (16, 16));
        assert_eq!(fit(256, 128, 64), (64, 32));
        assert_eq!(fit(10, 4000, 64), (1, 64));
    }

    #[test]
    fn only_small_regular_files_are_read() {
        assert!(read_small_file(Path::new("/dev/zero")).is_none(), "not a regular file");
        assert!(read_small_file(Path::new("/nonexistent/icon.png")).is_none());
        let dir = std::env::temp_dir().join(format!("meridian-notify-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("fifo");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success());
        if made {
            assert!(read_small_file(&fifo).is_none(), "a FIFO must not block");
        }
        let big = dir.join("big");
        File::create(&big).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(read_small_file(&big).is_none(), "too large");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn huge_images_are_not_decoded() {
        // A PNG header claiming 100000 x 100000 pixels.
        let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 8, 8).unwrap();
        let mut png = pixbuf.save_to_bufferv("png", &[]).unwrap();
        png[16..20].copy_from_slice(&100_000u32.to_be_bytes()); // IHDR width
        png[20..24].copy_from_slice(&100_000u32.to_be_bytes()); // IHDR height
        let crc = crc32(&png[12..29]); // chunk type + data, so libpng accepts it
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(decode(&png).is_none());

        let small = pixbuf.save_to_bufferv("png", &[]).unwrap();
        let pixels = decode(&small).expect("a small PNG decodes");
        assert_eq!((pixels.width, pixels.height), (8, 8));
    }

    #[test]
    fn large_images_become_icon_sized() {
        let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 1000, 500).unwrap();
        let jpeg = pixbuf.save_to_bufferv("jpeg", &[]).unwrap();
        let pixels = decode(&jpeg).expect("a JPEG decodes");
        assert_eq!((pixels.width, pixels.height), (64, 32));
        assert_eq!(pixels.bytes.len(), 64 * 32 * 4);
    }

    #[test]
    fn svg_is_drawn_at_icon_size() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30000" height="30000"><rect width="30000" height="30000" fill="red"/></svg>"#;
        let pixels = decode(svg).expect("an SVG decodes");
        assert_eq!((pixels.width, pixels.height), (64, 64));
        assert!(decode(b"just some text").is_none(), "unknown formats are not shown");
    }

    /// The CRC-32 that PNG chunks carry.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
}
