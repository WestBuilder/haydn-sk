//! The picture the phone's own system shows for its owner, read from the
//! user's photo and cut to the circle the pages draw it in.

use anyhow::{anyhow, ensure, Context, Result};
use std::path::Path;

/// A square picture, its pixels already cut to a circle: what lies outside the
/// circle is left transparent, so a page lays it over its card as it is.
#[derive(Clone, Debug)]
pub struct Avatar {
    /// The side of the square, in pixels.
    pub size: u32,
    /// `size * size` pixels of RGBA, row by row.
    pub rgba: Vec<u8>,
}

impl PartialEq for Avatar {
    /// Two of these are told apart without reading their pixels: a picture is
    /// read once, and the pages ask whether it has come, not what it shows.
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size && self.rgba.len() == other.rgba.len() && self.rgba.as_ptr() == other.rgba.as_ptr()
    }
}

impl Avatar {
    /// Read the picture at `path` and cut it to a circle `size` pixels across.
    ///
    /// The phone keeps its owner's picture as a JPEG; the pages also take a
    /// PNG, since what a phone saves it as is not theirs to choose.
    pub fn read(path: &Path, size: u32) -> Result<Avatar> {
        ensure!(size > 0, "a picture of no width");
        let meta = std::fs::symlink_metadata(path)?;
        ensure!(meta.is_file() && meta.len() <= 4 << 20 && size <= 512, "picture limit");
        let bytes = std::fs::read(path).with_context(|| format!("open {}", path.display()))?;
        let (pixels, w, h, channels) = match bytes.as_slice() {
            [0xFF, 0xD8, ..] => jpeg(&bytes, path)?,
            [0x89, b'P', b'N', b'G', ..] => png(&bytes, path)?,
            _ => anyhow::bail!("{} is neither a JPEG nor a PNG", path.display()),
        };
        let rgba = cut(&pixels, w, h, channels, size);
        Ok(Avatar { size, rgba })
    }
}

/// A PNG's pixels, normalized to eight bits a channel.
fn png(bytes: &[u8], path: &Path) -> Result<(Vec<u8>, u32, u32, usize)> {
    let _ = path;
    {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        // The phone's own picture is whatever it was saved as; the pages want
        // RGBA and nothing else.
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().with_context(|| format!("read {}", path.display()))?;
        ensure!(reader.output_buffer_size() <= 16 << 20, "PNG too large");
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).with_context(|| format!("read {}", path.display()))?;
        let (w, h) = (info.width, info.height);
        ensure!(w > 0 && h > 0, "{} is a picture of no size", path.display());
        let channels = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Grayscale => 1,
            other => anyhow::bail!("{} is a picture of {other:?}, which a page cannot show", path.display()),
        };
        Ok((buf, w, h, channels))
    }
}

/// A JPEG's pixels, as three channels.
fn jpeg(bytes: &[u8], path: &Path) -> Result<(Vec<u8>, u32, u32, usize)> {
    let mut decoder = zune_jpeg::JpegDecoder::new(bytes);
    // The decoder's own errors are not std ones, so they are said as they come.
    decoder.decode_headers().map_err(|e| anyhow!("read {}: {e:?}", path.display()))?;
    let (w, h) = decoder.dimensions().ok_or_else(|| anyhow!("{} is a picture of no size", path.display()))?;
    ensure!(w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= 4_194_304, "JPEG too large");
    let mut pixels = decoder.decode().map_err(|e| anyhow!("read {}: {e:?}", path.display()))?;
    // A four-channel picture is cut down to three: a page wants a picture, not
    // the two bytes per pixel the phone's own saved alongside.
    if pixels.len() == w as usize * h as usize * 4 {
        let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
        for px in pixels.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
        pixels = rgb;
    }
    ensure!(
        pixels.len() == w as usize * h as usize * 3,
        "{} is a picture of {} bytes, which is not a size",
        path.display(),
        pixels.len()
    );
    Ok((pixels, w as u32, h as u32, 3))
}

/// The picture scaled to `size` square, its corners taken off: each pixel of
/// the square is read from the one under it in the picture, and left clear when
/// it falls outside the circle.
fn cut(src: &[u8], w: u32, h: u32, channels: usize, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let radius = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            // The picture is square in practice, but one that is not is read
            // across its own width and height.
            let sx = ((x as u64 * w as u64) / size as u64) as u32;
            let sy = ((y as u64 * h as u64) / size as u64) as u32;
            let at = ((sy.min(h - 1) * w + sx.min(w - 1)) as usize) * channels;
            let into = ((y * size + x) * 4) as usize;
            let (r, g, b, a) = match channels {
                4 => (src[at], src[at + 1], src[at + 2], src[at + 3]),
                3 => (src[at], src[at + 1], src[at + 2], 255),
                2 => (src[at], src[at], src[at], src[at + 1]),
                _ => (src[at], src[at], src[at], 255),
            };
            out[into] = r;
            out[into + 1] = g;
            out[into + 2] = b;
            out[into + 3] = a;
        }
    }
    out
}

/// Only trust the value attribute of the named setting. Package names and
/// neighbouring strings (e.g. com.xiaomi.bluetooth) are not a phone name.
pub fn name_from_settings(data:&[u8]) -> Option<String> {
    if data.len() > 4<<20 { return None; }
    let doc=roxmltree::Document::parse(std::str::from_utf8(data).ok()?).ok()?;
    for key in ["device_name", "bluetooth_name"] {
        for node in doc.descendants().filter(|n|n.has_tag_name("setting") && n.attribute("name")==Some(key)) {
            let Some(name)=node.attribute("value").map(str::trim) else { continue };
            if name.is_empty() || name.chars().count()>48 || name.chars().any(char::is_control)
                || ["com.","org.","android.","net."].iter().any(|s|name.starts_with(s)) {continue}
            return Some(name.to_owned());
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn name_must_be_a_value_not_the_bluetooth_package() {
        assert_eq!(name_from_settings(br#"<settings><setting name="bluetooth_name" package="com.xiaomi.bluetooth" value="K40"/></settings>"#).as_deref(),Some("K40"));
        assert_eq!(name_from_settings(br#"<setting name="device_name" value="com.xiaomi.bluetooth"/>"#),None);
        assert_eq!(name_from_settings(b"bluetooth_name com.xiaomi.bluetooth"),None);
    }
    #[test]
    fn avatar_circle_keeps_transparent_corners() {
        let picture=cut(&[20,30,40],1,1,3,10);
        assert_eq!(picture[3],0);
        assert_eq!(&picture[220..224], &[20,30,40,255]);
    }
}
