//! Instances of variable fonts (OpenType font variations).
//!
//! A variable font holds one design (the default instance) and tables
//! that say how its outlines and metrics change along design axes
//! (weight, width, ...). A request selects a point of the design space
//! with `axis={wght=700,wdth=75}` or a named instance with
//! `instance=Bold`; [`instance`] then makes the static font of that
//! point, which the rest of retex reads like any other font file: the
//! outlines (`glyf` with `gvar`), the advance widths (`HVAR`, else the
//! phantom points of `gvar`) and the font-wide metrics (`MVAR`).
//!
//! Written from the OpenType specification (`fvar`, `avar`, `gvar`,
//! `HVAR`, `MVAR` and the item variation store, chapter "OpenType Font
//! Variations Overview"). Deltas are summed in full precision and the
//! final coordinates rounded to font units.

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::{TableDirectory, Tag};

/// An axis of `fvar`.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// The axis tag (`wght`).
    pub tag: String,
    /// The minimum value, in user units.
    pub min: f64,
    /// The default value.
    pub default: f64,
    /// The maximum value.
    pub max: f64,
    /// The `name` table record of its name.
    pub name_id: u16,
}

/// A named instance of `fvar`.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedInstance {
    /// The `name` table record of its subfamily name (`Bold`).
    pub subfamily_name_id: u16,
    /// Its coordinates, one per axis, in user units.
    pub coords: Vec<f64>,
    /// The `name` table record of its PostScript name, if any.
    pub postscript_name_id: Option<u16>,
}

/// The axes and named instances of a variable font (`fvar`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fvar {
    /// The axes.
    pub axes: Vec<Axis>,
    /// The named instances.
    pub instances: Vec<NamedInstance>,
}

fn fixed(r: &mut Reader) -> Result<f64, Error> {
    Ok(f64::from(r.i32()?) / 65536.0)
}

fn f2dot14(r: &mut Reader) -> Result<f64, Error> {
    Ok(f64::from(r.i16()?) / 16384.0)
}

/// Rounds to the nearest integer, halves up (as font tools write
/// instanced coordinates).
fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

impl Fvar {
    /// Parses `fvar`.
    pub fn parse(data: &[u8]) -> Result<Fvar, Error> {
        let mut r = Reader::new(data);
        r.skip(4)?;
        let axes_offset = usize::from(r.u16()?);
        r.skip(2)?;
        let axis_count = usize::from(r.u16()?);
        let axis_size = usize::from(r.u16()?);
        let instance_count = usize::from(r.u16()?);
        let instance_size = usize::from(r.u16()?);
        let mut axes = Vec::with_capacity(axis_count);
        for i in 0..axis_count {
            let mut a = Reader::at(data, axes_offset + i * axis_size)?;
            let tag = Tag(a.bytes(4)?.try_into().map_err(|_| Error::Truncated)?);
            let min = fixed(&mut a)?;
            let default = fixed(&mut a)?;
            let max = fixed(&mut a)?;
            a.skip(2)?;
            let name_id = a.u16()?;
            axes.push(Axis {
                tag: tag.as_str(),
                min,
                default,
                max,
                name_id,
            });
        }
        let mut instances = Vec::with_capacity(instance_count);
        let start = axes_offset + axis_count * axis_size;
        for i in 0..instance_count {
            let mut a = Reader::at(data, start + i * instance_size)?;
            let subfamily_name_id = a.u16()?;
            a.skip(2)?;
            let coords = (0..axis_count)
                .map(|_| fixed(&mut a))
                .collect::<Result<Vec<_>, _>>()?;
            let postscript_name_id = if instance_size >= axis_count * 4 + 6 {
                Some(a.u16()?).filter(|&n| n != 0xFFFF)
            } else {
                None
            };
            instances.push(NamedInstance {
                subfamily_name_id,
                coords,
                postscript_name_id,
            });
        }
        Ok(Fvar { axes, instances })
    }

    /// The normalized coordinates (-1 to 1, `avar` applied) of the point
    /// `user` (one value per axis, in user units). They are not rounded to
    /// F2DOT14 as the specification has it (observed: LuaTeX's instances
    /// of Junicode VF at weight 500, a third of the way).
    pub fn normalize(&self, user: &[f64], avar: Option<&[u8]>) -> Vec<f64> {
        let maps = avar.and_then(|a| parse_avar(a, self.axes.len()).ok());
        self.axes
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let v = user
                    .get(i)
                    .copied()
                    .unwrap_or(a.default)
                    .clamp(a.min, a.max);
                let n = if v < a.default {
                    if a.default > a.min {
                        (v - a.default) / (a.default - a.min)
                    } else {
                        0.0
                    }
                } else if v > a.default {
                    if a.max > a.default {
                        (v - a.default) / (a.max - a.default)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                let n = match maps.as_ref().and_then(|m| m.get(i)) {
                    Some(map) => avar_map(map, n),
                    None => n,
                };
                n.clamp(-1.0, 1.0)
            })
            .collect()
    }
}

/// The segment maps of `avar`, one per axis.
fn parse_avar(data: &[u8], axis_count: usize) -> Result<Vec<Vec<(f64, f64)>>, Error> {
    let mut r = Reader::new(data);
    r.skip(6)?;
    let n = usize::from(r.u16()?);
    let mut maps = Vec::with_capacity(n);
    for _ in 0..n.min(axis_count) {
        let count = usize::from(r.u16()?);
        let mut m = Vec::with_capacity(count);
        for _ in 0..count {
            m.push((f2dot14(&mut r)?, f2dot14(&mut r)?));
        }
        maps.push(m);
    }
    Ok(maps)
}

/// Maps a normalized coordinate through an `avar` segment map.
fn avar_map(map: &[(f64, f64)], v: f64) -> f64 {
    if map.len() < 3 {
        return v;
    }
    for w in map.windows(2) {
        let ((f0, t0), (f1, t1)) = (w[0], w[1]);
        if v == f0 {
            return t0;
        }
        if v > f0 && v < f1 {
            return t0 + (t1 - t0) * (v - f0) / (f1 - f0);
        }
        if v == f1 {
            return t1;
        }
    }
    v
}

/// The scalar of a region (peak, and start and end) at `coords`.
fn region_scalar(coords: &[f64], peak: &[f64], start: &[f64], end: &[f64]) -> f64 {
    let mut s = 1.0;
    for (i, &p) in peak.iter().enumerate() {
        if p == 0.0 {
            continue;
        }
        let v = coords.get(i).copied().unwrap_or(0.0);
        let (st, en) = (start[i], end[i]);
        if st > p || p > en || (st < 0.0 && en > 0.0) {
            continue;
        }
        if v < st || v > en {
            return 0.0;
        }
        if v == p {
            continue;
        }
        if v < p {
            s *= (v - st) / (p - st);
        } else {
            s *= (en - v) / (en - p);
        }
    }
    s
}

/// The scalar of a tuple variation without intermediate region.
fn tuple_scalar(coords: &[f64], peak: &[f64]) -> f64 {
    let mut s = 1.0;
    for (i, &p) in peak.iter().enumerate() {
        if p == 0.0 {
            continue;
        }
        let v = coords.get(i).copied().unwrap_or(0.0);
        if v == 0.0 || (v < 0.0) != (p < 0.0) || v.abs() > p.abs() {
            return 0.0;
        }
        s *= v / p;
    }
    s
}

/// An item variation store (`HVAR`, `MVAR`, `GDEF`).
pub struct ItemVariationStore<'a> {
    data: &'a [u8],
    /// Regions: (start, peak, end) per axis.
    regions: Vec<(Vec<f64>, Vec<f64>, Vec<f64>)>,
    outer: Vec<usize>,
}

impl<'a> ItemVariationStore<'a> {
    /// Parses the store at `data`.
    pub fn parse(data: &'a [u8]) -> Result<ItemVariationStore<'a>, Error> {
        let mut r = Reader::new(data);
        r.skip(2)?;
        let regions_off = r.u32()? as usize;
        let count = usize::from(r.u16()?);
        let outer = (0..count)
            .map(|_| r.u32().map(|o| o as usize))
            .collect::<Result<Vec<_>, _>>()?;
        let mut regions = Vec::new();
        if regions_off != 0 {
            let mut g = Reader::at(data, regions_off)?;
            let axis_count = usize::from(g.u16()?);
            let region_count = usize::from(g.u16()?);
            for _ in 0..region_count {
                let (mut st, mut pk, mut en) = (Vec::new(), Vec::new(), Vec::new());
                for _ in 0..axis_count {
                    st.push(f2dot14(&mut g)?);
                    pk.push(f2dot14(&mut g)?);
                    en.push(f2dot14(&mut g)?);
                }
                regions.push((st, pk, en));
            }
        }
        Ok(ItemVariationStore {
            data,
            regions,
            outer,
        })
    }

    /// The delta of item (`outer`, `inner`) at `coords`.
    pub fn delta(&self, outer: usize, inner: usize, coords: &[f64]) -> f64 {
        self.try_delta(outer, inner, coords).unwrap_or(0.0)
    }

    /// The scalars at `coords` of the regions of item variation data
    /// `outer`, in its order (for CFF2's `blend`).
    pub(crate) fn scalars(&self, outer: usize, coords: &[f64]) -> Result<Vec<f64>, Error> {
        let off = *self.outer.get(outer).ok_or(Error::Truncated)?;
        let mut r = Reader::at(self.data, off)?;
        r.skip(4)?;
        let count = usize::from(r.u16()?);
        (0..count)
            .map(|_| {
                let ri = usize::from(r.u16()?);
                Ok(match self.regions.get(ri) {
                    Some((st, pk, en)) => region_scalar(coords, pk, st, en),
                    None => 0.0,
                })
            })
            .collect()
    }

    fn try_delta(&self, outer: usize, inner: usize, coords: &[f64]) -> Result<f64, Error> {
        let off = *self.outer.get(outer).ok_or(Error::Truncated)?;
        let mut r = Reader::at(self.data, off)?;
        let item_count = usize::from(r.u16()?);
        let word_count_raw = r.u16()?;
        let long = word_count_raw & 0x8000 != 0;
        let word_count = usize::from(word_count_raw & 0x7FFF);
        let region_index_count = usize::from(r.u16()?);
        let region_indexes = (0..region_index_count)
            .map(|_| r.u16().map(usize::from))
            .collect::<Result<Vec<_>, _>>()?;
        if inner >= item_count {
            return Ok(0.0);
        }
        let (big, small) = if long { (4, 2) } else { (2, 1) };
        let row =
            word_count * big + (region_index_count - word_count.min(region_index_count)) * small;
        r.skip(inner * row)?;
        let mut sum = 0.0;
        for (k, &ri) in region_indexes.iter().enumerate() {
            let d = if k < word_count {
                if long {
                    f64::from(r.i32()?)
                } else {
                    f64::from(r.i16()?)
                }
            } else if long {
                f64::from(r.i16()?)
            } else {
                f64::from(r.u8()? as i8)
            };
            if let Some((st, pk, en)) = self.regions.get(ri) {
                let s = region_scalar(coords, pk, st, en);
                if s != 0.0 {
                    sum += s * d;
                }
            }
        }
        Ok(sum)
    }
}

/// A delta set index map: (outer, inner) for item `i`.
fn delta_set_index(data: &[u8], i: usize) -> Result<(usize, usize), Error> {
    let mut r = Reader::new(data);
    let format = r.u8()?;
    let entry_format = r.u8()?;
    let count = if format == 0 {
        usize::from(r.u16()?)
    } else {
        r.u32()? as usize
    };
    if count == 0 {
        return Ok((0, i));
    }
    let size = usize::from((entry_format & 0x30) >> 4) + 1;
    let inner_bits = u32::from(entry_format & 0x0F) + 1;
    r.skip(i.min(count - 1) * size)?;
    let mut e = 0u32;
    for _ in 0..size {
        e = (e << 8) | u32::from(r.u8()?);
    }
    Ok((
        (e >> inner_bits) as usize,
        (e & ((1 << inner_bits) - 1)) as usize,
    ))
}

/// Reads packed point numbers; `None` means all points.
fn packed_points(r: &mut Reader) -> Result<Option<Vec<usize>>, Error> {
    let first = r.u8()?;
    let count = if first & 0x80 != 0 {
        (usize::from(first & 0x7F) << 8) | usize::from(r.u8()?)
    } else {
        usize::from(first)
    };
    if count == 0 {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(count);
    let mut last = 0usize;
    while out.len() < count {
        let control = r.u8()?;
        let run = usize::from(control & 0x7F) + 1;
        for _ in 0..run {
            if out.len() >= count {
                break;
            }
            let d = if control & 0x80 != 0 {
                usize::from(r.u16()?)
            } else {
                usize::from(r.u8()?)
            };
            last += d;
            out.push(last);
        }
    }
    Ok(Some(out))
}

/// Reads `n` packed deltas.
fn packed_deltas(r: &mut Reader, n: usize) -> Result<Vec<f64>, Error> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let control = r.u8()?;
        let run = usize::from(control & 0x3F) + 1;
        for _ in 0..run {
            if out.len() >= n {
                break;
            }
            let d = match control & 0xC0 {
                0x80 => 0.0,
                0x40 => f64::from(r.i16()?),
                0xC0 => f64::from(r.i32()?),
                _ => f64::from(r.u8()? as i8),
            };
            out.push(d);
        }
    }
    Ok(out)
}

/// The deltas (x, y) for the `n` points of a glyph (outline points then
/// the four phantom points) from its `gvar` data, at `coords`. `ends`
/// are the contour end points (for inferring deltas of points a tuple
/// leaves out; none for composite glyphs) and `orig` the points.
fn glyph_deltas(
    gvar: &Gvar,
    gid: u16,
    coords: &[f64],
    orig: &[(f64, f64)],
    ends: &[usize],
    spec: bool,
) -> Result<Vec<Vec<(f64, f64)>>, Error> {
    let n = orig.len();
    let mut tuples = Vec::new();
    let Some(data) = gvar.glyph_data(gid)? else {
        return Ok(tuples);
    };
    if data.is_empty() {
        return Ok(tuples);
    }
    let mut h = Reader::new(data);
    let count_raw = h.u16()?;
    let shared_points = count_raw & 0x8000 != 0;
    let count = usize::from(count_raw & 0x0FFF);
    let data_off = usize::from(h.u16()?);
    let mut s = Reader::at(data, data_off)?;
    let shared = if shared_points {
        packed_points(&mut s)?
    } else {
        None
    };
    let axis_count = gvar.axis_count;
    for _ in 0..count {
        let size = usize::from(h.u16()?);
        let index = h.u16()?;
        let peak = if index & 0x8000 != 0 {
            (0..axis_count)
                .map(|_| f2dot14(&mut h))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            gvar.shared_tuple(usize::from(index & 0x0FFF))?
        };
        let scalar = if index & 0x4000 != 0 {
            let st = (0..axis_count)
                .map(|_| f2dot14(&mut h))
                .collect::<Result<Vec<_>, _>>()?;
            let en = (0..axis_count)
                .map(|_| f2dot14(&mut h))
                .collect::<Result<Vec<_>, _>>()?;
            region_scalar(coords, &peak, &st, &en)
        } else {
            tuple_scalar(coords, &peak)
        };
        let start = s.pos();
        let next = start + size;
        if scalar == 0.0 {
            s.seek(next)?;
            continue;
        }
        let points = if index & 0x2000 != 0 {
            packed_points(&mut s)?
        } else {
            shared.clone()
        };
        let m = points.as_ref().map_or(n, Vec::len);
        let dx = packed_deltas(&mut s, m)?;
        let dy = packed_deltas(&mut s, m)?;
        s.seek(next)?;
        let mut total = vec![(0.0, 0.0); n];
        match points {
            None => {
                for i in 0..n.min(m) {
                    total[i].0 += scalar * dx[i];
                    total[i].1 += scalar * dy[i];
                }
            }
            Some(pts) => {
                let mut deltas = vec![(0.0, 0.0); n];
                let mut touched = vec![false; n];
                for (k, &p) in pts.iter().enumerate() {
                    if p < n {
                        deltas[p] = (dx[k], dy[k]);
                        touched[p] = true;
                    }
                }
                // Inferred from where the tuples before left the points
                // (observed: Junicode VF at width 80 and weight 650, whose
                // width tuple infers `H`'s point 11 between points the
                // weight tuple has moved).
                let cur: Vec<(f64, f64)> = orig
                    .iter()
                    .enumerate()
                    .map(|(i, o)| {
                        tuples
                            .iter()
                            .fold(*o, |(x, y), t: &Vec<(f64, f64)>| (x + t[i].0, y + t[i].1))
                    })
                    .collect();
                let cur = if spec { orig.to_vec() } else { cur };
                infer_deltas(&cur, ends, &mut deltas, &touched);
                for i in 0..n {
                    total[i].0 += scalar * deltas[i].0;
                    total[i].1 += scalar * deltas[i].1;
                }
            }
        }
        tuples.push(total);
    }
    Ok(tuples)
}

/// Infers the deltas of the points of each contour that a tuple leaves
/// out (interpolation of untouched points, as the specification
/// describes for `gvar`).
fn infer_deltas(orig: &[(f64, f64)], ends: &[usize], deltas: &mut [(f64, f64)], touched: &[bool]) {
    let mut start = 0;
    for &end in ends {
        if end >= orig.len() || end < start {
            break;
        }
        let idx: Vec<usize> = (start..=end).filter(|&i| touched[i]).collect();
        if !idx.is_empty() && idx.len() < end - start + 1 {
            for i in start..=end {
                if touched[i] {
                    continue;
                }
                // The touched points before and after `i` in the contour.
                let prev = idx
                    .iter()
                    .rev()
                    .find(|&&j| j < i)
                    .or(idx.last())
                    .copied()
                    .unwrap();
                let next = idx
                    .iter()
                    .find(|&&j| j > i)
                    .or(idx.first())
                    .copied()
                    .unwrap();
                let x = interpolate(
                    orig[i].0,
                    orig[prev].0,
                    orig[next].0,
                    deltas[prev].0,
                    deltas[next].0,
                );
                let y = interpolate(
                    orig[i].1,
                    orig[prev].1,
                    orig[next].1,
                    deltas[prev].1,
                    deltas[next].1,
                );
                deltas[i] = (x, y);
            }
        }
        start = end + 1;
    }
}

fn interpolate(v: f64, a: f64, b: f64, da: f64, db: f64) -> f64 {
    if a == b {
        return if da == db { da } else { 0.0 };
    }
    let ((lo, dlo), (hi, dhi)) = if a < b {
        ((a, da), (b, db))
    } else {
        ((b, db), (a, da))
    };
    if v <= lo {
        dlo
    } else if v >= hi {
        dhi
    } else {
        dlo + (v - lo) / (hi - lo) * (dhi - dlo)
    }
}

/// `gvar`.
struct Gvar<'a> {
    data: &'a [u8],
    axis_count: usize,
    shared_off: usize,
    shared_count: usize,
    glyph_count: usize,
    long: bool,
    array_off: usize,
}

impl<'a> Gvar<'a> {
    fn parse(data: &'a [u8]) -> Result<Gvar<'a>, Error> {
        let mut r = Reader::new(data);
        r.skip(4)?;
        let axis_count = usize::from(r.u16()?);
        let shared_count = usize::from(r.u16()?);
        let shared_off = r.u32()? as usize;
        let glyph_count = usize::from(r.u16()?);
        let flags = r.u16()?;
        let array_off = r.u32()? as usize;
        Ok(Gvar {
            data,
            axis_count,
            shared_off,
            shared_count,
            glyph_count,
            long: flags & 1 != 0,
            array_off,
        })
    }

    fn shared_tuple(&self, i: usize) -> Result<Vec<f64>, Error> {
        if i >= self.shared_count {
            return Err(Error::Malformed("gvar shared tuple index"));
        }
        let mut r = Reader::at(self.data, self.shared_off + i * self.axis_count * 2)?;
        (0..self.axis_count).map(|_| f2dot14(&mut r)).collect()
    }

    fn glyph_data(&self, gid: u16) -> Result<Option<&'a [u8]>, Error> {
        let g = usize::from(gid);
        if g >= self.glyph_count {
            return Ok(None);
        }
        let (a, b) = if self.long {
            let mut r = Reader::at(self.data, 20 + g * 4)?;
            (r.u32()? as usize, r.u32()? as usize)
        } else {
            let mut r = Reader::at(self.data, 20 + g * 2)?;
            (usize::from(r.u16()?) * 2, usize::from(r.u16()?) * 2)
        };
        if b <= a {
            return Ok(None);
        }
        let start = self.array_off + a;
        let end = self.array_off + b;
        self.data.get(start..end).map(Some).ok_or(Error::Truncated)
    }
}

/// How a request places a variable font in its design space.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Location {
    /// Axis values (tag or axis name, user units), in the order given.
    pub axes: Vec<(String, f64)>,
    /// A named instance (its subfamily name).
    pub instance: Option<String>,
}

impl Location {
    /// Parses luaotfload's `axis={wght=700,wdth=75}` value (braces
    /// optional) and `instance=Bold`.
    pub fn from_request(axis: Option<&str>, instance: Option<&str>) -> Location {
        let mut axes = Vec::new();
        if let Some(a) = axis {
            let a = a.trim().trim_start_matches('{').trim_end_matches('}');
            for item in a.split(',') {
                if let Some((k, v)) = item.split_once('=')
                    && let Ok(v) = v.trim().parse::<f64>()
                {
                    axes.push((k.trim().to_string(), v));
                }
            }
        }
        let instance = instance
            .map(|s| {
                s.trim()
                    .trim_start_matches('{')
                    .trim_end_matches('}')
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty());
        Location { axes, instance }
    }

    /// Whether the location says nothing (the default instance).
    pub fn is_empty(&self) -> bool {
        self.axes.is_empty() && self.instance.is_none()
    }
}

/// The axes `loc` names that luaotfload ignores although the font has
/// them: tags with capitals (registered tags are lowercase, private ones
/// uppercase), which it cannot match since it reads the request in
/// lowercase (see [`user_coords`]).
pub fn ignored_axes(fvar: &Fvar, loc: &Location) -> Vec<String> {
    loc.axes
        .iter()
        .filter(|(k, _)| {
            let key = k.to_lowercase();
            !fvar.axes.iter().any(|a| a.tag == key)
                && fvar
                    .axes
                    .iter()
                    .any(|a| a.tag.eq_ignore_ascii_case(k.trim()) && a.tag != key)
        })
        .map(|(k, _)| k.trim().to_owned())
        .collect()
}

/// The user coordinates of `loc` in the font: the named instance's, or
/// the axes' defaults, then the axis values given (by tag, or by the
/// axis's name, case ignored).
pub fn user_coords(fvar: &Fvar, loc: &Location, name: &dyn Fn(u16) -> Option<String>) -> Vec<f64> {
    let squash = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let mut coords: Vec<f64> = fvar.axes.iter().map(|a| a.default).collect();
    if let Some(inst) = &loc.instance {
        let want = squash(inst);
        if let Some(i) = fvar.instances.iter().find(|i| {
            name(i.subfamily_name_id).is_some_and(|n| squash(&n) == want)
                || i.postscript_name_id
                    .and_then(name)
                    .is_some_and(|n| squash(&n) == want)
        }) {
            coords.clone_from(&i.coords);
        }
    }
    // luaotfload reads the request in lowercase: an axis with an
    // uppercase (private) tag cannot be named (observed: Junicode VF's
    // ENLA=50 is its default outlines).
    for (k, v) in &loc.axes {
        let key = squash(k);
        if let Some(i) = fvar
            .axes
            .iter()
            .position(|a| a.tag == key || name(a.name_id).is_some_and(|n| squash(&n) == key))
        {
            coords[i] = *v;
        }
    }
    coords
}

/// A glyph's exact instanced outline, before rounding (luaotfload's
/// composites, see [`flatten`]).
enum Exact {
    Empty,
    Simple {
        points: Vec<(f64, f64)>,
        on: Vec<bool>,
        ends: Vec<usize>,
    },
    /// Per component: its glyph and exact offset, or None when it is not
    /// placed by an offset alone (point matching, scaling).
    Composite(Vec<Option<(usize, f64, f64)>>),
}

/// The points of glyph `g` moved by `at`, appended (with their on-curve
/// flags and contour ends); false if it cannot be made one outline.
fn flatten(
    exact: &[Exact],
    g: usize,
    at: (f64, f64),
    depth: u8,
    pts: &mut Vec<(f64, f64)>,
    on: &mut Vec<bool>,
    ends: &mut Vec<usize>,
) -> bool {
    if depth > 8 {
        return false;
    }
    match exact.get(g) {
        Some(Exact::Empty) => true,
        Some(Exact::Simple {
            points,
            on: o,
            ends: e,
        }) => {
            let base = pts.len();
            pts.extend(points.iter().map(|&(x, y)| (x + at.0, y + at.1)));
            on.extend_from_slice(o);
            ends.extend(e.iter().map(|&k| k + base));
            true
        }
        Some(Exact::Composite(components)) => components.iter().all(|c| match c {
            Some((gid, dx, dy)) => flatten(
                exact,
                *gid,
                (at.0 + dx, at.1 + dy),
                depth + 1,
                pts,
                on,
                ends,
            ),
            None => false,
        }),
        None => false,
    }
}

/// A simple or composite glyph, decoded for instancing.
enum Glyph {
    Empty,
    Simple {
        ends: Vec<usize>,
        instructions: Vec<u8>,
        points: Vec<(f64, f64, bool)>,
    },
    Composite {
        /// (flags, glyph, dx, dy, transform bytes) per component; dx and
        /// dy are the offsets when the arguments are x and y values.
        components: Vec<(u16, u16, i32, i32, Vec<u8>)>,
        instructions: Vec<u8>,
    },
}

const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME: u8 = 0x10;
const Y_SAME: u8 = 0x20;
const ARG_WORDS: u16 = 0x0001;
const ARGS_XY: u16 = 0x0002;
const HAVE_SCALE: u16 = 0x0008;
const MORE: u16 = 0x0020;
const HAVE_XY_SCALE: u16 = 0x0040;
const HAVE_2X2: u16 = 0x0080;
const HAVE_INSTRUCTIONS: u16 = 0x0100;

fn decode_glyph(data: &[u8]) -> Result<Glyph, Error> {
    if data.len() < 10 {
        return Ok(Glyph::Empty);
    }
    let mut r = Reader::new(data);
    let contours = r.i16()?;
    r.skip(8)?;
    if contours >= 0 {
        let ends = (0..contours)
            .map(|_| r.u16().map(usize::from))
            .collect::<Result<Vec<_>, _>>()?;
        let n = ends.last().map_or(0, |&e| e + 1);
        let ins_len = usize::from(r.u16()?);
        let instructions = r.bytes(ins_len)?.to_vec();
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n {
            let f = r.u8()?;
            flags.push(f);
            if f & REPEAT != 0 {
                for _ in 0..r.u8()? {
                    flags.push(f);
                }
            }
        }
        flags.truncate(n);
        let mut coord = |short: u8, same: u8| -> Result<Vec<i32>, Error> {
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
        let xs = coord(X_SHORT, X_SAME)?;
        let ys = coord(Y_SHORT, Y_SAME)?;
        let points = (0..n)
            .map(|i| (f64::from(xs[i]), f64::from(ys[i]), flags[i] & ON_CURVE != 0))
            .collect();
        return Ok(Glyph::Simple {
            ends,
            instructions,
            points,
        });
    }
    let mut components = Vec::new();
    let mut have_instructions = false;
    loop {
        let flags = r.u16()?;
        let gid = r.u16()?;
        let (a1, a2) = if flags & ARG_WORDS != 0 {
            if flags & ARGS_XY != 0 {
                (i32::from(r.i16()?), i32::from(r.i16()?))
            } else {
                (i32::from(r.u16()?), i32::from(r.u16()?))
            }
        } else if flags & ARGS_XY != 0 {
            (i32::from(r.u8()? as i8), i32::from(r.u8()? as i8))
        } else {
            (i32::from(r.u8()?), i32::from(r.u8()?))
        };
        let tlen = if flags & HAVE_SCALE != 0 {
            2
        } else if flags & HAVE_XY_SCALE != 0 {
            4
        } else if flags & HAVE_2X2 != 0 {
            8
        } else {
            0
        };
        let transform = r.bytes(tlen)?.to_vec();
        have_instructions |= flags & HAVE_INSTRUCTIONS != 0;
        components.push((flags, gid, a1, a2, transform));
        if flags & MORE == 0 {
            break;
        }
    }
    let instructions = if have_instructions {
        let n = usize::from(r.u16()?);
        r.bytes(n)?.to_vec()
    } else {
        Vec::new()
    };
    Ok(Glyph::Composite {
        components,
        instructions,
    })
}

/// The 2×2 transform of a component (from its transform bytes).
fn component_matrix(flags: u16, t: &[u8]) -> [f64; 4] {
    let f = |i: usize| f64::from(i16::from_be_bytes([t[i], t[i + 1]])) / 16384.0;
    if flags & HAVE_SCALE != 0 {
        [f(0), 0.0, 0.0, f(0)]
    } else if flags & HAVE_XY_SCALE != 0 {
        [f(0), 0.0, 0.0, f(2)]
    } else if flags & HAVE_2X2 != 0 {
        [f(0), f(2), f(4), f(6)]
    } else {
        [1.0, 0.0, 0.0, 1.0]
    }
}

/// An instanced glyph: integer points (simple) or component offsets.
enum Instanced {
    Empty,
    Simple {
        ends: Vec<usize>,
        instructions: Vec<u8>,
        points: Vec<(i32, i32, bool)>,
    },
    Composite {
        components: Vec<(u16, u16, i32, i32, Vec<u8>)>,
        instructions: Vec<u8>,
    },
}

fn encode_simple(ends: &[usize], ins: &[u8], pts: &[(i32, i32, bool)], bbox: [i32; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(ends.len() as i16).to_be_bytes());
    for v in bbox {
        out.extend_from_slice(&(v as i16).to_be_bytes());
    }
    for &e in ends {
        out.extend_from_slice(&(e as u16).to_be_bytes());
    }
    out.extend_from_slice(&(ins.len() as u16).to_be_bytes());
    out.extend_from_slice(ins);
    let mut flags = Vec::with_capacity(pts.len());
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let (mut px, mut py) = (0i32, 0i32);
    for &(x, y, on) in pts {
        let mut f = if on { ON_CURVE } else { 0 };
        let (dx, dy) = (x - px, y - py);
        if dx == 0 {
            f |= X_SAME;
        } else if dx.abs() < 256 {
            f |= X_SHORT;
            if dx > 0 {
                f |= X_SAME;
            }
            xs.push(dx.unsigned_abs() as u8);
        } else {
            xs.extend_from_slice(&(dx as i16).to_be_bytes());
        }
        if dy == 0 {
            f |= Y_SAME;
        } else if dy.abs() < 256 {
            f |= Y_SHORT;
            if dy > 0 {
                f |= Y_SAME;
            }
            ys.push(dy.unsigned_abs() as u8);
        } else {
            ys.extend_from_slice(&(dy as i16).to_be_bytes());
        }
        flags.push(f);
        px = x;
        py = y;
    }
    out.extend_from_slice(&flags);
    out.extend_from_slice(&xs);
    out.extend_from_slice(&ys);
    out
}

fn encode_composite(
    comps: &[(u16, u16, i32, i32, Vec<u8>)],
    ins: &[u8],
    bbox: [i32; 4],
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(-1i16).to_be_bytes());
    for v in bbox {
        out.extend_from_slice(&(v as i16).to_be_bytes());
    }
    for (k, (flags, gid, a1, a2, t)) in comps.iter().enumerate() {
        let mut f = *flags & !(MORE | ARG_WORDS | HAVE_INSTRUCTIONS);
        if k + 1 < comps.len() {
            f |= MORE;
        }
        if !ins.is_empty() && k + 1 == comps.len() {
            f |= HAVE_INSTRUCTIONS;
        }
        let xy = f & ARGS_XY != 0;
        let small = if xy {
            (-128..=127).contains(a1) && (-128..=127).contains(a2)
        } else {
            (0..=255).contains(a1) && (0..=255).contains(a2)
        };
        if !small {
            f |= ARG_WORDS;
        }
        out.extend_from_slice(&f.to_be_bytes());
        out.extend_from_slice(&gid.to_be_bytes());
        if small {
            out.push(*a1 as u8);
            out.push(*a2 as u8);
        } else {
            out.extend_from_slice(&(*a1 as i16).to_be_bytes());
            out.extend_from_slice(&(*a2 as i16).to_be_bytes());
        }
        out.extend_from_slice(t);
    }
    if !ins.is_empty() {
        out.extend_from_slice(&(ins.len() as u16).to_be_bytes());
        out.extend_from_slice(ins);
    }
    out
}

/// The table of `data`'s directory.
fn table<'a>(dir: &TableDirectory, data: &'a [u8], tag: &str) -> Result<Option<&'a [u8]>, Error> {
    dir.table(data, Tag::new(tag))
}

/// Whether font `index` of `data` is a variable font with TrueType
/// outlines that [`instance`] can make instances of.
pub fn is_variable(data: &[u8], index: u32) -> bool {
    TableDirectory::parse(data, index)
        .is_ok_and(|d| d.tables.iter().any(|t| t.tag == Tag::new("fvar")))
}

/// The `fvar` of font `index` of `data`, if it is a variable font.
pub fn fvar(data: &[u8], index: u32) -> Option<Fvar> {
    let dir = TableDirectory::parse(data, index).ok()?;
    Fvar::parse(table(&dir, data, "fvar").ok()??).ok()
}

/// The static font of [`instance`], with what the TeX font needs beyond
/// its bytes.
pub struct InstanceFont {
    /// The font file (TrueType, or CFF for a `CFF2` font).
    pub bytes: Vec<u8>,
    /// luaotfload's advance widths from phantom points, with their
    /// fractions (fonts without `HVAR`, node mode).
    pub fractional: Option<Vec<f64>>,
    /// luaotfload's glyph boxes (node mode, TrueType outlines), from
    /// which the TeX font's heights and depths come; see
    /// [`luaotfload_box`].
    pub boxes: Option<Vec<Option<[i16; 4]>>>,
}

/// The static font (a TrueType font file) of font `index` of `data` at
/// the user coordinates `user` (one per `fvar` axis). Its advance widths
/// are luaotfload's (`HVAR` at the location normalized without `avar`),
/// or with `harf` HarfBuzz's (normalized with `avar`, observed: Junicode
/// VF at width 75 and weight 350). luaotfload's widths from phantom
/// points keep their fractions: they come back too, for the TeX font, as
/// do luaotfload's glyph boxes.
///
/// TrueType outlines are luaotfload's, or with `harf` the
/// specification's, as HarfBuzz and fontTools make them: at the location
/// normalized with `avar`, in F2DOT14 coordinates, deltas inferred from
/// the original points, the offsets of composite glyphs varied, and every
/// point rounded on its own. With `spec` (and not `harf`), the outlines
/// are luaotfload's with every point rounded on its own: luaotfload's
/// rounding of each point from the one before lets errors add up along
/// an outline (in Junicode VF at weight 650, most glyphs have a point 2
/// to 4 units off, a few 10). The location, and with it the weight of
/// the strokes and the places of the accents, stay luaotfload's, which
/// the widths, heights and depths of the TeX font follow. The widths do
/// not depend on `spec`.
pub fn instance(
    data: &[u8],
    index: u32,
    user: &[f64],
    harf: bool,
    spec: bool,
) -> Result<InstanceFont, Error> {
    // Each point rounded on its own (HarfBuzz's instances, and retex's
    // default mode).
    let round_each = spec || harf;
    // The specification's location, deltas and composites (HarfBuzz's
    // instances).
    let spec_geometry = harf;
    let dir = TableDirectory::parse(data, index)?;
    let fvar =
        Fvar::parse(table(&dir, data, "fvar")?.ok_or(Error::MissingTable(Tag::new("fvar")))?)?;
    let coords = fvar.normalize(user, table(&dir, data, "avar")?);
    // HarfBuzz's instances (mode=harf) are the specification's: F2DOT14
    // coordinates, deltas inferred from the original points, points
    // rounded on their own; luaotfload's otherwise (see below).
    // luaotfload's outlines are at the location normalized without avar,
    // as its widths and its CFF2 outlines (observed: EB Garamond VF at
    // weight 450, whose avar maps 0.125 to 0.145; Junicode VF has no
    // avar).
    let outline_coords: Vec<f64> = if spec_geometry {
        coords
            .iter()
            .map(|v| (v * 16384.0).round() / 16384.0)
            .collect()
    } else {
        fvar.normalize(user, None)
    };
    // HarfBuzz keeps normalized coordinates in F2DOT14 (observed: its
    // widths of Junicode VF at width 75 and weight 350).
    let plain_coords: Vec<f64> = if harf {
        coords
            .iter()
            .map(|v| (v * 16384.0).round() / 16384.0)
            .collect()
    } else {
        fvar.normalize(user, None)
    };
    let get = |t: &str| table(&dir, data, t);
    if get("glyf")?.is_none()
        && let Some(cff2) = get("CFF2")?
    {
        // luaotfload's outlines at the location normalized without avar
        // (observed: Cantarell VF at weight 700, whose avar maps 0.75 to
        // 0.51); HarfBuzz's with it, in F2DOT14.
        let at = if harf {
            &plain_coords
        } else {
            &fvar.normalize(user, None)
        };
        let (bytes, fractional) =
            instance_cff2(&dir, data, index, cff2, at, &plain_coords, &coords, harf)?;
        return Ok(InstanceFont {
            bytes,
            fractional,
            boxes: None,
        });
    }
    let head = get("head")?.ok_or(Error::MissingTable(Tag::new("head")))?;
    let hhea = get("hhea")?.ok_or(Error::MissingTable(Tag::new("hhea")))?;
    let maxp = get("maxp")?.ok_or(Error::MissingTable(Tag::new("maxp")))?;
    let hmtx = get("hmtx")?.ok_or(Error::MissingTable(Tag::new("hmtx")))?;
    let glyf = get("glyf")?.ok_or(Error::MissingTable(Tag::new("glyf")))?;
    let loca = get("loca")?.ok_or(Error::MissingTable(Tag::new("loca")))?;
    let num_glyphs = crate::sfnt::parse_maxp(maxp)?;
    let hh = crate::sfnt::Hhea::parse(hhea)?;
    let hm = crate::sfnt::Hmtx::parse(hmtx, hh.number_of_h_metrics, num_glyphs)?;
    let long_loca = i16::from_be_bytes([head[50], head[51]]) != 0;
    let offsets: Vec<usize> = {
        let mut r = Reader::new(loca);
        (0..=usize::from(num_glyphs))
            .map(|_| {
                if long_loca {
                    r.u32().map(|v| v as usize)
                } else {
                    r.u16().map(|v| usize::from(v) * 2)
                }
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let gvar = get("gvar")?.map(Gvar::parse).transpose()?;
    let hvar = get("HVAR")?;
    let hvar_store = match hvar {
        Some(h) => {
            let mut r = Reader::new(h);
            r.skip(4)?;
            let store_off = r.u32()? as usize;
            let adv_map = r.u32()? as usize;
            Some((
                ItemVariationStore::parse(crate::reader::slice_from(h, store_off)?)?,
                adv_map,
                h,
            ))
        }
        None => None,
    };
    // Instance every glyph: points (and phantom points) with deltas.
    let mut glyphs = Vec::with_capacity(usize::from(num_glyphs));
    let mut advances = Vec::with_capacity(usize::from(num_glyphs));
    let mut fractional: Vec<f64> = Vec::with_capacity(usize::from(num_glyphs));
    // luaotfload's composites (not `spec`): the exact points of the simple
    // glyphs and the exact offsets of the composites' components, from
    // which a composite becomes one outline, rounded as a whole (below).
    let mut exact: Vec<Exact> = Vec::with_capacity(usize::from(num_glyphs));
    for gid in 0..num_glyphs {
        let g = usize::from(gid);
        let gdata = glyf
            .get(offsets[g]..offsets[g + 1].max(offsets[g]))
            .unwrap_or(&[]);
        let decoded = decode_glyph(gdata)?;
        let adv = f64::from(hm.advances.get(g).copied().unwrap_or(0));
        let lsb = f64::from(hm.lsbs.get(g).copied().unwrap_or(0));
        let xmin = if gdata.len() >= 10 {
            f64::from(i16::from_be_bytes([gdata[2], gdata[3]]))
        } else {
            0.0
        };
        let origin = xmin - lsb;
        let phantom = [(origin, 0.0), (origin + adv, 0.0), (0.0, 0.0), (0.0, 0.0)];
        let (base, ends): (Vec<(f64, f64)>, Vec<usize>) = match &decoded {
            Glyph::Empty => (Vec::new(), Vec::new()),
            Glyph::Simple { ends, points, .. } => (
                points.iter().map(|&(x, y, _)| (x, y)).collect(),
                ends.clone(),
            ),
            Glyph::Composite { components, .. } => (
                components
                    .iter()
                    .map(|c| (f64::from(c.2), f64::from(c.3)))
                    .collect(),
                Vec::new(),
            ),
        };
        let mut all = base.clone();
        all.extend_from_slice(&phantom);
        let tuples = match &gvar {
            Some(gv) => glyph_deltas(gv, gid, &outline_coords, &all, &ends, spec_geometry)?,
            None => Vec::new(),
        };
        let mut deltas = vec![(0.0, 0.0); all.len()];
        for t in &tuples {
            for (d, e) in deltas.iter_mut().zip(t) {
                d.0 += e.0;
                d.1 += e.1;
            }
        }
        let n = base.len();
        // The advance: HVAR's delta if the font has HVAR, at the location
        // normalized without avar (observed: luaotfload's widths of
        // Josefin Sans at weight 400 and EB Garamond at 550 and 700; the
        // phantom points or HVAR with avar give other widths), else the
        // phantom points'.
        let advance = match &hvar_store {
            Some((store, map_off, h)) => {
                let (o, i) = if *map_off != 0 {
                    delta_set_index(crate::reader::slice_from(h, *map_off)?, g)?
                } else {
                    (0, g)
                };
                // The delta rounded on its own, halves away from zero
                // (observed: Work Sans's space at 650 is 341 - 45.5,
                // 295 units).
                let d = store.delta(o, i, &plain_coords);
                // HarfBuzz rounds halves up (observed: Junicode VF at
                // weight 350, a delta of a half).
                adv + if harf { (d + 0.5).floor() } else { d.round() }
            }
            None if harf => adv + (deltas[n + 1].0 - deltas[n].0).round(),
            // The phantom points' delta with its fraction (observed:
            // Pennstander VF's `e` at weight 600 and italic 100 is 1111.37
            // units wide in LuaTeX's TeX font). A composite glyph keeps
            // its width, as its components keep their offsets (observed:
            // Pennstander VF at weight 900, `egrave` 1092 units wide where
            // `e` is 1123 and the phantom points of both give 1123).
            None => {
                let exact = if matches!(decoded, Glyph::Composite { .. }) {
                    adv
                } else {
                    adv + deltas[n + 1].0 - deltas[n].0
                };
                fractional.push(exact);
                exact.round()
            }
        };
        if fractional.len() < advances.len() + 1 {
            fractional.push(advance);
        }
        advances.push(advance.max(0.0) as u16);
        if !spec_geometry {
            match &decoded {
                Glyph::Composite { components, .. } => exact.push(Exact::Composite(
                    components
                        .iter()
                        .map(|(f, gid, a1, a2, t)| {
                            // Only offsets, without scaling, are flattened.
                            // luaotfload keeps the offsets of the font: the
                            // composite's own deltas are not applied
                            // (observed: EB Garamond VF at weight 450, `i`
                            // and the accented capitals, whose accents
                            // move only with their own outlines).
                            let plain = f & ARGS_XY != 0 && t.is_empty();
                            plain.then(|| (usize::from(*gid), f64::from(*a1), f64::from(*a2)))
                        })
                        .collect(),
                )),
                Glyph::Simple { .. } => {}
                Glyph::Empty => exact.push(Exact::Empty),
            }
        }
        let inst = match decoded {
            Glyph::Empty => Instanced::Empty,
            Glyph::Simple {
                ends,
                instructions,
                points,
            } => {
                // The tuples' deltas summed, then the points rounded as
                // TrueType stores them: each one's step from the point
                // before, so that the errors add up along the outline
                // (observed: LuaTeX's instance at 0.7 of a square whose
                // corners move by -1.4 and -195.8 has the second at 500,
                // not 499).
                // Accumulated from the point, tuple after tuple (the order
                // of the additions decides steps of exactly a half).
                let mut acc: Vec<(f64, f64)> = points.iter().map(|&(x, y, _)| (x, y)).collect();
                for t in &tuples {
                    for (i, d) in acc.iter_mut().enumerate() {
                        d.0 += t[i].0;
                        d.1 += t[i].1;
                    }
                }
                if !spec_geometry {
                    exact.push(Exact::Simple {
                        points: acc.clone(),
                        on: points.iter().map(|p| p.2).collect(),
                        ends: ends.clone(),
                    });
                }
                let (mut px, mut py) = (0.0, 0.0);
                let (mut ix, mut iy) = (0.0f64, 0.0f64);
                let cur: Vec<(f64, f64)> = acc
                    .iter()
                    .map(|&(fx, fy)| {
                        if round_each {
                            return ((fx + 0.5).floor(), (fy + 0.5).floor());
                        }
                        ix += (fx - px).round();
                        iy += (fy - py).round();
                        (px, py) = (fx, fy);
                        (ix, iy)
                    })
                    .collect();
                let points = points
                    .iter()
                    .zip(&cur)
                    .map(|(&(_, _, on), &(x, y))| (x as i32, y as i32, on))
                    .collect();
                Instanced::Simple {
                    points,
                    ends,
                    instructions,
                }
            }
            Glyph::Composite {
                components,
                instructions,
            } => Instanced::Composite {
                components: components
                    .into_iter()
                    .enumerate()
                    .map(|(i, (f, gid, a1, a2, t))| {
                        if f & ARGS_XY != 0 {
                            let dx = round(f64::from(a1) + deltas[i].0) as i32;
                            let dy = round(f64::from(a2) + deltas[i].1) as i32;
                            (f, gid, dx, dy, t)
                        } else {
                            (f, gid, a1, a2, t)
                        }
                    })
                    .collect(),
                instructions,
            },
        };
        glyphs.push(inst);
    }
    // luaotfload makes a composite one outline: its components' points
    // (each component instanced) moved by their offsets, then rounded as
    // TrueType stores them, each from the point before across the
    // components (observed: EB Garamond VF at weight 450, `i` and the
    // accented capitals: all 20 glyphs of a test identical). With
    // `round_each`, every point is rounded on its own.
    // luaotfload's boxes of the glyphs, for the TeX font (see
    // `luaotfload_box`).
    let mut lua_boxes: Vec<Option<[i16; 4]>> = Vec::new();
    if !spec_geometry {
        for (g, e) in exact.iter().enumerate() {
            lua_boxes.push(match e {
                Exact::Empty => None,
                Exact::Simple { points, on, ends } => luaotfload_box(points, on, ends),
                Exact::Composite(_) => {
                    let (mut pts, mut on, mut ends) = (Vec::new(), Vec::new(), Vec::new());
                    if flatten(&exact, g, (0.0, 0.0), 0, &mut pts, &mut on, &mut ends) {
                        luaotfload_box(&pts, &on, &ends)
                    } else {
                        None
                    }
                }
            });
        }
        for (g, glyph) in glyphs.iter_mut().enumerate() {
            if !matches!(exact.get(g), Some(Exact::Composite(_))) {
                continue;
            }
            let mut pts = Vec::new();
            let mut on = Vec::new();
            let mut ends = Vec::new();
            if !flatten(&exact, g, (0.0, 0.0), 0, &mut pts, &mut on, &mut ends) {
                continue;
            }
            let (mut px, mut py) = (0.0, 0.0);
            let (mut ix, mut iy) = (0.0f64, 0.0f64);
            let points = pts
                .iter()
                .zip(&on)
                .map(|(&(fx, fy), &o)| {
                    if round_each {
                        return ((fx + 0.5).floor() as i32, (fy + 0.5).floor() as i32, o);
                    }
                    ix += (fx - px).round();
                    iy += (fy - py).round();
                    (px, py) = (fx, fy);
                    (ix as i32, iy as i32, o)
                })
                .collect();
            *glyph = Instanced::Simple {
                points,
                ends,
                instructions: Vec::new(),
            };
        }
    }
    // Bounding boxes (composites from their components' points).
    let mut boxes: Vec<Option<[i32; 4]>> = vec![None; glyphs.len()];
    fn points_of(
        glyphs: &[Instanced],
        g: usize,
        depth: u8,
        out: &mut Vec<(f64, f64)>,
        m: [f64; 6],
    ) {
        if depth > 16 || g >= glyphs.len() {
            return;
        }
        match &glyphs[g] {
            Instanced::Empty => {}
            Instanced::Simple { points, .. } => {
                for &(x, y, _) in points {
                    let (x, y) = (f64::from(x), f64::from(y));
                    out.push((m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
                }
            }
            Instanced::Composite { components, .. } => {
                for (f, gid, a1, a2, t) in components {
                    let c = component_matrix(*f, t);
                    // Child transform, then the parent's.
                    let mm = [
                        m[0] * c[0] + m[2] * c[1],
                        m[1] * c[0] + m[3] * c[1],
                        m[0] * c[2] + m[2] * c[3],
                        m[1] * c[2] + m[3] * c[3],
                        0.0,
                        0.0,
                    ];
                    let (dx, dy) = if f & ARGS_XY != 0 {
                        (f64::from(*a1), f64::from(*a2))
                    } else {
                        (0.0, 0.0)
                    };
                    let mm = [
                        mm[0],
                        mm[1],
                        mm[2],
                        mm[3],
                        m[0] * dx + m[2] * dy + m[4],
                        m[1] * dx + m[3] * dy + m[5],
                    ];
                    points_of(glyphs, usize::from(*gid), depth + 1, out, mm);
                }
            }
        }
    }
    for (g, b) in boxes.iter_mut().enumerate() {
        let mut pts = Vec::new();
        points_of(&glyphs, g, 0, &mut pts, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        if !pts.is_empty() {
            let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for (x, y) in pts {
                let (x, y) = (round(x) as i32, round(y) as i32);
                bb[0] = bb[0].min(x);
                bb[1] = bb[1].min(y);
                bb[2] = bb[2].max(x);
                bb[3] = bb[3].max(y);
            }
            *b = Some(bb);
        }
    }
    // New glyf, loca (long), hmtx.
    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::with_capacity((glyphs.len() + 1) * 4);
    let mut new_hmtx = Vec::with_capacity(glyphs.len() * 4);
    let mut font_box = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let mut max_adv = 0u16;
    for (g, inst) in glyphs.iter().enumerate() {
        new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
        let bb = boxes[g].unwrap_or([0, 0, 0, 0]);
        let bytes = match inst {
            Instanced::Empty => Vec::new(),
            Instanced::Simple {
                ends,
                instructions,
                points,
            } => encode_simple(ends, instructions, points, bb),
            Instanced::Composite {
                components,
                instructions,
            } => encode_composite(components, instructions, bb),
        };
        if boxes[g].is_some() {
            font_box = [
                font_box[0].min(bb[0]),
                font_box[1].min(bb[1]),
                font_box[2].max(bb[2]),
                font_box[3].max(bb[3]),
            ];
        }
        new_glyf.extend_from_slice(&bytes);
        new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        new_hmtx.extend_from_slice(&advances[g].to_be_bytes());
        new_hmtx.extend_from_slice(&(bb[0] as i16).to_be_bytes());
        max_adv = max_adv.max(advances[g]);
    }
    new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
    let mut new_head = head.to_vec();
    new_head[8..12].copy_from_slice(&[0; 4]);
    if font_box[0] <= font_box[2] {
        for (k, v) in font_box.iter().enumerate() {
            new_head[36 + 2 * k..38 + 2 * k].copy_from_slice(&(*v as i16).to_be_bytes());
        }
    }
    new_head[50..52].copy_from_slice(&1i16.to_be_bytes());
    let mut new_hhea = hhea.to_vec();
    new_hhea[10..12].copy_from_slice(&max_adv.to_be_bytes());
    new_hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());
    // Font-wide metrics (MVAR).
    let mut os2 = get("OS/2")?.map(<[u8]>::to_vec);
    let mut post = get("post")?.map(<[u8]>::to_vec);
    if let Some(mvar) = get("MVAR")? {
        apply_mvar(
            mvar,
            &coords,
            &mut new_hhea,
            os2.as_deref_mut(),
            post.as_deref_mut(),
        )?;
    }
    if let Some(o) = os2.as_mut()
        && o.len() >= 6
        && let Some(i) = fvar.axes.iter().position(|a| a.tag == "wght")
    {
        let w = user[i].clamp(1.0, 1000.0).round() as u16;
        o[4..6].copy_from_slice(&w.to_be_bytes());
    }
    // GPOS at the location: with HarfBuzz at the F2DOT14 coordinates
    // with avar (HarfBuzz's rounding), in node mode at luaotfload's
    // (see `bake_gpos`).
    let gpos = match (get("GPOS")?, get("GDEF")?) {
        (Some(p), Some(d)) if harf => {
            let q: Vec<f64> = coords
                .iter()
                .map(|v| (v * 16384.0).round() / 16384.0)
                .collect();
            Some(bake_gpos(p, d, &q, Baking::HarfBuzz)?)
        }
        (Some(p), Some(d)) => Some(bake_gpos(p, d, &plain_coords, Baking::Node)?),
        _ => None,
    };
    // Every table but the variation ones, the outlines and metrics
    // replaced.
    let drop = [
        "gvar", "HVAR", "MVAR", "cvar", "VVAR", "STAT", "DSIG", "hdmx", "LTSH", "VDMX",
    ];
    let mut tables: Vec<(String, Vec<u8>)> = Vec::new();
    for t in &dir.tables {
        let tag = t.tag.as_str();
        if drop.contains(&tag.as_str()) {
            continue;
        }
        let bytes = match tag.as_str() {
            "glyf" => new_glyf.clone(),
            "loca" => new_loca.clone(),
            "hmtx" => new_hmtx.clone(),
            "head" => new_head.clone(),
            "hhea" => new_hhea.clone(),
            "OS/2" => os2.clone().unwrap_or_default(),
            "post" => post.clone().unwrap_or_default(),
            "GPOS" if gpos.is_some() => gpos.clone().unwrap_or_default(),
            _ => table(&dir, data, &tag)?.unwrap_or(&[]).to_vec(),
        };
        tables.push((tag, bytes));
    }
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let refs: Vec<(&str, &[u8])> = tables
        .iter()
        .map(|(t, d)| (t.as_str(), d.as_slice()))
        .collect();
    let fractional = (hvar_store.is_none() && !harf).then_some(fractional);
    // A glyph luaotfload's way cannot box (a composite scaled or placed by
    // points) keeps the box of its instanced outline.
    let boxes = (!spec_geometry).then(|| {
        lua_boxes
            .iter()
            .zip(&boxes)
            .map(|(l, b)| l.or(b.map(|b| b.map(|v| v as i16))))
            .collect()
    });
    Ok(InstanceFont {
        bytes: crate::glyf_subset::write_sfnt([0, 1, 0, 0], &refs),
        fractional,
        boxes,
    })
}

/// luaotfload's box of a glyph of an instance (`[xmin, ymin, xmax,
/// ymax]`), from its exact points (`points`, on-curve flags `on`, contour
/// ends `ends`) before rounding: the box of the control points of the
/// outline written with cubic curves (each quadratic segment from p0 by
/// q to p1 becomes the cubic p0, p0 + 2/3 (q - p0), p1 + 2/3 (q - p1),
/// p1, with implied on-curve points halfway between two off-curve ones),
/// except that the off-curve points after a contour's last on-curve
/// point count as they are. Each side is rounded to font units, halves
/// away from zero. It is neither the box of the points nor that of the
/// curves, and not the box of luaotfload's rounded outline (observed:
/// `\ht` and `\dp` of 88 characters in lualatex, all 1760 values, for
/// EB Garamond VF and its italic at six weights, Junicode VF at weight
/// 650 and at weight 300 and width 80, Pennstander VF at weights 100 and
/// 900; at 460 EB Garamond's oldstyle six is 640 units high, its highest
/// point at 640.55 and its curve at 639.56; at 450 the oldstyle nine is
/// 194 units deep for a lowest point at -193.5; at 650 Junicode's
/// parenthesis is 185 units deep, the off-curve point that closes its
/// contour at -185.17, its curve at -179.8).
fn luaotfload_box(points: &[(f64, f64)], on: &[bool], ends: &[usize]) -> Option<[i16; 4]> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut add = |(x, y): (f64, f64)| {
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x);
        b[3] = b[3].max(y);
    };
    let mut start = 0;
    for &end in ends {
        if end >= points.len() || end < start {
            break;
        }
        let n = end - start + 1;
        let at = |k: usize| start + k % n;
        let is_on = |i: usize| on.get(i).copied().unwrap_or(true);
        let last_on = (start..=end).rev().find(|&i| is_on(i));
        for k in 0..n {
            let i = at(k);
            // The off-curve points that close the contour, after its last
            // on-curve point, count with their own coordinates.
            if is_on(i) || last_on.is_none_or(|l| i > l) {
                add(points[i]);
                continue;
            }
            // The on-curve ends of the segment of off-curve point i.
            let q = points[i];
            let mid = |j: usize| {
                if on.get(j).copied().unwrap_or(true) {
                    points[j]
                } else {
                    ((points[j].0 + q.0) / 2.0, (points[j].1 + q.1) / 2.0)
                }
            };
            let p0 = mid(at(k + n - 1));
            let p1 = mid(at(k + 1));
            add(p0);
            add(p1);
            add((
                p0.0 + 2.0 / 3.0 * (q.0 - p0.0),
                p0.1 + 2.0 / 3.0 * (q.1 - p0.1),
            ));
            add((
                p1.0 + 2.0 / 3.0 * (q.0 - p1.0),
                p1.1 + 2.0 / 3.0 * (q.1 - p1.1),
            ));
        }
        start = end + 1;
    }
    (b[0] <= b[2]).then(|| b.map(|v| v.round() as i16))
}

/// The instance of a font with CFF2 outlines: a `CFF ` table (see
/// [`crate::cff2`]), widths from `HVAR` (as for TrueType outlines; such
/// a font has no phantom points) and metrics from `MVAR`.
#[allow(clippy::too_many_arguments)]
fn instance_cff2(
    dir: &TableDirectory,
    data: &[u8],
    index: u32,
    cff2: &[u8],
    outline_coords: &[f64],
    plain_coords: &[f64],
    coords: &[f64],
    harf: bool,
) -> Result<(Vec<u8>, Option<Vec<f64>>), Error> {
    let get = |t: &str| table(dir, data, t);
    let head = get("head")?.ok_or(Error::MissingTable(Tag::new("head")))?;
    let hhea = get("hhea")?.ok_or(Error::MissingTable(Tag::new("hhea")))?;
    let maxp = get("maxp")?.ok_or(Error::MissingTable(Tag::new("maxp")))?;
    let hmtx = get("hmtx")?.ok_or(Error::MissingTable(Tag::new("hmtx")))?;
    let num_glyphs = crate::sfnt::parse_maxp(maxp)?;
    let hh = crate::sfnt::Hhea::parse(hhea)?;
    let hm = crate::sfnt::Hmtx::parse(hmtx, hh.number_of_h_metrics, num_glyphs)?;
    let name = crate::font::OpenTypeFont::parse(data, index)
        .ok()
        .and_then(|f| f.name(6).map(str::to_owned))
        .unwrap_or_else(|| "Instance".to_owned());
    let bbox = std::array::from_fn(|k| i16::from_be_bytes([head[36 + 2 * k], head[37 + 2 * k]]));
    let rounding = if harf {
        crate::cff2::Rounding::HalfUp
    } else {
        crate::cff2::Rounding::HalfAway
    };
    let cff = crate::cff2::to_cff(cff2, outline_coords, &name, bbox, rounding)?;
    let hvar = get("HVAR")?;
    let mut new_hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    let mut max_adv = 0u16;
    for g in 0..usize::from(num_glyphs) {
        let adv = f64::from(hm.advances.get(g).copied().unwrap_or(0));
        let lsb = hm.lsbs.get(g).copied().unwrap_or(0);
        let d = match hvar {
            Some(h) => {
                let mut r = Reader::new(h);
                r.skip(4)?;
                let store_off = r.u32()? as usize;
                let map_off = r.u32()? as usize;
                let store = ItemVariationStore::parse(crate::reader::slice_from(h, store_off)?)?;
                let (o, i) = if map_off != 0 {
                    delta_set_index(crate::reader::slice_from(h, map_off)?, g)?
                } else {
                    (0, g)
                };
                store.delta(o, i, plain_coords)
            }
            None => 0.0,
        };
        let a = adv + if harf { (d + 0.5).floor() } else { d.round() };
        let a = a.max(0.0) as u16;
        max_adv = max_adv.max(a);
        new_hmtx.extend_from_slice(&a.to_be_bytes());
        new_hmtx.extend_from_slice(&lsb.to_be_bytes());
    }
    let mut new_hhea = hhea.to_vec();
    new_hhea[10..12].copy_from_slice(&max_adv.to_be_bytes());
    new_hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());
    let mut os2 = get("OS/2")?.map(<[u8]>::to_vec);
    let mut post = get("post")?.map(<[u8]>::to_vec);
    if let Some(mvar) = get("MVAR")? {
        apply_mvar(
            mvar,
            coords,
            &mut new_hhea,
            os2.as_deref_mut(),
            post.as_deref_mut(),
        )?;
    }
    let baking = if harf { Baking::HarfBuzz } else { Baking::Node };
    let gpos = match (get("GPOS")?, get("GDEF")?) {
        (Some(p), Some(d)) => Some(bake_gpos(p, d, plain_coords, baking)?),
        _ => None,
    };
    let drop = [
        "CFF2", "HVAR", "MVAR", "VVAR", "STAT", "DSIG", "fvar", "avar",
    ];
    let mut tables: Vec<(String, Vec<u8>)> = vec![("CFF ".to_owned(), cff)];
    for t in &dir.tables {
        let tag = t.tag.as_str();
        if drop.contains(&tag.as_str()) {
            continue;
        }
        let bytes = match tag.as_str() {
            "hmtx" => new_hmtx.clone(),
            "hhea" => new_hhea.clone(),
            "OS/2" => os2.clone().unwrap_or_default(),
            "post" => post.clone().unwrap_or_default(),
            "GPOS" if gpos.is_some() => gpos.clone().unwrap_or_default(),
            _ => table(dir, data, &tag)?.unwrap_or(&[]).to_vec(),
        };
        tables.push((tag, bytes));
    }
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let refs: Vec<(&str, &[u8])> = tables
        .iter()
        .map(|(t, d)| (t.as_str(), d.as_slice()))
        .collect();
    Ok((crate::glyf_subset::write_sfnt(*b"OTTO", &refs), None))
}

/// Whose positioning [`bake_gpos`] reproduces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Baking {
    /// HarfBuzz's: deltas rounded halves up.
    HarfBuzz,
    /// luaotfload's in node mode: deltas rounded halves away from zero,
    /// and a device table whose offset is 0x8000 or more is not read.
    Node,
}

/// `GPOS` with the deltas of its variation device tables (from the item
/// variation store of `GDEF`) added to its values and anchors, and
/// those device tables unlinked.
///
/// With [`Baking::HarfBuzz`] it is the positioning HarfBuzz gives at
/// `coords` (observed: Junicode VF's `H`-`a` at width 75 and weight 350
/// is -13 - 7.5, -20 units; `a`-`m` 9 - 8.5, 1 unit).
///
/// With [`Baking::Node`] it is luaotfload's in node mode, at the
/// coordinates normalized without avar. Pair kerns of both formats and
/// mark anchors vary, each delta rounded on its own, halves away from
/// zero (EB Garamond VF italic at weight 600, normalized 0.5: `u`-`’`
/// is -70 + 17.5, -52 units; `f`-`hyphen` 0 - 17.5, -18; at 700 `a`-`f`
/// is 0 - 11.25, -11, where avar would give -12). A device table whose
/// offset is 0x8000 or more is not read, and its value stays the
/// default instance's. In Junicode VF the value records of three of its
/// four class pair subtables lie more than 32 KiB into the subtable, so
/// all their device offsets are that large and their kerns keep their
/// default values, while the format 1 pairs and those of the small
/// class subtable vary; a mark anchor of `x` and U+0302 varies on the
/// base side and not on the mark side, whose device offset is 36760.
/// In 1326 sampled pairs of Junicode VF, Pennstander VF and two
/// versions of EB Garamond VF, every kern follows these rules.
fn bake_gpos(gpos: &[u8], gdef: &[u8], coords: &[f64], baking: Baking) -> Result<Vec<u8>, Error> {
    let mut g = Reader::new(gdef);
    let major = g.u16()?;
    let minor = g.u16()?;
    if major != 1 || minor < 3 {
        return Ok(gpos.to_vec());
    }
    let store_off = Reader::at(gdef, 14)?.u32()? as usize;
    if store_off == 0 {
        return Ok(gpos.to_vec());
    }
    let store = ItemVariationStore::parse(crate::reader::slice_from(gdef, store_off)?)?;
    let mut out = gpos.to_vec();
    let mut b = Baker {
        src: gpos,
        out: &mut out,
        store: &store,
        coords,
        baking,
        done: std::collections::HashSet::new(),
    };
    let lookups = usize::from(Reader::at(gpos, 8)?.u16()?);
    let mut l = Reader::at(gpos, lookups)?;
    let n = usize::from(l.u16()?);
    for _ in 0..n {
        let lk = lookups + usize::from(l.u16()?);
        let mut lr = Reader::at(gpos, lk)?;
        let ty = lr.u16()?;
        lr.skip(2)?;
        let count = usize::from(lr.u16()?);
        for _ in 0..count {
            let st = lk + usize::from(lr.u16()?);
            // A subtable that cannot be read is left as it is.
            let _ = b.subtable(ty, st);
        }
    }
    Ok(out)
}

/// The state of [`bake_gpos`].
struct Baker<'a, 'b> {
    src: &'a [u8],
    out: &'b mut Vec<u8>,
    store: &'b ItemVariationStore<'b>,
    coords: &'b [f64],
    baking: Baking,
    /// Anchors and value records done (both may be shared: fonts share
    /// the pair sets of glyphs that kern alike).
    done: std::collections::HashSet<usize>,
}

impl Baker<'_, '_> {
    /// The delta of the variation device table `off` bytes after `base`,
    /// if it is one (and luaotfload reads it, see [`bake_gpos`]).
    fn device_delta(&self, base: usize, off: usize) -> Option<f64> {
        if off == 0 || (self.baking == Baking::Node && off >= 0x8000) {
            return None;
        }
        let mut r = Reader::at(self.src, base + off).ok()?;
        let outer = usize::from(r.u16().ok()?);
        let inner = usize::from(r.u16().ok()?);
        (r.u16().ok()? == 0x8000).then(|| self.store.delta(outer, inner, self.coords))
    }

    fn add(&mut self, at: usize, d: f64) {
        if self.out.len() >= at + 2 {
            let v = f64::from(i16::from_be_bytes([self.out[at], self.out[at + 1]]));
            let d = match self.baking {
                Baking::HarfBuzz => (d + 0.5).floor(),
                Baking::Node => d.round(),
            };
            let n = (v + d).clamp(-32768.0, 32767.0) as i16;
            self.out[at..at + 2].copy_from_slice(&n.to_be_bytes());
        }
    }

    fn zero(&mut self, at: usize) {
        if self.out.len() >= at + 2 {
            self.out[at..at + 2].copy_from_slice(&[0, 0]);
        }
    }

    /// A value record of `format` at `at`, its device tables relative to
    /// `base`; returns its size.
    fn value(&mut self, at: usize, format: u16, base: usize) -> Result<usize, Error> {
        let size = 2 * format.count_ones() as usize;
        if format & 0xf0 == 0 || !self.done.insert(at) {
            return Ok(size);
        }
        let mut fields = [None; 4];
        let mut pos = at;
        for (i, bit) in [1u16, 2, 4, 8].iter().enumerate() {
            if format & bit != 0 {
                fields[i] = Some(pos);
                pos += 2;
            }
        }
        for (i, bit) in [0x10u16, 0x20, 0x40, 0x80].iter().enumerate() {
            if format & bit != 0 {
                let off = usize::from(Reader::at(self.src, pos)?.u16()?);
                if let Some(field) = fields[i]
                    && let Some(d) = self.device_delta(base, off)
                {
                    self.add(field, d);
                    self.zero(pos);
                }
                pos += 2;
            }
        }
        Ok(pos - at)
    }

    /// The anchor at `at` (format 3 has device tables).
    fn anchor(&mut self, at: usize) -> Result<(), Error> {
        if !self.done.insert(at) || Reader::at(self.src, at)?.u16()? != 3 {
            return Ok(());
        }
        for (k, field) in [(at + 6, at + 2), (at + 8, at + 4)] {
            let off = usize::from(Reader::at(self.src, k)?.u16()?);
            if let Some(d) = self.device_delta(at, off) {
                self.add(field, d);
                self.zero(k);
            }
        }
        Ok(())
    }

    fn anchors(&mut self, base: usize, offsets: &mut Reader, count: usize) -> Result<(), Error> {
        for _ in 0..count {
            let a = usize::from(offsets.u16()?);
            if a != 0 {
                self.anchor(base + a)?;
            }
        }
        Ok(())
    }

    fn subtable(&mut self, ty: u16, st: usize) -> Result<(), Error> {
        let src = self.src;
        let mut r = Reader::at(src, st)?;
        let format = r.u16()?;
        match ty {
            1 => {
                r.skip(2)?;
                let vf = r.u16()?;
                if format == 1 {
                    self.value(r.pos(), vf, st)?;
                } else {
                    let count = usize::from(r.u16()?);
                    let mut at = r.pos();
                    for _ in 0..count {
                        at += self.value(at, vf, st)?;
                    }
                }
            }
            2 => {
                r.skip(2)?;
                let vf1 = r.u16()?;
                let vf2 = r.u16()?;
                if format == 1 {
                    let sets = usize::from(r.u16()?);
                    for _ in 0..sets {
                        // Device offsets from the pair set.
                        let ps = st + usize::from(r.u16()?);
                        let mut pr = Reader::at(src, ps)?;
                        let count = usize::from(pr.u16()?);
                        let mut at = pr.pos();
                        for _ in 0..count {
                            at += 2;
                            at += self.value(at, vf1, ps)?;
                            at += self.value(at, vf2, ps)?;
                        }
                    }
                } else {
                    r.skip(4)?;
                    let c1 = usize::from(r.u16()?);
                    let c2 = usize::from(r.u16()?);
                    let mut at = r.pos();
                    for _ in 0..c1 * c2 {
                        at += self.value(at, vf1, st)?;
                        at += self.value(at, vf2, st)?;
                    }
                }
            }
            3 => {
                r.skip(2)?;
                let count = usize::from(r.u16()?);
                self.anchors(st, &mut r, count * 2)?;
            }
            4..=6 => {
                r.skip(4)?;
                let classes = usize::from(r.u16()?);
                let marks = st + usize::from(r.u16()?);
                let bases = st + usize::from(r.u16()?);
                let mut mr = Reader::at(src, marks)?;
                let mc = usize::from(mr.u16()?);
                for _ in 0..mc {
                    mr.skip(2)?;
                    self.anchors(marks, &mut mr, 1)?;
                }
                let mut br = Reader::at(src, bases)?;
                let bc = usize::from(br.u16()?);
                if ty == 5 {
                    for _ in 0..bc {
                        let lig = bases + usize::from(br.u16()?);
                        let mut lr = Reader::at(src, lig)?;
                        let comps = usize::from(lr.u16()?);
                        self.anchors(lig, &mut lr, comps * classes)?;
                    }
                } else {
                    self.anchors(bases, &mut br, bc * classes)?;
                }
            }
            9 => {
                let ty = r.u16()?;
                let off = r.u32()? as usize;
                self.subtable(ty, st + off)?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Applies `MVAR`'s deltas to the metrics of `hhea`, `OS/2` and `post`.
fn apply_mvar(
    mvar: &[u8],
    coords: &[f64],
    hhea: &mut [u8],
    mut os2: Option<&mut [u8]>,
    mut post: Option<&mut [u8]>,
) -> Result<(), Error> {
    let mut r = Reader::new(mvar);
    r.skip(6)?;
    let record_size = usize::from(r.u16()?);
    let count = usize::from(r.u16()?);
    let store_off = usize::from(r.u16()?);
    if store_off == 0 {
        return Ok(());
    }
    let store = ItemVariationStore::parse(crate::reader::slice_from(mvar, store_off)?)?;
    fn add(buf: &mut [u8], off: usize, d: f64) {
        if buf.len() >= off + 2 {
            let v = f64::from(i16::from_be_bytes([buf[off], buf[off + 1]]));
            let n = (v + d).round().clamp(-32768.0, 32767.0) as i16;
            buf[off..off + 2].copy_from_slice(&n.to_be_bytes());
        }
    }
    for k in 0..count {
        let mut rec = Reader::at(mvar, 12 + k * record_size)?;
        let tag = Tag(rec.bytes(4)?.try_into().map_err(|_| Error::Truncated)?).as_str();
        let outer = usize::from(rec.u16()?);
        let inner = usize::from(rec.u16()?);
        let d = store.delta(outer, inner, coords);
        if d == 0.0 {
            continue;
        }
        match tag.as_str() {
            "hasc" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 68, d);
                }
            }
            "hdsc" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 70, d);
                }
            }
            "hlgp" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 72, d);
                }
            }
            "hcla" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 74, d);
                }
            }
            "hcld" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 76, d);
                }
            }
            "xhgt" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 86, d);
                }
            }
            "cpht" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 88, d);
                }
            }
            "strs" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 26, d);
                }
            }
            "stro" => {
                if let Some(o) = os2.as_deref_mut() {
                    add(o, 28, d);
                }
            }
            "unds" => {
                if let Some(p) = post.as_deref_mut() {
                    add(p, 10, d);
                }
            }
            "undo" => {
                if let Some(p) = post.as_deref_mut() {
                    add(p, 8, d);
                }
            }
            "hcrs" => add(hhea, 18, d),
            "hcrn" => add(hhea, 20, d),
            "hcof" => add(hhea, 22, d),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    /// Cantarell VF (CFF2) at weight 700 as LuaTeX embeds it: `A` from
    /// -4 to 679 by 0 to 694, 675 units wide (observed). Skipped without
    /// the font (it is not in TeX Live).
    #[test]
    fn cff2_instance_cantarell() {
        let path = "/usr/share/fonts/opentype/cantarell/Cantarell-VF.otf";
        let Ok(data) = std::fs::read(path) else {
            return;
        };
        let inst = instance(&data, 0, &[700.0], false, false).unwrap();
        let bytes = inst.bytes;
        assert!(inst.fractional.is_none());
        let f = crate::font::OpenTypeFont::parse(&bytes, 0).unwrap();
        let cff = f.cff.as_ref().unwrap();
        assert_eq!(cff.control_box(1).unwrap(), Some([-4.0, 0.0, 679.0, 694.0]));
        assert_eq!(f.advance(1), 675);
    }

    use super::*;

    /// luaotfload's composites (EB Garamond VF, not in TeX Live; skipped
    /// without it): `i` is one outline, its dot at the font's offset and
    /// rounded on from the dotless i's last point, as in lualatex's PDF.
    /// EB Garamond VF (upright), which is not in TeX Live, from the user's
    /// fonts; tests that need it are skipped without it.
    fn eb_garamond() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        std::fs::read(std::path::Path::new(&home).join(".fonts/EBGaramond-VariableFont_wght.ttf"))
            .ok()
    }

    /// A font of TeX Live's, found by kpsewhich, if installed.
    fn tex_live_font(file: &str) -> Option<Vec<u8>> {
        let out = std::process::Command::new("kpsewhich")
            .arg(file)
            .output()
            .ok()?;
        std::fs::read(String::from_utf8_lossy(&out.stdout).trim()).ok()
    }

    /// The points of glyph `gid` of the TrueType font `bytes`, which must
    /// be a simple glyph.
    fn simple_points(bytes: &[u8], gid: usize) -> Vec<(f64, f64)> {
        let dir = TableDirectory::parse(bytes, 0).unwrap();
        let head = table(&dir, bytes, "head").unwrap().unwrap();
        let loca = table(&dir, bytes, "loca").unwrap().unwrap();
        let glyf = table(&dir, bytes, "glyf").unwrap().unwrap();
        let long = i16::from_be_bytes([head[50], head[51]]) != 0;
        let at = |g: usize| {
            if long {
                u32::from_be_bytes(loca[g * 4..g * 4 + 4].try_into().unwrap()) as usize
            } else {
                usize::from(u16::from_be_bytes([loca[g * 2], loca[g * 2 + 1]])) * 2
            }
        };
        let Glyph::Simple { points, .. } = decode_glyph(&glyf[at(gid)..at(gid + 1)]).unwrap()
        else {
            panic!("glyph {gid} is not one outline");
        };
        points.iter().map(|p| (p.0, p.1)).collect()
    }

    /// luaotfload's composites (EB Garamond VF): `i` is one outline, its
    /// dot at the font's offset and rounded on from the dotless i's last
    /// point, as in lualatex's PDF.
    #[test]
    fn composite_as_luaotfload_instances_it() {
        let Some(data) = eb_garamond() else {
            return;
        };
        let bytes = instance(&data, 0, &[450.0], false, false).unwrap().bytes;
        // Glyph 481 is `i`.
        let points = simple_points(&bytes, 481);
        let dot: Vec<(f64, f64)> = points[46..52].to_vec();
        assert_eq!(
            dot,
            [
                (127.0, 514.0),
                (104.0, 514.0),
                (72.0, 546.0),
                (72.0, 569.0),
                (72.0, 593.0),
                (104.0, 625.0)
            ]
        );
    }

    /// The box luaotfload gives a glyph: off-curve points count by two
    /// thirds of their distance from the curve's ends, except those that
    /// close a contour; halves round away from zero.
    #[test]
    fn luaotfload_boxes() {
        // A square with a bump above (one off-curve point between two
        // on-curve ones) and a closing off-curve point below.
        let points = [
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 100.0),
            (50.0, 160.0),
            (0.0, 100.0),
            (0.0, -30.0),
        ];
        let on = [true, true, true, false, true, false];
        assert_eq!(luaotfload_box(&points, &on, &[5]), Some([0, -30, 100, 140]));
        // Two off-curve points in a row: their implied on-curve midpoint
        // ends both segments.
        let points = [(0.0, 0.0), (0.0, 90.0), (100.0, 90.0), (100.0, 0.0)];
        let on = [true, false, false, true];
        // Midpoint (50, 90); controls at y 60 and 90.
        assert_eq!(luaotfload_box(&points, &on, &[3]), Some([0, 0, 100, 90]));
        let points = [(0.0, -193.5), (10.5, -193.5), (10.5, 0.0)];
        assert_eq!(
            luaotfload_box(&points, &[true; 3], &[2]),
            Some([0, -194, 11, 0])
        );
    }

    /// The heights and depths of an instance's glyphs are lualatex's
    /// (EB Garamond VF; measured with `\ht` and `\dp` in lualatex).
    #[test]
    fn instance_boxes_eb_garamond() {
        let Some(data) = eb_garamond() else {
            return;
        };
        let boxes = |w: f64| {
            instance(&data, 0, &[w], false, false)
                .unwrap()
                .boxes
                .unwrap()
        };
        let b460 = boxes(460.0);
        // zero.tosf, 417 by 14 (from 417.3 and -14).
        let zero = b460[2241].unwrap();
        assert_eq!((zero[3], zero[1]), (417, -14));
        // six.tosf: 640 high, where its highest point is at 640.55 and
        // the outline luaotfload embeds reaches 641.
        assert_eq!(b460[2247].unwrap()[3], 640);
        // nine.tosf at 450: 194 deep, its lowest point at -193.5.
        assert_eq!(boxes(450.0)[2250].unwrap()[1], -194);
    }

    /// Junicode VF at weight 650: the parenthesis is 185 units deep, the
    /// off-curve point that closes its contour at -185.17 (its curve at
    /// -179.8).
    #[test]
    fn instance_boxes_closing_off_curve() {
        let Some(data) = tex_live_font("JunicodeVF-Roman.ttf") else {
            return;
        };
        let inst = instance(&data, 0, &[650.0, 100.0, 0.0], false, false).unwrap();
        assert_eq!(inst.boxes.unwrap()[3819].unwrap()[1], -185);
    }

    /// Pennstander VF (no HVAR) at weight 900: a composite glyph keeps the
    /// width of the default design, 1092 units for `egrave` where `e`
    /// (from its phantom points) is 1123, as in lualatex.
    #[test]
    fn composite_widths_without_hvar() {
        let Some(data) = tex_live_font("PennstanderVF.ttf") else {
            return;
        };
        let inst = instance(&data, 0, &[900.0, 0.0], false, false).unwrap();
        let widths = inst.fractional.unwrap();
        assert_eq!((widths[391], widths[406]), (1123.0, 1092.0));
    }

    /// The outlines of retex's default mode (`spec`) are at luaotfload's
    /// location, without avar, and its composites keep the font's offsets;
    /// only the rounding differs. EB Garamond VF's avar maps 0.5875
    /// (weight 635) to 0.6445, and its oldstyle six has an offset varied
    /// by 34 units at the heaviest weight.
    #[test]
    fn default_mode_outlines_at_luaotfload_location() {
        let Some(data) = eb_garamond() else {
            return;
        };
        let at635 = instance(&data, 0, &[635.0], false, true).unwrap().bytes;
        // `A`, points 5 to 8: 10.89, 28.94; 22.78, 32.76; 51.13, 40.76;
        // 94.54, 73.94 unrounded.
        assert_eq!(
            simple_points(&at635, 1)[5..9],
            [(11.0, 29.0), (23.0, 33.0), (51.0, 41.0), (95.0, 74.0)]
        );
        // six.tosf is one outline, at the offset of the font (lualatex's
        // first point is at 235 too; 242 with the offset varied).
        let at460 = instance(&data, 0, &[460.0], false, true).unwrap().bytes;
        assert_eq!(
            simple_points(&at460, 2247)[..3],
            [(235.0, -14.0), (169.0, -14.0), (83.0, 40.0)]
        );
    }

    #[test]
    fn scalars() {
        assert_eq!(tuple_scalar(&[0.5], &[1.0]), 0.5);
        assert_eq!(tuple_scalar(&[-0.5], &[1.0]), 0.0);
        assert_eq!(tuple_scalar(&[0.5, 1.0], &[1.0, 0.0]), 0.5);
        assert_eq!(region_scalar(&[0.25], &[0.5], &[0.0], &[1.0]), 0.5);
        assert_eq!(region_scalar(&[0.75], &[0.5], &[0.0], &[1.0]), 0.5);
    }

    #[test]
    fn inferred_deltas() {
        // A contour of three points; the middle one is between the two
        // touched ones in x and y.
        let orig = [(0.0, 0.0), (50.0, 100.0), (100.0, 200.0)];
        let mut d = [(10.0, 20.0), (0.0, 0.0), (30.0, 40.0)];
        infer_deltas(&orig, &[2], &mut d, &[true, false, true]);
        assert_eq!(d[1], (20.0, 30.0));
    }

    #[test]
    fn locations() {
        let l = Location::from_request(Some("{wght=700,wdth=75}"), None);
        assert_eq!(l.axes, [("wght".into(), 700.0), ("wdth".into(), 75.0)]);
        let l = Location::from_request(None, Some("{Condensed Light}"));
        assert_eq!(l.instance.as_deref(), Some("Condensed Light"));
    }
}
