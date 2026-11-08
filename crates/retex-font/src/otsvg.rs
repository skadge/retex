//! SVG glyphs: the `SVG ` table (OpenType specification, "SVG"), as in
//! Twemoji's and EmojiOne's colour fonts.
//!
//! The table holds SVG documents, each for a range of glyphs; the element
//! with id `glyph<gid>` of a glyph's document draws it, in font units, y
//! downwards, its origin at the glyph's origin. A document may be
//! compressed with gzip.

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// The SVG documents of a font.
#[derive(Debug, Clone)]
pub struct SvgGlyphs {
    data: Vec<u8>,
    /// First and last glyph, and the document's range in `data`, sorted.
    records: Vec<(u16, u16, std::ops::Range<usize>)>,
}

impl SvgGlyphs {
    /// Reads the SVG documents of font `index` in file `data`, if it has
    /// table `SVG `.
    pub fn load(data: &[u8], index: u32) -> Result<Option<SvgGlyphs>, Error> {
        let dir = TableDirectory::parse(data, index)?;
        match dir.table(data, Tag::new("SVG "))? {
            Some(t) => Self::parse(t),
            None => Ok(None),
        }
    }

    /// Reads table `SVG `; `None` if it has no document.
    pub fn parse(table: &[u8]) -> Result<Option<SvgGlyphs>, Error> {
        let mut r = Reader::new(table);
        let _version = r.u16()?;
        let list = r.u32()? as usize;
        let mut l = Reader::at(table, list)?;
        let n = l.u16()?;
        let mut records = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            let (first, last) = (l.u16()?, l.u16()?);
            let at = list + l.u32()? as usize;
            let len = l.u32()? as usize;
            if first <= last
                && let Some(end) = at.checked_add(len)
                && end <= table.len()
                && len > 0
            {
                records.push((first, last, at..end));
            }
        }
        records.sort_by_key(|r| r.0);
        Ok((!records.is_empty()).then(|| SvgGlyphs {
            data: table.to_vec(),
            records,
        }))
    }

    /// The SVG document of glyph `gid`, if it has one (possibly
    /// compressed).
    pub fn document(&self, gid: u16) -> Option<&[u8]> {
        let i = self
            .records
            .partition_point(|r| r.0 <= gid)
            .checked_sub(1)?;
        let (_, last, range) = &self.records[i];
        (gid <= *last).then(|| &self.data[range.clone()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_by_glyph() {
        let docs: [&[u8]; 2] = [b"<svg id='a'/>", b"<svg id='b'/>"];
        let mut t = vec![0, 0, 0, 0, 0, 10, 0, 0, 0, 0];
        t.extend_from_slice(&2u16.to_be_bytes());
        let mut at = 2 + 2 * 12;
        for (i, (first, last)) in [(3u16, 5u16), (8, 8)].into_iter().enumerate() {
            t.extend_from_slice(&first.to_be_bytes());
            t.extend_from_slice(&last.to_be_bytes());
            t.extend_from_slice(&(at as u32).to_be_bytes());
            t.extend_from_slice(&(docs[i].len() as u32).to_be_bytes());
            at += docs[i].len();
        }
        for d in docs {
            t.extend_from_slice(d);
        }
        let s = SvgGlyphs::parse(&t).unwrap().unwrap();
        assert_eq!(s.document(4), Some(docs[0]));
        assert_eq!(s.document(5), Some(docs[0]));
        assert_eq!(s.document(8), Some(docs[1]));
        assert_eq!(s.document(2), None);
        assert_eq!(s.document(6), None);
        assert!(SvgGlyphs::parse(&t[..12]).is_err());
    }
}
