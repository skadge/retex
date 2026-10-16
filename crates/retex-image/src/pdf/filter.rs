//! Stream filters (ISO 32000-1:2008, §7.4): decoding only.
//!
//! Decoding is needed for cross-reference and object streams, for pages
//! whose content is split over several streams (they are joined into one
//! form XObject), and for LuaTeX's behaviour of writing Flate streams
//! uncompressed when `\pdfvariable compresslevel` is 0. Streams that are
//! copied as they are never go through this module.

use std::io::Read;

use super::object::{Dict, Object};

/// Why a stream could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// A filter this module does not implement (`DCTDecode`, …).
    Unsupported(Vec<u8>),
    /// The data is damaged.
    Damaged(&'static str),
}

/// Upper bound for decoded data, against decompression bombs.
const MAX_DECODED: u64 = 1 << 31;

/// Applies the filters named in `dict` (`/Filter` and `/DecodeParms`,
/// already resolved) to `data`.
pub fn decode(dict: &Dict, data: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let filters: Vec<&[u8]> = match dict.get(b"Filter") {
        None | Some(Object::Null) => return Ok(data.to_vec()),
        Some(Object::Name(n)) => vec![n],
        Some(Object::Array(a)) => a
            .iter()
            .map(|o| match o {
                Object::Name(n) => Ok(&n[..]),
                _ => Err(DecodeError::Damaged("bad /Filter")),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(DecodeError::Damaged("bad /Filter")),
    };
    let parms = |i: usize| -> Option<&Dict> {
        match dict.get(b"DecodeParms").or_else(|| dict.get(b"DP")) {
            Some(Object::Dict(d)) if i == 0 => Some(d),
            Some(Object::Array(a)) => match a.get(i) {
                Some(Object::Dict(d)) => Some(d),
                _ => None,
            },
            _ => None,
        }
    };
    let mut cur = data.to_vec();
    for (i, f) in filters.iter().enumerate() {
        cur = decode_one(f, parms(i), &cur)?;
    }
    Ok(cur)
}

/// Applies one filter.
pub fn decode_one(
    filter: &[u8],
    parms: Option<&Dict>,
    data: &[u8],
) -> Result<Vec<u8>, DecodeError> {
    match filter {
        b"FlateDecode" | b"Fl" => predict(parms, inflate(data)?),
        b"LZWDecode" | b"LZW" => {
            let early = parms
                .and_then(|p| p.get(b"EarlyChange"))
                .and_then(Object::as_i64)
                .unwrap_or(1);
            predict(parms, lzw(data, early != 0)?)
        }
        b"ASCIIHexDecode" | b"AHx" => ascii_hex(data),
        b"ASCII85Decode" | b"A85" => ascii85(data),
        b"RunLengthDecode" | b"RL" => run_length(data),
        other => Err(DecodeError::Unsupported(other.to_vec())),
    }
}

/// zlib decompression. Data after a damaged or truncated end is dropped,
/// as long as something could be decoded.
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity(data.len().saturating_mul(3));
    let mut dec = flate2::read::ZlibDecoder::new(data).take(MAX_DECODED);
    match dec.read_to_end(&mut out) {
        Ok(_) => Ok(out),
        Err(_) if !out.is_empty() => Ok(out),
        Err(_) => Err(DecodeError::Damaged("damaged Flate data")),
    }
}

/// Undoes a TIFF or PNG predictor (`/Predictor` in `/DecodeParms`).
fn predict(parms: Option<&Dict>, data: Vec<u8>) -> Result<Vec<u8>, DecodeError> {
    let Some(p) = parms else { return Ok(data) };
    let int = |k: &[u8], def: i64| p.get(k).and_then(Object::as_i64).unwrap_or(def);
    let predictor = int(b"Predictor", 1);
    if predictor <= 1 {
        return Ok(data);
    }
    let colors = int(b"Colors", 1).clamp(1, 32) as usize;
    let bits = int(b"BitsPerComponent", 8).clamp(1, 16) as usize;
    let columns = int(b"Columns", 1).clamp(1, 1 << 24) as usize;
    let bpp = (colors * bits).div_ceil(8);
    let row = (colors * bits * columns).div_ceil(8);
    if predictor == 2 {
        if bits != 8 {
            return Err(DecodeError::Unsupported(b"TIFF predictor".to_vec()));
        }
        let mut data = data;
        for r in data.chunks_mut(row) {
            for i in bpp..r.len() {
                r[i] = r[i].wrapping_add(r[i - bpp]);
            }
        }
        return Ok(data);
    }
    // PNG predictors: each row starts with its filter type byte.
    let mut out = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; row];
    for chunk in data.chunks(row + 1) {
        let (&ty, src) = chunk.split_first().unwrap_or((&0, &[]));
        let mut cur = vec![0u8; row];
        cur[..src.len()].copy_from_slice(src);
        for i in 0..row {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            let x = cur[i];
            cur[i] = match ty {
                0 => x,
                1 => x.wrapping_add(a),
                2 => x.wrapping_add(b),
                3 => x.wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => x.wrapping_add(paeth(a, b, c)),
                _ => return Err(DecodeError::Damaged("bad PNG predictor")),
            };
        }
        out.extend_from_slice(&cur[..src.len()]);
        prev = cur;
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn is_white(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ascii_hex(data: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut hi: Option<u8> = None;
    for &c in data {
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            b'>' => break,
            c if is_white(c) => continue,
            _ => return Err(DecodeError::Damaged("bad ASCIIHex data")),
        };
        match hi.take() {
            Some(h) => out.push(h << 4 | v),
            None => hi = Some(v),
        }
    }
    if let Some(h) = hi {
        out.push(h << 4);
    }
    Ok(out)
}

fn ascii85(data: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity(data.len() * 4 / 5);
    let mut group = [0u32; 5];
    let mut n = 0;
    let mut i = 0;
    if data.starts_with(b"<~") {
        i = 2;
    }
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group[n] = u32::from(c - b'!');
                n += 1;
                if n == 5 {
                    let v = group.iter().fold(0u64, |acc, &d| acc * 85 + u64::from(d));
                    out.extend_from_slice(&(v as u32).to_be_bytes());
                    n = 0;
                }
            }
            c if is_white(c) => {}
            _ => return Err(DecodeError::Damaged("bad ASCII85 data")),
        }
    }
    if n > 1 {
        for g in group.iter_mut().skip(n) {
            *g = 84;
        }
        let v = group.iter().fold(0u64, |acc, &d| acc * 85 + u64::from(d));
        out.extend_from_slice(&(v as u32).to_be_bytes()[..n - 1]);
    }
    Ok(out)
}

fn run_length(data: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity(data.len() * 2);
    let mut i = 0;
    while let Some(&len) = data.get(i) {
        i += 1;
        match len {
            128 => break,
            0..=127 => {
                let n = usize::from(len) + 1;
                let end = (i + n).min(data.len());
                out.extend_from_slice(&data[i..end]);
                i = end;
            }
            _ => {
                let Some(&b) = data.get(i) else { break };
                i += 1;
                out.extend(std::iter::repeat_n(b, 257 - usize::from(len)));
            }
        }
    }
    Ok(out)
}

fn lzw(data: &[u8], early: bool) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::with_capacity(data.len() * 3);
    let mut table: Vec<Vec<u8>> = Vec::new();
    let reset = |t: &mut Vec<Vec<u8>>| {
        t.clear();
        t.extend((0..=255u8).map(|b| vec![b]));
        t.push(Vec::new()); // 256: clear
        t.push(Vec::new()); // 257: end of data
    };
    reset(&mut table);
    let mut width = 9;
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut prev: Option<usize> = None;
    for &byte in data {
        acc = acc << 8 | u32::from(byte);
        nbits += 8;
        while nbits >= width {
            let code = ((acc >> (nbits - width)) & ((1 << width) - 1)) as usize;
            nbits -= width;
            if code == 256 {
                reset(&mut table);
                width = 9;
                prev = None;
                continue;
            }
            if code == 257 {
                return Ok(out);
            }
            let entry = if code < table.len() {
                table[code].clone()
            } else if let Some(p) = prev.filter(|_| code == table.len()) {
                let mut e = table[p].clone();
                e.push(table[p][0]);
                e
            } else {
                return Err(DecodeError::Damaged("bad LZW code"));
            };
            out.extend_from_slice(&entry);
            if let Some(p) = prev
                && table.len() < 4096
            {
                let mut e = table[p].clone();
                e.push(entry[0]);
                table.push(e);
            }
            prev = Some(code);
            let next = table.len() + usize::from(early);
            width = if next >= 2048 {
                12
            } else if next >= 1024 {
                11
            } else if next >= 512 {
                10
            } else {
                9
            };
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zlib(d: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(d).unwrap();
        e.finish().unwrap()
    }

    fn dict(entries: Vec<(&str, Object)>) -> Dict {
        Dict(
            entries
                .into_iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v))
                .collect(),
        )
    }

    #[test]
    fn flate_with_png_up_predictor() {
        let rows = [2u8, 1, 2, 3, 4, 2, 1, 1, 1, 1];
        let d = dict(vec![
            ("Filter", Object::Name(b"FlateDecode".to_vec())),
            (
                "DecodeParms",
                Object::Dict(dict(vec![
                    ("Predictor", Object::Int(12)),
                    ("Columns", Object::Int(4)),
                ])),
            ),
        ]);
        assert_eq!(decode(&d, &zlib(&rows)).unwrap(), [1, 2, 3, 4, 2, 3, 4, 5]);
    }

    #[test]
    fn ascii_filters() {
        assert_eq!(ascii_hex(b"48 65 6c6C6f7>").unwrap(), b"Hellop");
        assert_eq!(ascii85(b"87cURD]i,\"Ebo80~>").unwrap(), b"Hello World!");
        assert_eq!(ascii85(b"z~>").unwrap(), [0, 0, 0, 0]);
        assert_eq!(
            run_length(&[2, b'a', b'b', b'c', 254, b'x', 128]).unwrap(),
            b"abcxxx"
        );
    }

    #[test]
    fn lzw_spec_example() {
        // ISO 32000-1, §7.4.4.2: "-----A---B" encoded with EarlyChange 1.
        let enc = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
        assert_eq!(lzw(&enc, true).unwrap(), b"-----A---B");
    }

    #[test]
    fn unsupported_filter() {
        let d = dict(vec![("Filter", Object::Name(b"DCTDecode".to_vec()))]);
        assert!(matches!(decode(&d, b""), Err(DecodeError::Unsupported(_))));
    }
}
