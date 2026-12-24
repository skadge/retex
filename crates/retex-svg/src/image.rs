//! Image XObjects as `data:` URIs: JPEG data passed through, other
//! images decoded and written as PNG (with their soft mask or colour key
//! mask as alpha).

use retex_pdf_reader::PdfFile;
use retex_pdf_reader::object::{Object, Stream};

use crate::color::ColorSpace;
use crate::fonts::decode_name;

fn resolve(pdf: &PdfFile, o: &Object) -> Option<Object> {
    match o {
        Object::Ref(..) => pdf.resolve(o).map(|r| r.as_ref().clone()),
        o => Some(o.clone()),
    }
}

/// Standard base64.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(v >> 18) as usize & 63] as char);
        out.push(T[(v >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(v >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[v as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn filters(s: &Stream) -> Vec<Vec<u8>> {
    match s.dict.get(b"Filter") {
        Some(Object::Name(n)) => vec![decode_name(n)],
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|o| match o {
                Object::Name(n) => Some(decode_name(n)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The samples of `s` (the encoded data of a final `DCTDecode` or
/// `JPXDecode` is left encoded), and that final filter.
fn data_of(pdf: &PdfFile, s: &Stream) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let fs = filters(s);
    let last = fs.last().cloned();
    if let Some(l) = &last
        && (l == b"DCTDecode" || l == b"DCT" || l == b"JPXDecode")
    {
        let mut data = pdf.stream_data(s).to_vec();
        for f in &fs[..fs.len() - 1] {
            data = retex_pdf_reader::filter::decode_one(f, None, &data).ok()?;
        }
        return Some((data, last));
    }
    Some((pdf.decode_stream(s).ok()?, None))
}

/// Unpacks `bits`-bit samples (rows padded to bytes) to values 0–max.
fn samples(data: &[u8], width: usize, height: usize, comps: usize, bits: usize) -> Vec<u32> {
    let row_bits = width * comps * bits;
    let row_bytes = row_bits.div_ceil(8);
    let mut out = Vec::with_capacity(width * height * comps);
    for y in 0..height {
        let row = data.get(y * row_bytes..(y + 1) * row_bytes).unwrap_or(&[]);
        for i in 0..width * comps {
            let v = match bits {
                8 => u32::from(row.get(i).copied().unwrap_or(0)),
                16 => {
                    u32::from(row.get(2 * i).copied().unwrap_or(0)) << 8
                        | u32::from(row.get(2 * i + 1).copied().unwrap_or(0))
                }
                b => {
                    let bit = i * b;
                    let byte = row.get(bit / 8).copied().unwrap_or(0);
                    u32::from(byte >> (8 - b - bit % 8)) & ((1 << b) - 1)
                }
            };
            out.push(v);
        }
    }
    out
}

/// An image as `data:` URIs.
pub enum ImageData {
    /// One image (PNG or JPEG).
    Plain(String),
    /// A JPEG image and its soft mask (a grayscale PNG), for a `<mask>`.
    Masked(String, String),
}

/// The image `s` as `data:` URIs. A stencil mask (`/ImageMask`) is
/// painted in `fill`.
pub fn image_uri(
    pdf: &PdfFile,
    s: &Stream,
    fill: [f64; 3],
    named_cs: &dyn Fn(&[u8]) -> Option<Object>,
) -> Result<ImageData, String> {
    let d = &s.dict;
    let int = |k: &[u8]| {
        d.get(k)
            .and_then(|v| resolve(pdf, v))
            .and_then(|v| v.as_i64())
    };
    let width = int(b"Width").or_else(|| int(b"W")).unwrap_or(0).max(0) as usize;
    let height = int(b"Height").or_else(|| int(b"H")).unwrap_or(0).max(0) as usize;
    if width == 0 || height == 0 || width * height > 1 << 26 {
        return Err("an image has no size or is too large".into());
    }
    let (data, encoded) = data_of(pdf, s).ok_or("an image's data cannot be decoded")?;
    let stencil = matches!(d.get(b"ImageMask"), Some(Object::Bool(true)));
    let bits = if stencil {
        1
    } else {
        int(b"BitsPerComponent").unwrap_or(8).clamp(1, 16) as usize
    };
    let decode = d
        .get(b"Decode")
        .and_then(|v| resolve(pdf, v))
        .map(|v| crate::nums(&v));
    let smask = d
        .get(b"SMask")
        .and_then(|m| resolve(pdf, m))
        .and_then(|m| match m {
            Object::Stream(s) => Some(s),
            _ => None,
        });
    if let Some(f) = &encoded {
        if f == b"JPXDecode" {
            return Err("JPEG 2000 images are not supported".into());
        }
        // An inverted CMYK image is Adobe's inverted storage, which
        // browsers undo themselves.
        let adobe_cmyk = decode
            .as_ref()
            .is_some_and(|d| d.len() == 8 && d.chunks(2).all(|p| p == [1.0, 0.0]));
        if decode.is_some() && !adobe_cmyk {
            return Err("JPEG images with a /Decode array are not supported".into());
        }
        let jpeg = format!("data:image/jpeg;base64,{}", base64(&data));
        return Ok(match smask {
            None => ImageData::Plain(jpeg),
            Some(m) => {
                // The mask's alpha as gray levels.
                let mut rgba = vec![255u8; width * height * 4];
                apply_smask(pdf, &m, width, height, &mut rgba);
                for px in rgba.chunks_exact_mut(4) {
                    px[0] = px[3];
                    px[1] = px[3];
                    px[2] = px[3];
                    px[3] = 255;
                }
                ImageData::Masked(jpeg, png_uri(&rgba, width, height)?)
            }
        });
    }
    let mut rgba = vec![255u8; width * height * 4];
    if stencil {
        let paint0 = decode
            .as_ref()
            .is_none_or(|v| v.first().copied().unwrap_or(0.0) == 0.0);
        let s = samples(&data, width, height, 1, 1);
        let c = fill.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        for (i, &v) in s.iter().enumerate() {
            let painted = (v == 0) == paint0;
            rgba[4 * i..4 * i + 3].copy_from_slice(&c);
            rgba[4 * i + 3] = if painted { 255 } else { 0 };
        }
    } else {
        let cs = d
            .get(b"ColorSpace")
            .and_then(|c| ColorSpace::parse(pdf, c, named_cs))
            .unwrap_or(ColorSpace::Rgb);
        let comps = cs.components().max(1);
        let s = samples(&data, width, height, comps, bits);
        let max = ((1u32 << bits) - 1) as f64;
        let indexed = matches!(cs, ColorSpace::Indexed(..));
        let dec: Vec<(f64, f64)> = (0..comps)
            .map(|k| match &decode {
                Some(v) if v.len() >= 2 * comps => (v[2 * k], v[2 * k + 1]),
                _ if indexed => (0.0, max),
                _ => (0.0, 1.0),
            })
            .collect();
        let color_key = match d.get(b"Mask").and_then(|m| resolve(pdf, m)) {
            Some(Object::Array(a)) => Some(crate::nums(&Object::Array(a))),
            _ => None,
        };
        let mut px = vec![0.0; comps];
        for i in 0..width * height {
            let raw = &s[i * comps..(i + 1) * comps];
            for k in 0..comps {
                px[k] = dec[k].0 + f64::from(raw[k]) * (dec[k].1 - dec[k].0) / max;
            }
            let rgb = cs.to_rgb(&px);
            for k in 0..3 {
                rgba[4 * i + k] = (rgb[k].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            if let Some(ck) = &color_key
                && (0..comps).all(|k| {
                    let v = f64::from(raw[k]);
                    v >= ck.get(2 * k).copied().unwrap_or(0.0)
                        && v <= ck.get(2 * k + 1).copied().unwrap_or(0.0)
                })
            {
                rgba[4 * i + 3] = 0;
            }
        }
        if let Some(m) = smask {
            apply_smask(pdf, &m, width, height, &mut rgba);
        }
    }
    Ok(ImageData::Plain(png_uri(&rgba, width, height)?))
}

/// RGBA pixels as a PNG `data:` URI.
fn png_uri(rgba: &[u8], width: usize, height: usize) -> Result<String, String> {
    let mut png_data = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_data, width as u32, height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(format!("data:image/png;base64,{}", base64(&png_data)))
}

/// Sets the alpha of `rgba` from the soft mask image `m` (scaled to the
/// image's size).
fn apply_smask(pdf: &PdfFile, m: &Stream, width: usize, height: usize, rgba: &mut [u8]) {
    let int = |k: &[u8]| {
        m.dict
            .get(k)
            .and_then(|v| resolve(pdf, v))
            .and_then(|v| v.as_i64())
    };
    let (mw, mh) = (
        int(b"Width").unwrap_or(0).max(0) as usize,
        int(b"Height").unwrap_or(0).max(0) as usize,
    );
    let bits = int(b"BitsPerComponent").unwrap_or(8).clamp(1, 16) as usize;
    let Some((data, None)) = data_of(pdf, m) else {
        return;
    };
    if mw == 0 || mh == 0 {
        return;
    }
    let s = samples(&data, mw, mh, 1, bits);
    let max = ((1u32 << bits) - 1) as f64;
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = (x * mw / width, y * mh / height);
            let v = s.get(sy * mw + sx).copied().unwrap_or(0);
            rgba[4 * (y * width + x) + 3] = (f64::from(v) / max * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_padding() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn unpacking() {
        assert_eq!(samples(&[0b1010_0000], 3, 1, 1, 1), [1, 0, 1]);
        assert_eq!(samples(&[0x12, 0x34], 2, 1, 1, 8), [0x12, 0x34]);
        assert_eq!(samples(&[0x12, 0x34], 1, 1, 1, 16), [0x1234]);
    }
}
