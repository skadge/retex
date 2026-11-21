//! PNG: size and resolution, and decoding for embedding.

use crate::{Error, Info, Kind};

/// Decoded pixels ready to be written as a PDF image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Colour components per pixel: 1 (gray), 3 (RGB) or 4 (CMYK).
    pub components: u8,
    /// Bits per component: 8 or 16.
    pub bits: u8,
    /// Samples, row by row, big-endian for 16 bits.
    pub data: Vec<u8>,
    /// The alpha channel (same bit depth), if the image has one.
    pub alpha: Option<Vec<u8>>,
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Reads the size and the resolution (`pHYs`, if in pixels per metre).
pub fn probe(data: &[u8]) -> Result<Info, Error> {
    let bad = || Error::Malformed("damaged PNG file".into());
    // The signature (8 bytes), then IHDR: length, type, width, height.
    if data.get(12..16) != Some(b"IHDR") {
        return Err(bad());
    }
    let width = be32(data, 16).ok_or_else(bad)?;
    let height = be32(data, 20).ok_or_else(bad)?;
    let (mut x_dpi, mut y_dpi) = (0, 0);
    let mut pos = 8;
    while let Some(len) = be32(data, pos) {
        let kind = data.get(pos + 4..pos + 8).ok_or_else(bad)?;
        if kind == b"pHYs" {
            let body = pos + 8;
            let (px, py) = (be32(data, body), be32(data, body + 4));
            if let (Some(px), Some(py), Some(&1)) = (px, py, data.get(body + 8)) {
                let dpi = |ppm: u32| (f64::from(ppm) * 0.0254).round() as u32;
                (x_dpi, y_dpi) = (dpi(px), dpi(py));
            }
        }
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        pos += 12 + len as usize;
    }
    Ok(Info {
        kind: Kind::Png,
        width_px: width,
        height_px: height,
        x_dpi,
        y_dpi,
        pages: 1,
        bbox: None,
        warnings: Vec::new(),
        rotate: 0,
        pdf_version: None,
    })
}

/// A PNG whose compressed data can go into the PDF unchanged: the IDAT
/// stream is a zlib stream of PNG-predicted rows, which PDF's
/// `/FlateDecode` filter with `/Predictor 15` reads directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Colour components: 1 (gray or palette index) or 3 (RGB).
    pub colors: u8,
    /// Bits per component (1, 2, 4, 8 or 16).
    pub bits: u8,
    /// The RGB palette of an indexed image.
    pub palette: Option<Vec<u8>>,
    /// The concatenated IDAT data.
    pub idat: Vec<u8>,
}

/// How a PNG is embedded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Embed {
    /// The compressed data is copied (fast path).
    Copy(Copy),
    /// The image had to be decoded (transparency or interlacing).
    Raster(Raster),
}

/// What the chunks of a PNG say about how to embed it.
struct Plan<'a> {
    width: u32,
    height: u32,
    bits: u8,
    color_type: u8,
    interlaced: bool,
    palette: Option<&'a [u8]>,
    transparency: bool,
    idat: Vec<&'a [u8]>,
}

impl Plan<'_> {
    /// Colour components of the copied data (0: has an alpha channel).
    fn colors(&self) -> u8 {
        match self.color_type {
            0 | 3 => 1,
            2 => 3,
            _ => 0,
        }
    }

    fn needs_decoding(&self) -> bool {
        self.interlaced
            || self.transparency
            || self.colors() == 0
            || (self.color_type == 3 && self.palette.is_none())
    }
}

fn plan(data: &[u8]) -> Result<Plan<'_>, Error> {
    let bad = || Error::Malformed("damaged PNG file".into());
    if data.get(12..16) != Some(b"IHDR") {
        return Err(bad());
    }
    let mut p = Plan {
        width: be32(data, 16).ok_or_else(bad)?,
        height: be32(data, 20).ok_or_else(bad)?,
        bits: *data.get(24).ok_or_else(bad)?,
        color_type: *data.get(25).ok_or_else(bad)?,
        interlaced: *data.get(28).ok_or_else(bad)? != 0,
        palette: None,
        transparency: false,
        idat: Vec::new(),
    };
    let mut pos = 8;
    while let Some(len) = be32(data, pos) {
        let len = len as usize;
        let kind = data.get(pos + 4..pos + 8).ok_or_else(bad)?;
        let body = data.get(pos + 8..pos + 8 + len).ok_or_else(bad)?;
        match kind {
            b"PLTE" => p.palette = Some(body),
            b"tRNS" => p.transparency = true,
            b"IDAT" => p.idat.push(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    Ok(p)
}

/// Whether [`embed`] has to decode the image (transparency, interlacing):
/// the costly case, worth caching.
pub fn needs_decoding(data: &[u8]) -> Result<bool, Error> {
    plan(data).map(|p| p.needs_decoding())
}

/// Prepares a PNG for embedding, copying its compressed data whenever the
/// PDF can use it as is: no interlacing and no transparency.
pub fn embed(data: &[u8]) -> Result<Embed, Error> {
    let p = plan(data)?;
    if p.needs_decoding() {
        return decode(data).map(Embed::Raster);
    }
    Ok(Embed::Copy(Copy {
        width: p.width,
        height: p.height,
        colors: p.colors(),
        bits: p.bits,
        palette: if p.color_type == 3 {
            p.palette.map(<[u8]>::to_vec)
        } else {
            None
        },
        idat: p.idat.concat(),
    }))
}

/// Decodes the pixels: palettes and gray levels below 8 bits are expanded,
/// 16-bit samples are kept, and alpha is split off.
pub fn decode(data: &[u8]) -> Result<Raster, Error> {
    let err = |e: &dyn std::fmt::Display| Error::Malformed(format!("PNG: {e}"));
    let mut dec = ::png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(::png::Transformations::EXPAND);
    let mut reader = dec.read_info().map_err(|e| err(&e))?;
    let info = reader.info();
    if u64::from(info.width) * u64::from(info.height) > crate::MAX_PIXELS {
        return Err(err(&"image too large"));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| err(&"image too large"))?;
    let mut buf = vec![0; size];
    let frame = reader.next_frame(&mut buf).map_err(|e| err(&e))?;
    buf.truncate(frame.buffer_size());
    let bytes = match frame.bit_depth {
        ::png::BitDepth::Sixteen => 2,
        _ => 1,
    };
    let (components, has_alpha) = match frame.color_type {
        ::png::ColorType::Grayscale => (1, false),
        ::png::ColorType::GrayscaleAlpha => (1, true),
        ::png::ColorType::Rgb => (3, false),
        ::png::ColorType::Rgba => (3, true),
        ::png::ColorType::Indexed => return Err(err(&"unexpanded palette")),
    };
    let (data, alpha) = if has_alpha {
        let px = (components + 1) * bytes;
        let mut color = Vec::with_capacity(buf.len() / px * components * bytes);
        let mut alpha = Vec::with_capacity(buf.len() / px * bytes);
        for p in buf.chunks_exact(px) {
            color.extend_from_slice(&p[..components * bytes]);
            alpha.extend_from_slice(&p[components * bytes..]);
        }
        (color, Some(alpha))
    } else {
        (buf, None)
    };
    Ok(Raster {
        width: frame.width,
        height: frame.height,
        components: components as u8,
        bits: (bytes * 8) as u8,
        data,
        alpha,
    })
}

/// The most pixels of a PNG image that [`decode_deflated`] reads (2^31,
/// a square of 46341 pixels).
pub const MAX_STREAMED_PIXELS: u64 = 1 << 31;

/// A decoded image compressed as it is decoded ([`decode_deflated`]): the
/// samples and the alpha channel as zlib (Flate) data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deflated {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Colour components per pixel: 1 (gray) or 3 (RGB).
    pub components: u8,
    /// Bits per component: 8 or 16.
    pub bits: u8,
    /// The samples, compressed.
    pub data: Vec<u8>,
    /// The alpha channel, compressed, if the image has one.
    pub alpha: Option<Vec<u8>>,
}

/// Decodes a non-interlaced PNG row by row, splitting off the alpha
/// channel, and compresses both at `level` as it goes: the decoded image
/// is never in memory, so images above [`MAX_PIXELS`](crate::MAX_PIXELS)
/// (photographs or plots exported at a high resolution: 21192 × 13104
/// pixels in an arXiv paper, 1.1 GB decoded) can be embedded, up to
/// [`MAX_STREAMED_PIXELS`]. The result has the same samples as
/// [`decode`].
pub fn decode_deflated(data: &[u8], level: u32) -> Result<Deflated, Error> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let err = |e: &dyn std::fmt::Display| Error::Malformed(format!("PNG: {e}"));
    let mut dec = ::png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(::png::Transformations::EXPAND);
    let mut reader = dec.read_info().map_err(|e| err(&e))?;
    let info = reader.info();
    if u64::from(info.width) * u64::from(info.height) > MAX_STREAMED_PIXELS {
        return Err(err(&"image too large"));
    }
    if info.interlaced {
        return Err(err(&"image too large to decode (interlaced)"));
    }
    let (width, height) = (info.width, info.height);
    let (color_type, depth) = reader.output_color_type();
    let bytes = match depth {
        ::png::BitDepth::Sixteen => 2,
        _ => 1,
    };
    let (components, has_alpha) = match color_type {
        ::png::ColorType::Grayscale => (1, false),
        ::png::ColorType::GrayscaleAlpha => (1, true),
        ::png::ColorType::Rgb => (3, false),
        ::png::ColorType::Rgba => (3, true),
        ::png::ColorType::Indexed => return Err(err(&"unexpanded palette")),
    };
    let level = Compression::new(level.min(9));
    let mut color = ZlibEncoder::new(Vec::new(), level);
    let mut alpha = has_alpha.then(|| ZlibEncoder::new(Vec::new(), level));
    let px = (components + usize::from(has_alpha)) * bytes;
    let (mut row_color, mut row_alpha) = (Vec::new(), Vec::new());
    let io = |e: std::io::Error| err(&e);
    for _ in 0..height {
        let row = reader
            .next_row()
            .map_err(|e| err(&e))?
            .ok_or_else(|| err(&"missing rows"))?;
        let row = row.data();
        match alpha.as_mut() {
            Some(a) => {
                row_color.clear();
                row_alpha.clear();
                for p in row.chunks_exact(px) {
                    row_color.extend_from_slice(&p[..components * bytes]);
                    row_alpha.extend_from_slice(&p[components * bytes..]);
                }
                color.write_all(&row_color).map_err(io)?;
                a.write_all(&row_alpha).map_err(io)?;
            }
            None => color.write_all(row).map_err(io)?,
        }
    }
    Ok(Deflated {
        width,
        height,
        components: components as u8,
        bits: (bytes * 8) as u8,
        data: color.finish().map_err(io)?,
        alpha: alpha.map(ZlibEncoder::finish).transpose().map_err(io)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The streamed decoder gives the samples of [`decode`].
    #[test]
    fn deflated_matches_decode() {
        use std::io::Read;
        let inflate = |d: &[u8]| {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(d)
                .read_to_end(&mut out)
                .unwrap();
            out
        };
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let mut seen_alpha = false;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "png") {
                continue;
            }
            let data = std::fs::read(&path).unwrap();
            let (Ok(r), Ok(d)) = (decode(&data), decode_deflated(&data, 6)) else {
                continue;
            };
            assert_eq!(
                (r.width, r.height, r.components, r.bits),
                (d.width, d.height, d.components, d.bits)
            );
            assert_eq!(r.data, inflate(&d.data), "{}", path.display());
            assert_eq!(
                r.alpha,
                d.alpha.as_deref().map(inflate),
                "{}",
                path.display()
            );
            seen_alpha |= r.alpha.is_some();
        }
        assert!(seen_alpha, "no test image with alpha");
    }

    fn read(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn resolutions() {
        let i = probe(&read("rgb-96x150dpi.png")).unwrap();
        assert_eq!(
            (i.width_px, i.height_px, i.x_dpi, i.y_dpi),
            (120, 80, 96, 150)
        );
        assert_eq!(probe(&read("rgb-72.png")).unwrap().x_dpi, 0);
    }

    #[test]
    fn fast_path() {
        let Embed::Copy(c) = embed(&read("rgb-300dpi.png")).unwrap() else {
            panic!("expected a copy");
        };
        assert_eq!((c.width, c.height, c.colors, c.bits), (120, 80, 3, 8));
        let Embed::Copy(p) = embed(&read("palette.png")).unwrap() else {
            panic!("expected a copy");
        };
        assert_eq!(p.palette.map(|p| p.len() % 3), Some(0));
        assert!(matches!(
            embed(&read("rgba.png")).unwrap(),
            Embed::Raster(_)
        ));
    }

    #[test]
    fn decoding() {
        let r = decode(&read("rgba.png")).unwrap();
        assert_eq!((r.width, r.height, r.components, r.bits), (60, 40, 3, 8));
        assert_eq!(r.data.len(), 60 * 40 * 3);
        assert_eq!(r.alpha.as_ref().map(Vec::len), Some(60 * 40));
        let p = decode(&read("palette.png")).unwrap();
        assert_eq!((p.components, p.bits, p.alpha.is_none()), (3, 8, true));
        let g = decode(&read("gray16.png")).unwrap();
        assert_eq!((g.components, g.bits, g.data.len()), (1, 16, 32 * 16 * 2));
    }
}
