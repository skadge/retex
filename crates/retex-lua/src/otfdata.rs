//! The fontloader's tables of an OpenType font, as luaotfload leaves them
//! in the font's Lua table (`font.getfont(id)`): `shared` (the features
//! asked for and `rawdata` with the `metadata` and the glyph
//! `descriptions`), `resources` (`cidinfo`, the layout `features` and
//! `sequences`, `duplicates`, `variants`, `marks`, `unicodes`) and
//! `properties`.
//!
//! retex shapes natively and needs none of this; luatexja reads it (the
//! vertical metrics of the glyphs, the `vert` substitutions, the CID
//! ordering). The tables are built when first read, with the shape and
//! values observed in lualatex (TeX Live 2026, luaotfload 3.29), dumped
//! from Lua; the fields luatexja does not read are left out.

use std::sync::Arc;

use mlua::{Lua, Table, Value};
use retex_font::LoadedFont;
use retex_font::layout::{GposSubtable, GsubSubtable, LayoutTable};

/// The features of a node-mode font without any asked for (observed),
/// with their values.
const DEFAULT_FEATURES: &[(&str, Dflt)] = &[
    ("abvm", Dflt::Bool),
    ("amtra", Dflt::Str("auto")),
    ("analyze", Dflt::Bool),
    ("blwm", Dflt::Bool),
    ("calt", Dflt::Bool),
    ("ccmp", Dflt::Bool),
    ("checkmarks", Dflt::Bool),
    ("clig", Dflt::Bool),
    ("curs", Dflt::Bool),
    ("devanagari", Dflt::Bool),
    ("dist", Dflt::Bool),
    ("dottedcircle", Dflt::Bool),
    ("features", Dflt::Bool),
    ("fixedspace", Dflt::Str("auto")),
    ("indic", Dflt::Str("auto")),
    ("internal__variablespace", Dflt::Bool),
    ("invisible", Dflt::Bool),
    ("itlc", Dflt::Bool),
    ("kern", Dflt::Bool),
    ("liga", Dflt::Bool),
    ("locl", Dflt::Bool),
    ("mark", Dflt::Bool),
    ("mkmk", Dflt::Bool),
    ("no_designsize", Dflt::Bool),
    ("nomathparam", Dflt::Str("auto")),
    ("normalize", Dflt::Str("nfc")),
    ("notdef", Dflt::Int(1)),
    ("rclt", Dflt::Bool),
    ("rlig", Dflt::Bool),
    ("semiignored-node", Dflt::Bool),
    ("spacekern", Dflt::Bool),
    ("szss", Dflt::Str("auto")),
];

#[derive(Clone, Copy)]
enum Dflt {
    Bool,
    Str(&'static str),
    Int(i64),
}

/// The value of a feature asked for in a request: `true`, `false`, a
/// number or a string.
fn feature_value(lua: &Lua, v: &retex_font::FeatureValue) -> mlua::Result<Value> {
    Ok(match v {
        retex_font::FeatureValue::Bool(b) => Value::Boolean(*b),
        retex_font::FeatureValue::Value(s) => match s.as_str() {
            "true" | "yes" => Value::Boolean(true),
            "false" | "no" => Value::Boolean(false),
            _ => match s.parse::<i64>() {
                Ok(n) => Value::Integer(n),
                Err(_) => match s.parse::<f64>() {
                    Ok(x) if x.is_finite() => Value::Number(x),
                    _ => Value::String(lua.create_string(s)?),
                },
            },
        },
    })
}

/// The script, language and mode of a font as luaotfload names them.
fn script_language(lf: &LoadedFont) -> (String, String, &'static str) {
    let script = lf.request.script.clone().unwrap_or_else(|| "dflt".into());
    let language = lf.request.language.clone().unwrap_or_else(|| "dflt".into());
    let mode = match lf.request.mode {
        retex_font::Mode::Harf => "harf",
        retex_font::Mode::Base => "base",
        retex_font::Mode::Node => "node",
    };
    (script, language, mode)
}

/// `properties`: the request, its script and language, the mode and the
/// embedding.
pub(crate) fn properties(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    let (script, language, mode) = script_language(lf);
    let p = lua.create_table()?;
    p.set("embedding", "subset")?;
    p.set("language", language)?;
    // Observed: "plug" for mode=harf.
    p.set("mode", if mode == "harf" { "plug" } else { mode })?;
    p.set("name", lf.request.raw.as_str())?;
    p.set("script", script)?;
    Ok(p)
}

/// `shared.features`: the default features with those asked for.
fn shared_features(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    let (script, language, mode) = script_language(lf);
    let t = lua.create_table()?;
    for (k, d) in DEFAULT_FEATURES {
        match d {
            Dflt::Bool => t.set(*k, true)?,
            Dflt::Str(s) => t.set(*k, *s)?,
            Dflt::Int(n) => t.set(*k, *n)?,
        }
    }
    t.set("language", language)?;
    t.set("script", script)?;
    // Observed in mode=harf.
    if mode == "harf" {
        t.set("mode", "plug")?;
        t.set("features", "harf")?;
    } else {
        t.set("mode", mode)?;
    }
    for (k, v) in &lf.request.features {
        t.set(k.to_lowercase(), feature_value(lua, v)?)?;
    }
    Ok(t)
}

/// `shared.features` of font `f`, through a proxy: setting an OpenType
/// feature there turns it on or off for the font's later shaping, as
/// luaotfload's node mode reads these features when it processes a list
/// (luatexja enables `vert` or `vrt2` in its vertical fonts so).
fn features_proxy(lua: &Lua, lf: &LoadedFont, f: u32) -> mlua::Result<Table> {
    let backing = shared_features(lua, lf)?;
    let proxy = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set("__index", backing.clone())?;
    let b = backing.clone();
    meta.set(
        "__newindex",
        lua.create_function(move |lua, (_t, k, v): (Table, Value, Value)| {
            b.raw_set(k.clone(), v.clone())?;
            let (Value::String(name), Value::Boolean(on)) = (&k, &v) else {
                return Ok(());
            };
            let name = name.to_str()?.to_owned();
            let is_tag =
                (1..=4).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric());
            if is_tag {
                let on = *on;
                crate::with_engine(lua, |e| {
                    if let Some(lf) = crate::luaotfload::loaded_font(e, f)
                        && let Some(fi) = e.fonts.fonts.get_mut(f as usize)
                    {
                        let new = lf.with_feature(&name, retex_font::FeatureValue::Bool(on));
                        fi.data = Some(retex_engine::fonts::FontData(std::rc::Rc::new(Arc::new(
                            new,
                        ))));
                    }
                })?;
            }
            Ok(())
        })?,
    )?;
    let b = backing;
    meta.set(
        "__pairs",
        lua.create_function(move |lua, _t: Table| {
            let next: mlua::Function = lua.globals().get("next")?;
            Ok((next, b.clone(), Value::Nil))
        })?,
    )?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

/// `shared`: `features`, `dynamics`, `processes` and `rawdata` (with
/// `metadata`, `resources` and, when first read, `descriptions`).
pub(crate) fn shared(
    lua: &Lua,
    lf: &Arc<LoadedFont>,
    resources: Table,
    f: u32,
) -> mlua::Result<Table> {
    let shared = lua.create_table()?;
    shared.set("features", features_proxy(lua, lf, f)?)?;
    shared.set("dynamics", lua.create_table()?)?;
    shared.set("processes", lua.create_table()?)?;
    let rawdata = rawdata(lua, lf, resources)?;
    shared.set("rawdata", rawdata)?;
    Ok(shared)
}

/// `shared.rawdata`. Observed: the fonts of a file have the same table,
/// whatever their size and features. (In base mode the `descriptions`
/// are after the font's substitutions here: only the `metadata` and
/// `resources` are shared.)
pub(crate) fn rawdata(lua: &Lua, lf: &Arc<LoadedFont>, resources: Table) -> mlua::Result<Table> {
    let build = |lua: &Lua| {
        let rawdata = lua.create_table()?;
        let metadata = of_file(lua, lf, "metadata", |lua| metadata(lua, lf))?;
        rawdata.set("metadata", metadata)?;
        rawdata.set("resources", resources)?;
        rawdata.set("format", "opentype")?;
        rawdata.set("nofglyphs", lf.file.num_glyphs)?;
        let meta = lua.create_table()?;
        let lf2 = lf.clone();
        meta.set(
            "__index",
            lua.create_function(move |lua, (t, k): (Table, Value)| {
                if matches!(&k, Value::String(s) if s.as_bytes().as_ref() == b"descriptions") {
                    let d = descriptions(lua, &lf2)?;
                    t.raw_set(k, d.clone())?;
                    return Ok(Value::Table(d));
                }
                Ok(Value::Nil)
            })?,
        )?;
        rawdata.set_metatable(Some(meta))?;
        Ok(rawdata)
    };
    if lf.request.mode == retex_font::Mode::Base {
        build(lua)
    } else {
        of_file(lua, lf, "rawdata", build)
    }
}

/// Registry key of the tables shared by the fonts of a file.
const FILES_KEY: &str = "retex.otfdata.files";

/// The files with shared tables, kept so that their addresses, the keys
/// of the tables, are not used again.
#[derive(Default)]
struct SharedFiles(Vec<Arc<retex_font::OpenTypeFont>>);

/// The table `name` of the font file of `lf` (of the instance, for a
/// variable font), made by `build` for the first of its fonts. Fonts in
/// mode=harf, whose private codes differ, have tables of their own.
fn of_file(
    lua: &Lua,
    lf: &LoadedFont,
    name: &str,
    build: impl FnOnce(&Lua) -> mlua::Result<Table>,
) -> mlua::Result<Table> {
    let harf = lf.request.mode == retex_font::Mode::Harf;
    let key = format!("{name} {harf} {:p}", Arc::as_ptr(&lf.file));
    let tables = match lua.named_registry_value::<Value>(FILES_KEY)? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table()?;
            lua.set_named_registry_value(FILES_KEY, &t)?;
            lua.set_app_data(SharedFiles::default());
            t
        }
    };
    if let Value::Table(t) = tables.raw_get(key.as_str())? {
        return Ok(t);
    }
    let t = build(lua)?;
    tables.raw_set(key, &t)?;
    if let Some(mut files) = lua.app_data_mut::<SharedFiles>()
        && !files.0.iter().any(|f| Arc::ptr_eq(f, &lf.file))
    {
        files.0.push(lf.file.clone());
    }
    Ok(t)
}

/// The table `name` of the file of `lf`, if [`of_file`] has built it.
fn existing(lua: &Lua, lf: &LoadedFont, name: &str) -> mlua::Result<Option<Table>> {
    let harf = lf.request.mode == retex_font::Mode::Harf;
    let key = format!("{name} {harf} {:p}", Arc::as_ptr(&lf.file));
    match lua.named_registry_value::<Option<Table>>(FILES_KEY)? {
        Some(tables) => tables.raw_get(key),
        None => Ok(None),
    }
}

/// `shared.rawdata.metadata`: names and global metrics in font units.
fn metadata(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    let file = &lf.file;
    let m = lua.create_table()?;
    let name = |id: u16| file.name(id).map(str::to_owned);
    if let Some(v) = name(5) {
        m.set("version", v)?;
    }
    m.set(
        "fontname",
        name(6).unwrap_or_else(|| file.postscript_name()),
    )?;
    // familyname is the typographic family when there is one, family the
    // legacy one (observed: Latin Modern Roman and LM Roman 10).
    if let Some(v) = name(16).or_else(|| name(1)) {
        m.set("familyname", v)?;
    }
    if let Some(v) = name(1) {
        m.set("family", v)?;
    }
    if let Some(v) = name(4) {
        m.set("fullname", v)?;
    }
    if let Some(v) = name(17).or_else(|| name(2)) {
        m.set("subfamilyname", v)?;
    }
    if let Some(v) = name(2) {
        m.set("subfamily", v)?;
    }
    m.set("subfontindex", lf.index() + 1)?;
    // The design size and range of the GPOS size feature, in decipoints
    // (observed: LM Roman 10 has 100, 95 and 110).
    if let Some(sz) = file
        .gpos
        .as_ref()
        .and_then(|g| g.features.iter().find_map(|f| f.size_params))
    {
        m.set("designsize", sz[0])?;
        if sz[3] != 0 || sz[4] != 0 {
            m.set("minsize", sz[3])?;
            m.set("maxsize", sz[4])?;
        }
    }
    m.set("units", file.units_per_em())?;
    let bb = lua.create_table()?;
    for (i, v) in file.head.bbox.iter().enumerate() {
        bb.set(i + 1, *v)?;
    }
    m.set("boundingbox", bb)?;
    if let Some(o) = file.os2 {
        m.set("ascender", o.typo_ascender)?;
        m.set("descender", o.typo_descender)?;
        m.set("averagewidth", o.x_avg_char_width)?;
        m.set("pfmweight", o.weight_class)?;
        m.set("pfmwidth", o.width_class)?;
        m.set("fstype", o.fs_type)?;
        if o.version >= 2 {
            m.set("capheight", o.cap_height)?;
            m.set("xheight", o.x_height)?;
        }
    }
    let italic = file.post.as_ref().map_or(0.0, |p| p.italic_angle_degrees());
    m.set("italicangle", italic)?;
    m.set(
        "monospaced",
        file.post.as_ref().is_some_and(|p| p.is_fixed_pitch),
    )?;
    let h = lua.create_table()?;
    h.set("ascender", file.hhea.ascender)?;
    h.set("descender", file.hhea.descender)?;
    h.set("linegap", file.hhea.line_gap)?;
    h.set("maxadvancewidth", file.hhea.advance_width_max)?;
    m.set("horizontalmetrics", h)?;
    // Observed: 0 for a font without vertical metrics.
    let vert = vertical(lf);
    m.set(
        "defaultvheight",
        vert.as_ref().map_or(0, |v| v.default_advance()),
    )?;
    if let Some(v) = vert {
        let t = lua.create_table()?;
        t.set("ascender", v.ascender)?;
        t.set("descender", v.descender)?;
        t.set("linegap", v.line_gap)?;
        t.set("maxadvanceheight", v.advance_height_max)?;
        t.set("maxextent", v.y_max_extent)?;
        t.set("mintopsidebearing", v.min_top_side_bearing)?;
        t.set("minbottomsidebearing", v.min_bottom_side_bearing)?;
        t.set("version", v.version)?;
        m.set("verticalmetrics", t)?;
    }
    Ok(m)
}

/// The vertical metrics of the font's file, if it has them.
fn vertical(lf: &LoadedFont) -> Option<retex_font::vmetrics::VerticalMetrics> {
    let data = lf.data().ok()?;
    retex_font::vmetrics::VerticalMetrics::parse(&data, lf.data_index(), lf.file.num_glyphs)
        .ok()
        .flatten()
}

/// `descriptions`: one per character code (all those of a glyph, and the
/// private codes of glyphs without one), in font units: `index`,
/// `name` (when the font names its glyphs), `unicode`, `width`, `height`
/// and `depth` (when not zero),
/// `boundingbox`, and from the vertical metrics `tsb` (when not zero)
/// and `vheight` (when neither zero nor the default advance).
pub(crate) fn descriptions(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    let file = &lf.file;
    let vert = vertical(lf);
    let default_vheight = vert.as_ref().map(|v| v.default_advance());
    let n = file.num_glyphs as usize;
    let bboxes = file.glyph_bboxes();
    let marks: std::collections::HashSet<u16> = match &file.gdef {
        Some(gdef) => (0..file.num_glyphs)
            .filter(|&g| gdef.glyph_class.get(g) == 3)
            .collect(),
        None => Default::default(),
    };
    let t = lua.create_table_with_capacity(0, lf.tex.num_chars())?;
    for (code, m) in lf.tex.chars() {
        let g = m.glyph as usize;
        if g >= n {
            continue;
        }
        let d = lua.create_table()?;
        d.set("index", g)?;
        if let Some(name) = file.glyph_name(m.glyph) {
            d.set("name", name)?;
        }
        if marks.contains(&m.glyph) {
            d.set("class", "mark")?;
        }
        // The characters of a ligature (observed: U+FB01 has { 102, 105 }),
        // else the code (and .notdef its own private code). The private
        // codes of other glyphs get the character retex derives for
        // text extraction, not always luaotfload's.
        match lf.tex.tounicode(code).as_slice() {
            [u] => d.set("unicode", *u)?,
            us if us.len() > 1 => d.set("unicode", us.to_vec())?,
            _ => d.set("unicode", code)?,
        }
        d.set("width", lf.tex.advance(g as u16))?;
        if let Some(b) = bboxes[g] {
            let b = b.map(|v| v.round() as i64);
            if b[3] > 0 {
                d.set("height", b[3])?;
            }
            if b[1] < 0 {
                d.set("depth", -b[1])?;
            }
            d.set("boundingbox", b.to_vec())?;
        } else {
            d.set("boundingbox", vec![0, 0, 0, 0])?;
        }
        if let Some(v) = &vert {
            // Observed: only the glyphs with a long metric have a tsb.
            let tsb = v.top_side_bearings.get(g).copied().unwrap_or(0);
            if tsb != 0 && g < usize::from(v.num_long) {
                d.set("tsb", tsb)?;
            }
            let adv = i32::from(v.advances.get(g).copied().unwrap_or(0));
            if adv != 0 && Some(adv) != default_vheight {
                d.set("vheight", adv)?;
            }
        }
        t.raw_set(code, d)?;
    }
    Ok(t)
}

/// `characters`, as luaotfload makes them: per character code, the
/// unrounded `width`, `height` and `depth` (when positive) of its glyph
/// at the font's size, its `index`, `unicode` and `tounicode` (observed:
/// あ in Harano Aji at 606020 sp is 606020.0 wide, 476937.74 high), and
/// for a math font its MATH data (see [`set_math_fields`]). With `copy`,
/// as LuaTeX's `font.getcopy` gives them: rounded, with every height and
/// depth, without `unicode`.
pub(crate) fn characters(lua: &Lua, lf: &LoadedFont, copy: bool) -> mlua::Result<Table> {
    let file = &lf.file;
    let tex = &lf.tex;
    let n = file.num_glyphs as usize;
    let bboxes = file.glyph_bboxes();
    let math = tex.math_chars(file);
    let mut kerns = lf.base_kerns();
    let mut ligatures = lf.base_ligatures();
    let tlig = lf.shaper.tlig && lf.request.mode == retex_font::request::Mode::Base;
    let num = |x: f64| scaled(x, copy);
    // One call for each character makes its table, at its final size: a
    // CJK font has 20 000 characters or more, and luatexja reads the
    // tables of every size.
    let make: mlua::Function = lua
        .load(
            "return function(index, width, height, depth, italic, unicode, tounicode)
               return { index = index, width = width, height = height, depth = depth,
                 italic = italic, unicode = unicode, tounicode = tounicode }
             end",
        )
        .set_name("=[retex]")
        .call(())?;
    let t = lua.create_table_with_capacity(0, tex.num_chars())?;
    let mut hex = String::new();
    for (code, m) in tex.chars() {
        let g = m.glyph as usize;
        let mut metrics = [Value::Nil, Value::Nil, Value::Nil, Value::Nil];
        if g < n {
            let [w, h, d, i] = tex.unrounded_metrics(g as u16, bboxes[g]);
            metrics[0] = num(w);
            metrics[1] = num(h);
            if d > 0.0 || copy {
                metrics[2] = num(d);
            }
            if i > 0.0 {
                metrics[3] = num(i);
            }
        } else {
            metrics[0] = num(f64::from(m.width));
        }
        // Observed: the characters that `tlig` replaces in base mode have
        // the text of their glyphs.
        let shown = match code {
            0x22 | 0x27 | 0x60 if tlig => tex.code_of_glyph(m.glyph).unwrap_or(code),
            _ => code,
        };
        let u = tex.tounicode(shown);
        let unicode = match u.as_slice() {
            _ if copy => Value::Nil,
            [x] => Value::Integer((*x).into()),
            // Observed: a private character whose glyph name says
            // nothing has no `unicode`, except .notdef.
            [] if g == 0 => Value::Integer(code.into()),
            [] => Value::Nil,
            xs => Value::Table(lua.create_sequence_from(xs.iter().copied())?),
        };
        utf16_hex(&u, &mut hex);
        let [width, height, depth, italic] = metrics;
        let c: Table = make.call((g, width, height, depth, italic, unicode, hex.as_str()))?;
        if let Some(mc) = math.get(&code) {
            set_math_fields(lua, &c, mc, copy)?;
        }
        if let Some(list) = kerns.remove(&code) {
            let k = lua.create_table_with_capacity(0, list.len())?;
            for (right, x) in list {
                k.raw_set(right, num(x))?;
            }
            c.set("kerns", k)?;
        }
        if let Some(list) = ligatures.remove(&code) {
            let l = lua.create_table_with_capacity(0, list.len())?;
            for (right, lig) in list {
                let e = lua.create_table()?;
                e.raw_set("char", lig)?;
                if copy {
                    e.raw_set("type", 0)?;
                }
                l.raw_set(right, e)?;
            }
            c.set("ligatures", l)?;
        }
        t.raw_set(code, c)?;
    }
    Ok(t)
}

/// Sets `hex` to the `tounicode` field of a character with text `text`:
/// UTF-16 in hexadecimal. Observed: U+FFFD for no text and for private
/// characters.
pub(crate) fn utf16_hex(text: &[u32], hex: &mut String) {
    let private = |x: u32| (0xE000..=0xF8FF).contains(&x) || x >= 0xF0000;
    hex.clear();
    if text.iter().all(|&x| private(x)) {
        hex.push_str("FFFD");
        return;
    }
    let mut unit = |v: u32| {
        for shift in [12, 8, 4, 0] {
            let digit = char::from_digit(v >> shift & 0xF, 16).unwrap_or('0');
            hex.push(digit.to_ascii_uppercase());
        }
    };
    for &x in text {
        if x > 0xFFFF {
            let v = x - 0x10000;
            unit(0xD800 + (v >> 10));
            unit(0xDC00 + (v & 0x3FF));
        } else {
            unit(x);
        }
    }
}

/// A dimension of a font table: unrounded as luaotfload keeps it, or
/// rounded to scaled points as `font.getcopy` gives it.
fn scaled(x: f64, copy: bool) -> Value {
    if copy {
        Value::Integer(retex_font::texfont::round_sp(x).into())
    } else {
        Value::Number(x)
    }
}

/// Sets the MATH fields of character table `c` (observed): `next`,
/// `top_accent`, `vert_italic`, the assemblies `vert_variants` and
/// `horiz_variants`, and `mathkern`.
fn set_math_fields(
    lua: &Lua,
    c: &Table,
    mc: &retex_font::texfont::MathChar,
    copy: bool,
) -> mlua::Result<()> {
    if let Some(n) = mc.next {
        c.set("next", n)?;
    }
    if let Some(x) = mc.top_accent {
        c.set("top_accent", scaled(x, copy))?;
    }
    if let Some(x) = mc.vert_italic {
        c.set("vert_italic", scaled(x, copy))?;
    }
    for (key, parts) in [("vert_variants", &mc.vert), ("horiz_variants", &mc.horiz)] {
        let Some(parts) = parts else { continue };
        let list = lua.create_table()?;
        for p in parts {
            let e = lua.create_table()?;
            e.set("glyph", p.code)?;
            // Observed: a connector of 0 is an integer.
            e.set("start", scaled(p.start, copy || p.start == 0.0))?;
            e.set("end", scaled(p.end, copy || p.end == 0.0))?;
            e.set("advance", scaled(p.advance, copy))?;
            set_extender(&e, p.extender.into(), copy)?;
            list.push(e)?;
        }
        c.set(key, list)?;
    }
    if let Some(kerns) = &mc.kerns {
        let corners = kerns.iter().map(|k| {
            k.as_ref().map(|k| {
                let heights = k.heights.iter().map(|&h| scaled(h, copy)).collect();
                let values = k.values.iter().map(|&v| scaled(v, copy)).collect();
                (heights, values)
            })
        });
        set_math_kerns(lua, c, corners)?;
    }
    Ok(())
}

/// The `extender` field of an assembly part. Observed: luaotfload's
/// tables have it (1) for extenders only, LuaTeX's copies always.
pub(crate) fn set_extender(e: &Table, extender: i32, copy: bool) -> mlua::Result<()> {
    if extender != 0 || copy {
        e.set("extender", extender)?;
    }
    Ok(())
}

/// Sets the `mathkern` field of character table `c` from the heights and
/// kerns of its corners, in the order of [`retex_font::math::KERN_CORNERS`].
/// The last kern of a corner, which has no upper height, gets height 0
/// (observed).
pub(crate) fn set_math_kerns(
    lua: &Lua,
    c: &Table,
    corners: impl Iterator<Item = Option<(Vec<Value>, Vec<Value>)>>,
) -> mlua::Result<()> {
    let t = lua.create_table()?;
    for (name, corner) in retex_font::math::KERN_CORNERS.iter().zip(corners) {
        let Some((heights, values)) = corner else {
            continue;
        };
        let list = lua.create_table()?;
        let heights = heights
            .into_iter()
            .chain(std::iter::repeat(Value::Integer(0)));
        for (height, kern) in heights.zip(values) {
            let e = lua.create_table()?;
            e.set("height", height)?;
            e.set("kern", kern)?;
            list.push(e)?;
        }
        t.set(*name, list)?;
    }
    c.set("mathkern", t)
}

/// A layout table's script and language tags as luaotfload writes them:
/// lowercase, without trailing spaces (`DFLT` is `dflt`).
fn tag_name(t: retex_font::Tag) -> String {
    t.to_string().trim_end().to_ascii_lowercase()
}

/// For each lookup of `table`, the features that use it, in the order
/// of the feature list, each with its scripts and languages.
#[allow(clippy::type_complexity)]
fn lookup_features<S>(table: &LayoutTable<S>) -> Vec<Vec<(String, Vec<(String, String)>)>> {
    let mut out: Vec<Vec<(String, Vec<(String, String)>)>> = vec![Vec::new(); table.lookups.len()];
    for script in &table.scripts {
        let sname = tag_name(script.tag);
        let systems = script
            .default
            .iter()
            .map(|l| ("dflt".to_owned(), l))
            .chain(script.langs.iter().map(|(t, l)| (tag_name(*t), l)));
        for (lname, sys) in systems {
            for &fi in sys.required.iter().chain(&sys.features) {
                let Some(feature) = table.features.get(fi as usize) else {
                    continue;
                };
                let fname = tag_name(feature.tag);
                for &li in &feature.lookups {
                    let Some(slot) = out.get_mut(li as usize) else {
                        continue;
                    };
                    let entry = match slot.iter_mut().position(|(f, _)| *f == fname) {
                        Some(i) => &mut slot[i],
                        None => {
                            slot.push((fname.clone(), Vec::new()));
                            slot.last_mut().expect("just pushed")
                        }
                    };
                    entry.1.push((sname.clone(), lname.clone()));
                }
            }
        }
    }
    out
}

/// `{ feature = { script = { language = true } } }`.
fn features_table(lua: &Lua, feats: &[(String, Vec<(String, String)>)]) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for (f, pairs) in feats {
        let ft: Table = match t.raw_get::<Value>(f.as_str())? {
            Value::Table(x) => x,
            _ => {
                let x = lua.create_table()?;
                t.raw_set(f.as_str(), x.clone())?;
                x
            }
        };
        for (s, l) in pairs {
            let st: Table = match ft.raw_get::<Value>(s.as_str())? {
                Value::Table(x) => x,
                _ => {
                    let x = lua.create_table()?;
                    ft.raw_set(s.as_str(), x.clone())?;
                    x
                }
            };
            st.raw_set(l.as_str(), true)?;
        }
    }
    Ok(t)
}

/// The fontloader's name of a `GSUB` lookup type.
fn gsub_type(kind: u16) -> &'static str {
    match kind {
        1 => "gsub_single",
        2 => "gsub_multiple",
        3 => "gsub_alternate",
        4 => "gsub_ligature",
        5 => "gsub_context",
        6 => "gsub_contextchain",
        8 => "gsub_reversecontextchain",
        _ => "gsub_unknown",
    }
}

/// The coverage of a `GPOS` lookup's step and its format, as luaotfload
/// gives them (observed with Harano Aji, whose lookups have several
/// subtables, merged into one step, the first subtable taking a glyph):
/// for single adjustments (`single`), each character's (duplicates
/// included) values
/// `{xplacement, yplacement, xadvance, yadvance}`; for pair adjustments,
/// each first character's table of second characters, with the first
/// glyph's horizontal advance when that is all the lookup changes
/// (`move`), else `{first values, second values}` (`pair`, the second
/// left out when zero). Classes are expanded; the pairs of class 0 and
/// those with no adjustment are left out.
fn gpos_coverage(
    lua: &Lua,
    lookup: &retex_font::layout::Lookup<GposSubtable>,
    codes: &dyn Fn(u16) -> Vec<u32>,
    code: &dyn Fn(u16) -> Option<u32>,
) -> mlua::Result<(Table, Option<&'static str>)> {
    use retex_font::layout::ValueRecord;
    let cov = lua.create_table()?;
    let values = |v: &ValueRecord| -> mlua::Result<Table> {
        lua.create_sequence_from([
            i32::from(v.x_placement),
            i32::from(v.y_placement),
            i32::from(v.x_advance),
            i32::from(v.y_advance),
        ])
    };
    match lookup.kind {
        1 => {
            for st in &lookup.subtables {
                if let GposSubtable::Single {
                    coverage,
                    values: vs,
                } = st
                {
                    for (i, g) in coverage.glyphs().into_iter().enumerate() {
                        let v = if vs.len() == 1 { vs.first() } else { vs.get(i) };
                        let Some(v) = v else { continue };
                        for a in codes(g) {
                            if cov.raw_get::<Value>(a)?.is_nil() {
                                cov.raw_set(a, values(v)?)?;
                            }
                        }
                    }
                }
            }
            Ok((cov, Some("single")))
        }
        2 => {
            // All pairs, in subtable order.
            let mut pairs: Vec<(u16, u16, ValueRecord, ValueRecord)> = Vec::new();
            for st in &lookup.subtables {
                match st {
                    GposSubtable::PairGlyphs {
                        coverage,
                        sets,
                        pairs: ps,
                    } => {
                        for (k, g1) in coverage.glyphs().into_iter().enumerate() {
                            let Some(&(start, len)) = sets.get(k) else {
                                continue;
                            };
                            let set = ps
                                .get(start as usize..(start as usize).saturating_add(len as usize))
                                .unwrap_or(&[]);
                            for &(g2, v1, v2) in set {
                                pairs.push((g1, g2, v1, v2));
                            }
                        }
                    }
                    GposSubtable::PairClasses {
                        coverage,
                        class1,
                        class2,
                        class2_count,
                        values: vs,
                    } => {
                        let seconds = class_members(class2);
                        for g1 in coverage.glyphs() {
                            let c1 = usize::from(class1.get(g1));
                            for &(g2, c2) in &seconds {
                                let at = c1 * usize::from(*class2_count) + usize::from(c2);
                                if let Some(&(v1, v2)) = vs.get(at) {
                                    pairs.push((g1, g2, v1, v2));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            pairs.retain(|p| !(p.2.is_zero() && p.3.is_zero()));
            let moves = pairs.iter().all(|(_, _, v1, v2)| {
                v2.is_zero() && v1.x_placement == 0 && v1.y_placement == 0 && v1.y_advance == 0
            });
            for (g1, g2, v1, v2) in pairs {
                // Pairs are keyed by the glyphs' own codes, without the
                // duplicates (observed: U+232A but not U+3009).
                if let Some(a) = code(g1) {
                    let t = match cov.raw_get::<Value>(a)? {
                        Value::Table(t) => t,
                        _ => {
                            let t = lua.create_table()?;
                            cov.raw_set(a, &t)?;
                            t
                        }
                    };
                    if let Some(b) = code(g2)
                        && t.raw_get::<Value>(b)?.is_nil()
                    {
                        if moves {
                            t.raw_set(b, i32::from(v1.x_advance))?;
                        } else {
                            let pv = lua.create_table()?;
                            pv.raw_set(1, values(&v1)?)?;
                            if !v2.is_zero() {
                                pv.raw_set(2, values(&v2)?)?;
                            }
                            t.raw_set(b, pv)?;
                        }
                    }
                }
            }
            Ok((cov, Some(if moves { "move" } else { "pair" })))
        }
        _ => Ok((cov, None)),
    }
}

/// The glyphs of class definition `cd` in a class above 0, with it.
fn class_members(cd: &retex_font::layout::ClassDef) -> Vec<(u16, u16)> {
    use retex_font::layout::ClassDef;
    match cd {
        ClassDef::Empty => Vec::new(),
        ClassDef::Array { start, classes } => classes
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c > 0)
            .map(|(i, &c)| (start.wrapping_add(i as u16), c))
            .collect(),
        ClassDef::Ranges(r) => r
            .iter()
            .filter(|&&(s, e, c)| c > 0 && s <= e)
            .flat_map(|&(s, e, c)| (s..=e).map(move |g| (g, c)))
            .collect(),
    }
}

/// The fontloader's name of a `GPOS` lookup type.
fn gpos_type(kind: u16) -> &'static str {
    match kind {
        1 => "gpos_single",
        2 => "gpos_pair",
        3 => "gpos_cursive",
        4 => "gpos_mark2base",
        5 => "gpos_mark2ligature",
        6 => "gpos_mark2mark",
        7 => "gpos_context",
        8 => "gpos_contextchain",
        _ => "gpos_unknown",
    }
}

/// The lookups that luaotfload puts before a font's own (observed).
const BUILTIN_BEFORE: [(&str, &str); 7] = [
    ("rot13", "gsub_single"),
    ("collapse", "gsub_ligature"),
    ("collapse", "gsub_ligature"),
    ("tquo", "gsub_ligature"),
    ("tlig", "gsub_ligature"),
    ("tlig", "gsub_single"),
    ("trep", "gsub_single"),
];

/// Those after a font's own substitutions; `anum` is in some fonts only
/// (see [`retex_font::builtin_after`]).
const BUILTIN_AFTER: [(&str, &str); 4] = [
    ("anum", "gsub_single"),
    ("anum", "gsub_single"),
    ("!!??", "gsub_ligature"),
    ("!!??", "gsub_ligature"),
];

/// A sequence that is not from the font's file, without its coverage.
fn extra_sequence(
    lua: &Lua,
    name: &str,
    kind: &str,
    systems: Option<&retex_font::AddedSystems>,
) -> mlua::Result<Table> {
    let any = || vec![("*".to_owned(), "*".to_owned())];
    let systems = systems.map_or_else(any, |s| {
        s.iter()
            .flat_map(|(s, ls)| ls.iter().map(|l| (s.clone(), l.clone())))
            .collect()
    });
    let s = sequence(lua, "", 0, 0, kind, 0, &[(name.to_owned(), systems)])?;
    s.set("name", name)?;
    s.set("index", Value::Nil)?;
    s.set("chain", i32::from(kind == "gsub_contextchain"))?;
    let step = lua.create_table()?;
    step.set("coverage", lua.create_table()?)?;
    step.set("index", 1)?;
    s.set("steps", vec![step])?;
    s.set("nofsteps", 1)?;
    Ok(s)
}

/// The sequences added to the file of `lf`, in the order in which they
/// were added, each with its `position`: `{ sequence, position }`.
fn added_sequences(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    of_file(lua, lf, "added", |lua| lua.create_table())
}

/// Puts an added sequence at its position among the substitutions, or
/// among the kerns, which follow them (observed).
fn insert_sequence(sequences: &Table, added: &Table) -> mlua::Result<()> {
    let s: Table = added.raw_get(1)?;
    let is_gsub = |s: &Table| Ok::<_, mlua::Error>(s.get::<String>("type")?.starts_with("gsub"));
    let len = sequences.raw_len();
    let mut gsub = 0;
    while gsub < len && is_gsub(&sequences.raw_get(gsub + 1)?)? {
        gsub += 1;
    }
    let position = added.raw_get(2)?;
    let at = if is_gsub(&s)? {
        retex_font::added_index(position, gsub)
    } else {
        gsub + retex_font::added_index(position, len - gsub)
    };
    sequences.raw_insert(at as i64 + 1, s)
}

/// Adds a step of an added feature to the `sequences` of the file of `lf`,
/// for those who read them from now on.
pub(crate) fn add_sequence(
    lua: &Lua,
    lf: &LoadedFont,
    step: &retex_font::AddedStep,
) -> mlua::Result<()> {
    use retex_font::{AddedFeature as F, AddedLookup as L};
    let kind = match &step.feature {
        F::Kern(_) => "gpos_pair",
        F::Lookup(L::Substitution(_)) => "gsub_single",
        F::Lookup(L::Alternate(_)) => "gsub_alternate",
        F::Lookup(L::Multiple(_)) => "gsub_multiple",
        F::Lookup(L::Ligature(_)) => "gsub_ligature",
        F::Chain { .. } => "gsub_contextchain",
    };
    let added = lua.create_table()?;
    added.raw_set(
        1,
        extra_sequence(lua, &step.name, kind, step.systems.as_ref())?,
    )?;
    added.raw_set(2, step.position)?;
    added_sequences(lua, lf)?.push(&added)?;
    // The resources that exist already get it now.
    if let Some(r) = existing(lua, lf, "resources")? {
        insert_sequence(&r.get("sequences")?, &added)?;
    }
    Ok(())
}

/// `resources`: the CID ordering, the layout features and sequences, the
/// glyphs with several characters (`duplicates`), the variation
/// sequences (`variants`), the marks and the glyph names (`unicodes`).
/// Observed: the fonts of a file have the same table.
pub(crate) fn resources(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    of_file(lua, lf, "resources", |lua| build_resources(lua, lf))
}

fn build_resources(lua: &Lua, lf: &LoadedFont) -> mlua::Result<Table> {
    let file = &lf.file;
    let code = |g: u16| lf.tex.code_of_glyph(g);
    // All the codes of each glyph: its characters (the duplicates
    // included, observed in the coverages), or its private code.
    let mut by_glyph: std::collections::HashMap<u16, Vec<u32>> = Default::default();
    for &(c, g) in &file.cmap.mappings {
        by_glyph.entry(g).or_default().push(c);
    }
    let codes = |g: u16| -> Vec<u32> {
        match by_glyph.get(&g) {
            Some(v) => v.clone(),
            None => code(g).into_iter().collect(),
        }
    };
    let r = lua.create_table()?;
    r.set("filename", retex_kpath::kpse_path(&lf.tex.path))?;
    // cidinfo, from the CFF ROS operator.
    if let Some(cff) = file.cff.as_ref().filter(|c| c.is_cid)
        && let Some(ros) = cff.top.get(retex_font::cff::dict::op::ROS)
        && ros.len() >= 3
    {
        let s = |i: usize| cff.string(ros[i].as_i32() as u16).map(str::to_owned);
        let c = lua.create_table()?;
        if let (Some(reg), Some(ord)) = (s(0), s(1)) {
            c.set("registry", reg)?;
            c.set("ordering", ord)?;
            c.set("supplement", ros[2].as_i32())?;
            r.set("cidinfo", c)?;
        }
    }
    // features and sequences.
    let features = lua.create_table()?;
    let sequences = lua.create_table()?;
    let mut index = 0;
    // Luaotfload's own lookups are before and after the font's, but for
    // HarfBuzz.
    let node = lf.request.mode != retex_font::Mode::Harf;
    if node {
        for (name, kind) in BUILTIN_BEFORE {
            sequences.push(extra_sequence(lua, name, kind, None)?)?;
        }
    }
    if let Some(gsub) = &file.gsub {
        let lf_feats = lookup_features(gsub);
        let all = lua.create_table()?;
        for (li, feats) in lf_feats.iter().enumerate() {
            if feats.is_empty() {
                continue;
            }
            merge_features(lua, &all, feats)?;
            index += 1;
            let lookup = &gsub.lookups[li];
            let s = sequence(
                lua,
                "s_s",
                li,
                index,
                gsub_type(lookup.kind),
                lookup.flag,
                feats,
            )?;
            let step = lua.create_table()?;
            let cov = lua.create_table()?;
            for st in &lookup.subtables {
                match st {
                    GsubSubtable::SingleDelta { coverage, delta } => {
                        for g in coverage.glyphs() {
                            let to = (g as i32 + i32::from(*delta)).rem_euclid(65536) as u16;
                            let Some(b) = code(to) else { continue };
                            for a in codes(g) {
                                if cov.raw_get::<Value>(a)?.is_nil() {
                                    cov.raw_set(a, b)?;
                                }
                            }
                        }
                    }
                    GsubSubtable::SingleList {
                        coverage,
                        substitutes,
                    } => {
                        for (i, g) in coverage.glyphs().into_iter().enumerate() {
                            let Some(b) = substitutes.get(i).and_then(|&s| code(s)) else {
                                continue;
                            };
                            for a in codes(g) {
                                if cov.raw_get::<Value>(a)?.is_nil() {
                                    cov.raw_set(a, b)?;
                                }
                            }
                        }
                    }
                    GsubSubtable::Multiple {
                        coverage,
                        sequences: seqs,
                    }
                    | GsubSubtable::Alternate {
                        coverage,
                        alternates: seqs,
                    } => {
                        for (i, g) in coverage.glyphs().into_iter().enumerate() {
                            let list: Vec<u32> = seqs
                                .get(i)
                                .map(|s| s.iter().filter_map(|&x| code(x)).collect())
                                .unwrap_or_default();
                            for a in codes(g) {
                                if cov.raw_get::<Value>(a)?.is_nil() {
                                    cov.raw_set(a, list.clone())?;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            step.set("coverage", cov)?;
            step.set("index", index)?;
            s.set("steps", vec![step])?;
            s.set("nofsteps", 1)?;
            sequences.push(s)?;
        }
        features.set("gsub", all)?;
    }
    if node {
        let skip = BUILTIN_AFTER.len() - retex_font::builtin_after(file);
        for (name, kind) in &BUILTIN_AFTER[skip..] {
            sequences.push(extra_sequence(lua, name, kind, None)?)?;
        }
    }
    if let Some(gpos) = &file.gpos {
        let lf_feats = lookup_features(gpos);
        let all = lua.create_table()?;
        for (li, feats) in lf_feats.iter().enumerate() {
            if feats.is_empty() {
                continue;
            }
            merge_features(lua, &all, feats)?;
            index += 1;
            let lookup = &gpos.lookups[li];
            let s = sequence(
                lua,
                "p_s",
                li,
                index,
                gpos_type(lookup.kind),
                lookup.flag,
                feats,
            )?;
            let step = lua.create_table()?;
            let (cov, format) = gpos_coverage(lua, lookup, &codes, &code)?;
            step.set("coverage", cov)?;
            if let Some(f) = format {
                step.set("format", f)?;
            }
            // Observed: the steps of GPOS sequences are numbered from 1.
            step.set("index", 1)?;
            s.set("steps", vec![step])?;
            s.set("nofsteps", 1)?;
            sequences.push(s)?;
        }
        features.set("gpos", all)?;
    }
    r.set("features", features)?;
    if node {
        for step in added_sequences(lua, lf)?.sequence_values::<Table>() {
            insert_sequence(&sequences, &step?)?;
        }
    }
    r.set("sequences", sequences)?;
    // duplicates: the first code of a glyph with the others.
    let duplicates = lua.create_table()?;
    for (&g, all) in &by_glyph {
        let Some(first) = code(g) else { continue };
        let others: Vec<u32> = all.iter().copied().filter(|&c| c != first).collect();
        if others.is_empty() {
            continue;
        }
        let d = lua.create_table()?;
        for c in others {
            d.raw_set(c, true)?;
        }
        duplicates.raw_set(first, d)?;
    }
    r.set("duplicates", duplicates)?;
    // variants: { selector = { base = code } }.
    let variants = lua.create_table()?;
    for (&(base, selector), &g) in &file.cmap.variations {
        let Some(c) = code(g) else { continue };
        let t: Table = match variants.raw_get::<Value>(selector)? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table()?;
                variants.raw_set(selector, t.clone())?;
                t
            }
        };
        t.raw_set(base, c)?;
    }
    r.set("variants", variants)?;
    // marks: the glyphs of GDEF class 3.
    let marks = lua.create_table()?;
    if let Some(gdef) = &file.gdef {
        for g in 0..file.num_glyphs {
            if gdef.glyph_class.get(g) == 3
                && let Some(c) = code(g)
            {
                marks.raw_set(c, true)?;
            }
        }
    }
    r.set("marks", marks)?;
    let unicodes = lua.create_table()?;
    for g in 0..file.num_glyphs {
        if let (Some(name), Some(c)) = (file.glyph_name(g), code(g)) {
            unicodes.set(name, c)?;
        }
    }
    r.set("unicodes", unicodes)?;
    Ok(r)
}

/// Adds a lookup's features to `resources.features.gsub` (or `gpos`).
fn merge_features(
    lua: &Lua,
    all: &Table,
    feats: &[(String, Vec<(String, String)>)],
) -> mlua::Result<()> {
    let t = features_table(lua, feats)?;
    for pair in t.pairs::<String, Table>() {
        let (f, scripts) = pair?;
        let ft: Table = match all.raw_get::<Value>(f.as_str())? {
            Value::Table(x) => x,
            _ => {
                all.raw_set(f.as_str(), scripts)?;
                continue;
            }
        };
        for pair in scripts.pairs::<String, Table>() {
            let (s, langs) = pair?;
            let st: Table = match ft.raw_get::<Value>(s.as_str())? {
                Value::Table(x) => x,
                _ => {
                    ft.raw_set(s.as_str(), langs)?;
                    continue;
                }
            };
            for pair in langs.pairs::<String, bool>() {
                let (l, v) = pair?;
                st.raw_set(l, v)?;
            }
        }
    }
    let _ = lua;
    Ok(())
}

/// A sequence (lookup) without its steps.
fn sequence(
    lua: &Lua,
    prefix: &str,
    lookup: usize,
    index: usize,
    kind: &str,
    flag: u16,
    feats: &[(String, Vec<(String, String)>)],
) -> mlua::Result<Table> {
    let s = lua.create_table()?;
    s.set("name", format!("{prefix}_{lookup}"))?;
    s.set("index", index)?;
    s.set("type", kind)?;
    s.set(
        "order",
        feats.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>(),
    )?;
    s.set("features", features_table(lua, feats)?)?;
    // Lookup flags: ignore marks, base glyphs and ligatures, mark
    // attachment type.
    s.set(
        "flags",
        vec![
            flag & 0x8 != 0,
            flag & 0x2 != 0,
            flag & 0x4 != 0,
            flag & 0xff00 != 0,
        ],
    )?;
    s.set("skiphash", false)?;
    Ok(s)
}

/// `specification`: the request as the fontloader's `analyze` reads it,
/// resolved (observed in lualatex, luaotfload 3.29): `name`, `filename`,
/// `resolved` and `forcedname` are the file's path, `forced` its
/// extension, and `hash` the path and the normal features. None without
/// the fontloader's `analyze`.
pub(crate) fn specification(lua: &Lua, lf: &LoadedFont, size: i64) -> mlua::Result<Option<Table>> {
    let analyze = lua
        .globals()
        .get::<Option<Table>>("fonts")?
        .and_then(|f| f.get::<Option<Table>>("definers").ok().flatten())
        .and_then(|d| d.get::<Option<mlua::Function>>("analyze").ok().flatten());
    let Some(analyze) = analyze else {
        return Ok(None);
    };
    let Some(spec) = analyze.call::<Option<Table>>((lf.request.raw.as_str(), size))? else {
        return Ok(None);
    };
    let path = retex_kpath::kpse_path(&lf.tex.path);
    for k in ["name", "filename", "resolved", "forcedname"] {
        spec.set(k, path.as_str())?;
    }
    let ext = std::path::Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("otf")
        .to_ascii_lowercase();
    spec.set("forced", ext)?;
    let mut normal = Vec::new();
    if let Some(n) = spec
        .get::<Option<Table>>("features")?
        .and_then(|f| f.get::<Option<Table>>("normal").ok().flatten())
    {
        for pair in n.pairs::<String, Value>() {
            let (k, v) = pair?;
            let v = match v {
                Value::Boolean(b) => b.to_string(),
                Value::Integer(i) => i.to_string(),
                Value::Number(x) => x.to_string(),
                Value::String(s) => s.to_string_lossy(),
                _ => continue,
            };
            normal.push(format!("{k}={v}"));
        }
    }
    normal.sort();
    spec.set("hash", format!("{path} @ normal:{}", normal.join("+")))?;
    Ok(Some(spec))
}
