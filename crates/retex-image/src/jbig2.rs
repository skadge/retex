//! JBIG2 files (ITU T.88 annex D): their pages' size and resolution, and
//! a page's segments as PDF embeds them (`/JBIG2Decode`, ISO 32000-2
//! 7.4.7), as LuaTeX does.
//!
//! Behaviour established black-box against LuaTeX 1.22: the number of
//! pages is the file header's (0 when the header leaves it out); a page's
//! size and resolution come from its page information segment, the
//! resolution rounded to whole dpi (none: 72 dpi). A page's stream holds
//! its segments, in order, without its end-of-page segment, each header
//! unchanged but for its page association, which becomes 1. When the
//! file has segments that belong to no page (other than the end of the
//! file), every page refers to a `/JBIG2Globals` stream holding those
//! the pages' segments refer to, unchanged (here: those any page of the
//! file refers to; LuaTeX: those of the pages written).

use crate::{Error, Info, Kind};

/// The file header's identifier.
pub const SIGNATURE: &[u8] = b"\x97JB2\r\n\x1a\n";

const PAGE_INFORMATION: u8 = 48;
const END_OF_PAGE: u8 = 49;
const END_OF_FILE: u8 = 51;

/// A segment of a JBIG2 file.
#[derive(Clone, Debug)]
pub struct Segment<'a> {
    /// Its type.
    pub kind: u8,
    /// The page it belongs to (0: none).
    pub page: u32,
    /// The segments it refers to.
    pub refers_to: Vec<u32>,
    /// Its number.
    pub number: u32,
    /// Its header, as in the file.
    header: &'a [u8],
    /// Where its page association is in `header`, and its size (1 or 4).
    page_field: (usize, usize),
    /// Its data.
    data: &'a [u8],
}

fn malformed(what: &str) -> Error {
    Error::Malformed(format!("damaged JBIG2 file ({what})"))
}

fn be32(d: &[u8], i: usize) -> Result<u32, Error> {
    d.get(i..i + 4)
        .map(|b| u32::from_be_bytes(b.try_into().unwrap_or_default()))
        .ok_or_else(|| malformed("truncated"))
}

/// A segment header at `at`: the segment without its data, and the
/// length of its data.
fn header(d: &[u8], at: usize) -> Result<(Segment<'_>, usize), Error> {
    let number = be32(d, at)?;
    let flags = *d.get(at + 4).ok_or_else(|| malformed("truncated"))?;
    let mut i = at + 5;
    let first = *d.get(i).ok_or_else(|| malformed("truncated"))?;
    let count = if first >> 5 == 7 {
        // Long form: a count, then one retention bit per segment and one
        // for this one.
        let n = be32(d, i)? & 0x1fff_ffff;
        i += 4 + (n as usize + 1).div_ceil(8);
        n
    } else {
        i += 1;
        u32::from(first >> 5)
    };
    let width = match number {
        0..=256 => 1,
        257..=65536 => 2,
        _ => 4,
    };
    let mut refers_to = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let b = d.get(i..i + width).ok_or_else(|| malformed("truncated"))?;
        refers_to.push(b.iter().fold(0u32, |v, &x| v << 8 | u32::from(x)));
        i += width;
    }
    let size = if flags & 0x40 != 0 { 4 } else { 1 };
    let page_field = (i - at, size);
    let page = if size == 4 {
        be32(d, i)?
    } else {
        u32::from(*d.get(i).ok_or_else(|| malformed("truncated"))?)
    };
    i += size;
    let len = be32(d, i)?;
    i += 4;
    if len == u32::MAX {
        return Err(Error::Malformed(
            "JBIG2 segments of unknown length are not supported".to_owned(),
        ));
    }
    let segment = Segment {
        kind: flags & 0x3f,
        page,
        refers_to,
        number,
        header: &d[at..i],
        page_field,
        data: &[],
    };
    Ok((segment, len as usize))
}

/// A JBIG2 file's segments and its number of pages (0 if the header
/// does not say).
pub fn segments(d: &[u8]) -> Result<(Vec<Segment<'_>>, u32), Error> {
    if !d.starts_with(SIGNATURE) {
        return Err(Error::UnknownFormat);
    }
    let flags = *d.get(8).ok_or_else(|| malformed("truncated"))?;
    let (pages, mut at) = if flags & 2 == 0 {
        (be32(d, 9)?, 13)
    } else {
        (0, 9)
    };
    let mut out = Vec::new();
    let data = |at: usize, len: usize| {
        at.checked_add(len)
            .and_then(|end| d.get(at..end))
            .ok_or_else(|| malformed("truncated"))
    };
    if flags & 1 != 0 {
        // Sequential: each header followed by its data.
        while at < d.len() {
            let (mut s, len) = header(d, at)?;
            at += s.header.len();
            s.data = data(at, len)?;
            at += len;
            let end = s.kind == END_OF_FILE;
            out.push(s);
            if end {
                break;
            }
        }
    } else {
        // Random access: the headers up to the end of the file, then
        // the data in the same order.
        let mut lens = Vec::new();
        loop {
            let (s, len) = header(d, at)?;
            at += s.header.len();
            let end = s.kind == END_OF_FILE;
            out.push(s);
            lens.push(len);
            if end || at >= d.len() {
                break;
            }
        }
        for (s, len) in out.iter_mut().zip(lens) {
            s.data = data(at, len)?;
            at += len;
        }
    }
    Ok((out, pages))
}

/// Page `page`'s information segment: (width, height, x dpi, y dpi).
fn page_info(segs: &[Segment<'_>], page: u32) -> Result<(u32, u32, u32, u32), Error> {
    let s = segs
        .iter()
        .find(|s| s.kind == PAGE_INFORMATION && s.page == page)
        .ok_or_else(|| Error::Malformed(format!("page {page} not found in image file")))?;
    let field = |i| be32(s.data, i);
    let dpi = |ppm: u32| (f64::from(ppm) * 0.0254).round() as u32;
    Ok((field(0)?, field(4)?, dpi(field(8)?), dpi(field(12)?)))
}

/// The size and resolution of page `page` (1-based) of a JBIG2 file.
pub fn probe(data: &[u8], page: u32) -> Result<Info, Error> {
    let (segs, pages) = segments(data)?;
    let (width_px, height_px, x_dpi, y_dpi) = page_info(&segs, page)?;
    if height_px == u32::MAX {
        return Err(Error::Malformed(
            "JBIG2 pages of unknown height are not supported".to_owned(),
        ));
    }
    Ok(Info {
        kind: Kind::Jbig2,
        width_px,
        height_px,
        x_dpi,
        y_dpi,
        pages,
        bbox: None,
        warnings: Vec::new(),
        rotate: 0,
        pdf_version: None,
    })
}

/// A page of a JBIG2 file, as PDF embeds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The image stream's data.
    pub stream: Vec<u8>,
    /// The data of the file's `/JBIG2Globals` stream, if it needs one
    /// (the same for every page of the file).
    pub globals: Option<Vec<u8>>,
}

fn write(out: &mut Vec<u8>, s: &Segment<'_>, page: Option<u32>) {
    match page {
        Some(p) => {
            let (at, size) = s.page_field;
            out.extend_from_slice(&s.header[..at]);
            if size == 4 {
                out.extend_from_slice(&p.to_be_bytes());
            } else {
                out.push(p as u8);
            }
            out.extend_from_slice(&s.header[at + size..]);
        }
        None => out.extend_from_slice(s.header),
    }
    out.extend_from_slice(s.data);
}

/// Page `page` (1-based) of a JBIG2 file, for `/JBIG2Decode`.
pub fn embed(data: &[u8], page: u32) -> Result<Page, Error> {
    let (segs, _) = segments(data)?;
    let (width, height, _, _) = page_info(&segs, page)?;
    let mut stream = Vec::new();
    for s in segs
        .iter()
        .filter(|s| s.page == page && s.kind != END_OF_PAGE)
    {
        write(&mut stream, s, Some(1));
    }
    let global = |s: &&Segment<'_>| s.page == 0 && s.kind != END_OF_FILE;
    let globals = segs.iter().any(|s| global(&s)).then(|| {
        let used: std::collections::HashSet<u32> = segs
            .iter()
            .filter(|s| s.page != 0)
            .flat_map(|s| s.refers_to.iter().copied())
            .collect();
        let mut g = Vec::new();
        for s in segs
            .iter()
            .filter(global)
            .filter(|s| used.contains(&s.number))
        {
            write(&mut g, s, None);
        }
        g
    });
    Ok(Page {
        width,
        height,
        stream,
        globals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A segment: header (short forms) and data.
    fn seg(number: u32, kind: u8, page: u8, refs: &[u8], data: &[u8]) -> Vec<u8> {
        let mut s = number.to_be_bytes().to_vec();
        s.push(kind);
        s.push((refs.len() as u8) << 5);
        s.extend_from_slice(refs);
        s.push(page);
        s.extend_from_slice(&(data.len() as u32).to_be_bytes());
        s.extend_from_slice(data);
        s
    }

    fn info(w: u32, h: u32, xres: u32, yres: u32) -> Vec<u8> {
        let mut d = Vec::new();
        for v in [w, h, xres, yres] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        d.extend_from_slice(&[0, 0, 0]);
        d
    }

    /// A two-page file with a code table that page 1's region refers to,
    /// and an unused one.
    fn file(sequential: bool) -> Vec<u8> {
        let segs = [
            seg(0, 53, 0, &[], b"table"),
            seg(1, 53, 0, &[], b"unused"),
            seg(2, 48, 1, &[], &info(200, 120, 11811, 5906)),
            seg(3, 39, 1, &[0], b"region one"),
            seg(4, 49, 1, &[], b""),
            seg(5, 48, 2, &[], &info(160, 100, 0, 0)),
            seg(6, 39, 2, &[], b"region two"),
            seg(7, 49, 2, &[], b""),
            seg(8, 51, 0, &[], b""),
        ];
        let mut f = SIGNATURE.to_vec();
        f.push(u8::from(sequential));
        f.extend_from_slice(&2u32.to_be_bytes());
        if sequential {
            f.extend(segs.concat());
        } else {
            // Headers (each segment less its data), then the data.
            let lens = [5, 6, 19, 10, 0, 19, 10, 0, 0];
            for (s, l) in segs.iter().zip(lens) {
                f.extend_from_slice(&s[..s.len() - l]);
            }
            for (s, l) in segs.iter().zip(lens) {
                f.extend_from_slice(&s[s.len() - l..]);
            }
        }
        f
    }

    #[test]
    fn pages() {
        for sequential in [true, false] {
            let f = file(sequential);
            let i = probe(&f, 1).unwrap();
            assert_eq!(
                (i.width_px, i.height_px, i.x_dpi, i.y_dpi, i.pages),
                (200, 120, 300, 150, 2)
            );
            // LuaTeX: 3157524sp × 3789029sp.
            assert_eq!(crate::natural_size(&i), (3157524, 3789029));
            let p = embed(&f, 2).unwrap();
            let mut expected = seg(5, 48, 1, &[], &info(160, 100, 0, 0));
            expected.extend(seg(6, 39, 1, &[], b"region two"));
            assert_eq!((p.width, p.height), (160, 100));
            assert_eq!(p.stream, expected);
            assert_eq!(p.globals, Some(seg(0, 53, 0, &[], b"table")));
            assert_eq!(
                probe(&f, 3).unwrap_err().to_string(),
                "page 3 not found in image file"
            );
        }
    }
}
