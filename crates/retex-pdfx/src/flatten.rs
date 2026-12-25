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

use retex_pdf_reader::{Dict, Object, PdfFile};

use crate::boxes::Rect;
use crate::cmyk::Cmm;
use crate::content::{self, Token};
use crate::fonts::{Fonts, shown};
use crate::state::{self, Interpreter, State, Text};
use crate::table::{Entry, Table, name, remove, set};
use retex_pdf_reader::matrix::{IDENTITY, Matrix, apply, concat, invert, transform};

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
    let media = page_rect(t, page, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);

    // The page's content, whole.
    let mut data = Vec::new();
    for n in t.content_refs(page) {
        if let Some(Entry::Stream { dict, data: d }) = t.get(n) {
            let d = retex_pdf_reader::filter::decode(dict, d)
                .map_err(|_| "a page's content could not be decoded".to_owned())?;
            data.extend_from_slice(&d);
            data.push(b'\n');
        }
    }
    let tokens = content::parse(&data);

    let Found {
        regions,
        mut edits,
        last,
        splits,
    } = find(t, &resd, media, &tokens);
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
    let drawn = crate::render::Drawn::page(file, number)?;
    let scale = dpi / 72.0;
    // The page at the resolution asked: 2^28 pixels at most (an A0 page
    // at 400 dpi has 2.5 * 10^8; the drawing takes several times that
    // much memory with transparency groups).
    let pixels = (drawn.width * scale).ceil() * (drawn.height * scale).ceil();
    if pixels.is_nan() || pixels > (1u64 << 28) as f64 {
        return Err(format!(
            "page {number} is too large to flatten at {dpi} dpi"
        ));
    }
    let pixmap = drawn
        .render([0.0, 0.0, drawn.width, drawn.height], scale)
        .ok_or_else(|| format!("page {number} cannot be drawn"))?;
    let (pw, ph) = (pixmap.width(), pixmap.height());
    let flip = drawn.flip;
    let mut patches = Vec::new();
    for (k, r) in regions.iter().enumerate() {
        // The region's pixels (page space → SVG space → pixels).
        let a = apply(flip, r[0], r[1]);
        let b = apply(flip, r[2], r[3]);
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
        let inv = invert(flip).unwrap_or(IDENTITY);
        let p0 = apply(inv, f64::from(px0) / scale, f64::from(py1) / scale);
        let p1 = apply(inv, f64::from(px1) / scale, f64::from(py0) / scale);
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
    let split = last
        .and_then(|l| splits.iter().find(|(i, _)| *i > l))
        .copied();
    let mut images = Vec::new();
    for (n, _, r) in &patches {
        images.extend_from_slice(b"q ");
        if let Some((_, ctm)) = split {
            for v in invert(ctm).unwrap_or(IDENTITY) {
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

/// The transparent objects of a page's content.
struct Found {
    /// Where they draw.
    regions: Vec<Rect>,
    /// What to do with token i: dropped, or replaced.
    edits: BTreeMap<usize, Option<Vec<Token>>>,
    /// The token of the last one.
    last: Option<usize>,
    /// The operators after which the regions' images can go, at the top
    /// level of the content (no `q` open, no text object), and the
    /// transformation then.
    splits: Vec<(usize, Matrix)>,
}

/// Finds the transparent objects of a page's content `tokens`, drawn with
/// resources `res` on a page of MediaBox `media`.
fn find(t: &Table, res: &Dict, media: Rect, tokens: &[Token]) -> Found {
    let res = Some(res);
    // Whether what is drawn is transparent, besides the common state.
    let mut it = Interpreter::new(State::new(false));
    let mut fonts = Fonts::new(t);
    let mut in_text = false;
    let mut found = Found {
        regions: Vec::new(),
        edits: BTreeMap::new(),
        last: None,
        splits: Vec::new(),
    };
    let mut operand_start = 0;
    for (i, tok) in tokens.iter().enumerate() {
        let op = match tok {
            Token::Operand(_) => continue,
            Token::InlineImage { .. } => {
                if it.gs.own {
                    let r = transform(it.gs.ctm, [0.0, 0.0, 1.0, 1.0]);
                    found.regions.push(r);
                    found.edits.insert(i, None);
                    found.last = Some(i);
                }
                operand_start = i + 1;
                continue;
            }
            Token::Op(op) => op.as_slice(),
        };
        let operands = &tokens[operand_start..i];
        // The operator and its operands left out.
        let left_out = (operand_start..=i).map(|k| (k, None));
        operand_start = i + 1;
        let nums = content::numbers(operands).unwrap_or_default();
        it.step(t, res, op, operands, &nums);
        let before = found.regions.len();
        match op {
            b"gs" => {
                if state::ext_gstate(t, res, operands).is_some_and(|d| gs_transparent(t, d)) {
                    it.gs.own = true;
                }
            }
            b"sh" if it.gs.own => {
                found.regions.push(media);
                found.edits.extend(left_out);
            }
            b"Do" => {
                if let Some(x) = state::xobject(t, res, operands)
                    && (it.gs.own || xobject_transparent(t, x, 0))
                {
                    let ctm = it.gs.ctm;
                    let regions = xobject_regions(t, x);
                    found
                        .regions
                        .extend(regions.into_iter().map(|r| transform(ctm, r)));
                    found.edits.extend(left_out);
                }
            }
            b"BT" => in_text = true,
            b"ET" => in_text = false,
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                let start = it.tm;
                let ends = text_ends(&mut fonts, &it.gs.text, &mut it.tm, operands);
                if it.gs.own {
                    found
                        .regions
                        .push(text_region(&mut fonts, &it.gs, start, ends));
                    // Drawn invisibly: the text still moves on.
                    let render = |mode| [Token::Operand(mode), Token::Op(b"Tr".to_vec())];
                    let mut invisible = render(Object::Int(3)).to_vec();
                    invisible.extend(operands.iter().cloned());
                    invisible.push(Token::Op(op.to_vec()));
                    invisible.extend(render(Object::Int(it.gs.text.render)));
                    found.edits.extend(left_out);
                    found.edits.insert(i, Some(invisible));
                }
            }
            _ => {
                if let Some(paints) = state::painting(op) {
                    let path = it.take_path();
                    if it.gs.own && (paints.fills || paints.strokes) {
                        found.regions.extend(path.bbox);
                        found.edits.insert(i, Some(vec![Token::Op(b"n".to_vec())]));
                    }
                }
            }
        }
        if found.regions.len() != before || found.edits.contains_key(&i) {
            found.last = Some(i);
        }
        if it.top_level() && !in_text {
            found.splits.push((i, it.gs.ctm));
        }
    }
    found
}

/// Moves `tm` past the text that `operands` show. Returns how far left and
/// right of the start it goes, in text space (kerns go back too).
fn text_ends(fonts: &mut Fonts, text: &Text, tm: &mut Matrix, operands: &[Token]) -> (f64, f64) {
    let Some(f) = text.font else {
        return (0.0, 0.0);
    };
    let start = invert(*tm).unwrap_or(IDENTITY);
    let (mut left, mut right) = (0.0f64, 0.0f64);
    for p in shown(operands) {
        fonts.advance(text, f, tm, p);
        let x = apply(start, tm[4], tm[5]).0;
        left = left.min(x);
        right = right.max(x);
    }
    (left, right)
}

/// The region of text shown from text matrix `start` that goes from `left`
/// to `right`: with an em around it, for glyphs larger than their widths.
fn text_region(
    fonts: &mut Fonts,
    gs: &State<bool>,
    start: Matrix,
    (left, right): (f64, f64),
) -> Rect {
    let text = &gs.text;
    let scale = text.font.map_or(1.0, |f| fonts.get(f).size_scale);
    let em = text.size.abs() * scale.max(1.0);
    transform(
        concat(start, gs.ctm),
        [left - em, text.rise - em, right + em, text.rise + 1.5 * em],
    )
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
    let Ok(alpha) = retex_pdf_reader::filter::decode(dict, data) else {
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
    let Some(jpeg) = crate::cmyk::cmyk_jpeg(cmyk, w, h) else {
        return t.add_stream(d, cmyk);
    };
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
    match state::form_matrix(t, d) {
        Some(m) => transform(m, bbox),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The regions of the transparent text of `content`, in font F1 at
    /// object 1, whose characters (from code 65) are 1000 and 200 wide.
    fn regions(content: &str) -> Vec<[i64; 4]> {
        let mut font = Dict::default();
        set(&mut font, b"Type", name(b"Font"));
        set(&mut font, b"Subtype", name(b"Type1"));
        set(&mut font, b"FirstChar", Object::Int(65));
        let widths = vec![Object::Int(1000), Object::Int(200)];
        set(&mut font, b"Widths", Object::Array(widths));
        let mut fonts = Dict::default();
        set(&mut fonts, b"F1", Object::Ref(1, 0));
        let mut half = Dict::default();
        set(&mut half, b"ca", Object::Real(0.5));
        let mut states = Dict::default();
        set(&mut states, b"Half", Object::Dict(half));
        let mut res = Dict::default();
        set(&mut res, b"Font", Object::Dict(fonts));
        set(&mut res, b"ExtGState", Object::Dict(states));
        let t = Table {
            objects: vec![None, Some(Entry::Plain(Object::Dict(font)))],
            root: 1,
            info: None,
            id: None,
        };
        let tokens = content::parse(format!("/Half gs {content}").as_bytes());
        find(&t, &res, [0.0, 0.0, 600.0, 800.0], &tokens)
            .regions
            .iter()
            .map(|r| r.map(|v| v.round() as i64))
            .collect()
    }

    #[test]
    fn transparent_text_on_the_next_line_and_after_a_restored_state() {
        // `'` shows its text a line further down.
        let r = regions("BT /F1 10 Tf 12 TL 100 700 Td (A) Tj (A) ' ET");
        assert_eq!((r[0][1], r[0][3]), (690, 715));
        assert_eq!((r[1][1], r[1][3]), (678, 703));
        // `Q` brings the font size back.
        let r = regions("/F1 40 Tf q /F1 10 Tf Q BT 100 700 Td (A) Tj ET");
        assert_eq!((r[0][1], r[0][3]), (660, 760));
    }

    #[test]
    fn transparent_text_as_wide_as_its_font_says() {
        // Ten characters of 1 em, with an em on each side.
        let r = regions("BT /F1 10 Tf 100 700 Td (AAAAAAAAAA) Tj ET");
        assert_eq!(r, [[90, 690, 210, 715]]);
        // The second string starts where the first one and the kern end.
        let r = regions("BT /F1 10 Tf 100 700 Td [(AB) -2000] TJ (A) Tj ET");
        assert_eq!(r, [[90, 690, 142, 715], [122, 690, 152, 715]]);
        // A kern that goes back.
        let r = regions("BT /F1 10 Tf 100 700 Td [3000 (A)] TJ ET");
        assert_eq!(r, [[60, 690, 110, 715]]);
        // The spacing, the horizontal scale and the rise.
        let r = regions("BT /F1 10 Tf 5 Tc 200 Tz 20 Ts 100 700 Td (AA) Tj ET");
        assert_eq!(r, [[90, 710, 170, 735]]);
    }

    #[test]
    fn the_spacing_set_with_the_text() {
        let r = regions("BT /F1 10 Tf 12 TL 100 712 Td 0 5 (AA) \" ET");
        assert_eq!(r, [[90, 690, 140, 715]]);
    }
}
