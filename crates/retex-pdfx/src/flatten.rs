//! Transparency flattened, for PDF/X-1a, which has none.
//!
//! On a page that draws something transparent (an image with a soft
//! mask, a transparency group, a graphics state with an alpha below 1, a
//! soft mask or a blend mode), the regions those objects cover are drawn
//! as images: the page is rendered (PDF → SVG → resvg, retex's own
//! renderer), the regions cut out, converted to CMYK and laid over the
//! page, opaque. The transparent objects themselves are taken out of the
//! page's content; what the page draws elsewhere stays as it was, text
//! and vectors included.

use std::collections::BTreeMap;

use retex_image::pdf::{Dict, Object, PdfFile};

use crate::cmyk::Cmm;
use crate::content::{self, Token};
use crate::table::{Entry, Table, name, remove, set};

/// A rectangle in page space: `[x0, y0, x1, y1]`.
type Rect = [f64; 4];

/// An affine transformation `[a b c d e f]`.
type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` then `n` (PDF's order: `m × n`).
fn concat(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// The box of rectangle `r` transformed by `m`.
fn transform_rect(m: &Matrix, r: &Rect) -> Rect {
    let pts = [
        apply(m, r[0], r[1]),
        apply(m, r[2], r[1]),
        apply(m, r[0], r[3]),
        apply(m, r[2], r[3]),
    ];
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in pts {
        out[0] = out[0].min(x);
        out[1] = out[1].min(y);
        out[2] = out[2].max(x);
        out[3] = out[3].max(y);
    }
    out
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Rectangles merged where they mostly overlap (one in the other): the
/// bands of a silhouette, which only touch, stay apart.
fn merge(mut rects: Vec<Rect>) -> Vec<Rect> {
    let area = |r: &Rect| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    loop {
        let mut merged = false;
        'outer: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (&rects[i], &rects[j]);
                let common = [
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                    a[2].min(b[2]),
                    a[3].min(b[3]),
                ];
                if overlaps(a, b) && area(&common) >= 0.8 * area(a).min(area(b)) {
                    let b = rects.remove(j);
                    let a = &mut rects[i];
                    *a = [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ];
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            return rects;
        }
    }
}

/// Whether graphics state dictionary `gs` makes what is drawn
/// transparent.
fn gs_transparent(t: &Table, gs: &Dict) -> bool {
    let below_one = |k: &[u8]| gs.get(k).and_then(Object::as_f64).is_some_and(|a| a < 1.0);
    let smask = gs
        .get(b"SMask")
        .and_then(|m| t.resolve(m))
        .is_some_and(|m| m.as_name() != Some(b"None"));
    let blend = gs
        .get(b"BM")
        .and_then(|b| t.resolve(b))
        .is_some_and(|b| !matches!(b.as_name(), Some(b"Normal" | b"Compatible")));
    below_one(b"CA") || below_one(b"ca") || smask || blend
}

/// Whether XObject `n` draws anything transparent.
fn xobject_transparent(t: &Table, n: u32, depth: usize) -> bool {
    let Some(d) = t.get(n).and_then(Entry::dict) else {
        return false;
    };
    if depth > 16 {
        return true;
    }
    match d.get(b"Subtype").and_then(Object::as_name) {
        Some(b"Image") => {
            d.get(b"SMask")
                .is_some_and(|m| m.as_name() != Some(b"None"))
                || d.get(b"SMaskInData").and_then(Object::as_i64).unwrap_or(0) > 0
        }
        Some(b"Form") => {
            if d.get(b"Group")
                .and_then(|g| t.dict(g))
                .and_then(|g| g.get(b"S"))
                .and_then(Object::as_name)
                == Some(b"Transparency")
            {
                return true;
            }
            resources_transparent(t, d.get(b"Resources"), depth + 1)
        }
        _ => false,
    }
}

/// Whether resources `res` hold anything transparent (graphics states,
/// XObjects).
fn resources_transparent(t: &Table, res: Option<&Object>, depth: usize) -> bool {
    let Some(r) = res.and_then(|r| t.dict(r)) else {
        return false;
    };
    let gs = r.get(b"ExtGState").and_then(|g| t.dict(g));
    if gs.is_some_and(|g| {
        g.0.iter()
            .any(|(_, v)| t.dict(v).is_some_and(|d| gs_transparent(t, d)))
    }) {
        return true;
    }
    let xo = r.get(b"XObject").and_then(|x| t.dict(x));
    xo.is_some_and(|x| {
        x.0.iter().any(|(_, v)| match v {
            Object::Ref(n, _) => xobject_transparent(t, *n, depth),
            _ => false,
        })
    })
}

/// The graphics state the interpreter follows.
#[derive(Clone)]
struct State {
    ctm: Matrix,
    transparent: bool,
    text_render: f64,
}

/// What [`flatten_page`] did.
pub struct Flattened {
    /// The number of regions drawn as images.
    pub regions: usize,
}

/// Flattens page `number` (1-based; object `page_obj`) of the table, the
/// page being drawn from `file` (the PDF before any change) at `dpi`.
pub fn flatten_page(
    t: &mut Table,
    file: &PdfFile,
    number: u32,
    page_obj: u32,
    page: &Dict,
    cmm: &Cmm,
    dpi: f64,
) -> Result<Flattened, String> {
    let res = page.get(b"Resources").cloned();
    let resd = res
        .as_ref()
        .and_then(|r| t.dict(r))
        .cloned()
        .unwrap_or_default();
    let xobjects: BTreeMap<Vec<u8>, u32> = resd
        .get(b"XObject")
        .and_then(|x| t.dict(x))
        .map(|x| {
            x.0.iter()
                .filter_map(|(k, v)| match v {
                    Object::Ref(n, _) => Some((k.clone(), *n)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let gstates: BTreeMap<Vec<u8>, bool> = resd
        .get(b"ExtGState")
        .and_then(|g| t.dict(g))
        .map(|g| {
            g.0.iter()
                .map(|(k, v)| (k.clone(), t.dict(v).is_some_and(|d| gs_transparent(t, d))))
                .collect()
        })
        .unwrap_or_default();
    let media = page_rect(t, page, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);

    // The page's content, whole.
    let mut data = Vec::new();
    for n in content_refs(t, page) {
        if let Some(Entry::Stream { dict, data: d }) = t.get(n) {
            let d = retex_image::pdf::filter::decode(dict, d)
                .map_err(|_| "a page's content could not be decoded".to_owned())?;
            data.extend_from_slice(&d);
            data.push(b'\n');
        }
    }
    let tokens = content::parse(&data);

    // Interpret it: the transparent operations and where they draw.
    let mut state = State {
        ctm: IDENTITY,
        transparent: false,
        text_render: 0.0,
    };
    let mut stack: Vec<State> = Vec::new();
    let mut path: Option<Rect> = None;
    let mut text_m = IDENTITY;
    let mut line_m = IDENTITY;
    let (mut font_size, mut leading) = (10.0, 0.0);
    let mut regions: Vec<Rect> = Vec::new();
    // Where the regions' images can go: after the last transparent
    // object, at the top level of the content (no `q` open, no text
    // object), with the transformation then.
    let mut in_text = false;
    let mut last_transparent = None;
    let mut splits: Vec<(usize, Matrix)> = Vec::new();
    // What to do with token i: dropped, or replaced.
    let mut edits: BTreeMap<usize, Option<Vec<Token>>> = BTreeMap::new();
    let mut operand_start = 0;
    for (i, tok) in tokens.iter().enumerate() {
        let op = match tok {
            Token::Operand(_) => continue,
            Token::InlineImage { .. } => {
                if state.transparent {
                    regions.push(transform_rect(&state.ctm, &[0.0, 0.0, 1.0, 1.0]));
                    edits.insert(i, None);
                    last_transparent = Some(i);
                }
                operand_start = i + 1;
                continue;
            }
            Token::Op(op) => op.as_slice(),
        };
        let operands = &tokens[operand_start..i];
        let nums = content::numbers(operands).unwrap_or_default();
        let found = regions.len();
        let mut add_point = |x: f64, y: f64, ctm: &Matrix| {
            let (x, y) = apply(ctm, x, y);
            let r = path.get_or_insert([x, y, x, y]);
            r[0] = r[0].min(x);
            r[1] = r[1].min(y);
            r[2] = r[2].max(x);
            r[3] = r[3].max(y);
        };
        match op {
            b"q" => stack.push(state.clone()),
            b"Q" => {
                if let Some(s) = stack.pop() {
                    state = s;
                }
            }
            b"cm" if nums.len() == 6 => {
                let m = [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]];
                state.ctm = concat(&m, &state.ctm);
            }
            b"gs" => {
                if let Some(Token::Operand(Object::Name(n))) = operands.last()
                    && gstates.get(n).copied().unwrap_or(false)
                {
                    state.transparent = true;
                }
            }
            b"m" | b"l" if nums.len() == 2 => add_point(nums[0], nums[1], &state.ctm),
            b"c" if nums.len() == 6 => {
                for p in nums.chunks(2) {
                    add_point(p[0], p[1], &state.ctm);
                }
            }
            b"v" | b"y" if nums.len() == 4 => {
                for p in nums.chunks(2) {
                    add_point(p[0], p[1], &state.ctm);
                }
            }
            b"re" if nums.len() == 4 => {
                add_point(nums[0], nums[1], &state.ctm);
                add_point(nums[0] + nums[2], nums[1] + nums[3], &state.ctm);
            }
            b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" => {
                if state.transparent {
                    if let Some(r) = path {
                        regions.push(r);
                    }
                    edits.insert(i, Some(vec![Token::Op(b"n".to_vec())]));
                }
                path = None;
            }
            b"n" => path = None,
            b"sh" => {
                if state.transparent {
                    regions.push(media);
                    edits.insert(i, None);
                    for k in operand_start..i {
                        edits.insert(k, None);
                    }
                }
            }
            b"Do" => {
                if let Some(Token::Operand(Object::Name(n))) = operands.last()
                    && let Some(&x) = xobjects.get(n)
                    && (state.transparent || xobject_transparent(t, x, 0))
                {
                    for r in xobject_regions(t, x) {
                        regions.push(transform_rect(&state.ctm, &r));
                    }
                    edits.insert(i, None);
                    for k in operand_start..i {
                        edits.insert(k, None);
                    }
                }
            }
            b"BT" => {
                text_m = IDENTITY;
                line_m = IDENTITY;
                in_text = true;
            }
            b"ET" => in_text = false,
            b"Tf" => {
                if let Some(Token::Operand(o)) = operands.last()
                    && let Some(s) = o.as_f64()
                {
                    font_size = s;
                }
            }
            b"TL" if nums.len() == 1 => leading = nums[0],
            b"Tr" if nums.len() == 1 => state.text_render = nums[0],
            b"Tm" if nums.len() == 6 => {
                text_m = [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]];
                line_m = text_m;
            }
            b"Td" | b"TD" if nums.len() == 2 => {
                if op == b"TD" {
                    leading = -nums[1];
                }
                line_m = concat(&[1.0, 0.0, 0.0, 1.0, nums[0], nums[1]], &line_m);
                text_m = line_m;
            }
            b"T*" => {
                line_m = concat(&[1.0, 0.0, 0.0, 1.0, 0.0, -leading], &line_m);
                text_m = line_m;
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if state.transparent {
                    // Where the text is, roughly: its glyph count times
                    // the font size.
                    let glyphs = operands
                        .iter()
                        .map(|o| match o {
                            Token::Operand(Object::String(s)) => s.len() / 2,
                            Token::Operand(Object::Array(a)) => a
                                .iter()
                                .map(|v| match v {
                                    Object::String(s) => s.len() / 2,
                                    _ => 0,
                                })
                                .sum(),
                            _ => 0,
                        })
                        .sum::<usize>()
                        .max(1);
                    let w = glyphs as f64 * font_size;
                    let m = concat(&text_m, &state.ctm);
                    regions.push(transform_rect(
                        &m,
                        &[-font_size, -font_size, w, 1.5 * font_size],
                    ));
                    // Drawn invisibly: the text still moves on.
                    let mut repl = vec![Token::Operand(Object::Int(3)), Token::Op(b"Tr".to_vec())];
                    repl.extend(operands.iter().cloned());
                    repl.push(Token::Op(op.to_vec()));
                    repl.push(Token::Operand(Object::Real(state.text_render)));
                    repl.push(Token::Op(b"Tr".to_vec()));
                    for k in operand_start..i {
                        edits.insert(k, None);
                    }
                    edits.insert(i, Some(repl));
                }
            }
            _ => {}
        }
        if regions.len() != found || edits.contains_key(&i) {
            last_transparent = Some(i);
        }
        if stack.is_empty() && !in_text {
            splits.push((i, state.ctm));
        }
        operand_start = i + 1;
    }
    if regions.is_empty() {
        return Ok(Flattened { regions: 0 });
    }
    // The regions, a little larger, within the page.
    let regions: Vec<Rect> = merge(
        regions
            .into_iter()
            .map(|r| {
                [
                    (r[0] - 0.5).max(media[0]),
                    (r[1] - 0.5).max(media[1]),
                    (r[2] + 0.5).min(media[2]),
                    (r[3] + 0.5).min(media[3]),
                ]
            })
            .filter(|r| r[2] > r[0] && r[3] > r[1])
            .collect(),
    );

    // The page drawn, and the regions cut out of it.
    let (svg_page, _) = retex_svg::convert_page(file, number)
        .ok_or_else(|| format!("page {number} could not be drawn"))?;
    let tree = resvg::usvg::Tree::from_str(&svg_page.svg, &resvg::usvg::Options::default())
        .map_err(|e| format!("page {number}: {e}"))?;
    let scale = dpi / 72.0;
    let (pw, ph) = (
        (svg_page.width * scale).ceil().max(1.0) as u32,
        (svg_page.height * scale).ceil().max(1.0) as u32,
    );
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)
        .ok_or_else(|| format!("page {number} is too large to draw"))?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let size = tree.size();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            (svg_page.width * scale) as f32 / size.width(),
            (svg_page.height * scale) as f32 / size.height(),
        ),
        &mut pixmap.as_mut(),
    );
    let flip = svg_page.flip;
    let mut patches = Vec::new();
    for (k, r) in regions.iter().enumerate() {
        // The region's pixels (page space → SVG space → pixels).
        let a = apply(&flip, r[0], r[1]);
        let b = apply(&flip, r[2], r[3]);
        let px0 = (a.0.min(b.0) * scale).floor().max(0.0) as u32;
        let py0 = (a.1.min(b.1) * scale).floor().max(0.0) as u32;
        let px1 = ((a.0.max(b.0) * scale).ceil() as u32).min(pw);
        let py1 = ((a.1.max(b.1) * scale).ceil() as u32).min(ph);
        if px1 <= px0 || py1 <= py0 {
            continue;
        }
        let (w, h) = (px1 - px0, py1 - py0);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let data = pixmap.data();
        for y in py0..py1 {
            let row = (y * pw) as usize * 4;
            for x in px0..px1 {
                let p = row + x as usize * 4;
                rgb.extend_from_slice(&data[p..p + 3]);
            }
        }
        let cmyk = cmm.pixels(&rgb);
        let mut d = Dict::default();
        set(&mut d, b"Type", name(b"XObject"));
        set(&mut d, b"Subtype", name(b"Image"));
        set(&mut d, b"Width", Object::Int(i64::from(w)));
        set(&mut d, b"Height", Object::Int(i64::from(h)));
        set(&mut d, b"ColorSpace", name(b"DeviceCMYK"));
        set(&mut d, b"BitsPerComponent", Object::Int(8));
        let img = image_stream(t, d, &cmyk, w, h);
        // Where the pixels are, back in page space (whole pixels).
        let inv = invert(&flip);
        let p0 = apply(&inv, f64::from(px0) / scale, f64::from(py1) / scale);
        let p1 = apply(&inv, f64::from(px1) / scale, f64::from(py0) / scale);
        patches.push((format!("RtxFlat{k}"), img, [p0.0, p0.1, p1.0, p1.1]));
    }

    // The page's content without the transparent objects, the regions
    // drawn over it.
    let mut kept = Vec::with_capacity(tokens.len());
    // How many tokens each edited token became.
    let mut edit_len = BTreeMap::new();
    for (i, tok) in tokens.into_iter().enumerate() {
        match edits.remove(&i) {
            None => kept.push(tok),
            Some(None) => {
                edit_len.insert(i, 0);
            }
            Some(Some(repl)) => {
                edit_len.insert(i, repl.len());
                kept.extend(repl);
            }
        }
    }
    // Text and drawings after the last transparent object are above it:
    // they stay as they are, over the images.
    let split = last_transparent
        .and_then(|l| splits.iter().find(|(i, _)| *i > l))
        .copied();
    let mut images = Vec::new();
    for (n, _, r) in &patches {
        images.extend_from_slice(b"q ");
        if let Some((_, ctm)) = split {
            for v in invert(&ctm) {
                crate::table::write_real(v, &mut images);
                images.push(b' ');
            }
            images.extend_from_slice(b"cm ");
        }
        for v in [r[2] - r[0], 0.0, 0.0, r[3] - r[1], r[0], r[1]] {
            crate::table::write_real(v, &mut images);
            images.push(b' ');
        }
        images.extend_from_slice(format!("cm /{n} Do Q\n").as_bytes());
    }
    let mut out = Vec::new();
    match split {
        Some((at, _)) => {
            // `kept` lost the dropped tokens: find `at` again by counting.
            let before: usize = (0..=at)
                .map(|i| edit_len.get(&i).copied().unwrap_or(1))
                .sum();
            out.extend_from_slice(&content::write(&kept[..before]));
            out.extend_from_slice(&images);
            out.extend_from_slice(&content::write(&kept[before..]));
        }
        None => {
            out.extend_from_slice(b"q\n");
            out.extend_from_slice(&content::write(&kept));
            out.extend_from_slice(b"Q\n");
            out.extend_from_slice(&images);
        }
    }
    let contents = t.add_stream(Dict::default(), &out);

    // The page's own resources, with the regions' images.
    let mut new_res = resd;
    let mut xo = new_res
        .get(b"XObject")
        .and_then(|x| t.dict(x))
        .cloned()
        .unwrap_or_default();
    for (n, img, _) in &patches {
        set(&mut xo, n.as_bytes(), Object::Ref(*img, 0));
    }
    set(&mut new_res, b"XObject", Object::Dict(xo));
    let regions = patches.len();
    if let Some(d) = t.get_mut(page_obj).and_then(Entry::dict_mut) {
        set(d, b"Contents", Object::Ref(contents, 0));
        set(d, b"Resources", Object::Dict(new_res));
        remove(d, b"Group");
    }
    Ok(Flattened { regions })
}

/// The inverse of affine transformation `m`.
fn invert(m: &Matrix) -> Matrix {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return IDENTITY;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)]
}

/// The regions XObject `n` draws in, in its user space: for an image
/// with a soft mask, bands of rows each as wide as their opaque pixels
/// (a silhouette's outline); otherwise its box.
fn xobject_regions(t: &Table, n: u32) -> Vec<Rect> {
    let mask = t
        .get(n)
        .and_then(Entry::dict)
        .filter(|d| d.get(b"Subtype").and_then(Object::as_name) == Some(b"Image"))
        .and_then(|d| match d.get(b"SMask") {
            Some(Object::Ref(m, _)) => Some(*m),
            _ => None,
        });
    let Some(Entry::Stream { dict, data }) = mask.and_then(|m| t.get(m)) else {
        return vec![xobject_box(t, n)];
    };
    let dim = |k: &[u8]| dict.get(k).and_then(Object::as_i64).unwrap_or(0).max(0) as usize;
    let (w, h) = (dim(b"Width"), dim(b"Height"));
    let bpc = dict
        .get(b"BitsPerComponent")
        .and_then(Object::as_i64)
        .unwrap_or(8);
    let Ok(alpha) = retex_image::pdf::filter::decode(dict, data) else {
        return vec![xobject_box(t, n)];
    };
    if bpc != 8 || w == 0 || h == 0 || alpha.len() < w * h {
        return vec![xobject_box(t, n)];
    }
    let bands = h.min(96);
    let mut out = Vec::new();
    for b in 0..bands {
        let (r0, r1) = (b * h / bands, (b + 1) * h / bands);
        let (mut x0, mut x1) = (w, 0);
        for r in r0..r1 {
            let row = &alpha[r * w..(r + 1) * w];
            if let Some(first) = row.iter().position(|&a| a > 2) {
                let last = row.iter().rposition(|&a| a > 2).unwrap_or(first);
                x0 = x0.min(first);
                x1 = x1.max(last + 1);
            }
        }
        if x1 > x0 {
            // Image space: the unit square, its first row at the top.
            out.push([
                x0 as f64 / w as f64,
                1.0 - r1 as f64 / h as f64,
                x1 as f64 / w as f64,
                1.0 - r0 as f64 / h as f64,
            ]);
        }
    }
    out
}

/// A CMYK image of `w` × `h` pixels, as JPEG (DCTDecode), finely
/// compressed: what is flattened is mostly photographs.
///
/// The JPEG has an Adobe marker, and CMYK in such a JPEG is stored
/// inverted (Photoshop's convention, which PDF readers follow).
fn image_stream(t: &mut Table, mut d: Dict, cmyk: &[u8], w: u32, h: u32) -> u32 {
    let inverted: Vec<u8> = cmyk.iter().map(|v| 255 - v).collect();
    let mut jpeg = Vec::new();
    let encoded = u16::try_from(w)
        .ok()
        .zip(u16::try_from(h).ok())
        .is_some_and(|(w, h)| {
            jpeg_encoder::Encoder::new(&mut jpeg, 92)
                .encode(&inverted, w, h, jpeg_encoder::ColorType::Cmyk)
                .is_ok()
        });
    if !encoded {
        return t.add_stream(d, cmyk);
    }
    set(&mut d, b"Filter", name(b"DCTDecode"));
    t.add(Entry::Stream {
        dict: d,
        data: jpeg,
    })
}

/// The box an XObject draws in, in its user space: the unit square for
/// an image, the form's `BBox` through its `Matrix`.
fn xobject_box(t: &Table, n: u32) -> Rect {
    let Some(d) = t.get(n).and_then(Entry::dict) else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    if d.get(b"Subtype").and_then(Object::as_name) == Some(b"Image") {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let nums = |k: &[u8]| -> Option<Vec<f64>> {
        match d.get(k).and_then(|v| t.resolve(v))? {
            Object::Array(a) => a.iter().map(Object::as_f64).collect(),
            _ => None,
        }
    };
    let bbox = nums(b"BBox")
        .filter(|b| b.len() == 4)
        .map(|b| {
            [
                b[0].min(b[2]),
                b[1].min(b[3]),
                b[0].max(b[2]),
                b[1].max(b[3]),
            ]
        })
        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
    match nums(b"Matrix").filter(|m| m.len() == 6) {
        Some(m) => transform_rect(&[m[0], m[1], m[2], m[3], m[4], m[5]], &bbox),
        None => bbox,
    }
}

/// Page box `key` of `page`, normalized.
fn page_rect(t: &Table, page: &Dict, key: &[u8]) -> Option<Rect> {
    let a = match t.resolve(page.get(key)?)? {
        Object::Array(a) if a.len() == 4 => {
            a.iter().map(Object::as_f64).collect::<Option<Vec<_>>>()?
        }
        _ => return None,
    };
    Some([
        a[0].min(a[2]),
        a[1].min(a[3]),
        a[0].max(a[2]),
        a[1].max(a[3]),
    ])
}

/// The content streams of `page`, in order.
fn content_refs(t: &Table, page: &Dict) -> Vec<u32> {
    match page.get(b"Contents") {
        Some(Object::Ref(n, _)) => match t.get(*n) {
            Some(Entry::Plain(Object::Array(a))) => a
                .iter()
                .filter_map(|c| match c {
                    Object::Ref(m, _) => Some(*m),
                    _ => None,
                })
                .collect(),
            _ => vec![*n],
        },
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|c| match c {
                Object::Ref(m, _) => Some(*m),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// What remains of transparency once the pages are flattened, taken
/// out: soft masks and alphas of graphics states, transparency groups,
/// images' soft masks (in objects and in the dictionaries inside them).
pub fn neutralize(t: &mut Table) {
    fn dict(d: &mut Dict) {
        let image = d.get(b"Subtype").and_then(Object::as_name) == Some(b"Image");
        if image {
            remove(d, b"SMask");
            remove(d, b"SMaskInData");
        } else if d.get(b"SMask").is_some() {
            set(d, b"SMask", name(b"None"));
        }
        for k in [&b"CA"[..], b"ca"] {
            if d.get(k).is_some() {
                set(d, k, Object::Int(1));
            }
        }
        if d.get(b"BM").is_some() {
            set(d, b"BM", name(b"Normal"));
        }
        remove(d, b"Group");
        for (_, v) in &mut d.0 {
            walk(v);
        }
    }
    fn walk(o: &mut Object) {
        match o {
            Object::Dict(d) => dict(d),
            Object::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    for e in t.objects.iter_mut().flatten() {
        match e {
            Entry::Plain(o) => walk(o),
            Entry::Stream { dict: d, .. } => dict(d),
        }
    }
}
