//! Fonts set at the size they are drawn at.
//!
//! LuaTeX embeds a CFF font whose glyphs are in other units than
//! thousandths of an em (2048 per em for Playfair Display, Inter) with
//! the `FontMatrix` `[0.001 0 0 0.001 0 0]`, its widths in font units and
//! its `Tf` size multiplied by 1000/units per em; retex does the same. The
//! glyphs are drawn at the right size, but the size the PDF sets is
//! smaller (7.8125 for 16 pt text in a font of 2048 units per em), and
//! printers' preflight, which reads that size, reports large text as
//! small.
//!
//! The PDF/X conversion writes such fonts with the `FontMatrix` of their
//! units per em (`[1/2048 0 0 1/2048 0 0]`), their `/W` widths in
//! thousandths of an em, and multiplies their `Tf` sizes by units per
//! em/1000 and divides their `TJ` adjustments by as much. The glyphs, their
//! widths and the positions of the text in user space are those of the
//! original file.
//!
//! The units per em are not in the PDF: they are found from the font
//! descriptor's `FontBBox`, in thousandths of an em, against the CFF's,
//! in font units. A font is changed only when every reference to it is
//! from a font resource, and every content stream that shows text sets
//! its font itself (with `Tf`); a font program, descriptor or descendant
//! shared with other fonts is changed with all of them, or not at all.

use std::collections::{BTreeMap, BTreeSet};

use retex_font::cff::{Cff, op};
use retex_pdf_reader::{Dict, Object};

use crate::cmyk::{content_streams, replace_stream};
use crate::content::{self, Token};
use crate::table::{Entry, Table, set};

/// Fonts of one font program, all changed together.
#[derive(Default)]
struct Group {
    /// The `Type0` fonts.
    fonts: BTreeSet<u32>,
    /// The other objects of the fonts (descendants, descriptors, arrays
    /// of descendants and widths, the font program).
    parts: BTreeSet<u32>,
    /// The descendant fonts.
    cid_fonts: BTreeSet<u32>,
    /// The font program (`FontFile3`).
    program: u32,
    /// Its units per em.
    units: u32,
    /// The font program with the new `FontMatrix`.
    data: Vec<u8>,
}

/// Writes the fonts of `t` whose glyphs are in other units than their
/// `FontMatrix` says with the `FontMatrix` of their units per em, and
/// the text set in them at the size it is drawn at. Returns how many
/// fonts changed.
pub fn true_sizes(t: &mut Table) -> usize {
    // What the passes before left unreferenced would count as other
    // references to the fonts.
    t.collect_garbage();
    let mut groups = candidates(t);
    if groups.is_empty() {
        return 0;
    }
    exclude_shared(t, &mut groups);
    let streams = content_streams(t);
    // Text shown before a `Tf` is in a font set by whoever draws the
    // stream (a form's caller), which this pass does not follow; a font
    // missing from the stream's resources is one of its caller's.
    for (&n, res) in &streams {
        if unknown_fonts(t, n, res.as_ref()) {
            return 0;
        }
    }
    let factor: BTreeMap<u32, f64> = groups
        .values()
        .flat_map(|g| g.fonts.iter().map(|&f| (f, f64::from(g.units) / 1000.0)))
        .collect();
    if factor.is_empty() {
        return 0;
    }
    let mut rewritten = Vec::new();
    for (&n, res) in &streams {
        if let Some(data) = rescale_content(t, n, res.as_ref(), &factor) {
            rewritten.push((n, data));
        }
    }
    for (n, data) in rewritten {
        replace_stream(t, n, &data);
    }
    for g in groups.values() {
        let k = f64::from(g.units) / 1000.0;
        replace_stream(t, g.program, &g.data);
        for &c in &g.cid_fonts {
            rescale_widths(t, c, k);
        }
    }
    factor.len()
}

/// The `Type0` fonts of `t` with a CFF program whose glyphs are in other
/// units than thousandths of an em under a `FontMatrix` of 1/1000, by
/// font program.
fn candidates(t: &Table) -> BTreeMap<u32, Group> {
    let mut groups: BTreeMap<u32, Group> = BTreeMap::new();
    let mut rejected = BTreeSet::new();
    for (n, e) in t.objects.iter().enumerate() {
        let n = n as u32;
        let Some(d) = e.as_ref().and_then(Entry::dict) else {
            continue;
        };
        if d.get(b"Subtype").and_then(Object::as_name) != Some(b"Type0") {
            continue;
        }
        let mut parts = BTreeSet::new();
        let descendants = match d.get(b"DescendantFonts") {
            Some(Object::Ref(a, _)) => {
                parts.insert(*a);
                t.get(*a).and_then(|e| match e {
                    Entry::Plain(Object::Array(a)) => Some(a),
                    _ => None,
                })
            }
            Some(Object::Array(a)) => Some(a),
            _ => None,
        };
        let Some(&[Object::Ref(c, _)]) = descendants.map(Vec::as_slice) else {
            continue;
        };
        let Some(cd) = t.get(c).and_then(Entry::dict) else {
            continue;
        };
        if cd.get(b"Subtype").and_then(Object::as_name) != Some(b"CIDFontType0") {
            continue;
        }
        let Some(Object::Ref(fd, _)) = cd.get(b"FontDescriptor") else {
            continue;
        };
        for k in [&b"W"[..], b"W2"] {
            if let Some(Object::Ref(w, _)) = cd.get(k) {
                parts.insert(*w);
            }
        }
        let Some(desc) = t.get(*fd).and_then(Entry::dict) else {
            continue;
        };
        let Some(Object::Ref(ff, _)) = desc.get(b"FontFile3") else {
            continue;
        };
        let ff = *ff;
        parts.extend([c, *fd, ff]);
        if rejected.contains(&ff) {
            continue;
        }
        let g = match groups.entry(ff) {
            std::collections::btree_map::Entry::Occupied(g) => g.into_mut(),
            std::collections::btree_map::Entry::Vacant(v) => match program(t, ff, desc) {
                Some((units, data)) => v.insert(Group {
                    program: ff,
                    units,
                    data,
                    ..Group::default()
                }),
                None => {
                    rejected.insert(ff);
                    continue;
                }
            },
        };
        g.fonts.insert(n);
        g.cid_fonts.insert(c);
        g.parts.extend(parts);
    }
    groups
}

/// For font program `ff` described by `desc`: its units per em and the
/// program with their `FontMatrix`, if its glyphs are in other units
/// than its `FontMatrix` (of 1/1000) says.
fn program(t: &Table, ff: u32, desc: &Dict) -> Option<(u32, Vec<u8>)> {
    let Some(Entry::Stream { dict, data }) = t.get(ff) else {
        return None;
    };
    if dict.get(b"Subtype").and_then(Object::as_name) != Some(b"CIDFontType0C") {
        return None;
    }
    let data = retex_pdf_reader::filter::decode(dict, data).ok()?;
    let cff = Cff::parse(&data).ok()?;
    let thousandth = |m: &[f64]| {
        m.len() == 6
            && (m[0] - 0.001).abs() < 1e-9
            && (m[3] - 0.001).abs() < 1e-9
            && [m[1], m[2], m[4], m[5]].iter().all(|v| v.abs() < 1e-9)
    };
    if !cff.is_cid
        || !thousandth(&cff.font_matrix())
        || cff
            .fd_array
            .iter()
            .any(|(d, _)| d.get(op::FONT_MATRIX).is_some())
    {
        return None;
    }
    let cff_box: Vec<f64> = cff
        .top
        .get(op::FONT_BBOX)?
        .iter()
        .map(|o| o.as_f64())
        .collect();
    let desc_box = desc
        .get(b"FontBBox")
        .and_then(|b| t.resolve(b))
        .and_then(crate::press::rect)?;
    let units = units_per_em(cff_box.try_into().ok()?, desc_box)?;
    let u = 1.0 / f64::from(units);
    let data = retex_font::cff::subset::with_font_matrix(&cff, [u, 0.0, 0.0, u, 0.0, 0.0]).ok()?;
    Some((units, data))
}

/// The units per em of a font whose CFF `FontBBox` is `cff` (in font
/// units) and whose descriptor's `FontBBox` is `desc` (in thousandths
/// of an em, rounded or truncated), if they are not 1000.
///
/// Each coordinate of at least 100 font units bounds the units per em;
/// of the integers within all the bounds, a power of two, then a
/// multiple of 100, then the one nearest the middle is taken.
fn units_per_em(cff: [f64; 4], desc: [f64; 4]) -> Option<u32> {
    let cff = [
        cff[0].min(cff[2]),
        cff[1].min(cff[3]),
        cff[0].max(cff[2]),
        cff[1].max(cff[3]),
    ];
    let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
    let mut bounds = 0;
    for (c, d) in cff.into_iter().zip(desc) {
        if c.abs() < 100.0 || d.abs() < 2.0 || c.signum() != d.signum() {
            continue;
        }
        // |c| × 1000 / units is within 1 of |d|.
        lo = lo.max(c.abs() * 1000.0 / (d.abs() + 1.0));
        hi = hi.min(c.abs() * 1000.0 / (d.abs() - 1.0));
        bounds += 1;
    }
    if bounds < 2 || lo >= hi || hi > 100_000.0 {
        return None;
    }
    let mid = (lo + hi) / 2.0;
    let rank = |u: u32| {
        let class = if u.is_power_of_two() {
            0
        } else if u.is_multiple_of(100) {
            1
        } else {
            2
        };
        (class, (f64::from(u) - mid).abs().to_bits())
    };
    let units = (lo.floor() as u32 + 1..=hi.ceil() as u32)
        .filter(|&u| f64::from(u) > lo && f64::from(u) < hi)
        .min_by_key(|&u| rank(u))?;
    (units.abs_diff(1000) > 10 && units >= 100).then_some(units)
}

/// Where in an object a reference is.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Anywhere but in resources.
    Other,
    /// In a resource dictionary.
    Resources,
    /// In the `Font` dictionary of resources: the references are fonts
    /// as content streams name them.
    FontResources,
}

/// Drops the groups that something other than their own fonts and font
/// resources refers to (a font in a graphics state, in an interactive
/// form's resources).
fn exclude_shared(t: &Table, groups: &mut BTreeMap<u32, Group>) {
    let mut fonts = BTreeMap::new();
    let mut parts = BTreeMap::new();
    for (&k, g) in groups.iter() {
        for &f in &g.fonts {
            fonts.insert(f, k);
        }
        for &p in &g.parts {
            parts.insert(p, k);
        }
    }
    // The resource dictionaries and the font resource dictionaries that
    // are objects of their own.
    let mut resources = BTreeSet::new();
    let mut font_resources = BTreeSet::new();
    for e in t.objects.iter().flatten() {
        if let Some(d) = e.dict() {
            collect_resources(t, d, &mut resources, &mut font_resources);
        }
    }
    let mut bad = BTreeSet::new();
    for (n, e) in t.objects.iter().enumerate() {
        let n = n as u32;
        let Some(e) = e else { continue };
        let place = if font_resources.contains(&n) {
            Place::FontResources
        } else if resources.contains(&n) {
            Place::Resources
        } else {
            Place::Other
        };
        let mut refs = Vec::new();
        match e {
            Entry::Plain(o) => references(o, place, &mut refs),
            Entry::Stream { dict, .. } => references(&Object::Dict(dict.clone()), place, &mut refs),
        }
        for (r, in_font_resources) in refs {
            if let Some(&k) = fonts.get(&r)
                && !in_font_resources
            {
                bad.insert(k);
            }
            // A part may be referred to from its own group only.
            if let Some(&k) = parts.get(&r)
                && parts.get(&n) != Some(&k)
                && fonts.get(&n) != Some(&k)
            {
                bad.insert(k);
            }
        }
    }
    groups.retain(|k, _| !bad.contains(k));
}

/// Collects the objects referred to as resources, and as their `Font`
/// dictionaries, from dictionary `d`.
fn collect_resources(
    t: &Table,
    d: &Dict,
    resources: &mut BTreeSet<u32>,
    font_resources: &mut BTreeSet<u32>,
) {
    let fonts_of = |r: &Dict, font_resources: &mut BTreeSet<u32>| {
        if let Some(Object::Ref(f, _)) = r.get(b"Font") {
            font_resources.insert(*f);
        }
    };
    match d.get(b"Resources") {
        Some(Object::Ref(r, _)) => {
            resources.insert(*r);
            if let Some(rd) = t.get(*r).and_then(Entry::dict) {
                fonts_of(rd, font_resources);
            }
        }
        Some(Object::Dict(rd)) => fonts_of(rd, font_resources),
        _ => {}
    }
}

/// The references in `o`, found at `place`, and whether each names a
/// font in font resources.
fn references(o: &Object, place: Place, out: &mut Vec<(u32, bool)>) {
    match o {
        Object::Ref(n, _) => out.push((*n, place == Place::FontResources)),
        Object::Array(a) => {
            for v in a {
                references(v, Place::Other, out);
            }
        }
        Object::Dict(d) => {
            for (k, v) in &d.0 {
                let inner = match place {
                    Place::FontResources => Place::FontResources,
                    Place::Resources if k == b"Font" => Place::FontResources,
                    _ if k == b"Resources" => Place::Resources,
                    _ => Place::Other,
                };
                // In a font resource dictionary, only its direct values
                // name fonts.
                let inner = match (place, v) {
                    (Place::FontResources, Object::Dict(_) | Object::Array(_)) => Place::Other,
                    _ => inner,
                };
                references(v, inner, out);
            }
        }
        _ => {}
    }
}

/// The font object named `name` in resources `res`.
fn font_ref(t: &Table, res: Option<&Object>, name: &[u8]) -> Option<u32> {
    match res
        .and_then(|r| t.dict(r))
        .and_then(|r| r.get(b"Font"))
        .and_then(|f| t.dict(f))
        .and_then(|f| f.get(name))
    {
        Some(Object::Ref(n, _)) => Some(*n),
        _ => None,
    }
}

/// The tokens of content stream `n`.
fn tokens(t: &Table, n: u32) -> Option<Vec<Token>> {
    let Some(Entry::Stream { dict, data }) = t.get(n) else {
        return None;
    };
    let decoded = retex_pdf_reader::filter::decode(dict, data).ok()?;
    Some(content::parse(&decoded))
}

const SHOW: [&[u8]; 4] = [b"Tj", b"TJ", b"'", b"\""];

/// Whether content stream `n`, drawn with resources `res`, shows text
/// before it sets a font, or sets a font its resources do not have.
fn unknown_fonts(t: &Table, n: u32, res: Option<&Object>) -> bool {
    let Some(tokens) = tokens(t, n) else {
        return false;
    };
    // Whether a font is set, saved by `q`.
    let mut set_here = false;
    let mut stack = Vec::new();
    for (i, tok) in tokens.iter().enumerate() {
        let Token::Op(op) = tok else { continue };
        match op.as_slice() {
            b"q" => stack.push(set_here),
            b"Q" => set_here = stack.pop().unwrap_or(set_here),
            b"Tf" => {
                let named = match i.checked_sub(2).map(|j| &tokens[j]) {
                    Some(Token::Operand(Object::Name(f))) => font_ref(t, res, f).is_some(),
                    _ => false,
                };
                if !named {
                    return true;
                }
                set_here = true;
            }
            o if SHOW.contains(&o) && !set_here => return true,
            _ => {}
        }
    }
    false
}

/// Content stream `n` (drawn with resources `res`) with the `Tf` sizes
/// of the fonts in `factor` multiplied by their factor and the `TJ`
/// adjustments in them divided by it, if it changes.
fn rescale_content(
    t: &Table,
    n: u32,
    res: Option<&Object>,
    factor: &BTreeMap<u32, f64>,
) -> Option<Vec<u8>> {
    let mut tokens = tokens(t, n)?;
    let mut changed = false;
    // The factor of the current font, saved by `q`.
    let mut current: Option<f64> = None;
    let mut stack = Vec::new();
    for i in 0..tokens.len() {
        let Token::Op(op) = &tokens[i] else { continue };
        match op.as_slice() {
            b"q" => stack.push(current),
            b"Q" => current = stack.pop().unwrap_or(current),
            b"Tf" if i >= 2 => {
                current = match &tokens[i - 2] {
                    Token::Operand(Object::Name(f)) => {
                        font_ref(t, res, f).and_then(|f| factor.get(&f).copied())
                    }
                    _ => None,
                };
                if let (Some(k), Token::Operand(s)) = (current, &tokens[i - 1])
                    && let Some(size) = s.as_f64()
                {
                    tokens[i - 1] = Token::Operand(Object::Real(size * k));
                    changed = true;
                }
            }
            b"TJ" if i >= 1 => {
                if let (Some(k), Token::Operand(Object::Array(a))) = (current, &mut tokens[i - 1]) {
                    for v in a.iter_mut() {
                        if let Some(x) = v.as_f64() {
                            *v = Object::Real(x / k);
                            changed = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    changed.then(|| content::write(&tokens))
}

/// Divides the widths of descendant font `c` (`/W`, `/DW`, `/W2`,
/// `/DW2`, defaults included) by `k`.
fn rescale_widths(t: &mut Table, c: u32, k: f64) {
    let scale = |o: &Object| o.as_f64().map(|v| Object::Real(v / k));
    // `/W`: c [w…] or c_first c_last w. `/W2`: c [w1y v1x v1y …] or
    // c_first c_last w1y v1x v1y.
    let widths = |a: &[Object], run: usize| -> Vec<Object> {
        let mut out = Vec::with_capacity(a.len());
        let mut i = 0;
        while i < a.len() {
            out.push(a[i].clone());
            match a.get(i + 1) {
                Some(Object::Array(list)) => {
                    out.push(Object::Array(
                        list.iter()
                            .map(|v| scale(v).unwrap_or_else(|| v.clone()))
                            .collect(),
                    ));
                    i += 2;
                }
                Some(last) => {
                    out.push(last.clone());
                    for v in a.iter().skip(i + 2).take(run) {
                        out.push(scale(v).unwrap_or_else(|| v.clone()));
                    }
                    i += 2 + run;
                }
                None => i += 1,
            }
        }
        out
    };
    let Some(d) = t.get(c).and_then(Entry::dict).cloned() else {
        return;
    };
    let mut d: Dict = d;
    for (key, run) in [(&b"W"[..], 1), (b"W2", 3)] {
        match d.get(key).cloned() {
            Some(Object::Array(a)) => set(&mut d, key, Object::Array(widths(&a, run))),
            Some(Object::Ref(w, _)) => {
                if let Some(Entry::Plain(Object::Array(a))) = t.get(w) {
                    let new = widths(a, run);
                    if let Some(e) = t.get_mut(w) {
                        *e = Entry::Plain(Object::Array(new));
                    }
                }
            }
            _ => {}
        }
    }
    let dw = d
        .get(b"DW")
        .and_then(|v| t.resolve(v))
        .and_then(Object::as_f64);
    set(&mut d, b"DW", Object::Real(dw.unwrap_or(1000.0) / k));
    let dw2 = match d.get(b"DW2").and_then(|v| t.resolve(v)) {
        Some(Object::Array(a)) => a.iter().filter_map(Object::as_f64).collect(),
        _ => vec![880.0, -1000.0],
    };
    set(
        &mut d,
        b"DW2",
        Object::Array(dw2.iter().map(|v| Object::Real(v / k)).collect()),
    );
    if let Some(e) = t.get_mut(c) {
        *e = Entry::Plain(Object::Dict(d));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_per_em_from_the_bounding_boxes() {
        // Playfair Display Bold, as LuaTeX and retex embed it.
        let cff = [-553.0, -498.0, 2592.0, 2059.0];
        assert_eq!(
            units_per_em(cff, [-270.0, -243.0, 1265.0, 1005.0]),
            Some(2048)
        );
        // Rounded rather than truncated.
        assert_eq!(
            units_per_em(cff, [-270.0, -243.0, 1266.0, 1005.0]),
            Some(2048)
        );
        // A font of 1000 units per em, and boxes that do not agree.
        assert_eq!(
            units_per_em(
                [-430.0, -290.0, 1417.0, 1127.0],
                [-430.0, -290.0, 1417.0, 1127.0]
            ),
            None
        );
        assert_eq!(units_per_em(cff, [-270.0, -100.0, 1265.0, 1005.0]), None);
        // 2000 units per em.
        assert_eq!(
            units_per_em(
                [-600.0, -400.0, 2400.0, 1800.0],
                [-300.0, -200.0, 1200.0, 900.0]
            ),
            Some(2000)
        );
    }
}
