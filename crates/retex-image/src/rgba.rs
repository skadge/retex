//! Pixels for programs that show pictures (an editor's preview of a
//! project's images): any raster format retex reads, JPEG included,
//! decoded to 8-bit RGBA.

use crate::{Error, Kind, MAX_PIXELS};

/// The pixels of an image: its width and height, and its samples, row by
/// row, four bytes a pixel (red, green, blue, alpha; alpha not
/// premultiplied).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba8 {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The samples, `width * height * 4` bytes.
    pub data: Vec<u8>,
}

/// Decodes a PNG, JPEG, GIF (its first frame), WebP, TIFF (its first
/// image) or JPEG XL file (with the `jxl` feature) to 8-bit RGBA: grey
/// and CMYK are converted to RGB, 16-bit samples rounded to 8 bits, and
/// an image without alpha is opaque. A PDF is not a raster: its pages
/// are drawn by retex's renderer (`retex::render_pdf`).
pub fn decode_rgba8(data: &[u8]) -> Result<Rgba8, Error> {
    let kind = crate::kind_of(data).ok_or(Error::UnknownFormat)?;
    let raster = match kind {
        Kind::Png => crate::png::decode(data)?,
        Kind::Jpeg => return jpeg(data),
        Kind::Gif | Kind::Webp | Kind::Tiff | Kind::Jxl => crate::raster::decode(kind, data)?,
        Kind::Pdf | Kind::Jpx | Kind::Jbig2 => return Err(Error::UnknownFormat),
    };
    from_raster(&raster)
}

fn jpeg(data: &[u8]) -> Result<Rgba8, Error> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), opts);
    d.decode_headers()
        .map_err(|e| Error::Malformed(format!("JPEG: {e:?}")))?;
    let (w, h) = d
        .dimensions()
        .ok_or_else(|| Error::Malformed("JPEG without a size".into()))?;
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(Error::Malformed("JPEG too large".into()));
    }
    let px = d
        .decode()
        .map_err(|e| Error::Malformed(format!("JPEG: {e:?}")))?;
    let out = d.output_colorspace();
    let data = match out {
        Some(ColorSpace::RGBA) => px,
        Some(ColorSpace::RGB) => px
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        Some(ColorSpace::Luma) => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => {
            return Err(Error::Malformed(
                "JPEG in an unexpected colour space".into(),
            ));
        }
    };
    Ok(Rgba8 {
        width: w as u32,
        height: h as u32,
        data,
    })
}

/// A decoded raster as 8-bit RGBA.
fn from_raster(r: &crate::png::Raster) -> Result<Rgba8, Error> {
    let n = (r.width as usize) * (r.height as usize);
    let bytes = if r.bits == 16 { 2 } else { 1 };
    let comps = r.components as usize;
    if r.data.len() < n * comps * bytes || !matches!(comps, 1 | 3 | 4) || !matches!(r.bits, 8 | 16)
    {
        return Err(Error::Malformed("unexpected raster layout".into()));
    }
    // The high byte of a 16-bit sample (big-endian), or the sample.
    let sample = |d: &[u8], i: usize| d[i * bytes];
    let mut out = Vec::with_capacity(n * 4);
    for p in 0..n {
        let s = |c: usize| sample(&r.data, p * comps + c);
        let (red, green, blue) = match comps {
            1 => (s(0), s(0), s(0)),
            3 => (s(0), s(1), s(2)),
            _ => {
                // DeviceCMYK samples: 0 is no ink.
                let k = 255 - u32::from(s(3));
                let ink = |c: u8| ((255 - u32::from(c)) * k / 255) as u8;
                (ink(s(0)), ink(s(1)), ink(s(2)))
            }
        };
        let alpha = r
            .alpha
            .as_ref()
            .map_or(255, |a| a.get(p * bytes).copied().unwrap_or(255));
        out.extend_from_slice(&[red, green, blue, alpha]);
    }
    Ok(Rgba8 {
        width: r.width,
        height: r.height,
        data: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasters_to_rgba() {
        let grey = crate::png::Raster {
            width: 2,
            height: 1,
            components: 1,
            bits: 8,
            data: vec![0, 200],
            alpha: Some(vec![255, 10]),
        };
        assert_eq!(
            from_raster(&grey).unwrap().data,
            [0, 0, 0, 255, 200, 200, 200, 10]
        );
        let cmyk = crate::png::Raster {
            width: 1,
            height: 1,
            components: 4,
            bits: 8,
            data: vec![255, 0, 0, 0],
            alpha: None,
        };
        assert_eq!(from_raster(&cmyk).unwrap().data, [0, 255, 255, 255]);
        let deep = crate::png::Raster {
            width: 1,
            height: 1,
            components: 3,
            bits: 16,
            data: vec![0x12, 0x34, 0xab, 0xcd, 0xff, 0x00],
            alpha: None,
        };
        assert_eq!(from_raster(&deep).unwrap().data, [0x12, 0xab, 0xff, 255]);
    }

    /// A PNG and a JPEG file of the same picture.
    #[test]
    fn png_and_jpeg_files() {
        // A 2x1 PNG: a red and a blue pixel.
        let png = {
            let mut out = Vec::new();
            {
                let mut e = ::png::Encoder::new(&mut out, 2, 1);
                e.set_color(::png::ColorType::Rgb);
                e.set_depth(::png::BitDepth::Eight);
                let mut w = e.write_header().unwrap();
                w.write_image_data(&[255, 0, 0, 0, 0, 255]).unwrap();
            }
            out
        };
        let img = decode_rgba8(&png).unwrap();
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.data, [255, 0, 0, 255, 0, 0, 255, 255]);
        // A grey JPEG, 8x8, made by the encoder the PDF/X code uses.
        let jpeg = include_bytes!("../tests/data/grey8.jpg");
        let img = decode_rgba8(jpeg).unwrap();
        assert_eq!((img.width, img.height), (8, 8));
        assert!(
            img.data
                .chunks(4)
                .all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2])
        );
        // A CMYK JPEG converts too.
        let cmyk = decode_rgba8(include_bytes!("../tests/data/cmyk.jpg")).unwrap();
        assert_eq!(cmyk.data.len(), (cmyk.width * cmyk.height * 4) as usize);
        assert!(decode_rgba8(b"%PDF-1.7").is_err());
    }
}
