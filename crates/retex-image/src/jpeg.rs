//! JPEG: size, resolution and the facts needed to embed the file as is
//! (`/DCTDecode`).

use crate::{Error, Info, Kind};

/// What the PDF image dictionary of a JPEG needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Colour components: 1 (gray), 3 (RGB/YCbCr) or 4 (CMYK).
    pub components: u8,
    /// Bits per component (8, or 12 for extended JPEG).
    pub bits: u8,
    /// Whether the file has an Adobe APP14 segment (CMYK data is then
    /// stored inverted and needs a `/Decode` array).
    pub adobe: bool,
    /// Whether the coding is progressive.
    pub progressive: bool,
    /// JFIF density (units, x, y): units 0 = aspect ratio only, 1 = dots
    /// per inch, 2 = dots per centimetre.
    jfif: Option<(u8, u16, u16)>,
    /// Exif resolution in dpi.
    exif_dpi: Option<(u32, u32)>,
}

fn be16(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

/// The resolution in an Exif (TIFF) block: XResolution, YResolution and
/// ResolutionUnit of the first IFD, in dpi.
pub(crate) fn exif_resolution(tiff: &[u8]) -> Option<(u32, u32)> {
    let le = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |i: usize| -> Option<u16> {
        let b = tiff.get(i..i + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let u32_at = |i: usize| -> Option<u32> {
        let b = tiff.get(i..i + 4)?;
        Some(if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    let (mut x, mut y, mut unit) = (None, None, 2u16);
    for k in 0..n {
        let e = ifd + 2 + 12 * k;
        let tag = u16_at(e)?;
        let rational = || -> Option<f64> {
            let off = u32_at(e + 8)? as usize;
            let (num, den) = (u32_at(off)?, u32_at(off + 4)?);
            // LuaTeX keeps the integer part of the rational.
            (den != 0).then(|| f64::from(num / den))
        };
        match tag {
            0x011A => x = rational(),
            0x011B => y = rational(),
            0x0128 => unit = u16_at(e + 8)?,
            _ => {}
        }
    }
    let scale = match unit {
        2 => 1.0,
        3 => 2.54,
        _ => return None,
    };
    let dpi = |v: f64| (v * scale).round() as u32;
    Some((dpi(x?), dpi(y?)))
}

/// Parses the segments up to the first scan.
pub fn header(data: &[u8]) -> Result<Header, Error> {
    let bad = || Error::Malformed("damaged JPEG file".into());
    if data.get(0..2) != Some(&[0xFF, 0xD8]) {
        return Err(bad());
    }
    let mut h = Header {
        width: 0,
        height: 0,
        components: 0,
        bits: 8,
        adobe: false,
        progressive: false,
        jfif: None,
        exif_dpi: None,
    };
    let mut pos = 2;
    let mut seen_frame = false;
    loop {
        // Skip fill bytes before a marker.
        while data.get(pos) == Some(&0xFF) && data.get(pos + 1) == Some(&0xFF) {
            pos += 1;
        }
        if data.get(pos) != Some(&0xFF) {
            return Err(bad());
        }
        let marker = *data.get(pos + 1).ok_or_else(bad)?;
        pos += 2;
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            continue; // markers without a length
        }
        let len = usize::from(be16(data, pos).ok_or_else(bad)?);
        let body = data.get(pos + 2..pos + len).ok_or_else(bad)?;
        match marker {
            0xE0 if body.starts_with(b"JFIF\0") && body.len() >= 12 => {
                h.jfif = Some((
                    body[7],
                    u16::from_be_bytes([body[8], body[9]]),
                    u16::from_be_bytes([body[10], body[11]]),
                ));
            }
            0xE1 if body.starts_with(b"Exif\0\0") => {
                h.exif_dpi = exif_resolution(&body[6..]);
            }
            0xEE if body.starts_with(b"Adobe") => h.adobe = true,
            // Start of frame (all coding processes; not DHT, JPG, DAC).
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) && !seen_frame => {
                seen_frame = true;
                h.bits = *body.first().ok_or_else(bad)?;
                h.height = u32::from(be16(body, 1).ok_or_else(bad)?);
                h.width = u32::from(be16(body, 3).ok_or_else(bad)?);
                h.components = *body.get(5).ok_or_else(bad)?;
                h.progressive = matches!(marker, 0xC2 | 0xC6 | 0xCA | 0xCE);
            }
            0xDA => break, // start of scan
            _ => {}
        }
        pos += len;
    }
    if !seen_frame {
        return Err(bad());
    }
    Ok(h)
}

/// Reads the size and resolution.
pub fn probe(data: &[u8]) -> Result<Info, Error> {
    let h = header(data)?;
    let jfif_dpi = match h.jfif {
        Some((1, x, y)) => Some((u32::from(x), u32::from(y))),
        // Dots per centimetre are truncated to whole dpi.
        Some((2, x, y)) => Some(((f64::from(x) * 2.54) as u32, (f64::from(y) * 2.54) as u32)),
        _ => None,
    };
    let mut warnings = Vec::new();
    let (x_dpi, y_dpi) = match (h.exif_dpi, jfif_dpi) {
        (Some(e), Some(j)) => {
            if e != j {
                warnings.push((
                    "readjpg".to_owned(),
                    format!(
                        "Exif resolution {}dpi x {}dpi differs from the input resolution {}dpi x {}dpi",
                        e.0, e.1, j.0, j.1
                    ),
                ));
            }
            e
        }
        (Some(e), None) => e,
        (None, Some(j)) => j,
        (None, None) => (0, 0),
    };
    Ok(Info {
        kind: Kind::Jpeg,
        width_px: h.width,
        height_px: h.height,
        x_dpi,
        y_dpi,
        pages: 1,
        bbox: None,
        warnings,
        rotate: 0,
        pdf_version: None,
    })
}

/// The resolution pdfTeX takes for a JPEG file: the JFIF density when the
/// file has one (units 0, an aspect ratio, giving the default 72 dpi as
/// (0, 0)), the Exif resolution only without it (observed with pdflatex:
/// JFIF 96 dpi and Exif 300 dpi give 96 dpi, JFIF units 0 and Exif 300 dpi
/// give 72 dpi, where LuaTeX takes the Exif resolution).
pub fn pdftex_resolution(data: &[u8]) -> Option<(u32, u32)> {
    let h = header(data).ok()?;
    match h.jfif {
        Some((1, x, y)) => Some((u32::from(x), u32::from(y))),
        Some((2, x, y)) => Some(((f64::from(x) * 2.54) as u32, (f64::from(y) * 2.54) as u32)),
        Some(_) => Some((0, 0)),
        None => Some(h.exif_dpi.unwrap_or((0, 0))),
    }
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

    #[test]
    fn headers() {
        let h = header(&read("cmyk.jpg")).unwrap();
        assert_eq!(
            (h.width, h.height, h.components, h.adobe),
            (90, 70, 4, true)
        );
        let p = header(&read("progressive.jpg")).unwrap();
        assert!(p.progressive);
        assert_eq!(header(&read("gray.jpg")).unwrap().components, 1);
    }

    #[test]
    fn pdftex_takes_jfif_first() {
        // JFIF 37 dots/cm (93 dpi) and Exif 94 dpi: pdfTeX takes the JFIF.
        let d = read("exif-94dpi-jfif-37dpcm.jpg");
        assert_eq!(pdftex_resolution(&d), Some((93, 93)));
    }

    #[test]
    fn exif_takes_precedence() {
        // JFIF 37 dots/cm (93 dpi), Exif 94 dpi, 240x160 pixels.
        let i = probe(&read("exif-94dpi-jfif-37dpcm.jpg")).unwrap();
        assert_eq!((i.x_dpi, i.y_dpi), (94, 94));
        assert_eq!(
            i.warnings[0].1,
            "Exif resolution 94dpi x 94dpi differs from the input resolution 93dpi x 93dpi"
        );
        // LuaTeX sizes this image 184.51868pt x 123.01245pt; retex's
        // natural_size gives 31sp more: an open issue.
    }
}
