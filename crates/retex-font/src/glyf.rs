//! TrueType outlines: the `glyf` and `loca` tables.
//!
//! `loca` gives the place of each glyph's record in `glyf`. A record
//! starts with its contour count and its bounding box (xMin, yMin, xMax,
//! yMax). With a count of zero or more, the contours follow (a
//! [`SimpleGlyph`]); with a negative one, the glyph is a composite of
//! other glyphs ([`Components`]).
//!
//! Written from the OpenType specification (chapters "glyf" and "loca").

use crate::Error;
use crate::reader::Reader;

/// Flags of the points of simple glyphs.
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
/// The flag is that of the next points too; a byte with their number
/// follows.
pub(crate) const REPEAT: u8 = 0x08;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;

/// Flags of the components of composite glyphs.
const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
const ARGS_ARE_XY_VALUES: u16 = 0x0002;
const WE_HAVE_A_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;
const WE_HAVE_INSTRUCTIONS: u16 = 0x0100;
const SCALED_COMPONENT_OFFSET: u16 = 0x0800;

/// The length of the contour count and the bounding box.
const HEADER: usize = 10;

/// The offsets in `glyf` of the glyphs' records and of the end of the last
/// one (`num_glyphs` + 1 offsets). `long` is whether `head`'s
/// `indexToLocFormat` is not 0.
pub fn loca_offsets(loca: &[u8], long: bool, num_glyphs: u16) -> Result<Vec<usize>, Error> {
    let mut r = Reader::new(loca);
    let mut out = Vec::with_capacity(usize::from(num_glyphs) + 1);
    for _ in 0..=num_glyphs {
        out.push(if long {
            r.u32()? as usize
        } else {
            usize::from(r.u16()?) * 2
        });
    }
    Ok(out)
}

/// Reads the stored bounding box of every glyph. Empty glyphs get `None`.
pub fn bboxes(
    glyf: &[u8],
    loca: &[u8],
    index_to_loc_format: i16,
    num_glyphs: u16,
) -> Result<Vec<Option<[i16; 4]>>, Error> {
    let offsets = loca_offsets(loca, index_to_loc_format != 0, num_glyphs)?;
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

/// A glyph with contours of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimpleGlyph<'a> {
    /// The index of the last point of each contour, as stored: in a
    /// damaged font they may decrease and exceed the points.
    pub ends: Vec<usize>,
    /// The hinting instructions.
    pub instructions: &'a [u8],
    /// The points: x, y and whether the point is on the curve.
    pub points: Vec<(i32, i32, bool)>,
}

impl<'a> SimpleGlyph<'a> {
    /// Reads the record of a glyph that is not a composite.
    pub fn parse(glyph: &'a [u8]) -> Result<SimpleGlyph<'a>, Error> {
        let mut r = Reader::new(glyph);
        let contours = r.i16()?;
        r.seek(HEADER)?;
        let ends = (0..contours)
            .map(|_| r.u16().map(usize::from))
            .collect::<Result<Vec<_>, _>>()?;
        let n = ends.last().map_or(0, |&e| e + 1);
        let len = usize::from(r.u16()?);
        let instructions = r.bytes(len)?;
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n {
            let f = r.u8()?;
            let times = if f & REPEAT != 0 { r.u8()? } else { 0 };
            flags.extend(std::iter::repeat_n(f, usize::from(times) + 1));
        }
        flags.truncate(n);
        let mut coordinates = |short: u8, same: u8| -> Result<Vec<i32>, Error> {
            let mut v = 0i32;
            let mut out = Vec::with_capacity(n);
            for &f in &flags {
                if f & short != 0 {
                    let d = i32::from(r.u8()?);
                    v += if f & same != 0 { d } else { -d };
                } else if f & same == 0 {
                    v += i32::from(r.i16()?);
                }
                out.push(v);
            }
            Ok(out)
        };
        let xs = coordinates(X_SHORT, X_SAME_OR_POSITIVE)?;
        let ys = coordinates(Y_SHORT, Y_SAME_OR_POSITIVE)?;
        let points = (0..n)
            .map(|i| (xs[i], ys[i], flags[i] & ON_CURVE != 0))
            .collect();
        Ok(SimpleGlyph {
            ends,
            instructions,
            points,
        })
    }

    /// The flags of the points, one byte each, and the x and y coordinates
    /// as stored: steps from the point before, left out when 0, of one
    /// byte below 256 and else of two.
    pub(crate) fn point_data(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut flags = Vec::with_capacity(self.points.len());
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        let (mut px, mut py) = (0, 0);
        for &(x, y, on) in &self.points {
            let mut f = if on { ON_CURVE } else { 0 };
            for (d, short, same, out) in [
                (x - px, X_SHORT, X_SAME_OR_POSITIVE, &mut xs),
                (y - py, Y_SHORT, Y_SAME_OR_POSITIVE, &mut ys),
            ] {
                if d == 0 {
                    f |= same;
                } else if d.abs() < 256 {
                    f |= short;
                    if d > 0 {
                        f |= same;
                    }
                    out.push(d.unsigned_abs() as u8);
                } else {
                    out.extend_from_slice(&(d as i16).to_be_bytes());
                }
            }
            (px, py) = (x, y);
            flags.push(f);
        }
        (flags, xs, ys)
    }

    /// The glyph's record, with the bounding box `bbox`.
    pub(crate) fn write(&self, bbox: [i16; 4]) -> Vec<u8> {
        let mut out = header(self.ends.len() as i16, bbox);
        for &e in &self.ends {
            out.extend_from_slice(&(e as u16).to_be_bytes());
        }
        out.extend_from_slice(&(self.instructions.len() as u16).to_be_bytes());
        out.extend_from_slice(self.instructions);
        let (flags, xs, ys) = self.point_data();
        for part in [flags, xs, ys] {
            out.extend_from_slice(&part);
        }
        out
    }
}

fn header(contours: i16, bbox: [i16; 4]) -> Vec<u8> {
    let mut out = contours.to_be_bytes().to_vec();
    for v in bbox {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

/// A component of a composite glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component<'a> {
    flags: u16,
    /// The component's glyph.
    pub glyph: u16,
    /// Where the glyph index is in the composite's record.
    pub glyph_at: usize,
    /// The two arguments: an [`offset`](Self::offset), or a point of the
    /// composite so far and the point of the component to put there.
    pub args: (i32, i32),
    /// The transformation as stored.
    transform: &'a [u8],
}

impl Component<'_> {
    /// The offset of the component, if it is placed by one.
    pub fn offset(&self) -> Option<(i32, i32)> {
        (self.flags & ARGS_ARE_XY_VALUES != 0).then_some(self.args)
    }

    /// Whether the transformation applies to the offset too.
    pub fn scales_offset(&self) -> bool {
        self.flags & SCALED_COMPONENT_OFFSET != 0
    }

    /// The transformation, if the component has one: `[a b c d]` takes
    /// (x, y) to (ax + cy, bx + dy).
    pub fn matrix(&self) -> Option<[f64; 4]> {
        let v: Vec<f64> = self
            .transform
            .chunks_exact(2)
            .map(|b| f64::from(i16::from_be_bytes([b[0], b[1]])) / 16384.0)
            .collect();
        match v[..] {
            [s] => Some([s, 0.0, 0.0, s]),
            [x, y] => Some([x, 0.0, 0.0, y]),
            [a, b, c, d] => Some([a, b, c, d]),
            _ => None,
        }
    }
}

/// The components of a composite glyph, in order. The first one that
/// cannot be read is an error and the last item.
#[derive(Debug, Clone)]
pub struct Components<'a> {
    r: Reader<'a>,
    more: bool,
    instructions: bool,
}

impl<'a> Components<'a> {
    /// The components of the glyph of record `glyph`; `None` if it is
    /// empty or not a composite.
    pub fn of(glyph: &'a [u8]) -> Option<Components<'a>> {
        let r = Reader::at(glyph, HEADER).ok()?;
        (Reader::new(glyph).i16().ok()? < 0).then_some(Components {
            r,
            more: true,
            instructions: false,
        })
    }

    fn read(&mut self) -> Result<Component<'a>, Error> {
        let r = &mut self.r;
        let flags = r.u16()?;
        let glyph_at = r.pos();
        let glyph = r.u16()?;
        let words = flags & ARG_1_AND_2_ARE_WORDS != 0;
        let signed = flags & ARGS_ARE_XY_VALUES != 0;
        let mut arg = || -> Result<i32, Error> {
            Ok(match (words, signed) {
                (true, true) => i32::from(r.i16()?),
                (true, false) => i32::from(r.u16()?),
                (false, true) => i32::from(r.u8()? as i8),
                (false, false) => i32::from(r.u8()?),
            })
        };
        let args = (arg()?, arg()?);
        let transform = r.bytes(if flags & WE_HAVE_A_SCALE != 0 {
            2
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            4
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
            8
        } else {
            0
        })?;
        self.more = flags & MORE_COMPONENTS != 0;
        self.instructions |= flags & WE_HAVE_INSTRUCTIONS != 0;
        Ok(Component {
            flags,
            glyph,
            glyph_at,
            args,
            transform,
        })
    }
}

impl<'a> Iterator for Components<'a> {
    type Item = Result<Component<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.more {
            return None;
        }
        self.more = false;
        Some(self.read())
    }
}

/// A glyph read as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Glyph<'a> {
    /// A glyph without a record.
    Empty,
    /// A glyph with contours.
    Simple(SimpleGlyph<'a>),
    /// A composite glyph: its components and hinting instructions.
    Composite(Vec<Component<'a>>, &'a [u8]),
}

impl<'a> Glyph<'a> {
    /// Reads the record `glyph` (one too short for a header is empty).
    pub(crate) fn parse(glyph: &'a [u8]) -> Result<Glyph<'a>, Error> {
        if glyph.len() < HEADER {
            return Ok(Glyph::Empty);
        }
        let Some(mut c) = Components::of(glyph) else {
            return Ok(Glyph::Simple(SimpleGlyph::parse(glyph)?));
        };
        let components = c.by_ref().collect::<Result<Vec<_>, _>>()?;
        let instructions = if c.instructions {
            let len = usize::from(c.r.u16()?);
            c.r.bytes(len)?
        } else {
            &[]
        };
        Ok(Glyph::Composite(components, instructions))
    }

    /// The glyph's record, with the bounding box `bbox`.
    pub(crate) fn write(&self, bbox: [i16; 4]) -> Vec<u8> {
        match self {
            Glyph::Empty => Vec::new(),
            Glyph::Simple(s) => s.write(bbox),
            Glyph::Composite(components, instructions) => {
                write_composite(components, instructions, bbox)
            }
        }
    }
}

fn write_composite(components: &[Component], instructions: &[u8], bbox: [i16; 4]) -> Vec<u8> {
    let mut out = header(-1, bbox);
    for (k, c) in components.iter().enumerate() {
        let mut f = c.flags & !(MORE_COMPONENTS | ARG_1_AND_2_ARE_WORDS | WE_HAVE_INSTRUCTIONS);
        if k + 1 < components.len() {
            f |= MORE_COMPONENTS;
        } else if !instructions.is_empty() {
            f |= WE_HAVE_INSTRUCTIONS;
        }
        let bytes = if c.offset().is_some() {
            -128..=127
        } else {
            0..=255
        };
        let (a, b) = c.args;
        let small = bytes.contains(&a) && bytes.contains(&b);
        if !small {
            f |= ARG_1_AND_2_ARE_WORDS;
        }
        out.extend_from_slice(&f.to_be_bytes());
        out.extend_from_slice(&c.glyph.to_be_bytes());
        if small {
            out.extend_from_slice(&[a as u8, b as u8]);
        } else {
            out.extend_from_slice(&(a as i16).to_be_bytes());
            out.extend_from_slice(&(b as i16).to_be_bytes());
        }
        out.extend_from_slice(c.transform);
    }
    if !instructions.is_empty() {
        out.extend_from_slice(&(instructions.len() as u16).to_be_bytes());
        out.extend_from_slice(instructions);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: [i16; 4] = [-1, -2, 300, 400];

    #[test]
    fn simple_glyphs() {
        let g = SimpleGlyph {
            ends: vec![2, 3],
            instructions: &[7, 8],
            points: vec![
                (0, 0, true),
                (300, -5, false),
                (300, 400, true),
                (-1, 400, true),
            ],
        };
        let data = g.write(BOX);
        assert_eq!(SimpleGlyph::parse(&data).unwrap(), g);
        assert!(Components::of(&data).is_none());
        // The flags follow the header, the ends and the instructions.
        assert_eq!(data[18..22], [0x31, 0x04, 0x11, 0x21]);
        for n in 0..data.len() {
            assert!(SimpleGlyph::parse(&data[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn repeated_flags() {
        // Three points on the curve, each one unit right of the last.
        let data = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0x3B, 2, 1, 1, 1];
        let g = SimpleGlyph::parse(&data).unwrap();
        assert_eq!(g.points, [(1, 0, true), (2, 0, true), (3, 0, true)]);
    }

    #[test]
    fn composite_glyphs() {
        let c = |flags, glyph, args, transform| Component {
            flags,
            glyph,
            glyph_at: 0,
            args,
            transform,
        };
        let g = Glyph::Composite(
            vec![
                c(ARGS_ARE_XY_VALUES, 5, (-128, 127), &[]),
                c(
                    ARGS_ARE_XY_VALUES | WE_HAVE_A_SCALE,
                    6,
                    (200, -1),
                    &[0x20, 0],
                ),
                c(WE_HAVE_AN_X_AND_Y_SCALE, 7, (255, 0), &[0x40, 0, 0xC0, 0]),
                c(
                    WE_HAVE_A_TWO_BY_TWO,
                    8,
                    (1, 2),
                    &[0x40, 0, 0x20, 0, 0, 0, 0x40, 0],
                ),
            ],
            &[9],
        );
        let data = g.write(BOX);
        let Glyph::Composite(read, instructions) = Glyph::parse(&data).unwrap() else {
            panic!("not a composite");
        };
        assert_eq!(instructions, [9]);
        let ids: Vec<u16> = read.iter().map(|c| c.glyph).collect();
        assert_eq!(ids, [5, 6, 7, 8]);
        for c in &read {
            let at = c.glyph_at;
            assert_eq!(data[at..at + 2], c.glyph.to_be_bytes());
        }
        let offsets: Vec<_> = read.iter().map(Component::offset).collect();
        assert_eq!(offsets, [Some((-128, 127)), Some((200, -1)), None, None]);
        assert_eq!(read[2].args, (255, 0));
        let matrices: Vec<_> = read.iter().map(Component::matrix).collect();
        assert_eq!(
            matrices,
            [
                None,
                Some([0.5, 0.0, 0.0, 0.5]),
                Some([1.0, 0.0, 0.0, -1.0]),
                Some([1.0, 0.5, 0.0, 1.0]),
            ]
        );
        assert_eq!(Glyph::parse(&data).unwrap().write(BOX), data);
        // Cut short, it has the components before the cut, then an error.
        let cut: Vec<_> = Components::of(&data[..20]).unwrap().collect();
        assert_eq!(cut.len(), 2);
        assert!(cut[0].is_ok() && cut[1].is_err());
    }
}
