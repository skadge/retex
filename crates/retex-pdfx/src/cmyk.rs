//! Colour converted to CMYK through the output intent, for PDF/X-1a:
//! device RGB (taken as sRGB) and ICC-based colour become DeviceCMYK,
//! in content streams, colour spaces, images and shadings. Device gray
//! stays (it prints with black ink).
//!
//! Neutral RGB (the three components equal: black and gray text, rules)
//! becomes black ink alone, as printers want small text, rather than a
//! mix of the four inks that would blur if the plates moved.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use moxcms::{ColorProfile, Layout, RenderingIntent, TransformExecutor, TransformOptions};
use retex_image::pdf::{Dict, Object};

use crate::content::{self, Token};
use crate::table::{Entry, Table, name, remove, set};

/// The colour conversion: sRGB to the output intent's CMYK.
pub struct Cmm {
    f32: Arc<dyn TransformExecutor<f32> + Send + Sync>,
    u8: Arc<dyn TransformExecutor<u8> + Send + Sync>,
}

impl Cmm {
    /// The conversion from `rgb` (an RGB ICC profile) to `cmyk` (a CMYK
    /// one), relative colorimetric.
    pub fn new(rgb: &[u8], cmyk: &[u8]) -> Result<Cmm, String> {
        let src = ColorProfile::new_from_slice(rgb).map_err(|e| format!("RGB profile: {e:?}"))?;
        let dst = ColorProfile::new_from_slice(cmyk).map_err(|e| format!("CMYK profile: {e:?}"))?;
        let opts = TransformOptions {
            rendering_intent: RenderingIntent::RelativeColorimetric,
            ..Default::default()
        };
        let f32 = src
            .create_transform_f32(Layout::Rgb, &dst, Layout::Rgba, opts)
            .map_err(|e| format!("{e:?}"))?;
        let u8 = src
            .create_transform_8bit(Layout::Rgb, &dst, Layout::Rgba, opts)
            .map_err(|e| format!("{e:?}"))?;
        Ok(Cmm { f32, u8 })
    }

    /// The CMYK of RGB colour `c` (components 0 to 1).
    pub fn color(&self, c: [f64; 3]) -> [f64; 4] {
        if (c[0] - c[1]).abs() < 1e-4 && (c[1] - c[2]).abs() < 1e-4 {
            return [0.0, 0.0, 0.0, (1.0 - c[0]).clamp(0.0, 1.0)];
        }
        let src = c.map(|v| v.clamp(0.0, 1.0) as f32);
        let mut dst = [0f32; 4];
        if self.f32.transform(&src, &mut dst).is_err() {
            return [0.0, 0.0, 0.0, 1.0];
        }
        // Rounded to a thousandth: 0.1% of ink is below what prints.
        dst.map(|v| (f64::from(v).clamp(0.0, 1.0) * 1000.0).round() / 1000.0)
    }

    /// RGB pixels (3 bytes each) as CMYK pixels (4 bytes each).
    pub fn pixels(&self, rgb: &[u8]) -> Vec<u8> {
        let n = rgb.len() / 3;
        let mut out = vec![0u8; n * 4];
        // In rows of pixels, to keep the buffers small.
        for (s, d) in rgb[..n * 3].chunks(3 * 4096).zip(out.chunks_mut(4 * 4096)) {
            let _ = self.u8.transform(s, d);
        }
        out
    }
}

/// What colour is converted to: the output intent's CMYK, or gray (in
/// soft masks, whose luminosity is what counts).
#[derive(Clone, Copy)]
pub struct To<'a> {
    /// The conversion to CMYK; `None` for gray.
    cmm: Option<&'a Cmm>,
    /// Whether transparency groups stay (PDF/X-4), blended in the
    /// target's space, or go with flattening (PDF/X-1a).
    keep_groups: bool,
}

impl To<'_> {
    /// The colour of RGB `c` in the target space.
    fn color(self, c: [f64; 3]) -> Vec<f64> {
        match self.cmm {
            Some(m) => m.color(c).to_vec(),
            None => vec![luminance(c)],
        }
    }

    /// RGB pixels (3 bytes each) in the target space.
    fn pixels(self, rgb: &[u8]) -> Vec<u8> {
        match self.cmm {
            Some(m) => m.pixels(rgb),
            None => rgb
                .chunks_exact(3)
                .map(|p| {
                    let c = [p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0);
                    (luminance(c) * 255.0).round() as u8
                })
                .collect(),
        }
    }

    /// The device space of the target.
    fn space(self) -> &'static [u8] {
        if self.cmm.is_some() {
            b"DeviceCMYK"
        } else {
            b"DeviceGray"
        }
    }

    /// The operator that sets a colour of the target space, for filling
    /// (`k`, `g`) or stroking (`K`, `G`).
    fn op(self, fill: bool) -> &'static [u8] {
        match (self.cmm.is_some(), fill) {
            (true, true) => b"k",
            (true, false) => b"K",
            (false, true) => b"g",
            (false, false) => b"G",
        }
    }
}

/// The gray of RGB `c` that a luminosity soft mask sees, rounded to a
/// thousandth.
fn luminance(c: [f64; 3]) -> f64 {
    let y = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    (y.clamp(0.0, 1.0) * 1000.0).round() / 1000.0
}

/// How the colour of a file is converted.
#[derive(Clone, Copy, Debug)]
pub struct Conversion {
    /// Whether images are converted too (PDF/X-1a); otherwise they keep
    /// their RGB, tagged as sRGB (the Ghent Workgroup's PDF/X-4).
    pub images: bool,
    /// Whether gray (and the default black) is drawn in CMYK black ink
    /// rather than in DeviceGray, as the Ghent Workgroup wants.
    pub gray_to_black: bool,
    /// Whether transparency groups stay (PDF/X-4).
    pub keep_groups: bool,
}

/// What a colour space is, for the conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Three RGB components: converted.
    Rgb,
    /// One gray component (device or ICC-based): written as DeviceGray.
    Gray,
    /// CMYK (device or ICC-based): written as DeviceCMYK.
    Cmyk,
    /// An uncoloured pattern over RGB: its colour components converted.
    PatternRgb,
    /// Gray drawn as black ink (in content only).
    GrayAsBlack,
    /// Patterns, Separation, DeviceN, Lab, Indexed: left as they are
    /// (Indexed and Separation spaces are converted where they are
    /// defined).
    Other,
}

/// The kind of colour space `cs` (a name or an array, maybe indirect).
fn kind(t: &Table, cs: &Object) -> Kind {
    let Some(cs) = t.resolve(cs) else {
        // A stream: not a colour space.
        return Kind::Other;
    };
    match cs {
        Object::Name(n) => match n.as_slice() {
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Kind::Rgb,
            b"DeviceGray" | b"G" | b"CalGray" => Kind::Gray,
            b"DeviceCMYK" | b"CMYK" => Kind::Cmyk,
            _ => Kind::Other,
        },
        Object::Array(a) => match a.first().and_then(Object::as_name) {
            Some(b"CalRGB") => Kind::Rgb,
            Some(b"CalGray") => Kind::Gray,
            Some(b"Pattern") if a.get(1).is_some_and(|b| kind(t, b) == Kind::Rgb) => {
                Kind::PatternRgb
            }
            Some(b"ICCBased") => {
                let n = a
                    .get(1)
                    .and_then(|p| t.dict(p))
                    .and_then(|d| d.get(b"N"))
                    .and_then(Object::as_i64);
                match n {
                    Some(3) => Kind::Rgb,
                    Some(1) => Kind::Gray,
                    Some(4) => Kind::Cmyk,
                    _ => Kind::Other,
                }
            }
            _ => Kind::Other,
        },
        _ => Kind::Other,
    }
}

/// The device space written for a space of kind `k`.
fn device(k: Kind, to: To<'_>) -> Option<&'static [u8]> {
    match k {
        Kind::Rgb => Some(to.space()),
        Kind::Gray => Some(b"DeviceGray"),
        Kind::Cmyk | Kind::GrayAsBlack => Some(b"DeviceCMYK"),
        Kind::Other | Kind::PatternRgb => None,
    }
}

/// Converts the colour of the whole file to CMYK through `cmm`, as
/// `conv` says; soft masks to gray. Returns what could not be converted.
pub fn convert(t: &mut Table, cmm: &Cmm, conv: Conversion) -> Vec<String> {
    let mut problems = BTreeSet::new();
    let cmyk = To {
        cmm: Some(cmm),
        keep_groups: conv.keep_groups,
    };
    let gray = To {
        cmm: None,
        keep_groups: conv.keep_groups,
    };
    let masks = mask_objects(t);
    let streams = content_streams(t);
    if conv.gray_to_black {
        default_black(t);
    }
    for (n, resources) in streams {
        let in_mask = masks.contains(&n);
        let to = if in_mask { gray } else { cmyk };
        let spaces = named_spaces(t, resources.as_ref());
        let Some(Entry::Stream { dict, data }) = t.get(n) else {
            continue;
        };
        let Ok(decoded) = retex_image::pdf::filter::decode(dict, data) else {
            problems.insert("a content stream could not be decoded".to_owned());
            continue;
        };
        let tokens = content::parse(&decoded);
        let black = conv.gray_to_black && !in_mask;
        let (tokens, changed) = convert_content(tokens, &spaces, to, black, &mut problems);
        if changed {
            replace_stream(t, n, &content::write(&tokens));
        }
    }
    convert_objects(t, cmyk, gray, &masks, conv.images, &mut problems);
    problems.into_iter().collect()
}

/// Every page drawn from CMYK black: the colour a page starts with is
/// DeviceGray black, which the Ghent Workgroup flags for text.
fn default_black(t: &mut Table) {
    let start = t.add_stream(Dict::default(), b"0 0 0 1 k 0 0 0 1 K\n");
    for (n, page) in t.pages() {
        let mut contents = vec![Object::Ref(start, 0)];
        match page.get(b"Contents") {
            Some(Object::Ref(c, _)) => match t.get(*c) {
                Some(Entry::Plain(Object::Array(a))) => contents.extend(a.iter().cloned()),
                _ => contents.push(Object::Ref(*c, 0)),
            },
            Some(Object::Array(a)) => contents.extend(a.iter().cloned()),
            _ => continue,
        }
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            set(d, b"Contents", Object::Array(contents));
        }
    }
}

/// The objects that draw soft masks: the forms of `SMask` dictionaries
/// (`/G`), and the forms, shadings, patterns and functions their
/// resources name.
fn mask_objects(t: &Table) -> BTreeSet<u32> {
    let mut todo = Vec::new();
    for e in t.objects.iter().flatten() {
        let mut find = |d: &Dict| {
            if matches!(
                d.get(b"S").and_then(Object::as_name),
                Some(b"Luminosity" | b"Alpha")
            ) && let Some(Object::Ref(g, _)) = d.get(b"G")
            {
                todo.push(*g);
            }
        };
        fn walk(o: &Object, f: &mut dyn FnMut(&Dict)) {
            match o {
                Object::Dict(d) => {
                    f(d);
                    d.0.iter().for_each(|(_, v)| walk(v, f));
                }
                Object::Array(a) => a.iter().for_each(|v| walk(v, f)),
                _ => {}
            }
        }
        match e {
            Entry::Plain(o) => walk(o, &mut find),
            Entry::Stream { dict, .. } => walk(&Object::Dict(dict.clone()), &mut find),
        }
    }
    let mut out = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if !out.insert(n) {
            continue;
        }
        let Some(d) = t.get(n).and_then(Entry::dict) else {
            continue;
        };
        // A shading's or a pattern's function, a pattern's shading.
        for k in [&b"Function"[..], b"Shading"] {
            match d.get(k) {
                Some(Object::Ref(m, _)) => todo.push(*m),
                Some(Object::Array(a)) => {
                    todo.extend(a.iter().filter_map(|v| match v {
                        Object::Ref(m, _) => Some(*m),
                        _ => None,
                    }));
                }
                _ => {}
            }
        }
        let Some(res) = d.get(b"Resources").and_then(|r| t.dict(r)) else {
            continue;
        };
        for k in [&b"XObject"[..], b"Shading", b"Pattern"] {
            if let Some(x) = res.get(k).and_then(|x| t.dict(x)) {
                for (_, v) in &x.0 {
                    if let Object::Ref(m, _) = v {
                        // Forms only, not images.
                        let image = t.get(*m).and_then(Entry::dict).is_some_and(|d| {
                            d.get(b"Subtype").and_then(Object::as_name) == Some(b"Image")
                        });
                        if !image {
                            todo.push(*m);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Replaces the data of stream `n` by `data`, compressed.
pub fn replace_stream(t: &mut Table, n: u32, data: &[u8]) {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = z.write_all(data);
    let z = z.finish().unwrap_or_default();
    if let Some(Entry::Stream { dict, data }) = t.get_mut(n) {
        remove(dict, b"DecodeParms");
        set(dict, b"Filter", name(b"FlateDecode"));
        *data = z;
    }
}

/// Every content stream with the resources it is drawn with: pages,
/// forms, tiling patterns, the glyphs of Type 3 fonts, annotations'
/// appearances (which have their own resources).
pub fn content_streams(t: &Table) -> BTreeMap<u32, Option<Object>> {
    let mut out = BTreeMap::new();
    for (_, page) in t.pages() {
        let res = page.get(b"Resources").cloned();
        match page.get(b"Contents") {
            Some(Object::Ref(n, _)) => match t.get(*n) {
                Some(Entry::Plain(Object::Array(a))) => {
                    for c in a {
                        if let Object::Ref(m, _) = c {
                            out.insert(*m, res.clone());
                        }
                    }
                }
                _ => {
                    out.insert(*n, res.clone());
                }
            },
            Some(Object::Array(a)) => {
                for c in a {
                    if let Object::Ref(m, _) = c {
                        out.insert(*m, res.clone());
                    }
                }
            }
            _ => {}
        }
    }
    for (n, e) in t.objects.iter().enumerate() {
        let Some(e) = e else { continue };
        let Some(d) = e.dict() else { continue };
        let is_form = d.get(b"Subtype").and_then(Object::as_name) == Some(b"Form");
        let is_tiling = d.get(b"PatternType").and_then(Object::as_i64) == Some(1);
        if matches!(e, Entry::Stream { .. }) && (is_form || is_tiling) {
            out.insert(n as u32, d.get(b"Resources").cloned());
        }
        if d.get(b"Subtype").and_then(Object::as_name) == Some(b"Type3")
            && let Some(procs) = d.get(b"CharProcs").and_then(|p| t.dict(p))
        {
            for (_, p) in &procs.0 {
                if let Object::Ref(m, _) = p {
                    out.insert(*m, d.get(b"Resources").cloned());
                }
            }
        }
    }
    out
}

/// The kinds of the colour spaces named in resources `res`.
fn named_spaces(t: &Table, res: Option<&Object>) -> BTreeMap<Vec<u8>, Kind> {
    let mut out = BTreeMap::new();
    let Some(cs) = res
        .and_then(|r| t.dict(r))
        .and_then(|r| r.get(b"ColorSpace"))
        .and_then(|c| t.dict(c))
    else {
        return out;
    };
    for (k, v) in &cs.0 {
        out.insert(k.clone(), kind(t, v));
    }
    out
}

/// The colour operators of `tokens` in CMYK. Returns the tokens and
/// whether any changed.
fn convert_content(
    tokens: Vec<Token>,
    spaces: &BTreeMap<Vec<u8>, Kind>,
    to: To<'_>,
    black: bool,
    problems: &mut BTreeSet<String>,
) -> (Vec<Token>, bool) {
    let space_kind = |o: &Object| match o.as_name() {
        Some(b"DeviceRGB") => Kind::Rgb,
        Some(b"DeviceGray") => Kind::Gray,
        Some(b"DeviceCMYK") => Kind::Cmyk,
        Some(n) => spaces.get(n).copied().unwrap_or(Kind::Other),
        None => Kind::Other,
    };
    // The kinds of the current fill and stroke spaces, saved by `q`.
    let mut state = (Kind::Gray, Kind::Gray);
    let mut saved = Vec::new();
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut operands: Vec<Token> = Vec::new();
    let mut changed = false;
    let push_cmyk = |out: &mut Vec<Token>, c: Vec<f64>| {
        for v in c {
            out.push(Token::Operand(number(v)));
        }
    };
    for tok in tokens {
        let op = match tok {
            Token::Op(op) => op,
            Token::Operand(_) => {
                operands.push(tok);
                continue;
            }
            Token::InlineImage { .. } => {
                if inline_is_rgb(&tok) {
                    problems.insert("an RGB inline image is not converted".to_owned());
                }
                out.append(&mut operands);
                out.push(tok);
                continue;
            }
        };
        match op.as_slice() {
            b"q" => saved.push(state),
            b"Q" => state = saved.pop().unwrap_or((Kind::Gray, Kind::Gray)),
            b"rg" | b"RG" => {
                if let Some(c) = content::numbers(&operands).filter(|c| c.len() == 3) {
                    push_cmyk(&mut out, to.color([c[0], c[1], c[2]]));
                    out.push(Token::Op(to.op(op == b"rg").to_vec()));
                    operands.clear();
                    changed = true;
                    let k = if to.cmm.is_some() {
                        Kind::Cmyk
                    } else {
                        Kind::Gray
                    };
                    if op == b"rg" {
                        state.0 = k;
                    } else {
                        state.1 = k;
                    }
                    continue;
                }
            }
            b"g" | b"G" => {
                let fill = op == b"g";
                if black && let Some(c) = content::numbers(&operands).filter(|c| c.len() == 1) {
                    push_cmyk(&mut out, vec![0.0, 0.0, 0.0, (1.0 - c[0]).clamp(0.0, 1.0)]);
                    out.push(Token::Op(if fill { b"k".to_vec() } else { b"K".to_vec() }));
                    operands.clear();
                    changed = true;
                    if fill {
                        state.0 = Kind::Cmyk;
                    } else {
                        state.1 = Kind::Cmyk;
                    }
                    continue;
                }
                if fill {
                    state.0 = Kind::Gray;
                } else {
                    state.1 = Kind::Gray;
                }
            }
            b"k" => state.0 = Kind::Cmyk,
            b"K" => state.1 = Kind::Cmyk,
            b"cs" | b"CS" => {
                if let Some(Token::Operand(o)) = operands.last() {
                    let mut k = space_kind(o);
                    if black && k == Kind::Gray {
                        k = Kind::GrayAsBlack;
                    }
                    if let Some(dev) = device(k, to)
                        && o.as_name() != Some(dev)
                    {
                        operands.pop();
                        operands.push(Token::Operand(name(dev)));
                        changed = true;
                    }
                    if op == b"cs" {
                        state.0 = k;
                    } else {
                        state.1 = k;
                    }
                }
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let k = if op[0] == b's' { state.0 } else { state.1 };
                // An uncoloured pattern's components come before its name.
                let pattern = match (k, operands.last()) {
                    (Kind::PatternRgb, Some(Token::Operand(Object::Name(_)))) => operands.pop(),
                    _ => None,
                };
                if k == Kind::GrayAsBlack
                    && let Some(c) = content::numbers(&operands).filter(|c| c.len() == 1)
                {
                    push_cmyk(&mut out, vec![0.0, 0.0, 0.0, (1.0 - c[0]).clamp(0.0, 1.0)]);
                    out.push(Token::Op(op));
                    operands.clear();
                    changed = true;
                    continue;
                }
                if matches!(k, Kind::Rgb | Kind::PatternRgb)
                    && let Some(c) = content::numbers(&operands).filter(|c| c.len() == 3)
                {
                    push_cmyk(&mut out, to.color([c[0], c[1], c[2]]));
                    out.extend(pattern);
                    out.push(Token::Op(op));
                    operands.clear();
                    changed = true;
                    continue;
                }
                operands.extend(pattern);
            }
            _ => {}
        }
        out.append(&mut operands);
        out.push(Token::Op(op));
    }
    out.append(&mut operands);
    (out, changed)
}

/// Whether an inline image token is in RGB.
fn inline_is_rgb(tok: &Token) -> bool {
    let Token::InlineImage { dict, .. } = tok else {
        return false;
    };
    let s = String::from_utf8_lossy(dict);
    s.contains("/RGB") || s.contains("/DeviceRGB")
}

/// A number operand, integral when it is.
fn number(v: f64) -> Object {
    if v.fract() == 0.0 {
        Object::Int(v as i64)
    } else {
        Object::Real(v)
    }
}

/// Images, colour space resources, shadings and transparency groups.
fn convert_objects(
    t: &mut Table,
    cmyk: To<'_>,
    gray: To<'_>,
    masks: &BTreeSet<u32>,
    images: bool,
    problems: &mut BTreeSet<String>,
) {
    // Indirect colour spaces (ICC-based arrays shared by references) are
    // replaced where they are used, so the walk sees every use.
    let spaces = space_dicts(t);
    for n in 0..t.objects.len() {
        let Some(e) = t.objects[n].take() else {
            continue;
        };
        let in_mask = masks.contains(&(n as u32));
        let to = if in_mask { gray } else { cmyk };
        let e = match e {
            Entry::Plain(Object::Dict(mut d)) if spaces.contains(&(n as u32)) => {
                convert_spaces(t, &mut d, to, problems);
                Entry::Plain(Object::Dict(d))
            }
            Entry::Stream { mut dict, data } => {
                let is_image = dict.get(b"Subtype").and_then(Object::as_name) == Some(b"Image");
                if is_image && !images {
                    Entry::Stream { dict, data }
                } else if is_image {
                    match convert_image(t, &mut dict, &data, to) {
                        Ok(Some(new)) => Entry::Stream { dict, data: new },
                        Ok(None) => Entry::Stream { dict, data },
                        Err(p) => {
                            problems.insert(p);
                            Entry::Stream { dict, data }
                        }
                    }
                } else {
                    convert_dict(t, &mut dict, to, problems);
                    Entry::Stream { dict, data }
                }
            }
            Entry::Plain(mut o) => {
                if let Object::Dict(d) = &mut o {
                    convert_dict(t, d, to, problems);
                }
                Entry::Plain(o)
            }
        };
        t.objects[n] = Some(e);
    }
}

/// A dictionary's colour: a resource dictionary's colour spaces, a
/// shading's, a transparency group's.
fn convert_dict(t: &Table, d: &mut Dict, to: To<'_>, problems: &mut BTreeSet<String>) {
    // A shading.
    if d.get(b"ShadingType").is_some()
        && let Some(cs) = d.get(b"ColorSpace").cloned()
    {
        let k = kind(t, &cs);
        if k == Kind::Rgb {
            match d
                .get(b"Function")
                .cloned()
                .map(|f| convert_function(t, &f, to))
            {
                Some(Some(f)) => set(d, b"Function", f),
                Some(None) => {
                    problems.insert("an RGB shading's function is not converted".into());
                }
                None => {
                    problems.insert("an RGB shading without a function is not converted".into());
                }
            }
            if let Some(Object::Array(bg)) = d.get(b"Background").cloned()
                && let Some(c) = bg.iter().map(Object::as_f64).collect::<Option<Vec<_>>>()
                && c.len() == 3
            {
                let c = to.color([c[0], c[1], c[2]]);
                set(
                    d,
                    b"Background",
                    Object::Array(c.iter().map(|&v| number(v)).collect()),
                );
            }
        }
        if let Some(dev) = device(k, to) {
            set(d, b"ColorSpace", name(dev));
        }
    }
    // A transparency group's blending space: the target's (groups go
    // with flattening for PDF/X-1a).
    if d.get(b"S").and_then(Object::as_name) == Some(b"Transparency") {
        if to.keep_groups {
            set(d, b"CS", name(to.space()));
        } else {
            remove(d, b"CS");
        }
    }
    // A luminosity soft mask's backdrop, in its group's space (gray).
    if d.get(b"S").and_then(Object::as_name) == Some(b"Luminosity")
        && let Some(Object::Array(bc)) = d.get(b"BC").cloned()
        && let Some(c) = bc.iter().map(Object::as_f64).collect::<Option<Vec<_>>>()
        && c.len() == 3
    {
        set(
            d,
            b"BC",
            Object::Array(vec![number(luminance([c[0], c[1], c[2]]))]),
        );
    }
    // Inside: a resource dictionary's colour spaces (a `ColorSpace`
    // whose value is a dictionary), and nested dictionaries (inline
    // resources, their shadings and patterns).
    for (k, v) in &mut d.0 {
        match v {
            Object::Dict(inner) if k == b"ColorSpace" => convert_spaces(t, inner, to, problems),
            Object::Dict(inner) => convert_dict(t, inner, to, problems),
            Object::Array(a) => {
                for v in a {
                    if let Object::Dict(inner) = v {
                        convert_dict(t, inner, to, problems);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The entries of a colour space resource dictionary, for CMYK output.
fn convert_spaces(t: &Table, cs: &mut Dict, to: To<'_>, problems: &mut BTreeSet<String>) {
    remove(cs, b"DefaultRGB");
    for (_, v) in &mut cs.0 {
        *v = convert_space(t, v, to, problems);
    }
}

/// The objects that are colour space resource dictionaries: what a
/// `/ColorSpace` entry refers to when it is a dictionary (an image's or
/// a shading's space is a name or an array).
fn space_dicts(t: &Table) -> BTreeSet<u32> {
    fn walk(t: &Table, o: &Object, out: &mut BTreeSet<u32>) {
        match o {
            Object::Dict(d) => walk_dict(t, d, out),
            Object::Array(a) => a.iter().for_each(|v| walk(t, v, out)),
            _ => {}
        }
    }
    fn walk_dict(t: &Table, d: &Dict, out: &mut BTreeSet<u32>) {
        for (k, v) in &d.0 {
            if k == b"ColorSpace"
                && let Object::Ref(n, _) = v
                && matches!(t.get(*n), Some(Entry::Plain(Object::Dict(_))))
            {
                out.insert(*n);
            }
            walk(t, v, out);
        }
    }
    let mut out = BTreeSet::new();
    for e in t.objects.iter().flatten() {
        match e {
            Entry::Plain(o) => walk(t, o, &mut out),
            Entry::Stream { dict, .. } => walk_dict(t, dict, &mut out),
        }
    }
    out
}

/// A colour space written for CMYK output.
fn convert_space(t: &Table, v: &Object, to: To<'_>, problems: &mut BTreeSet<String>) -> Object {
    let k = kind(t, v);
    if let Some(dev) = device(k, to) {
        return name(dev);
    }
    let Some(Object::Array(a)) = t.resolve(v) else {
        return v.clone();
    };
    match a.first().and_then(Object::as_name) {
        Some(b"Indexed") => {
            let base = a.get(1).cloned().unwrap_or(Object::Null);
            let bk = kind(t, &base);
            if bk != Kind::Rgb {
                let mut a = a.clone();
                if let Some(dev) = device(bk, to) {
                    a[1] = name(dev);
                }
                return Object::Array(a);
            }
            let Some(table) = a.get(3).and_then(|l| lookup_bytes(t, l)) else {
                problems.insert("an indexed colour space's table is not read".into());
                return v.clone();
            };
            let converted = to.pixels(&table);
            let mut hex = b"<".to_vec();
            for b in converted {
                hex.extend_from_slice(format!("{b:02X}").as_bytes());
            }
            hex.push(b'>');
            Object::Array(vec![
                name(b"Indexed"),
                name(to.space()),
                a.get(2).cloned().unwrap_or(Object::Int(0)),
                Object::String(hex),
            ])
        }
        Some(b"Pattern") if a.len() == 2 => Object::Array(vec![
            name(b"Pattern"),
            convert_space(t, &a[1], to, problems),
        ]),
        Some(b"Separation" | b"DeviceN") => {
            // The alternate space and its tint transform.
            let mut a = a.clone();
            let alt = kind(t, a.get(2).unwrap_or(&Object::Null));
            if alt == Kind::Rgb {
                if let Some(f) = a.get(3).and_then(|f| convert_function(t, f, to)) {
                    a[2] = name(to.space());
                    a[3] = f;
                } else {
                    problems.insert("a spot colour's RGB alternate is not converted".into());
                }
            } else if let Some(dev) = device(alt, to) {
                a[2] = name(dev);
            }
            Object::Array(a)
        }
        _ => v.clone(),
    }
}

/// The bytes of an indexed space's table: a string or a stream.
fn lookup_bytes(t: &Table, l: &Object) -> Option<Vec<u8>> {
    match l {
        Object::String(s) => Some(
            crate::meta::decode_string(s)
                .chars()
                .map(|c| c as u32 as u8)
                .collect(),
        ),
        Object::Ref(n, _) => match t.get(*n)? {
            Entry::Stream { dict, data } => retex_image::pdf::filter::decode(dict, data).ok(),
            Entry::Plain(Object::String(s)) => Some(
                crate::meta::decode_string(s)
                    .chars()
                    .map(|c| c as u32 as u8)
                    .collect(),
            ),
            _ => None,
        },
        _ => None,
    }
}

/// A function giving RGB as one giving CMYK: exponential functions
/// (their two ends converted) and stitching functions of them.
fn convert_function(t: &Table, f: &Object, to: To<'_>) -> Option<Object> {
    let d = t.dict(f)?;
    if matches!(f, Object::Ref(n, _) if matches!(t.get(*n), Some(Entry::Stream { .. }))) {
        // Sampled and PostScript functions are streams.
        return None;
    }
    let mut d = d.clone();
    match d.get(b"FunctionType").and_then(Object::as_i64)? {
        2 => {
            let end = |k: &[u8], default: f64| -> Option<[f64; 3]> {
                match d.get(k) {
                    Some(Object::Array(a)) if a.len() == 3 => {
                        let v: Option<Vec<f64>> = a.iter().map(Object::as_f64).collect();
                        let v = v?;
                        Some([v[0], v[1], v[2]])
                    }
                    None => Some([default; 3]),
                    _ => None,
                }
            };
            let c0 = to.color(end(b"C0", 0.0)?);
            let c1 = to.color(end(b"C1", 1.0)?);
            let arr = |c: Vec<f64>| Object::Array(c.iter().map(|&v| number(v)).collect());
            set(&mut d, b"C0", arr(c0));
            set(&mut d, b"C1", arr(c1));
            remove(&mut d, b"Range");
            Some(Object::Dict(d))
        }
        3 => {
            let Some(Object::Array(fs)) = d.get(b"Functions").and_then(|a| t.resolve(a)).cloned()
            else {
                return None;
            };
            let fs: Option<Vec<Object>> = fs.iter().map(|f| convert_function(t, f, to)).collect();
            set(&mut d, b"Functions", Object::Array(fs?));
            remove(&mut d, b"Range");
            Some(Object::Dict(d))
        }
        _ => None,
    }
}

/// An image's pixels in CMYK, if it is in RGB: the new data (its
/// dictionary changed), `None` if the image needs no change.
fn convert_image(
    t: &Table,
    dict: &mut Dict,
    data: &[u8],
    to: To<'_>,
) -> Result<Option<Vec<u8>>, String> {
    if dict
        .get(b"ImageMask")
        .is_some_and(|m| *m == Object::Bool(true))
    {
        return Ok(None);
    }
    let filters = match dict.get(b"Filter") {
        Some(Object::Name(n)) => vec![n.clone()],
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|f| f.as_name().map(<[u8]>::to_vec))
            .collect(),
        _ => Vec::new(),
    };
    // Before the colour space: a JPEG 2000 image has none in its
    // dictionary, its colour being in the file.
    if filters.iter().any(|f| f == b"JPXDecode") {
        return Err(
            "a JPEG 2000 image is not allowed in a PDF/X-1a (include it as JPEG or PNG)".into(),
        );
    }
    let Some(cs) = dict.get(b"ColorSpace").cloned() else {
        return Ok(None);
    };
    let jpeg = filters.iter().any(|f| f == b"DCTDecode");
    let bpc = dict
        .get(b"BitsPerComponent")
        .and_then(Object::as_i64)
        .unwrap_or(8);
    let w = dict
        .get(b"Width")
        .and_then(Object::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let h = dict
        .get(b"Height")
        .and_then(Object::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let k = kind(t, &cs);
    if k != Kind::Rgb {
        // ICC-based gray and CMYK become device spaces; indexed and
        // separation spaces are converted where they are.
        let mut problems = BTreeSet::new();
        let new = convert_space(t, &cs, to, &mut problems);
        if new != cs {
            set(dict, b"ColorSpace", new);
        }
        if let Some(p) = problems.into_iter().next() {
            return Err(p);
        }
        // 16 bits per component: PDF 1.3 has 8 at most.
        if bpc == 16 && !jpeg {
            let raw = retex_image::pdf::filter::decode(dict, data)
                .map_err(|_| "a 16-bit image could not be decoded".to_owned())?;
            let high: Vec<u8> = raw.chunks_exact(2).map(|c| c[0]).collect();
            set(dict, b"BitsPerComponent", Object::Int(8));
            remove(dict, b"DecodeParms");
            set(dict, b"Filter", name(b"FlateDecode"));
            return Ok(Some(deflate(&high)));
        }
        return Ok(None);
    }
    if jpeg {
        if filters.len() > 1 {
            return Err("an RGB JPEG image with other filters is not converted".into());
        }
        let rgb = decode_jpeg(data)
            .filter(|p| p.len() >= w * h * 3)
            .ok_or_else(|| "an RGB JPEG image could not be decoded".to_owned())?;
        let px = to.pixels(&rgb[..w * h * 3]);
        set(dict, b"ColorSpace", name(to.space()));
        set(dict, b"BitsPerComponent", Object::Int(8));
        remove(dict, b"DecodeParms");
        remove(dict, b"Decode");
        if to.cmm.is_some()
            && let Some(j) = cmyk_jpeg(&px, w as u32, h as u32)
        {
            return Ok(Some(j));
        }
        set(dict, b"Filter", name(b"FlateDecode"));
        return Ok(Some(deflate(&px)));
    }
    let raw = retex_image::pdf::filter::decode(dict, data)
        .map_err(|_| "an RGB image could not be decoded".to_owned())?;
    let rgb: Vec<u8> = match bpc {
        8 if raw.len() >= w * h * 3 => raw[..w * h * 3].to_vec(),
        16 if raw.len() >= w * h * 6 => raw[..w * h * 6].chunks(2).map(|c| c[0]).collect(),
        _ => {
            return Err(format!(
                "an RGB image of {bpc} bits per component is not converted"
            ));
        }
    };
    let px = to.pixels(&rgb);
    set(dict, b"ColorSpace", name(to.space()));
    set(dict, b"BitsPerComponent", Object::Int(8));
    set(dict, b"Filter", name(b"FlateDecode"));
    remove(dict, b"DecodeParms");
    remove(dict, b"Decode");
    Ok(Some(deflate(&px)))
}

/// `data` compressed with Flate.
fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = z.write_all(data);
    z.finish().unwrap_or_default()
}

/// The RGB pixels of JPEG `data`.
fn decode_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), opts);
    d.decode().ok()
}

/// The CMYK pixels of a CMYK JPEG `data`, as the PDF's DCT filter
/// gives them.
pub fn decode_jpeg_cmyk(data: &[u8]) -> Option<Vec<u8>> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::CMYK);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), opts);
    let px = d.decode().ok()?;
    let cs = d.output_colorspace()?;
    (cs == ColorSpace::CMYK).then_some(px)
}

/// CMYK pixels `cmyk` (`w` by `h`) as a JPEG, stored inverted as
/// Adobe's CMYK JPEGs are (readers invert them back).
pub fn cmyk_jpeg(cmyk: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let inverted: Vec<u8> = cmyk.iter().map(|v| 255 - v).collect();
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 92)
        .encode(
            &inverted,
            u16::try_from(w).ok()?,
            u16::try_from(h).ok()?,
            jpeg_encoder::ColorType::Cmyk,
        )
        .ok()?;
    Some(jpeg)
}
