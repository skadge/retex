//! Formats that LuaTeX does not read and PDF cannot embed as they are:
//! GIF (its first frame), WebP and TIFF (its first image). They are
//! decoded into a [`Raster`] (and from there written as Flate streams,
//! lossy WebP images as JPEG, with a soft mask for transparency, and kept
//! in the image cache).
//!
//! Without LuaTeX to follow, their resolutions are read as for PNG and
//! JPEG: TIFF's (and WebP's Exif) XResolution and YResolution rounded to
//! whole dpi, none (72 dpi) for GIF.

use std::io::Cursor;

use crate::png::Raster;
use crate::{Error, Info, Kind};

/// Whether `data` starts like a GIF file.
pub fn is_gif(data: &[u8]) -> bool {
    data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")
}

/// Whether `data` starts like a WebP file.
pub fn is_webp(data: &[u8]) -> bool {
    data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP")
}

/// Whether WebP file `data` is lossy (VP8, with or without an alpha
/// channel) and not animated: such an image is written as a JPEG, the
/// first frame of an animation as it is decoded.
pub fn is_lossy_webp(data: &[u8]) -> bool {
    image_webp::WebPDecoder::new(Cursor::new(data))
        .is_ok_and(|mut d| !d.is_animated() && d.is_lossy())
}

/// Whether `data` starts like a TIFF file (classic or BigTIFF).
pub fn is_tiff(data: &[u8]) -> bool {
    matches!(
        data.get(..4),
        Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+")
    )
}

fn info(kind: Kind, (width_px, height_px): (u32, u32), (x_dpi, y_dpi): (u32, u32)) -> Info {
    Info {
        kind,
        width_px,
        height_px,
        x_dpi,
        y_dpi,
        pages: 1,
        bbox: None,
        warnings: Vec::new(),
        rotate: 0,
        pdf_version: None,
    }
}

fn err(format: &str) -> impl Fn(&dyn std::fmt::Display) -> Error + '_ {
    move |e| Error::Malformed(format!("{format}: {e}"))
}

/// The size and resolution of a GIF, WebP or TIFF file.
pub fn probe(kind: Kind, data: &[u8]) -> Result<Info, Error> {
    match kind {
        Kind::Gif => {
            // The logical screen's size, little-endian.
            let size = data
                .get(6..10)
                .ok_or_else(|| Error::Malformed("damaged GIF file".to_owned()))?;
            let size = (
                u32::from(u16::from_le_bytes([size[0], size[1]])),
                u32::from(u16::from_le_bytes([size[2], size[3]])),
            );
            Ok(info(kind, size, (0, 0)))
        }
        Kind::Webp => {
            let mut d =
                image_webp::WebPDecoder::new(Cursor::new(data)).map_err(|e| err("WebP")(&e))?;
            let dpi = d
                .exif_metadata()
                .ok()
                .flatten()
                .and_then(|exif| {
                    let tiff = exif.strip_prefix(b"Exif\0\0").unwrap_or(&exif);
                    crate::jpeg::exif_resolution(tiff)
                })
                .unwrap_or((0, 0));
            Ok(info(kind, d.dimensions(), dpi))
        }
        Kind::Tiff => {
            let mut d = tiff_decoder(data)?;
            let size = d.dimensions().map_err(|e| err("TIFF")(&e))?;
            let color = tiff_color(data)?;
            if !tiff_supported(color) {
                return Err(err("TIFF")(&format!("{color:?} images are not supported")));
            }
            let dpi = crate::jpeg::exif_resolution(data).unwrap_or((0, 0));
            Ok(info(kind, size, dpi))
        }
        _ => Err(Error::UnknownFormat),
    }
}

/// Splits interleaved colour and alpha samples (`components` colour
/// samples then one alpha sample per pixel, `bytes` bytes each); the
/// alpha channel is dropped when every pixel is opaque.
pub(crate) fn split_alpha(
    buf: &[u8],
    components: usize,
    bytes: usize,
) -> (Vec<u8>, Option<Vec<u8>>) {
    let px = (components + 1) * bytes;
    let mut color = Vec::with_capacity(buf.len() / px * components * bytes);
    let mut alpha = Vec::with_capacity(buf.len() / px * bytes);
    for p in buf.chunks_exact(px) {
        color.extend_from_slice(&p[..components * bytes]);
        alpha.extend_from_slice(&p[components * bytes..]);
    }
    let opaque = alpha.iter().all(|&a| a == 0xff);
    (color, (!opaque).then_some(alpha))
}

/// Decodes a GIF, WebP or TIFF file.
pub fn decode(kind: Kind, data: &[u8]) -> Result<Raster, Error> {
    match kind {
        Kind::Gif => decode_gif(data),
        Kind::Webp => decode_webp(data),
        Kind::Tiff => decode_tiff(data),
        Kind::Jxl => crate::jxl::decode(data),
        _ => Err(Error::UnknownFormat),
    }
}

/// The first frame, on the logical screen (transparent around it).
fn decode_gif(data: &[u8]) -> Result<Raster, Error> {
    let e = err("GIF");
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut d = options.read_info(Cursor::new(data)).map_err(|x| e(&x))?;
    let (w, h) = (usize::from(d.width()), usize::from(d.height()));
    if (w * h) as u64 > crate::MAX_PIXELS {
        return Err(e(&"image too large"));
    }
    let frame = d
        .read_next_frame()
        .map_err(|x| e(&x))?
        .ok_or_else(|| e(&"no image"))?;
    let mut rgba = vec![0u8; w * h * 4];
    let (fw, fh) = (usize::from(frame.width), usize::from(frame.height));
    let (left, top) = (usize::from(frame.left), usize::from(frame.top));
    // The frame's rows that are in the buffer and on the screen.
    let n = fw.min(w.saturating_sub(left)) * 4;
    if n > 0 {
        let rows = frame.buffer.chunks_exact(fw * 4);
        for (y, from) in rows.take(fh.min(h.saturating_sub(top))).enumerate() {
            rgba[((top + y) * w + left) * 4..][..n].copy_from_slice(&from[..n]);
        }
    }
    let (data, alpha) = split_alpha(&rgba, 3, 1);
    Ok(Raster {
        width: w as u32,
        height: h as u32,
        components: 3,
        bits: 8,
        data,
        alpha,
    })
}

/// The image (an animation's first frame).
fn decode_webp(data: &[u8]) -> Result<Raster, Error> {
    let e = err("WebP");
    let mut d = image_webp::WebPDecoder::new(Cursor::new(data)).map_err(|x| e(&x))?;
    let (width, height) = d.dimensions();
    if u64::from(width) * u64::from(height) > crate::MAX_PIXELS {
        return Err(e(&"image too large"));
    }
    let size = d
        .output_buffer_size()
        .ok_or_else(|| e(&"image too large"))?;
    let mut buf = vec![0; size];
    d.read_image(&mut buf).map_err(|x| e(&x))?;
    let (data, alpha) = if d.has_alpha() {
        split_alpha(&buf, 3, 1)
    } else {
        (buf, None)
    };
    Ok(Raster {
        width,
        height,
        components: 3,
        bits: 8,
        data,
        alpha,
    })
}

fn tiff_decoder(data: &[u8]) -> Result<tiff::decoder::Decoder<Cursor<&[u8]>>, Error> {
    // Room for the largest image allowed in the widest samples (CMYK and
    // alpha, 16 bits each).
    let mut limits = tiff::decoder::Limits::unlimited();
    limits.decoding_buffer_size = (crate::MAX_PIXELS * 10) as usize;
    limits.intermediate_buffer_size = (crate::MAX_PIXELS * 10) as usize;
    limits.ifd_value_size = 1 << 26;
    let mut d = tiff::decoder::Decoder::new(Cursor::new(data))
        .map_err(|x| err("TIFF")(&x))?
        .with_limits(limits);
    let (w, h) = d.dimensions().map_err(|x| err("TIFF")(&x))?;
    if u64::from(w) * u64::from(h) > crate::MAX_PIXELS {
        return Err(err("TIFF")(&"image too large"));
    }
    Ok(d)
}

/// Whether [`decode`] reads TIFF images of colour type `c`.
fn tiff_supported(c: tiff::ColorType) -> bool {
    use tiff::ColorType as C;
    matches!(
        c,
        C::Gray(1 | 2 | 4 | 8 | 16)
            | C::Palette(1 | 2 | 4 | 8)
            | C::GrayA(8 | 16)
            | C::RGB(8 | 16)
            | C::RGBA(8 | 16)
            | C::CMYK(8 | 16)
            | C::CMYKA(8 | 16)
    )
}

/// The first image's samples: (bytes per sample, samples, big-endian
/// for 16 bits).
fn tiff_samples(data: &[u8]) -> Result<(usize, Vec<u8>), Error> {
    use tiff::decoder::DecodingResult as R;
    let e = err("TIFF");
    match tiff_decoder(data)?.read_image().map_err(|x| e(&x))? {
        R::U8(v) => Ok((1, v)),
        R::U16(v) => Ok((2, v.iter().flat_map(|s| s.to_be_bytes()).collect())),
        _ => Err(e(&"floating-point and wide samples are not supported")),
    }
}

/// Where the first image's PhotometricInterpretation is (a SHORT in
/// place, classic TIFF only), its value and the byte order.
fn photometric(data: &[u8]) -> Option<(usize, u16, bool)> {
    let le = match data.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |i: usize| {
        let b: [u8; 2] = data.get(i..i + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let b: [u8; 4] = data.get(4..8)?.try_into().ok()?;
    let ifd = (if le {
        u32::from_le_bytes(b)
    } else {
        u32::from_be_bytes(b)
    }) as usize;
    let n = usize::from(u16_at(ifd)?);
    let e = (0..n)
        .map(|k| ifd + 2 + 12 * k)
        .find(|&e| u16_at(e) == Some(262) && u16_at(e + 2) == Some(3))?;
    Some((e + 8, u16_at(e + 8)?, le))
}

/// A palette image (PhotometricInterpretation 3) as a grey one
/// (BlackIsZero): the tiff crate does not read palette images, but reads
/// their indices as grey levels then.
fn palette_as_grey(data: &[u8]) -> Option<Vec<u8>> {
    let (at, 3, le) = photometric(data)? else {
        return None;
    };
    let mut out = data.to_vec();
    out[at..at + 2].copy_from_slice(&if le {
        1u16.to_le_bytes()
    } else {
        1u16.to_be_bytes()
    });
    Some(out)
}

/// The first image's colour type; palette images as `Palette`.
fn tiff_color(data: &[u8]) -> Result<tiff::ColorType, Error> {
    let e = err("TIFF");
    if let Some(grey) = palette_as_grey(data) {
        return match tiff_decoder(&grey)?.colortype().map_err(|x| e(&x))? {
            tiff::ColorType::Gray(b) => Ok(tiff::ColorType::Palette(b)),
            other => Err(e(&format!("unexpected palette image {other:?}"))),
        };
    }
    tiff_decoder(data)?.colortype().map_err(|x| e(&x))
}

/// The first image.
fn decode_tiff(data: &[u8]) -> Result<Raster, Error> {
    use tiff::ColorType as C;
    let e = err("TIFF");
    let mut d = tiff_decoder(data)?;
    let (width, height) = d.dimensions().map_err(|x| e(&x))?;
    let color = tiff_color(data)?;
    if !tiff_supported(color) {
        return Err(e(&format!("{color:?} images are not supported")));
    }
    let (w, h) = (width as usize, height as usize);
    // Samples below 8 bits come packed, rows padded to whole bytes.
    let unpack = |buf: &[u8], bits: u8| -> Result<Vec<u8>, Error> {
        let stride = (w * usize::from(bits)).div_ceil(8);
        if buf.len() < stride * h {
            return Err(e(&"truncated image"));
        }
        let mask = ((1u16 << bits) - 1) as u8;
        let mut out = Vec::with_capacity(w * h);
        for row in buf.chunks(stride).take(h) {
            for x in 0..w {
                let bit = x * usize::from(bits);
                out.push((row[bit / 8] >> (8 - usize::from(bits) - bit % 8)) & mask);
            }
        }
        Ok(out)
    };
    if let C::Palette(b) = color {
        let map = d
            .get_tag_u32_vec(tiff::tags::Tag::ColorMap)
            .map_err(|x| e(&x))?;
        let n = 1usize << b;
        if map.len() < 3 * n {
            return Err(e(&"damaged colour map"));
        }
        let grey = palette_as_grey(data).ok_or_else(|| e(&"damaged palette image"))?;
        let (_, buf) = tiff_samples(&grey)?;
        let indices = if b == 8 { buf } else { unpack(&buf, b)? };
        // The map holds the reds, then the greens, then the blues, 16
        // bits each: kept so (no rounding to 8 bits here).
        let mut rgb = Vec::with_capacity(indices.len() * 6);
        for i in indices {
            for c in 0..3 {
                rgb.extend_from_slice(&(map[c * n + usize::from(i)] as u16).to_be_bytes());
            }
        }
        return Ok(Raster {
            width,
            height,
            components: 3,
            bits: 16,
            data: rgb,
            alpha: None,
        });
    }
    let (bytes, buf) = tiff_samples(data)?;
    let (components, alpha) = match color {
        C::GrayA(_) => (1, true),
        C::RGB(_) => (3, false),
        C::RGBA(_) => (3, true),
        C::CMYK(_) => (4, false),
        C::CMYKA(_) => (4, true),
        _ => (1, false),
    };
    let (data, alpha) = match color {
        // Grey levels below 8 bits, scaled to 8.
        C::Gray(b @ (1 | 2 | 4)) => {
            let max = (1u16 << b) - 1;
            let v = unpack(&buf, b)?;
            (
                v.into_iter()
                    .map(|s| (u16::from(s) * 255 / max) as u8)
                    .collect(),
                None,
            )
        }
        _ if alpha => split_alpha(&buf, components, bytes),
        _ => (buf, None),
    };
    let bits = match color {
        C::Gray(1 | 2 | 4) => 8,
        _ => bytes as u8 * 8,
    };
    Ok(Raster {
        width,
        height,
        components: components as u8,
        bits,
        data,
        alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(name),
        )
        .unwrap()
    }

    fn decoded(name: &str) -> Raster {
        let data = read(name);
        let kind = crate::kind_of(&data).unwrap();
        let info = crate::probe(&data, 1, crate::PageBox::Crop).unwrap();
        let r = decode(kind, &data).unwrap();
        assert_eq!(
            (r.width, r.height),
            (info.width_px, info.height_px),
            "{name}"
        );
        assert_eq!((r.width, r.height), (24, 16), "{name}");
        r
    }

    /// Pixel `i`'s samples, 16-bit ones as such.
    fn pixel(r: &Raster, i: usize) -> Vec<u16> {
        let (n, b) = (usize::from(r.components), usize::from(r.bits / 8));
        r.data[i * n * b..(i + 1) * n * b]
            .chunks(b)
            .map(|s| s.iter().fold(0u16, |v, &x| v << 8 | u16::from(x)))
            .collect()
    }

    // The expected values are Pillow's.

    #[test]
    fn tiff_palettes_keep_their_16_bits() {
        let r = decoded("pal4.tiff");
        assert_eq!((r.components, r.bits, r.alpha.is_none()), (3, 16, true));
        assert_eq!(pixel(&r, 0), [38620, 38141, 7103]);
        assert_eq!(pixel(&r, 24 * 16 - 1), [7556, 42238, 22667]);
        let r = decoded("pal8.tiff");
        assert_eq!(pixel(&r, 0), [37008, 34695, 12079]);
        assert_eq!(pixel(&r, 24 * 16 - 1), [5782, 44333, 17476]);
    }

    #[test]
    fn tiff_grey_alpha_cmyk() {
        // Bilevel, white is zero, CCITT G4.
        let r = decoded("bw-miw.tiff");
        assert_eq!((r.components, r.bits), (1, 8));
        assert_eq!(r.data.iter().filter(|&&v| v == 0).count(), 313);
        assert_eq!((r.data[0], r.data[1]), (255, 0));
        // 16-bit RGBA at 150 dpi.
        let data = read("rgba16-150dpi.tiff");
        let info = crate::probe(&data, 1, crate::PageBox::Crop).unwrap();
        assert_eq!((info.x_dpi, info.y_dpi), (150, 150));
        let r = decoded("rgba16-150dpi.tiff");
        assert_eq!((r.components, r.bits), (3, 16));
        let centre = 8 * 24 + 12;
        let high: Vec<u16> = pixel(&r, centre).iter().map(|v| v >> 8).collect();
        assert_eq!(high, [47, 109, 72]);
        assert_eq!(r.alpha.as_ref().unwrap()[centre * 2], 119);
        let r = decoded("cmyk.tiff");
        assert_eq!((r.components, r.bits), (4, 8));
        assert_eq!(pixel(&r, 0), [0, 16, 172, 111]);
        // Floating-point samples: refused when the file is read.
        let err = crate::probe(&read("float.tiff"), 1, crate::PageBox::Crop).unwrap_err();
        assert!(err.to_string().starts_with("TIFF: "), "{err}");
    }

    /// Damaged files found by fuzzing: refused (or decoded), without a
    /// panic or an allocation of the size their header claims.
    #[test]
    fn damaged_files_are_refused() {
        // A TIFF file whose strips claim 23 GB of samples.
        let data = read("fuzz/huge-claimed-size.tiff");
        let err = decode(Kind::Tiff, &data).unwrap_err();
        assert!(err.to_string().starts_with("TIFF: "), "{err}");
        // A WebP canvas of 17 GB, and a PNG header claiming 40 GB.
        let data = read("fuzz/huge-canvas.webp");
        let err = decode(Kind::Webp, &data).unwrap_err();
        assert!(err.to_string().starts_with("WebP: "), "{err}");
        let data = read("fuzz/huge-claimed-size.png");
        let err = crate::png::decode(&data).unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
        // A GIF frame placed outside the logical screen.
        let data = read("fuzz/frame-off-screen.gif");
        let _ = decode(Kind::Gif, &data);
    }

    #[test]
    fn gif_and_webp() {
        let r = decoded("trans.gif");
        assert_eq!((r.components, r.bits), (3, 8));
        let alpha = r.alpha.as_ref().unwrap();
        assert_eq!(alpha.iter().filter(|&&a| a == 255).count(), 148);
        assert_eq!((alpha[0], alpha[34]), (0, 255));
        assert_eq!(pixel(&r, 34), [142, 152, 26]);
        assert_eq!(pixel(&r, 8 * 24 + 12), [45, 108, 70]);
        // Lossless, with alpha.
        let r = decoded("alpha.webp");
        assert_eq!(pixel(&r, 8 * 24 + 12), [47, 109, 72]);
        assert_eq!(r.alpha.as_ref().unwrap()[8 * 24 + 12], 119);
        assert!(!is_lossy_webp(&read("alpha.webp")));
        // Lossy (VP8), without and with alpha (VP8X, ALPH and VP8 chunks).
        for name in ["lossy.webp", "lossy-alpha.webp"] {
            assert!(is_lossy_webp(&read(name)), "{name}");
            let r = decoded(name);
            assert_eq!((r.components, r.bits), (3, 8));
            assert_eq!(r.alpha.is_some(), name == "lossy-alpha.webp");
        }
    }
}
