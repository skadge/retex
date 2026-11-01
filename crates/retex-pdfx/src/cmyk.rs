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
fn device(k: Kind) -> Option<&'static [u8]> {
    match k {
        Kind::Rgb => Some(b"DeviceCMYK"),
        Kind::Gray => Some(b"DeviceGray"),
        Kind::Cmyk => Some(b"DeviceCMYK"),
        Kind::Other | Kind::PatternRgb => None,
    }
}

/// Converts the colour of the whole file. Returns what could not be
/// converted.
pub fn convert(t: &mut Table, cmm: &Cmm) -> Vec<String> {
    let mut problems = BTreeSet::new();
    let streams = content_streams(t);
    for (n, resources) in streams {
        let spaces = named_spaces(t, resources.as_ref());
        let Some(Entry::Stream { dict, data }) = t.get(n) else {
            continue;
        };
        let Ok(decoded) = retex_image::pdf::filter::decode(dict, data) else {
            problems.insert("a content stream could not be decoded".to_owned());
            continue;
        };
        let tokens = content::parse(&decoded);
        let (tokens, changed) = convert_content(tokens, &spaces, cmm, &mut problems);
        if changed {
            replace_stream(t, n, &content::write(&tokens));
        }
    }
    convert_objects(t, cmm, &mut problems);
    problems.into_iter().collect()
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
    cmm: &Cmm,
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
    let push_cmyk = |out: &mut Vec<Token>, c: [f64; 4]| {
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
                    push_cmyk(&mut out, cmm.color([c[0], c[1], c[2]]));
                    out.push(Token::Op(if op == b"rg" {
                        b"k".to_vec()
                    } else {
                        b"K".to_vec()
                    }));
                    operands.clear();
                    changed = true;
                    if op == b"rg" {
                        state.0 = Kind::Cmyk;
                    } else {
                        state.1 = Kind::Cmyk;
                    }
                    continue;
                }
            }
            b"g" => state.0 = Kind::Gray,
            b"G" => state.1 = Kind::Gray,
            b"k" => state.0 = Kind::Cmyk,
            b"K" => state.1 = Kind::Cmyk,
            b"cs" | b"CS" => {
                if let Some(Token::Operand(o)) = operands.last() {
                    let k = space_kind(o);
                    if let Some(dev) = device(k)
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
                if matches!(k, Kind::Rgb | Kind::PatternRgb)
                    && let Some(c) = content::numbers(&operands).filter(|c| c.len() == 3)
                {
                    push_cmyk(&mut out, cmm.color([c[0], c[1], c[2]]));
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
fn convert_objects(t: &mut Table, cmm: &Cmm, problems: &mut BTreeSet<String>) {
    // Indirect colour spaces (ICC-based arrays shared by references) are
    // replaced where they are used, so the walk sees every use.
    let spaces = space_dicts(t);
    for n in 0..t.objects.len() {
        let Some(e) = t.objects[n].take() else {
            continue;
        };
        let e = match e {
            Entry::Plain(Object::Dict(mut d)) if spaces.contains(&(n as u32)) => {
                convert_spaces(t, &mut d, cmm, problems);
                Entry::Plain(Object::Dict(d))
            }
            Entry::Stream { mut dict, data } => {
                let is_image = dict.get(b"Subtype").and_then(Object::as_name) == Some(b"Image");
                if is_image {
                    match convert_image(t, &mut dict, &data, cmm) {
                        Ok(Some(new)) => Entry::Stream { dict, data: new },
                        Ok(None) => Entry::Stream { dict, data },
                        Err(p) => {
                            problems.insert(p);
                            Entry::Stream { dict, data }
                        }
                    }
                } else {
                    convert_dict(t, &mut dict, cmm, problems);
                    Entry::Stream { dict, data }
                }
            }
            Entry::Plain(mut o) => {
                if let Object::Dict(d) = &mut o {
                    convert_dict(t, d, cmm, problems);
                }
                Entry::Plain(o)
            }
        };
        t.objects[n] = Some(e);
    }
}

/// A dictionary's colour: a resource dictionary's colour spaces, a
/// shading's, a transparency group's.
fn convert_dict(t: &Table, d: &mut Dict, cmm: &Cmm, problems: &mut BTreeSet<String>) {
    // A shading.
    if d.get(b"ShadingType").is_some()
        && let Some(cs) = d.get(b"ColorSpace").cloned()
    {
        let k = kind(t, &cs);
        if k == Kind::Rgb {
            match d
                .get(b"Function")
                .cloned()
                .map(|f| convert_function(t, &f, cmm))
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
                let c = cmm.color([c[0], c[1], c[2]]);
                set(
                    d,
                    b"Background",
                    Object::Array(c.iter().map(|&v| number(v)).collect()),
                );
            }
        }
        if let Some(dev) = device(k) {
            set(d, b"ColorSpace", name(dev));
        }
    }
    // A transparency group's blending space (groups go with flattening).
    if d.get(b"S").and_then(Object::as_name) == Some(b"Transparency") {
        remove(d, b"CS");
    }
    // Inside: a resource dictionary's colour spaces (a `ColorSpace`
    // whose value is a dictionary), and nested dictionaries (inline
    // resources, their shadings and patterns).
    for (k, v) in &mut d.0 {
        match v {
            Object::Dict(inner) if k == b"ColorSpace" => convert_spaces(t, inner, cmm, problems),
            Object::Dict(inner) => convert_dict(t, inner, cmm, problems),
            Object::Array(a) => {
                for v in a {
                    if let Object::Dict(inner) = v {
                        convert_dict(t, inner, cmm, problems);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The entries of a colour space resource dictionary, for CMYK output.
fn convert_spaces(t: &Table, cs: &mut Dict, cmm: &Cmm, problems: &mut BTreeSet<String>) {
    remove(cs, b"DefaultRGB");
    for (_, v) in &mut cs.0 {
        *v = convert_space(t, v, cmm, problems);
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
fn convert_space(t: &Table, v: &Object, cmm: &Cmm, problems: &mut BTreeSet<String>) -> Object {
    let k = kind(t, v);
    if let Some(dev) = device(k) {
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
                if let Some(dev) = device(bk) {
                    a[1] = name(dev);
                }
                return Object::Array(a);
            }
            let Some(table) = a.get(3).and_then(|l| lookup_bytes(t, l)) else {
                problems.insert("an indexed colour space's table is not read".into());
                return v.clone();
            };
            let cmyk = cmm.pixels(&table);
            let mut hex = b"<".to_vec();
            for b in cmyk {
                hex.extend_from_slice(format!("{b:02X}").as_bytes());
            }
            hex.push(b'>');
            Object::Array(vec![
                name(b"Indexed"),
                name(b"DeviceCMYK"),
                a.get(2).cloned().unwrap_or(Object::Int(0)),
                Object::String(hex),
            ])
        }
        Some(b"Pattern") if a.len() == 2 => Object::Array(vec![
            name(b"Pattern"),
            convert_space(t, &a[1], cmm, problems),
        ]),
        Some(b"Separation" | b"DeviceN") => {
            // The alternate space and its tint transform.
            let mut a = a.clone();
            let alt = kind(t, a.get(2).unwrap_or(&Object::Null));
            if alt == Kind::Rgb {
                if let Some(f) = a.get(3).and_then(|f| convert_function(t, f, cmm)) {
                    a[2] = name(b"DeviceCMYK");
                    a[3] = f;
                } else {
                    problems.insert("a spot colour's RGB alternate is not converted".into());
                }
            } else if let Some(dev) = device(alt) {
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
fn convert_function(t: &Table, f: &Object, cmm: &Cmm) -> Option<Object> {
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
            let c0 = cmm.color(end(b"C0", 0.0)?);
            let c1 = cmm.color(end(b"C1", 1.0)?);
            let arr = |c: [f64; 4]| Object::Array(c.iter().map(|&v| number(v)).collect());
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
            let fs: Option<Vec<Object>> = fs.iter().map(|f| convert_function(t, f, cmm)).collect();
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
    cmm: &Cmm,
) -> Result<Option<Vec<u8>>, String> {
    if dict
        .get(b"ImageMask")
        .is_some_and(|m| *m == Object::Bool(true))
    {
        return Ok(None);
    }
    let Some(cs) = dict.get(b"ColorSpace").cloned() else {
        return Ok(None);
    };
    let k = kind(t, &cs);
    if k != Kind::Rgb {
        // ICC-based gray and CMYK become device spaces; indexed and
        // separation spaces are converted where they are.
        let mut problems = BTreeSet::new();
        let new = convert_space(t, &cs, cmm, &mut problems);
        if new != cs {
            set(dict, b"ColorSpace", new);
        }
        return match problems.into_iter().next() {
            Some(p) => Err(p),
            None => Ok(None),
        };
    }
    let filters = match dict.get(b"Filter") {
        Some(Object::Name(n)) => vec![n.clone()],
        Some(Object::Array(a)) => a
            .iter()
            .filter_map(|f| f.as_name().map(<[u8]>::to_vec))
            .collect(),
        _ => Vec::new(),
    };
    if filters
        .iter()
        .any(|f| matches!(f.as_slice(), b"DCTDecode" | b"JPXDecode"))
    {
        return Err("an RGB JPEG image is not converted (convert it to CMYK beforehand)".into());
    }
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
    let cmyk = cmm.pixels(&rgb);
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = z.write_all(&cmyk);
    set(dict, b"ColorSpace", name(b"DeviceCMYK"));
    set(dict, b"BitsPerComponent", Object::Int(8));
    set(dict, b"Filter", name(b"FlateDecode"));
    remove(dict, b"DecodeParms");
    remove(dict, b"Decode");
    Ok(Some(z.finish().unwrap_or_default()))
}
