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

/// Sample `i` of a row of `bits`-bit samples (1 to 16; PDF has 1, 2, 4, 8
/// and 16, damaged files others); 0 after the end of the data.
fn sample(row: &[u8], i: usize, bits: usize) -> u32 {
    let byte = |k: usize| u32::from(row.get(k).copied().unwrap_or(0));
    match bits {
        8 => byte(i),
        16 => byte(2 * i) << 8 | byte(2 * i + 1),
        b => {
            let (at, bit) = (i * b / 8, i * b % 8);
            let three = byte(at) << 16 | byte(at + 1) << 8 | byte(at + 2);
            three >> (24 - b - bit) & ((1 << b) - 1)
        }
    }
}

/// Unpacks `bits`-bit samples (rows padded to bytes) to values 0–max.
fn samples(data: &[u8], width: usize, height: usize, comps: usize, bits: usize) -> Vec<u32> {
    let row_bytes = (width * comps * bits).div_ceil(8);
    let mut out = Vec::with_capacity(width * height * comps);
    for y in 0..height {
        let row = data.get(y * row_bytes..(y + 1) * row_bytes).unwrap_or(&[]);
        out.extend((0..width * comps).map(|i| sample(row, i, bits)));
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
    if width == 0 || height == 0 || width.checked_mul(height).is_none_or(|n| n > 1 << 26) {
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
    // Not read whole: a damaged mask can be of any size.
    let side = |k: &[u8]| {
        int(k)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0)
    };
    let (Some(mw), Some(mh)) = (side(b"Width"), side(b"Height")) else {
        return;
    };
    let (mw, mh) = (u64::from(mw), u64::from(mh));
    let bits = int(b"BitsPerComponent").unwrap_or(8).clamp(1, 16) as usize;
    let Some((data, None)) = data_of(pdf, m) else {
        return;
    };
    let max = ((1u32 << bits) - 1) as f64;
    let row_bytes = (mw * bits as u64).div_ceil(8);
    // Position `i` of `n` in the image, in a mask of `m` positions.
    let scaled = |i: usize, n: usize, m: u64| i as u64 * m / n as u64;
    for y in 0..height {
        let start = scaled(y, height, mh) * row_bytes;
        let row = usize::try_from(start)
            .ok()
            .zip(usize::try_from(start + row_bytes).ok())
            .and_then(|(a, b)| data.get(a..b))
            .unwrap_or(&[]);
        for x in 0..width {
            let v = sample(row, scaled(x, width, mw) as usize, bits);
            rgba[4 * (y * width + x) + 3] = (f64::from(v) / max * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use retex_pdf_reader::Dict;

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
        // Sizes that PDF does not have, over the ends of bytes.
        assert_eq!(samples(&[0b1010_0111, 0b1000_0000], 3, 1, 1, 3), [5, 1, 7]);
        assert_eq!(samples(&[0x12, 0x34, 0x56], 2, 1, 1, 12), [0x123, 0x456]);
        assert_eq!(samples(&[0xff, 0, 0, 0], 2, 1, 1, 15), [0x7f80, 0]);
    }

    /// An image or soft mask of the size and the bits given, with 4 bytes
    /// of data.
    fn gray(width: i64, height: i64, bits: i64, mask: Option<Object>) -> Stream {
        let entry = |k: &[u8], v| (k.to_vec(), v);
        let mut dict = Dict(vec![
            entry(b"Width", Object::Int(width)),
            entry(b"Height", Object::Int(height)),
            entry(b"BitsPerComponent", Object::Int(bits)),
            entry(b"ColorSpace", Object::Name(b"DeviceGray".to_vec())),
        ]);
        dict.0.extend(mask.map(|m| entry(b"SMask", m)));
        Stream {
            dict,
            start: 0,
            len: 4,
        }
    }

    #[test]
    fn a_damaged_image_size() {
        // The number of pixels is 0 modulo 2^64.
        let pdf = crate::tests::pdf_file("<<>>", "", &[]);
        let image = gray(1 << 32, 1 << 32, 8, None);
        assert!(image_uri(&pdf, &image, [0.0; 3], &|_| None).is_err());
    }

    #[test]
    fn a_soft_mask_far_larger_than_its_data() {
        let pdf = crate::tests::pdf_file("<<>>", "", &[]);
        for size in [1 << 24, 1 << 40, i64::MAX] {
            let mask = Object::Stream(gray(size, size, 8, None).into());
            let image = gray(2, 2, 8, Some(mask));
            assert!(image_uri(&pdf, &image, [0.0; 3], &|_| None).is_ok());
        }
    }
}
