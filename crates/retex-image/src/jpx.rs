//! JPEG 2000 files (JP2 and JPX, ISO/IEC 15444-1 annex I and -2 annex M):
//! their size and resolution. The file is embedded as it is
//! (`/JPXDecode`), as LuaTeX does.
//!
//! Behaviour established black-box against LuaTeX 1.22: only files with
//! the JP2 signature box are images (a bare codestream is not); the
//! resolution is the display resolution (`resd`) if there is one, else
//! the capture resolution (`resc`), each rounded to whole dpi (below
//! 0.5 dpi: none, 72 dpi); a zero denominator or a negative exponent
//! makes the image's dimensions invalid.

use crate::{Error, Info, Kind};

/// The signature box every JP2 or JPX file starts with.
pub const SIGNATURE: &[u8] = b"\0\0\0\x0cjP  \r\n\x87\n";

/// LuaTeX's message for an unusable resolution.
pub const INVALID: &str = "invalid image dimensions";

fn be16(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(i..i + 2)?.try_into().ok()?))
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?))
}

/// The boxes of `d` as (type, contents).
fn boxes(d: &[u8]) -> impl Iterator<Item = Result<(&[u8], &[u8]), Error>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= d.len() {
            return None;
        }
        let bad = || Error::Malformed("damaged JPEG 2000 box".to_owned());
        let (Some(len), Some(kind)) = (be32(d, at), d.get(at + 4..at + 8)) else {
            at = d.len();
            return Some(Err(bad()));
        };
        let (header, len) = match len {
            // To the end of the file.
            0 => (8, d.len() - at),
            1 => match d
                .get(at + 8..at + 16)
                .and_then(|b| usize::try_from(u64::from_be_bytes(b.try_into().ok()?)).ok())
            {
                Some(l) => (16, l),
                None => {
                    at = d.len();
                    return Some(Err(bad()));
                }
            },
            l => (8, l as usize),
        };
        let Some(body) = d.get(at + header..at + len).filter(|_| len >= header) else {
            at = d.len();
            return Some(Err(bad()));
        };
        at += len;
        Some(Ok((kind, body)))
    })
}

/// A resolution box (`resc` or `resd`) in dpi, (x, y).
fn resolution(b: &[u8]) -> Result<(u32, u32), Error> {
    let bad = || Error::Malformed("damaged JPEG 2000 resolution box".to_owned());
    let field = |n: usize, d: usize, e: usize| -> Result<u32, Error> {
        let (n, d) = (be16(b, n).ok_or_else(bad)?, be16(b, d).ok_or_else(bad)?);
        let e = *b.get(e).ok_or_else(bad)? as i8;
        if d == 0 || e < 0 {
            return Err(Error::Malformed(INVALID.to_owned()));
        }
        // Pixels per metre, to dots per inch.
        let ppm = f64::from(n) / f64::from(d) * 10f64.powi(i32::from(e));
        Ok((ppm * 0.0254).round().min(f64::from(u32::MAX)) as u32)
    };
    // Vertical first, then horizontal.
    let y = field(0, 2, 8)?;
    let x = field(4, 6, 9)?;
    Ok((x, y))
}

/// The size and resolution of a JP2 or JPX file.
pub fn probe(data: &[u8]) -> Result<Info, Error> {
    if !data.starts_with(SIGNATURE) {
        return Err(Error::UnknownFormat);
    }
    let mut size = None;
    let (mut capture, mut display) = (None, None);
    for b in boxes(data) {
        let (kind, body) = b?;
        if kind != b"jp2h" {
            continue;
        }
        for b in boxes(body) {
            let (kind, body) = b?;
            match kind {
                b"ihdr" => size = Some((be32(body, 4), be32(body, 0))),
                b"res " => {
                    for b in boxes(body) {
                        let (kind, body) = b?;
                        match kind {
                            b"resc" => capture = Some(resolution(body)?),
                            b"resd" => display = Some(resolution(body)?),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        break;
    }
    let Some((Some(width_px), Some(height_px))) = size else {
        return Err(Error::Malformed(
            "JPEG 2000 file without an image header".to_owned(),
        ));
    };
    let (x_dpi, y_dpi) = display.or(capture).unwrap_or((0, 0));
    Ok(Info {
        kind: Kind::Jpx,
        width_px,
        height_px,
        x_dpi,
        y_dpi,
        pages: 1,
        bbox: None,
        warnings: Vec::new(),
        rotate: 0,
        pdf_version: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JP2 file's boxes around `extra` boxes in its header: 120 × 80
    /// pixels.
    fn jp2(extra: &[u8]) -> Vec<u8> {
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b
        };
        let mut ihdr = 80u32.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&120u32.to_be_bytes());
        ihdr.extend_from_slice(&[0, 3, 7, 7, 0, 0]);
        let mut header = boxed(b"ihdr", &ihdr);
        header.extend_from_slice(extra);
        let mut f = SIGNATURE.to_vec();
        f.extend(boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "));
        f.extend(boxed(b"jp2h", &header));
        f.extend(boxed(b"jp2c", b"\xff\x4f\xff\x51"));
        f
    }

    fn res(boxes: &[(&[u8], [u16; 4], [i8; 2])]) -> Vec<u8> {
        let mut inner = Vec::new();
        for (kind, [vn, vd, hn, hd], [ve, he]) in boxes {
            inner.extend_from_slice(&18u32.to_be_bytes());
            inner.extend_from_slice(kind);
            for v in [vn, vd, hn, hd] {
                inner.extend_from_slice(&v.to_be_bytes());
            }
            inner.extend_from_slice(&[*ve as u8, *he as u8]);
        }
        let mut b = ((inner.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(b"res ");
        b.extend(inner);
        b
    }

    /// Sizes observed with LuaTeX 1.22.
    #[test]
    fn resolutions() {
        let size = |extra: &[u8]| {
            crate::natural_size(&probe(&jp2(extra)).map_err(|e| e.to_string()).unwrap())
        };
        assert_eq!(size(b""), (7893811, 5262541));
        // 300 dpi across, 150 down.
        assert_eq!(
            size(&res(&[(b"resc", [5906, 1, 11811, 1], [0, 0])])),
            (1894515, 2526020)
        );
        // The display resolution wins, before or after the capture one.
        let both = [
            (b"resc".as_slice(), [5906, 1, 5906, 1], [0, 0]),
            (b"resd", [11811, 1, 11811, 1], [0, 0]),
        ];
        assert_eq!(size(&res(&both)), (1894515, 1263010));
        assert_eq!(size(&res(&[both[1], both[0]])), (1894515, 1263010));
        // 76.45 and 76.96 dpi round; so do exponents and denominators.
        assert_eq!(
            size(&res(&[(b"resc", [3010, 1, 3030, 1], [0, 0])])),
            (7381226, 4985565)
        );
        assert_eq!(
            size(&res(&[(b"resc", [30, 1, 30, 1], [2, 2])])),
            (7478347, 4985565)
        );
        assert_eq!(
            size(&res(&[(b"resc", [5000, 3, 5000, 3], [0, 0])])),
            (13532248, 9021499)
        );
        // Under half a dpi: none.
        assert_eq!(
            size(&res(&[(b"resc", [19, 1, 19, 1], [0, 0])])),
            (7893811, 5262541)
        );
        // A zero denominator, a negative exponent: invalid.
        for (fraction, exponent) in [
            ([3000, 0, 3000, 0], [0, 0]),
            ([30000, 1, 30000, 1], [-1, -1]),
        ] {
            let err = probe(&jp2(&res(&[(b"resc", fraction, exponent)])))
                .unwrap_err()
                .to_string();
            assert_eq!(err, INVALID);
        }
        // A bare codestream is not an image.
        assert!(matches!(
            probe(b"\xff\x4f\xff\x51"),
            Err(Error::UnknownFormat)
        ));
    }
}
