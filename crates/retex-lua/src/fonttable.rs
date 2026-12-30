//! Converting LuaTeX font tables (as returned by `define_font` callbacks
//! or `font.define`) into engine fonts (LuaTeX manual chapter 6).

use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, Table, Value};
use retex_engine::Engine;
use retex_engine::fonts::{
    CharMetrics, ExtPart, FontInfo, FontKind, LEFT_BOUNDARY, LigKernStep, LigOp, MathCharInfo,
    MathKern, PacketCommand, RIGHT_BOUNDARY, VirtualFont,
};

/// The integer nearest to `x`, halves rounded up; a number that does not
/// fit gives the smallest one (observed for all numbers of font tables).
pub(crate) fn rounded(x: f64) -> i32 {
    exact_rounded(x).unwrap_or(i32::MIN)
}

/// [`rounded`], or nothing for a number that does not fit.
fn exact_rounded(x: f64) -> Option<i32> {
    let r = (x + 0.5).floor();
    (f64::from(i32::MIN)..=f64::from(i32::MAX))
        .contains(&r)
        .then_some(r as i32)
}

/// `v` if it is a number. Observed: in the fields of a font table a
/// string is not one, even `"12"`, and counts as no value, as all other
/// types do.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Integer(n) => Some(*n as f64),
        Value::Number(x) => Some(*x),
        _ => None,
    }
}

/// Field `key` of `t` as a number of scaled points: a float is rounded
/// (observed), anything but a number is nothing.
fn dimen(t: &Table, key: &str) -> mlua::Result<Option<i32>> {
    Ok(number(&t.get::<Value>(key)?).map(rounded))
}

/// A kern or a math constant: Lua's conversion of strings applies, and
/// what is no number is 0 (observed).
fn coerced(lua: &Lua, v: Value) -> i32 {
    lua.coerce_number(v).ok().flatten().map_or(0, rounded)
}

/// Field `key` of `t` as the number of a character: nothing if negative
/// (observed).
fn character(t: &Table, key: &str) -> mlua::Result<Option<u32>> {
    Ok(dimen(t, key)?.and_then(|c| u32::try_from(c).ok()))
}

/// Field `key` of `t` if it is a table; other values count as none
/// (observed).
fn subtable(t: &Table, key: &str) -> mlua::Result<Option<Table>> {
    Ok(match t.get::<Value>(key)? {
        Value::Table(t) => Some(t),
        _ => None,
    })
}

/// The type of a ligature, by its number (7 bits are kept) or its name
/// (observed).
fn ligature_type(v: &Value) -> u8 {
    const NAMES: [(&[u8], u8); 9] = [
        (b"=:", 0),
        (b"=:|", 1),
        (b"|=:", 2),
        (b"|=:|", 3),
        (b"", 4),
        (b"=:|>", 5),
        (b"|=:>", 6),
        (b"|=:|>", 7),
        (b"|=:|>>", 11),
    ];
    match v {
        Value::Integer(n) => (*n & 0x7F) as u8,
        Value::String(s) => NAMES
            .iter()
            .find(|(n, _)| *n == s.as_bytes().as_ref())
            .map_or(0, |&(_, op)| op),
        _ => 0,
    }
}

/// A font read from a Lua table.
pub struct LuaFont {
    pub info: FontInfo,
    /// Whether the table has a table of `characters`.
    pub has_characters: bool,
    /// LuaTeX's warnings about fields that are ignored.
    pub warnings: Vec<String>,
}

impl LuaFont {
    /// Adds the font to the engine's and gives its number, with LuaTeX's
    /// warnings.
    pub fn register(self, e: &mut Engine) -> u32 {
        self.warn(e);
        let f = e.register_font(self.info);
        e.check_lua_loaded_font(f, self.has_characters);
        f
    }

    /// Writes the warnings about ignored fields.
    pub fn warn(&self, e: &mut Engine) {
        for w in &self.warnings {
            e.luatex_warning("font", w);
        }
    }
}

/// Builds a font from a Lua font table.
pub fn font_from_table(lua: &Lua, t: &Table) -> mlua::Result<LuaFont> {
    let mut warnings = Vec::new();
    let info = read_font(lua, t, true, &mut warnings)?;
    let has_characters = subtable(t, "characters")?.is_some();
    Ok(LuaFont {
        info,
        has_characters,
        warnings,
    })
}

/// [`font_from_table`], or without the characters.
fn read_font(
    lua: &Lua,
    t: &Table,
    with_characters: bool,
    warnings: &mut Vec<String>,
) -> mlua::Result<FontInfo> {
    let mut info = FontInfo::null();
    if let Value::String(s) = t.get::<Value>("name")? {
        info.name = s.as_bytes().to_vec();
    }
    info.size = dimen(t, "size")?.unwrap_or(655360);
    // LuaTeX's default design size is 10pt, whatever the size.
    info.design_size = dimen(t, "designsize")?.unwrap_or(655360);
    info.checksum = number(&t.get::<Value>("checksum")?).map_or(0, |x| (x + 0.5) as i64 as u32);
    let mut params = vec![0; 8];
    // stretch, shrink and step replace a later \expandglyphsinfont.
    if let (Some(st), Some(sh), Some(sp)) =
        (dimen(t, "stretch")?, dimen(t, "shrink")?, dimen(t, "step")?)
        && (st > 0 || sh > 0)
        && sp > 0
    {
        info.expansion = Some(retex_engine::expansion::FontExpansion {
            stretch: st,
            shrink: sh,
            step: sp,
        });
    }
    if let Some(p) = subtable(t, "parameters")? {
        let names = [
            "slant",
            "space",
            "space_stretch",
            "space_shrink",
            "x_height",
            "quad",
            "extra_space",
        ];
        for (i, n) in names.iter().enumerate() {
            if let Some(v) = dimen(&p, n)? {
                params[i + 1] = v;
            } else if let Some(v) = number(&p.get::<Value>(i as i64 + 1)?) {
                params[i + 1] = rounded(v);
            }
        }
        // The dimensions after the seventh have numbers (cmex10's).
        let mut k = names.len() + 1;
        while let Some(v) = number(&p.get::<Value>(k)?) {
            params.push(rounded(v));
            k += 1;
        }
    }
    info.params = params;
    if with_characters {
        read_characters(lua, t, &mut info, warnings)?;
    }
    if let Some(mc) = subtable(t, "MathConstants")? {
        let mut m = retex_engine::fonts::MathConstants::new();
        for pair in mc.pairs::<Value, Value>() {
            let (k, v) = pair?;
            if let Value::String(k) = k {
                m.insert(k.to_string_lossy(), coerced(lua, v));
            }
        }
        // `font.read_tfm` gives an empty table, which does not make a
        // font an OpenType math font.
        if !m.is_empty() {
            info.math_constants = Some(std::rc::Rc::new(m));
        }
    }
    // Observed: 0 for a value that is no number.
    let special = |key: &str| -> mlua::Result<i32> {
        Ok(match t.get::<Value>(key)? {
            Value::Nil => i32::MIN,
            v => number(&v).map_or(0, rounded),
        })
    };
    info.hyphen_char = special("hyphenchar")?;
    info.vertical = is_vertical(t);
    info.skew_char = special("skewchar")?;
    info.kind = FontKind::OpenType;
    Ok(info)
}

/// The code of a key of a `characters`, `kerns` or `ligatures` table: a
/// character, or one of the boundaries, which have names. Observed: the
/// lower 32 bits of an integer count, and a float is 0.
fn char_code(k: &Value) -> Option<u32> {
    match k {
        Value::Integer(c) => u32::try_from(*c as i32).ok(),
        Value::Number(_) => Some(0),
        Value::String(s) if s.as_bytes() == b"left_boundary" => Some(LEFT_BOUNDARY),
        Value::String(s) if s.as_bytes() == b"right_boundary" => Some(RIGHT_BOUNDARY),
        _ => None,
    }
}

/// The ligature of table `v`; nothing if it is no table or has no
/// character. Observed: -1, LuaTeX's mark of no character, is none.
fn ligature(v: &Value) -> mlua::Result<Option<LigOp>> {
    let Value::Table(t) = v else {
        return Ok(None);
    };
    let Some(chr) = dimen(t, "char")?.filter(|&c| c != -1) else {
        return Ok(None);
    };
    Ok(Some(LigOp::Lig {
        op: ligature_type(&t.get::<Value>("type")?),
        chr: chr as u32,
    }))
}

/// Reads the `characters` of font table `t` into `info`, each replacing
/// the character `info` has there, if any.
fn read_characters(
    lua: &Lua,
    t: &Table,
    info: &mut FontInfo,
    warnings: &mut Vec<String>,
) -> mlua::Result<()> {
    let Some(cs) = subtable(t, "characters")? else {
        return Ok(());
    };
    let font = String::from_utf8_lossy(&info.name).into_owned();
    // Observed: nothing for the left boundary.
    let mut warn = |c: u32, field: &str| {
        if c != LEFT_BOUNDARY {
            warnings.push(format!(
                "lua-loaded font {font} char U+{c:X} has an invalid {field} field"
            ));
        }
    };
    let mut math = info
        .math_chars
        .take()
        .map_or_else(HashMap::new, |m| (*m).clone());
    for pair in cs.pairs::<Value, Value>() {
        let (Some(c), Value::Table(ct)) =
            (pair.as_ref().ok().and_then(|p| char_code(&p.0)), pair?.1)
        else {
            continue;
        };
        if c == RIGHT_BOUNDARY {
            info.right_boundary = Some(c);
        }
        if c != LEFT_BOUNDARY && c != RIGHT_BOUNDARY {
            info.chars.insert(
                c,
                CharMetrics {
                    width: dimen(&ct, "width")?.unwrap_or(0),
                    height: dimen(&ct, "height")?.unwrap_or(0),
                    depth: dimen(&ct, "depth")?.unwrap_or(0),
                    italic: dimen(&ct, "italic")?.unwrap_or(0),
                    index: character(&ct, "index")?.unwrap_or(c),
                },
            );
        }
        // `\lpcode`, `\rpcode` and `\efcode`.
        for (codes, key) in info.char_codes.iter_mut().zip(CODE_FIELDS) {
            match dimen(&ct, key)? {
                Some(v) => codes.insert(c, v),
                None => codes.remove(&c),
            };
        }
        let mc = math_fields(&ct)?;
        // The warnings are in LuaTeX's order.
        if mc.vert.is_none() && subtable(&ct, "extensible")?.is_some() {
            warn(c, "extensible");
        }
        // `kerns[next]` and `ligatures[next] = { char, type }`.
        let mut steps = Vec::new();
        if let Some(k) = subtable(&ct, "kerns")? {
            let mut entries = false;
            for pair in k.pairs::<Value, Value>() {
                let (next, amount) = pair?;
                entries = true;
                let Some(next) = char_code(&next) else {
                    warn(c, "kern");
                    continue;
                };
                steps.push(LigKernStep {
                    next,
                    op: LigOp::Kern(coerced(lua, amount)),
                });
            }
            if entries && steps.is_empty() {
                warn(c, "kerns");
            }
        }
        if let Some(l) = subtable(&ct, "ligatures")? {
            let mut entries = false;
            let kerns = steps.len();
            for pair in l.pairs::<Value, Value>() {
                let (next, lt) = pair?;
                entries = true;
                let Some(op) = ligature(&lt)? else {
                    warn(c, "ligature");
                    continue;
                };
                let Some(next) = char_code(&next) else {
                    warn(c, "ligature");
                    continue;
                };
                steps.push(LigKernStep { next, op });
            }
            if entries && steps.len() == kerns {
                warn(c, "ligatures");
            }
        }
        if steps.iter().any(|s| s.next == RIGHT_BOUNDARY) {
            info.right_boundary = Some(RIGHT_BOUNDARY);
        }
        info.lig_kern.remove(&c);
        if !steps.is_empty() {
            // A ligature comes before a kern with the same character.
            steps.sort_by_key(|st| (st.next, matches!(st.op, LigOp::Kern(_))));
            info.lig_kern.insert(c, steps.into_boxed_slice());
        }
        math.remove(&c);
        if mc != MathCharInfo::default() {
            math.insert(c, mc);
        }
    }
    info.math_chars = (!math.is_empty()).then(|| Rc::new(math));
    Ok(())
}

/// The math fields of character table `ct`: `next`, `top_accent`,
/// `vert_italic`, `mathkern`, `vert_variants` and `horiz_variants`, or
/// the `extensible` recipe of a traditional font, which stands for
/// vertical parts without connectors (observed in what `font.getcopy`
/// gives back).
fn math_fields(ct: &Table) -> mlua::Result<MathCharInfo> {
    // Observed: the list of parts ends at the first entry that is no
    // table. The glyph and the extender are kept as they are, signed.
    let parts = |key: &str| -> mlua::Result<Option<Rc<[ExtPart]>>> {
        let Some(list) = subtable(ct, key)? else {
            return Ok(None);
        };
        let mut out = Vec::new();
        for p in list.sequence_values::<Value>() {
            let Value::Table(p) = p? else {
                break;
            };
            out.push(ExtPart {
                code: dimen(&p, "glyph")?.unwrap_or(0) as u32,
                start: dimen(&p, "start")?.unwrap_or(0),
                end: dimen(&p, "end")?.unwrap_or(0),
                advance: dimen(&p, "advance")?.unwrap_or(0),
                extender: dimen(&p, "extender")?.unwrap_or(0),
            });
        }
        Ok((!out.is_empty()).then(|| out.into()))
    };
    let mut vert = parts("vert_variants")?;
    if vert.is_none()
        && let Some(e) = subtable(ct, "extensible")?
    {
        let piece = |key: &str| dimen(&e, key).map(|c| c.unwrap_or(0) as u32);
        let recipe = [piece("top")?, piece("mid")?, piece("bot")?, piece("rep")?];
        // Observed: here, not in a TFM file, 0 is no repeated piece.
        let kept: Vec<ExtPart> = ExtPart::from_recipe(recipe)
            .iter()
            .filter(|p| p.code != 0)
            .copied()
            .collect();
        vert = (!kept.is_empty()).then(|| kept.into());
    }
    let mut kerns: retex_engine::fonts::MathKerns = Default::default();
    if let Some(mk) = subtable(ct, "mathkern")? {
        for (slot, name) in kerns.iter_mut().zip(retex_font::math::KERN_CORNERS) {
            let Some(list) = subtable(&mk, name)? else {
                continue;
            };
            let mut k = MathKern::default();
            for e in list.sequence_values::<Value>() {
                let Value::Table(e) = e? else {
                    continue;
                };
                let field = |key: &str| -> mlua::Result<Option<i32>> {
                    Ok(number(&e.get::<Value>(key)?).and_then(exact_rounded))
                };
                // Observed: an entry without one of the two is skipped.
                if let (Some(height), Some(kern)) = (field("height")?, field("kern")?) {
                    k.heights.push(height);
                    k.values.push(kern);
                }
            }
            // The last kern applies from the height before it up; its own
            // height changes nothing and is kept for `font.getcopy`.
            if !k.values.is_empty() {
                *slot = Some(k);
            }
        }
    }
    Ok(MathCharInfo {
        next: character(ct, "next")?,
        // Observed: the smallest number is LuaTeX's mark of no accent.
        top_accent: dimen(ct, "top_accent")?.filter(|&x| x != i32::MIN),
        vert,
        horiz: parts("horiz_variants")?,
        kerns: kerns.iter().any(Option::is_some).then(|| Rc::new(kerns)),
        vert_italic: dimen(ct, "vert_italic")?,
    })
}

/// The fields of a character table with its `\lpcode`, `\rpcode` and
/// `\efcode`, in the order of `FontInfo::char_codes`.
pub(crate) const CODE_FIELDS: [&str; 3] =
    ["left_protruding", "right_protruding", "expansion_factor"];

/// Gives font `f` what a font feature defined in Lua changed in its table
/// `t`: the characters' dimensions, protrusion and packets, the
/// parameters and the expansion.
pub(crate) fn update_font(lua: &Lua, t: &Table, f: u32) -> mlua::Result<()> {
    // The characters are in the table once something has read them.
    let touched = !t.raw_get::<Value>("characters")?.is_nil();
    let new = read_font(lua, t, touched, &mut Vec::new())?;
    apply(lua, t, f, new, touched)
}

/// Gives font `f` what the `luaotfload.patch_font` callbacks changed in
/// its table `t`: what [`update_font`] gives, and the characters added,
/// their text, kerns, ligatures and math data, and the math constants.
pub(crate) fn patch_font(lua: &Lua, t: &Table, f: u32) -> mlua::Result<()> {
    let touched = !t.raw_get::<Value>("characters")?.is_nil();
    let mut new = read_font(lua, t, touched, &mut Vec::new())?;
    let lf = crate::with_engine(lua, |e| crate::luaotfload::loaded_font(e, f))?;
    let texts = if touched {
        changed_texts(t, lf.as_deref())?
    } else {
        HashMap::new()
    };
    if let Some(lf) = &lf {
        new.lig_kern = changed_lig_kern(&new, lf);
    }
    crate::with_engine(lua, |e| {
        let fi = &mut e.fonts.fonts[f as usize];
        if touched {
            for (&c, &m) in &new.chars {
                fi.chars.entry(c).or_insert(m);
            }
            fi.lig_kern = std::mem::take(&mut new.lig_kern);
            if fi.math_chars != new.math_chars {
                fi.math_chars = new.math_chars.take();
            }
            fi.tounicode = (!texts.is_empty()).then(|| Rc::new(texts));
        }
        if new.math_constants.is_some() && fi.math_constants != new.math_constants {
            fi.math_constants = new.math_constants.take();
        }
    })?;
    apply(lua, t, f, new, touched)
}

/// The kerns and ligatures of `new`, read from the font's table, that are
/// not the shaper's of `lf` (the table has these in base mode, and none in
/// the other modes). They replace the shaper's: it adds no kern where the
/// list has one, even of 0, which is what a kern taken out becomes.
fn changed_lig_kern(
    new: &FontInfo,
    lf: &retex_font::LoadedFont,
) -> retex_engine::fonts::LigKernMap {
    let mut kerns = lf.base_kerns();
    let ligatures = lf.base_ligatures();
    let mut out = retex_engine::fonts::LigKernMap::default();
    for (&c, steps) in &new.lig_kern {
        let mut own: HashMap<u32, i32> = kerns
            .remove(&c)
            .into_iter()
            .flatten()
            .map(|(next, k)| (next, rounded(k)))
            .collect();
        let mut changed: Vec<LigKernStep> = steps
            .iter()
            .filter_map(|s| {
                let op = match s.op {
                    LigOp::Kern(k) => {
                        if k == own.remove(&s.next).unwrap_or(0) {
                            return None;
                        }
                        s.op
                    }
                    LigOp::Lig { op, chr } => {
                        let old = ligatures.get(&c).and_then(|l| l.get(&s.next));
                        if op == 0 && old == Some(&chr) {
                            return None;
                        }
                        s.op
                    }
                };
                Some(LigKernStep { next: s.next, op })
            })
            .collect();
        // Those taken out of the table.
        changed.extend(
            own.into_iter()
                .filter(|o| o.1 != 0)
                .map(|(next, _)| LigKernStep {
                    next,
                    op: LigOp::Kern(0),
                }),
        );
        if !changed.is_empty() {
            changed.sort_by_key(|s| (s.next, matches!(s.op, LigOp::Kern(_))));
            out.insert(c, changed.into_boxed_slice());
        }
    }
    out
}

/// The texts of the characters of table `t` whose `tounicode` is not that
/// of font `lf` (LuaTeX manual: UTF-16 in hexadecimal, a character's
/// number, or a table of numbers).
fn changed_texts(
    t: &Table,
    lf: Option<&retex_font::LoadedFont>,
) -> mlua::Result<HashMap<u32, Vec<u32>>> {
    let mut out = HashMap::new();
    let (Some(lf), Some(cs)) = (lf, subtable(t, "characters")?) else {
        return Ok(out);
    };
    let mut own = String::new();
    for pair in cs.pairs::<Value, Value>() {
        let (Value::Integer(c), Value::Table(ct)) = pair? else {
            continue;
        };
        let Ok(c) = u32::try_from(c) else { continue };
        let number = |v: &Value| match v {
            Value::Integer(n) => u32::try_from(*n).ok(),
            _ => None,
        };
        let text = match ct.raw_get::<Value>("tounicode")? {
            Value::String(s) => {
                let s = s.as_bytes();
                crate::otfdata::utf16_hex(&lf.tex.tounicode(c), &mut own);
                if *s == *own.as_bytes() {
                    continue;
                }
                let units: Vec<u16> = s
                    .chunks(4)
                    .map_while(|h| u16::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())
                    .collect();
                char::decode_utf16(units)
                    .map(|c| c.map_or(0xFFFD, u32::from))
                    .collect()
            }
            Value::Table(l) => l
                .sequence_values::<Value>()
                .filter_map(|v| number(&v.ok()?))
                .collect(),
            v => number(&v).into_iter().collect::<Vec<u32>>(),
        };
        if !text.is_empty() && text != lf.tex.tounicode(c) {
            out.insert(c, text);
        }
    }
    Ok(out)
}

/// Gives font `f` the dimensions, codes, parameters, expansion and
/// packets of `new`, read from table `t`; `touched`: with its characters.
fn apply(lua: &Lua, t: &Table, f: u32, new: FontInfo, touched: bool) -> mlua::Result<()> {
    crate::with_engine(lua, |e| {
        let fi = &mut e.fonts.fonts[f as usize];
        for (c, m) in &new.chars {
            if let Some(old) = fi.chars.get_mut(c) {
                *old = CharMetrics {
                    index: old.index,
                    ..*m
                };
            }
        }
        if touched {
            fi.char_codes = new.char_codes;
            fi.amended = true;
        }
        fi.expansion = new.expansion.or(fi.expansion);
        for (old, v) in fi.params.iter_mut().zip(&new.params).skip(1) {
            *old = *v;
        }
        e.fonts.invalidate_dense(f);
    })?;
    if touched {
        attach_commands(lua, t, f)?;
    }
    Ok(())
}

/// `font.addcharacters(f, t)`: adds the characters of table `t` to font
/// `f`, replacing those it has. A `fonts` table replaces the local fonts
/// of its virtual characters (observed).
pub fn add_characters(lua: &Lua, t: &Table, f: u32) -> mlua::Result<()> {
    // The engine is lent to Lua: the font is changed in a copy, as
    // reading the table can run Lua code.
    let mut info = crate::with_engine(lua, |e| e.font(f).clone())?;
    let mut warnings = Vec::new();
    read_characters(lua, t, &mut info, &mut warnings)?;
    info.amended = true;
    crate::with_engine(lua, |e| {
        let frozen = e.font(f).frozen;
        e.fonts.fonts[f as usize] = FontInfo { frozen, ..info };
        e.fonts.invalidate_dense(f);
        for w in &warnings {
            e.luatex_warning("font", w);
        }
    })?;
    attach_commands(lua, t, f)
}

/// Makes font `f`, defined from Lua table `t`, a virtual font if some of
/// its characters have `commands` (LuaTeX manual, "Virtual fonts"): loads
/// the fonts of its `fonts` table (by default the font itself) and
/// attaches the packets. Runs with the engine lent to Lua.
pub fn attach_commands(lua: &Lua, t: &Table, f: u32) -> mlua::Result<()> {
    let Some(cs) = subtable(t, "characters")? else {
        return Ok(());
    };
    // A font that is virtual already (`font.addcharacters`) keeps its
    // other characters and, without a `fonts` table, its local fonts.
    let (old, size) = crate::with_engine(lua, |e| (e.font(f).vf.clone(), e.font(f).size))?;
    let mut packets: HashMap<u32, Box<[PacketCommand]>, retex_engine::hash::FastHash> = old
        .as_ref()
        .map_or_else(HashMap::default, |v| v.packets.clone());
    let mut changed = false;
    for pair in cs.pairs::<Value, Value>() {
        let (Value::Integer(c), Value::Table(ct)) = pair? else {
            continue;
        };
        if let Some(cmds) = subtable(&ct, "commands")? {
            packets.insert(c as u32, packet(lua, &cmds, size)?.into_boxed_slice());
            changed = true;
        } else {
            changed |= packets.remove(&(c as u32)).is_some();
        }
    }
    if !changed {
        return Ok(());
    }
    let mut fonts = Vec::new();
    match subtable(t, "fonts")? {
        Some(ft) => {
            for entry in ft.sequence_values::<Value>() {
                let Value::Table(entry) = entry? else {
                    fonts.push(0);
                    continue;
                };
                fonts.push(local_font(lua, &entry, f)?);
            }
        }
        None => match &old {
            Some(v) => fonts.clone_from(&v.fonts),
            None => fonts.push(f),
        },
    }
    crate::with_engine(lua, |e| {
        e.fonts.fonts[f as usize].vf = Some(Rc::new(VirtualFont { fonts, packets }));
    })
}

/// The engine font of an entry of a virtual font's `fonts` table: `{ id
/// = n }` (0 is the font `f` itself) or `{ name = s, size = n }`, which
/// is loaded unless a font of that name and size is (as for the local
/// fonts of VF files).
fn local_font(lua: &Lua, entry: &Table, f: u32) -> mlua::Result<u32> {
    if let Some(id) = dimen(entry, "id")? {
        return crate::with_engine(lua, |e| match id {
            0 => f,
            _ if e.font_exists(id) => id as u32,
            _ => 0,
        });
    }
    let Value::String(name) = entry.get::<Value>("name")? else {
        return Ok(0);
    };
    let name = name.as_bytes().to_vec();
    let size = dimen(entry, "size")?.unwrap_or(655360);
    let existing = crate::with_engine(lua, |e| {
        (1..e.fonts.fonts.len()).find(|&g| {
            let fi = &e.fonts.fonts[g];
            fi.size == size && fi.name == name
        })
    })?;
    if let Some(g) = existing {
        return Ok(g as u32);
    }
    crate::with_engine(lua, |e| e.load_font(&name, size).unwrap_or(0))
}

/// Length `x` of a packet of a font of size `size`. Observed: LuaTeX keeps
/// it as a fraction of the size in units of 2^-20, and rounds down both
/// times (65536 in a font at 10pt becomes 65535). LuaTeX stops at lengths of
/// 16 times the size; they are kept here.
fn packet_length(x: i64, size: i32) -> i32 {
    let z = i64::from(size);
    if z <= 0 || x.abs() >= 16 * z {
        return x as i32;
    }
    retex_font::tfm::FixScaler::new(size).scale((x << 20).div_euclid(z) as i32)
}

/// The packet of one character's `commands` table.
fn packet(lua: &Lua, cmds: &Table, size: i32) -> mlua::Result<Vec<PacketCommand>> {
    let num = |v: Option<&Value>| -> i64 {
        match v {
            Some(Value::Integer(n)) => *n,
            Some(Value::Number(x)) => *x as i64,
            Some(v @ Value::String(_)) => lua.coerce_integer(v.clone()).ok().flatten().unwrap_or(0),
            _ => 0,
        }
    };
    let length = |v: Option<&Value>| match v {
        Some(Value::Number(x)) => packet_length(x.round() as i64, size),
        v => packet_length(num(v), size),
    };
    let bytes = |v: Option<&Value>| -> Option<Vec<u8>> {
        match v {
            Some(Value::String(s)) => Some(s.as_bytes().to_vec()),
            Some(v @ (Value::Integer(_) | Value::Number(_))) => lua
                .coerce_string(v.clone())
                .ok()
                .flatten()
                .map(|s| s.as_bytes().to_vec()),
            _ => None,
        }
    };
    let mut out = Vec::new();
    for cmd in cmds.sequence_values::<Value>() {
        let Value::Table(cmd) = cmd? else {
            continue;
        };
        let items: Vec<Value> = cmd
            .sequence_values::<Value>()
            .collect::<mlua::Result<_>>()?;
        let Some(Value::String(name)) = items.first() else {
            continue;
        };
        let arg = |i: usize| items.get(i);
        match name.as_bytes().as_ref() {
            b"font" => out.push(PacketCommand::Font(num(arg(1)).wrapping_sub(1) as usize)),
            b"char" => out.push(PacketCommand::Char(num(arg(1)) as u32)),
            b"slot" => {
                out.push(PacketCommand::Font(num(arg(1)).wrapping_sub(1) as usize));
                out.push(PacketCommand::Char(num(arg(2)) as u32));
            }
            b"right" => out.push(PacketCommand::Right(length(arg(1)))),
            b"down" => out.push(PacketCommand::Down(length(arg(1)))),
            b"push" => out.push(PacketCommand::Push),
            b"pop" => out.push(PacketCommand::Pop),
            b"rule" => out.push(PacketCommand::Rule {
                height: length(arg(1)),
                width: length(arg(2)),
            }),
            b"special" => {
                if let Some(s) = bytes(arg(1)) {
                    out.push(PacketCommand::Special(s));
                }
            }
            b"pdf" => {
                // `{ "pdf", text }` writes in origin mode, `{ "pdf",
                // mode, text }` in the named one.
                let (mode, text) = match (bytes(arg(1)), bytes(arg(2))) {
                    (Some(m), Some(text)) => {
                        let mode = crate::pdflib::MODES
                            .iter()
                            .chain(&[("font", 5)])
                            .find(|(n, _)| n.as_bytes() == m.as_slice())
                            .map(|&(_, m)| m);
                        match mode {
                            Some(mode) => (mode, text),
                            None => continue,
                        }
                    }
                    (Some(text), None) => (retex_engine::pdfext::literal_mode::ORIGIN, text),
                    _ => continue,
                };
                out.push(PacketCommand::Pdf(mode, text));
            }
            // Observed: each `lua` command holds a Lua reference.
            b"lua" => {
                if let Some(v @ (Value::String(_) | Value::Function(_))) = arg(1) {
                    out.push(PacketCommand::Lua(crate::nodelib::lua_ref(lua, v.clone())?));
                }
            }
            b"node" => {
                if let Some(p) = arg(1).and_then(crate::nodelib::to_ref) {
                    out.push(PacketCommand::Node(p));
                }
            }
            // `nop`, `comment`, and `image` (retex has no `img` library).
            _ => {}
        }
    }
    Ok(out)
}

/// Whether font table `t` is for vertical writing (`writingmode`
/// `"vertical"`), which the backend draws with an `Identity-V` font.
pub(crate) fn is_vertical(t: &Table) -> bool {
    matches!(t.raw_get::<Value>("writingmode"), Ok(Value::String(s)) if s.as_bytes() == b"vertical")
}

/// Whether a font table has a name LuaTeX accepts: `name` or `fullname`
/// a string (observed: a number, or `psname` alone, is "has no name").
pub(crate) fn has_name(t: &mlua::Table) -> bool {
    ["name", "fullname"]
        .iter()
        .any(|k| matches!(t.raw_get::<mlua::Value>(*k), Ok(mlua::Value::String(_))))
}
