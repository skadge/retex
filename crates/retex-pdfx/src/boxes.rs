//! Bleed and crop marks: the page as designed becomes the TrimBox, the
//! BleedBox is the trim enlarged by the bleed, and the MediaBox is
//! enlarged further when crop marks are asked for, to give them room
//! outside the BleedBox.
//!
//! The content is moved so that the new MediaBox starts at (0, 0), as
//! imposition software and RIPs expect: a `cm` at the start of each
//! page's content, and with it what refers to the page's default
//! coordinates (pattern matrices, annotation rectangles, destinations).
//! What the document drew beyond the edge of its page (eso-pic art
//! overflowing the paper) then lies in the bleed.
//!
//! A page that sets its own TrimBox (the crop package, `\pdfpageattr`)
//! keeps it: the bleed and the marks are placed around it, and its
//! MediaBox is enlarged only where it does not already hold them.

use std::collections::{BTreeMap, BTreeSet};

use retex_image::pdf::{Dict, Object};

use crate::table::{Entry, Table, name, remove, set};

/// A rectangle `[x0, y0, x1, y1]`.
pub type Rect = [f64; 4];

/// One millimetre, in PostScript points.
pub const MM: f64 = 72.0 / 25.4;

/// The crop marks: their length, their line width, the least distance
/// from the trim, and the margin left around them.
const MARK_LENGTH: f64 = 5.0 * MM;
const MARK_WIDTH: f64 = 0.25;
const MARK_MIN_OFFSET: f64 = 3.0 * MM;
const MARK_MARGIN: f64 = 2.0 * MM;

/// The name of the registration colour space in page resources.
const REGISTRATION: &[u8] = b"RetexRegistration";

/// What a page's boxes became.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The TrimBox, in the new coordinates.
    pub trim: Rect,
    /// The BleedBox.
    pub bleed: Rect,
    /// The MediaBox.
    pub media: Rect,
    /// How far the content moved.
    pub shift: (f64, f64),
}

/// `r` enlarged by `by` on every side.
fn grow(r: Rect, by: f64) -> Rect {
    [r[0] - by, r[1] - by, r[2] + by, r[3] + by]
}

fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn moved(r: Rect, (dx, dy): (f64, f64)) -> Rect {
    [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy]
}

/// The distance of the crop marks from the trim, for bleed `bleed`.
fn mark_offset(bleed: f64) -> f64 {
    bleed.max(MARK_MIN_OFFSET) + 1.0
}

/// The boxes of a page whose MediaBox is `media` and whose TrimBox (as
/// designed) is `trim`, with `bleed` and, if `marks`, room for crop
/// marks.
pub fn place(media: Rect, trim: Rect, bleed: f64, marks: bool) -> Placed {
    let bleed_box = grow(trim, bleed);
    let needed = if marks {
        grow(trim, mark_offset(bleed) + MARK_LENGTH + MARK_MARGIN)
    } else {
        bleed_box
    };
    // A MediaBox that holds what is needed already (the document's own
    // bleed) is kept; otherwise it grows to it.
    let new_media = union(
        needed,
        if media_holds(media, trim) {
            media
        } else {
            needed
        },
    );
    // Rounding errors of the document's boxes are not moves.
    let snap = |v: f64| if v.abs() < 0.01 { 0.0 } else { v };
    let shift = (snap(-new_media[0]), snap(-new_media[1]));
    Placed {
        trim: moved(trim, shift),
        bleed: moved(bleed_box, shift),
        media: moved(new_media, shift),
        shift,
    }
}

/// Whether `media` contains `trim` (a document's own TrimBox can lie
/// outside its MediaBox, which is then not kept).
fn media_holds(media: Rect, trim: Rect) -> bool {
    media[0] <= trim[0] + 0.01
        && media[1] <= trim[1] + 0.01
        && media[2] >= trim[2] - 0.01
        && media[3] >= trim[3] - 0.01
}

/// The crop marks of trim `trim`, as content: at each corner, a line
/// along each edge of the trim, outside the BleedBox, in registration
/// colour (all inks, `Separation /All`).
pub fn marks_content(trim: Rect, bleed: f64) -> Vec<u8> {
    let off = mark_offset(bleed);
    let len = MARK_LENGTH;
    let [x0, y0, x1, y1] = trim;
    let mut s = format!(
        "q /{} CS 1 SCN {MARK_WIDTH} w 0 J 0 j [] 0 d\n",
        String::from_utf8_lossy(REGISTRATION)
    );
    let mut line = |a: (f64, f64), b: (f64, f64)| {
        s += &format!(
            "{} {} m {} {} l S\n",
            num(a.0),
            num(a.1),
            num(b.0),
            num(b.1)
        );
    };
    for (x, dx) in [(x0, -1.0), (x1, 1.0)] {
        for (y, dy) in [(y0, -1.0), (y1, 1.0)] {
            // Horizontal, on the trim's horizontal edge, outside it.
            line((x + dx * off, y), (x + dx * (off + len), y));
            // Vertical.
            line((x, y + dy * off), (x, y + dy * (off + len)));
        }
    }
    s += "Q\n";
    s.into_bytes()
}

/// A number for a content stream: three decimals, no trailing zeros.
fn num(v: f64) -> String {
    let s = format!("{:.3}", (v * 1000.0).round() / 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A box as a PDF array.
fn rect_object(r: Rect) -> Object {
    Object::Array(
        r.iter()
            .map(|&v| {
                let r = (v * 1000.0).round() / 1000.0;
                if r.fract() == 0.0 {
                    Object::Int(r as i64)
                } else {
                    Object::Real(r)
                }
            })
            .collect(),
    )
}

/// Gives every page of `t` a bleed of `bleed` points and, if `marks`,
/// crop marks. Returns what each page's boxes became (in page order) and
/// a note.
pub fn apply(t: &mut Table, bleed: f64, marks: bool) -> (Vec<Placed>, Option<String>) {
    let mut placed = Vec::new();
    let mut own_trim = 0;
    let mut shifted: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    let mut copies: BTreeMap<(u32, i64, i64), u32> = BTreeMap::new();
    let pages = t.pages();
    for (n, page) in &pages {
        let get = |k: &[u8]| {
            page.get(k)
                .and_then(|b| t.resolve(b))
                .and_then(crate::press::rect)
        };
        let Some(media) = get(b"MediaBox") else {
            placed.push(Placed {
                trim: [0.0; 4],
                bleed: [0.0; 4],
                media: [0.0; 4],
                shift: (0.0, 0.0),
            });
            continue;
        };
        let trim = match get(b"TrimBox").or_else(|| get(b"ArtBox")) {
            Some(t) => {
                own_trim += 1;
                t
            }
            None => get(b"CropBox").unwrap_or(media),
        };
        let p = place(media, trim, bleed, marks);
        let has_shift = p.shift.0.abs() > 1e-6 || p.shift.1.abs() > 1e-6;
        if has_shift {
            shifted.insert(*n, p.shift);
            shift_patterns(t, *n, page, p.shift, &mut copies);
            shift_annotations(t, page, p.shift);
        }
        let mut prefix = Vec::new();
        if marks {
            add_registration(t, *n, page);
            prefix.extend(marks_content(moved(trim, p.shift), bleed));
            // The page's content clipped to the BleedBox: what it draws
            // farther out would print over the marks.
            let b = p.bleed;
            prefix.extend(
                format!(
                    "{} {} {} {} re W n\n",
                    num(b[0]),
                    num(b[1]),
                    num(b[2] - b[0]),
                    num(b[3] - b[1])
                )
                .into_bytes(),
            );
        }
        if has_shift {
            prefix
                .extend(format!("1 0 0 1 {} {} cm\n", num(p.shift.0), num(p.shift.1)).into_bytes());
        }
        if !prefix.is_empty() {
            let s = t.add_stream(Dict::default(), &prefix);
            let contents = match page.get(b"Contents") {
                Some(Object::Array(a)) => a.clone(),
                Some(o @ Object::Ref(m, _)) => match t.get(*m) {
                    Some(Entry::Plain(Object::Array(a))) => a.clone(),
                    _ => vec![o.clone()],
                },
                _ => Vec::new(),
            };
            let mut all = vec![Object::Ref(s, 0)];
            all.extend(contents);
            if let Some(d) = t.get_mut(*n).and_then(Entry::dict_mut) {
                set(d, b"Contents", Object::Array(all));
            }
        }
        if let Some(d) = t.get_mut(*n).and_then(Entry::dict_mut) {
            set(d, b"MediaBox", rect_object(p.media));
            remove(d, b"CropBox");
            set(d, b"BleedBox", rect_object(p.bleed));
            set(d, b"TrimBox", rect_object(p.trim));
            remove(d, b"ArtBox");
        }
        placed.push(p);
    }
    shift_destinations(t, &shifted);
    let mm = |v: f64| {
        let s = format!("{:.1}", v / MM);
        s.trim_end_matches(".0").to_owned()
    };
    let what = match (bleed > 0.0, marks) {
        (true, true) => format!("{} mm of bleed and crop marks", mm(bleed)),
        (true, false) => format!("{} mm of bleed", mm(bleed)),
        (false, true) => "crop marks".to_owned(),
        (false, false) => return (placed, None),
    };
    let around = if own_trim > 0 {
        "around the document's TrimBox"
    } else {
        "around the page as designed (the TrimBox)"
    };
    (placed, Some(format!("{what} {around}")))
}

/// The page's patterns, whose matrices map to the page's default
/// coordinates (which the `cm` at the start of the content does not
/// move): each gets a copy moved by `shift`.
fn shift_patterns(
    t: &mut Table,
    n: u32,
    page: &Dict,
    shift: (f64, f64),
    copies: &mut BTreeMap<(u32, i64, i64), u32>,
) {
    let Some(res) = page.get(b"Resources").and_then(|r| t.dict(r)).cloned() else {
        return;
    };
    let Some(patterns) = res.get(b"Pattern").and_then(|p| t.dict(p)).cloned() else {
        return;
    };
    let key = |m: u32| (m, (shift.0 * 1000.0) as i64, (shift.1 * 1000.0) as i64);
    let mut new = Dict::default();
    for (k, v) in &patterns.0 {
        let Object::Ref(m, _) = v else {
            new.0.push((k.clone(), v.clone()));
            continue;
        };
        let copy = if let Some(c) = copies.get(&key(*m)) {
            *c
        } else {
            let Some(mut e) = t.get(*m).cloned() else {
                new.0.push((k.clone(), v.clone()));
                continue;
            };
            if let Some(d) = e.dict_mut() {
                let mut mat = d
                    .get(b"Matrix")
                    .and_then(|m| match m {
                        Object::Array(a) => {
                            a.iter().map(Object::as_f64).collect::<Option<Vec<_>>>()
                        }
                        _ => None,
                    })
                    .filter(|a| a.len() == 6)
                    .unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                mat[4] += shift.0;
                mat[5] += shift.1;
                set(
                    d,
                    b"Matrix",
                    Object::Array(mat.into_iter().map(Object::Real).collect()),
                );
            }
            let c = t.add(e);
            copies.insert(key(*m), c);
            c
        };
        new.0.push((k.clone(), Object::Ref(copy, 0)));
    }
    let mut res = res;
    set(&mut res, b"Pattern", Object::Dict(new));
    if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
        set(d, b"Resources", Object::Dict(res));
    }
}

/// Annotation rectangles (and quadrilaterals) moved with the content.
fn shift_annotations(t: &mut Table, page: &Dict, (dx, dy): (f64, f64)) {
    let annots: Vec<u32> = match page.get(b"Annots").and_then(|a| t.resolve(a)) {
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|o| match o {
                Object::Ref(n, _) => Some(*n),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    for a in annots {
        let Some(d) = t.get_mut(a).and_then(Entry::dict_mut) else {
            continue;
        };
        for key in [&b"Rect"[..], b"QuadPoints"] {
            if let Some(Object::Array(v)) = d.0.iter_mut().find(|(k, _)| k == key).map(|e| &mut e.1)
            {
                for (i, x) in v.iter_mut().enumerate() {
                    if let Some(f) = x.as_f64() {
                        *x = Object::Real(f + if i % 2 == 0 { dx } else { dy });
                    }
                }
            }
        }
    }
}

/// Explicit destinations (`[page /XYZ left top zoom]` and the others)
/// to moved pages, wherever they are (outlines, name trees, actions).
fn shift_destinations(t: &mut Table, shifted: &BTreeMap<u32, (f64, f64)>) {
    if shifted.is_empty() {
        return;
    }
    fn walk(o: &mut Object, shifted: &BTreeMap<u32, (f64, f64)>, depth: usize) {
        if depth > 32 {
            return;
        }
        match o {
            Object::Array(a) => {
                if let Some(Object::Ref(p, _)) = a.first()
                    && let Some(&(dx, dy)) = shifted.get(p)
                    && let Some(kind) = a.get(1).and_then(Object::as_name)
                {
                    // Which operands are x and which y.
                    let axes: &[(usize, bool)] = match kind {
                        b"XYZ" => &[(2, true), (3, false)],
                        b"FitH" | b"FitBH" => &[(2, false)],
                        b"FitV" | b"FitBV" => &[(2, true)],
                        b"FitR" => &[(2, true), (3, false), (4, true), (5, false)],
                        _ => &[],
                    };
                    for &(i, x) in axes {
                        if let Some(v) = a.get(i).and_then(Object::as_f64) {
                            a[i] = Object::Real(v + if x { dx } else { dy });
                        }
                    }
                    return;
                }
                for v in a {
                    walk(v, shifted, depth + 1);
                }
            }
            Object::Dict(d) => {
                for (_, v) in &mut d.0 {
                    walk(v, shifted, depth + 1);
                }
            }
            _ => {}
        }
    }
    let pages: BTreeSet<u32> = shifted.keys().copied().collect();
    for (n, e) in t.objects.iter_mut().enumerate() {
        if pages.contains(&(n as u32)) {
            continue;
        }
        if let Some(Entry::Plain(o)) = e {
            walk(o, shifted, 0);
        }
    }
}

/// The registration colour space, in the page's resources.
fn add_registration(t: &mut Table, n: u32, page: &Dict) {
    let mut function = Dict::default();
    set(&mut function, b"FunctionType", Object::Int(2));
    set(
        &mut function,
        b"Domain",
        Object::Array(vec![Object::Int(0), Object::Int(1)]),
    );
    set(&mut function, b"C0", Object::Array(vec![Object::Int(0); 4]));
    set(&mut function, b"C1", Object::Array(vec![Object::Int(1); 4]));
    set(&mut function, b"N", Object::Int(1));
    let space = Object::Array(vec![
        name(b"Separation"),
        name(b"All"),
        name(b"DeviceCMYK"),
        Object::Dict(function),
    ]);
    // The page's own resources (as `add_xobjects` does): inherited or
    // shared ones are copied into the page.
    let page_now = t.get(n).and_then(Entry::dict).cloned().unwrap_or_default();
    let res_obj = page_now
        .get(b"Resources")
        .or_else(|| page.get(b"Resources"))
        .cloned();
    let mut res = res_obj
        .as_ref()
        .and_then(|r| t.dict(r))
        .cloned()
        .unwrap_or_default();
    let mut cs = res
        .get(b"ColorSpace")
        .and_then(|c| t.dict(c))
        .cloned()
        .unwrap_or_default();
    set(&mut cs, REGISTRATION, space);
    set(&mut res, b"ColorSpace", Object::Dict(cs));
    if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
        set(d, b"Resources", Object::Dict(res));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: Rect = [0.0, 0.0, 595.276, 841.89];

    fn close(a: Rect, b: Rect) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
    }

    #[test]
    fn bleed_alone_makes_the_page_the_trim_box() {
        let b = 3.0 * MM;
        let p = place(A4, A4, b, false);
        assert!(close(p.trim, [b, b, 595.276 + b, 841.89 + b]), "{p:?}");
        assert!(close(
            p.bleed,
            [0.0, 0.0, 595.276 + 2.0 * b, 841.89 + 2.0 * b]
        ));
        assert!(close(p.media, p.bleed));
        assert_eq!(p.shift, (b, b));
    }

    #[test]
    fn crop_marks_get_room_outside_the_bleed() {
        let b = 3.0 * MM;
        let p = place(A4, A4, b, true);
        let room = mark_offset(b) + MARK_LENGTH + MARK_MARGIN;
        assert!(close(
            p.media,
            [0.0, 0.0, 595.276 + 2.0 * room, 841.89 + 2.0 * room]
        ));
        assert!(close(p.trim, moved(A4, (room, room))));
        // Media ⊃ bleed ⊃ trim.
        assert!(p.media[0] < p.bleed[0] && p.bleed[0] < p.trim[0]);
        assert!(p.media[2] > p.bleed[2] && p.bleed[2] > p.trim[2]);
    }

    #[test]
    fn crop_marks_lie_outside_the_bleed_box() {
        let b = 3.0 * MM;
        let p = place(A4, A4, b, true);
        let s = String::from_utf8(marks_content(p.trim, b)).unwrap();
        let mut lines = 0;
        for l in s.lines().filter(|l| l.ends_with(" l S")) {
            lines += 1;
            let v: Vec<f64> = l.split(' ').filter_map(|w| w.parse().ok()).collect();
            for pt in v.chunks(2) {
                let (x, y) = (pt[0], pt[1]);
                let inside = x > p.bleed[0] && x < p.bleed[2] && y > p.bleed[1] && y < p.bleed[3];
                assert!(!inside, "{l}");
                assert!(x >= p.media[0] && x <= p.media[2] && y >= p.media[1] && y <= p.media[3]);
            }
        }
        assert_eq!(lines, 8);
        assert!(s.contains("/RetexRegistration CS 1 SCN 0.25 w"));
    }

    #[test]
    fn a_documents_own_bleed_is_kept() {
        // A 148 × 105 mm card on paper 3 mm larger, with its TrimBox.
        let media = [0.0, 0.0, 436.54, 314.65];
        let trim = [8.504, 8.504, 428.03, 306.14];
        let p = place(media, trim, 3.0 * MM, false);
        assert_eq!(p.shift, (0.0, 0.0));
        assert!(close(p.trim, trim));
        assert!(close(p.media, media));
        // A larger bleed than the paper has: the paper grows.
        let p = place(media, trim, 5.0 * MM, false);
        assert!(p.shift.0 > 0.0);
        assert!(close(p.bleed, p.media));
    }

    #[test]
    fn numbers_in_content() {
        assert_eq!(num(8.5039), "8.504");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(12.0), "12");
    }
}
