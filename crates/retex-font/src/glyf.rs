//! TrueType glyph bounding boxes from `glyf`/`loca`.
//!
//! Each glyph record of `glyf` starts with its contour count and its
//! bounding box (xMin, yMin, xMax, yMax); `loca` gives the record offsets.
//! Only the stored boxes are read; outlines are not decoded.

use crate::Error;
use crate::reader::Reader;

/// Reads the stored bounding box of every glyph. Empty glyphs get `None`.
pub fn bboxes(
    glyf: &[u8],
    loca: &[u8],
    index_to_loc_format: i16,
    num_glyphs: u16,
) -> Result<Vec<Option<[i16; 4]>>, Error> {
    let mut r = Reader::new(loca);
    let mut offsets = Vec::with_capacity(num_glyphs as usize + 1);
    for _ in 0..=num_glyphs {
        let o = if index_to_loc_format == 0 {
            r.u16()? as usize * 2
        } else {
            r.u32()? as usize
        };
        offsets.push(o);
    }
    let mut out = Vec::with_capacity(num_glyphs as usize);
    for w in offsets.windows(2) {
        if w[1] <= w[0] {
            out.push(None);
            continue;
        }
        let mut g = Reader::at(glyf, w[0])?;
        let _contours = g.i16()?;
        out.push(Some([g.i16()?, g.i16()?, g.i16()?, g.i16()?]));
    }
    Ok(out)
}
