//! The `font` library (LuaTeX manual §6.3).

use std::collections::HashMap;

use mlua::{Lua, Table, Value};
use retex_engine::Engine;
use retex_engine::fonts::{FontInfo, FontKind, LEFT_BOUNDARY};

use crate::fonttable::CODE_FIELDS;
use crate::{create_function_plain_errors, with_engine};

/// The registry table of the font tables kept by id.
const KEPT: &str = "retex.font_tables";
/// The registry set of the fonts whose built table is kept (those the
/// `define_font` callback gave as a font id).
const CALLBACK_FONTS: &str = "retex.callback_fonts";
/// The registry table of the built tables kept, mapped to their font id
/// (weak keys).
const BUILT: &str = "retex.built_font_tables";

fn registry_table(lua: &Lua, name: &str, weak_keys: bool) -> mlua::Result<Table> {
    if let Ok(t) = lua.named_registry_value::<Table>(name) {
        return Ok(t);
    }
    let t = lua.create_table()?;
    if weak_keys {
        let mt = lua.create_table()?;
        mt.set("__mode", "k")?;
        t.set_metatable(Some(mt))?;
    }
    lua.set_named_registry_value(name, t.clone())?;
    Ok(t)
}

/// Keeps `t` as the table of font `f`: `font.getfont(f)` then returns it,
/// as LuaTeX returns the very table given to `font.define` or returned by
/// the `define_font` callback (observed: fields added to it later are
/// seen, and `\fontdimen` assignments are not).
pub(crate) fn keep_table(lua: &Lua, f: u32, t: &Table) -> mlua::Result<()> {
    registry_table(lua, KEPT, false)?.raw_set(f, t.clone())
}

/// Marks font `f` as defined by the `define_font` callback without a
/// table (by the native luaotfload): its table is built once and kept,
/// as luaotfload's are.
pub(crate) fn mark_callback_font(lua: &Lua, f: u32) -> mlua::Result<()> {
    registry_table(lua, CALLBACK_FONTS, false)?.raw_set(f, true)
}

/// Keeps table `t`, built for font `f`, which it stands for (see
/// [`built_table_font`]).
pub(crate) fn keep_built_table(lua: &Lua, f: u32, t: &Table) -> mlua::Result<()> {
    keep_table(lua, f, t)?;
    registry_table(lua, BUILT, true)?.raw_set(t.clone(), f)
}

/// The font a table built for `font.getfont` belongs to, if `t` is one:
/// returned by a `define_font` callback, it stands for that font.
pub(crate) fn built_table_font(lua: &Lua, t: &Table) -> mlua::Result<Option<u32>> {
    let Ok(built) = lua.named_registry_value::<Table>(BUILT) else {
        return Ok(None);
    };
    built.raw_get::<Option<u32>>(t.clone())
}

/// The font dimensions `params` (from 1) as a Lua font table's
/// `parameters`: the first seven by name, the others by number.
fn parameters_table(lua: &Lua, params: &[i32]) -> mlua::Result<Table> {
    let p = lua.create_table()?;
    let names = [
        "slant",
        "space",
        "space_stretch",
        "space_shrink",
        "x_height",
        "quad",
        "extra_space",
    ];
    for (i, v) in params.iter().enumerate().skip(1) {
        if let Some(n) = names.get(i - 1) {
            p.set(*n, *v)?;
        } else {
            p.set(i, *v)?;
        }
    }
    Ok(p)
}

/// `font.getfont(f)`: the kept table of font `f`, or a new one.
fn getfont(lua: &Lua, f: u32) -> mlua::Result<Option<Table>> {
    if let Ok(kept) = lua.named_registry_value::<Table>(KEPT)
        && let Value::Table(t) = kept.raw_get(f)?
    {
        return Ok(Some(t));
    }
    let t = font_table(lua, f, false)?;
    if let Some(t) = &t
        && let Ok(cb) = lua.named_registry_value::<Table>(CALLBACK_FONTS)
        && cb.raw_get::<bool>(f)?
    {
        keep_built_table(lua, f, t)?;
    }
    Ok(t)
}

/// Builds the Lua font table of engine font `f` (a subset of LuaTeX's
/// fields: name, size, designsize, parameters, characters, hyphenchar,
/// skewchar, psname, filename, and for OpenType fonts luaotfload's
/// fields, see [`crate::otfdata`]). With `copy`, the characters are as
/// `font.getcopy` gives them.
fn font_table(lua: &Lua, f: u32, copy: bool) -> mlua::Result<Option<Table>> {
    struct Snap {
        name: Vec<u8>,
        size: i32,
        dsize: i32,
        params: Vec<i32>,
        hyphen: i32,
        skew: i32,
        file: Option<(String, String, String)>,
        math: Option<Vec<(&'static str, retex_font::texfont::MathValue)>>,
        expansion: Option<retex_engine::expansion::FontExpansion>,
        /// The OpenType font, if it is one.
        lf: Option<std::sync::Arc<retex_font::LoadedFont>>,
    }
    let snap = with_engine(lua, |e| {
        if !e.font_exists(f as i32) {
            return None;
        }
        let fi = e.font(f);
        let file = crate::luaotfload::loaded_font(e, f).map(|lf| {
            // Observed: the full name is the `name` table's (`DejaVu
            // Sans`, `Noto Serif CJK SC Bold`), not the PostScript name.
            let full = lf
                .file
                .name(4)
                .map_or_else(|| lf.tex.psname.clone(), str::to_owned);
            (
                retex_kpath::kpse_path(&lf.tex.path),
                lf.tex.psname.clone(),
                full,
            )
        });
        let lf = crate::luaotfload::loaded_font(e, f);
        let math = lf.as_ref().and_then(|lf| lf.tex.math.clone());
        Some(Snap {
            name: fi.name.clone(),
            size: fi.size,
            dsize: fi.design_size,
            params: fi.params.clone(),
            hyphen: fi.hyphen_char,
            skew: fi.skew_char,
            file,
            math,
            expansion: fi.expansion,
            lf,
        })
    })?;
    let Some(s) = snap else {
        return Ok(None);
    };
    let t = lua.create_table()?;
    t.set("name", lua.create_string(&s.name)?)?;
    t.set("size", s.size)?;
    t.set("designsize", s.dsize)?;
    t.set("hyphenchar", s.hyphen)?;
    t.set("skewchar", s.skew)?;
    if let Some(x) = s.expansion {
        t.set("stretch", x.stretch)?;
        t.set("shrink", x.shrink)?;
        t.set("step", x.step)?;
    }
    t.set("parameters", parameters_table(lua, &s.params)?)?;
    if let Some(lf) = &s.lf {
        // luaotfload's fields of an OpenType font (observed), its
        // parameters unrounded.
        t.set("parameters", crate::luaotfload::loader_parameters(lua, lf)?)?;
        t.set("properties", crate::otfdata::properties(lua, lf)?)?;
        t.set("units", lf.tex.units_per_em)?;
        t.set("encodingbytes", 2)?;
        t.set("embedding", "subset")?;
        t.set("tounicode", 1)?;
        t.set("type", "real")?;
        t.set("direction", 0)?;
        t.set("cache", "yes")?;
        // Observed: given, extend and slant are thousandths as floats.
        match lf.request.number_option("extend").filter(|e| *e > 0.0) {
            Some(e) => t.set("extend", e * 1000.0)?,
            None => t.set("extend", 1000)?,
        }
        match lf.request.number_option("slant") {
            Some(v) => t.set("slant", v * 1000.0)?,
            None => t.set("slant", 0)?,
        }
        t.set("squeeze", 1000)?;
        if let Some(w) = lf.request.embolden_width(lf.tex.size) {
            t.set("mode", 2)?;
            t.set("width", w)?;
        }
        t.set("identity", "horizontal")?;
        t.set("writingmode", "horizontal")?;
        t.set("fontname", lf.tex.psname.as_str())?;
        t.set("subfont", lf.index() + 1)?;
        if lf.tex.math.is_none() {
            t.set("nomath", true)?;
        }
    }
    // The character table is large, and the fontloader's tables of an
    // OpenType font larger: they are built when first used.
    let meta = lua.create_table()?;
    meta.set(
        "__index",
        lua.create_function(move |lua, (t, k): (Table, Value)| {
            let Value::String(key) = &k else {
                return Ok(Value::Nil);
            };
            let key = key.as_bytes().to_vec();
            if key == b"characters" {
                // (A copy shows what `font.addcharacters` changed.)
                let lf = with_engine(lua, |e| {
                    let amended = copy && e.font(f).amended;
                    crate::luaotfload::loaded_font(e, f).filter(|_| !amended)
                })?;
                let built = match lf {
                    Some(lf) => crate::otfdata::characters(lua, &lf, copy)?,
                    None => {
                        let snap = with_engine(lua, |e| CharsSnap::of(e.font(f)))?;
                        characters_table(lua, snap, copy)?
                    }
                };
                t.raw_set(k, built.clone())?;
                return Ok(Value::Table(built));
            }
            if key == b"specification" {
                let Some(lf) = with_engine(lua, |e| crate::luaotfload::loaded_font(e, f))? else {
                    return Ok(Value::Nil);
                };
                let size: i64 = t.raw_get("size")?;
                let Some(spec) = crate::otfdata::specification(lua, &lf, size)? else {
                    return Ok(Value::Nil);
                };
                t.raw_set(k, spec.clone())?;
                return Ok(Value::Table(spec));
            }
            if !matches!(key.as_slice(), b"resources" | b"shared" | b"descriptions") {
                return Ok(Value::Nil);
            }
            let Some(lf) = with_engine(lua, |e| crate::luaotfload::loaded_font(e, f))? else {
                return Ok(Value::Nil);
            };
            let built = match key.as_slice() {
                b"resources" => crate::otfdata::resources(lua, &lf)?,
                b"shared" => {
                    let resources: Table = t.get("resources")?;
                    crate::otfdata::shared(lua, &lf, resources, f)?
                }
                _ => crate::otfdata::descriptions(lua, &lf)?,
            };
            t.raw_set(k, built.clone())?;
            Ok(Value::Table(built))
        })?,
    )?;
    t.set_metatable(Some(meta))?;
    if let Some(m) = s.math {
        // luaotfload's MathConstants: percentages as integers, lengths
        // as unrounded floats.
        let mc = lua.create_table()?;
        for (k, v) in m {
            match v {
                retex_font::texfont::MathValue::Percent(p) => mc.set(k, p)?,
                retex_font::texfont::MathValue::Scaled(x) => mc.set(k, x)?,
            }
        }
        t.set("MathConstants", mc)?;
    }
    if let Some((file, ps, full)) = s.file {
        t.set("filename", file)?;
        t.set("psname", ps)?;
        t.set("fullname", full)?;
        t.set("format", "opentype")?;
    }
    Ok(Some(t))
}

/// The `characters` table of the font `s` was taken from. With `copy`, as
/// `font.getcopy` and `font.read_tfm` give it (observed): no `italic` of
/// 0, `index` only if it is not the character itself, and `extender` in
/// every part.
fn characters_table(lua: &Lua, s: CharsSnap, copy: bool) -> mlua::Result<Table> {
    let chars = lua.create_table()?;
    for (c, m) in s.chars {
        let ct = lua.create_table()?;
        ct.set("width", m.width)?;
        ct.set("height", m.height)?;
        ct.set("depth", m.depth)?;
        if m.italic != 0 || !copy {
            ct.set("italic", m.italic)?;
        }
        if !copy || m.index != c {
            ct.set("index", m.index)?;
        }
        let defaults = [0, 0, 1000];
        for ((codes, key), default) in s.codes.iter().zip(CODE_FIELDS).zip(defaults) {
            if let Some(&v) = codes.get(&c).filter(|&&v| v != default) {
                ct.set(key, v)?;
            }
        }
        if let Some(prog) = s.lig_kern.get(&c) {
            set_lig_kern(lua, &ct, prog, s.right_boundary)?;
        }
        if let Some(mi) = s.math_chars.as_ref().and_then(|m| m.get(&c)) {
            set_math_info(lua, &ct, mi, copy)?;
        }
        chars.set(c, ct.clone())?;
        // Observed: the boundary character is there under its name too.
        if s.right_boundary == Some(c) {
            chars.set("right_boundary", ct)?;
        }
    }
    if let Some(prog) = s.lig_kern.get(&LEFT_BOUNDARY) {
        let ct = lua.create_table()?;
        for k in ["width", "height", "depth"] {
            ct.set(k, 0)?;
        }
        set_lig_kern(lua, &ct, prog, s.right_boundary)?;
        chars.set("left_boundary", ct)?;
    }
    Ok(chars)
}

/// Sets the lig/kern program `prog` of character table `ct` as
/// `kerns[next]` and `ligatures[next] = { char = …, type = … }`.
fn set_lig_kern(
    lua: &Lua,
    ct: &Table,
    prog: &[retex_engine::fonts::LigKernStep],
    right_boundary: Option<u32>,
) -> mlua::Result<()> {
    use retex_engine::fonts::LigOp;
    let kerns = lua.create_table()?;
    let ligs = lua.create_table()?;
    for st in prog {
        let value = match st.op {
            LigOp::Kern(k) => Value::Integer(k.into()),
            LigOp::Lig { op, chr } => {
                let l = lua.create_table()?;
                l.set("char", chr as i32)?;
                // Observed: seven bits, signed.
                l.set("type", ((op << 1) as i8) >> 1)?;
                Value::Table(l)
            }
        };
        let list = if matches!(st.op, LigOp::Kern(_)) {
            &kerns
        } else {
            &ligs
        };
        if right_boundary == Some(st.next) {
            list.set("right_boundary", value)?;
        } else {
            list.set(st.next, value)?;
        }
    }
    let has = |kern: bool| prog.iter().any(|s| matches!(s.op, LigOp::Kern(_)) == kern);
    if has(true) {
        ct.set("kerns", kerns)?;
    }
    if has(false) {
        ct.set("ligatures", ligs)?;
    }
    Ok(())
}

/// Sets the math fields of character table `ct`.
fn set_math_info(
    lua: &Lua,
    ct: &Table,
    mi: &retex_engine::fonts::MathCharInfo,
    copy: bool,
) -> mlua::Result<()> {
    if let Some(n) = mi.next {
        ct.set("next", n)?;
    }
    if let Some(t) = mi.top_accent.filter(|&t| t != 0 || !copy) {
        ct.set("top_accent", t)?;
    }
    if let Some(i) = mi.vert_italic.filter(|&i| i != 0 || !copy) {
        ct.set("vert_italic", i)?;
    }
    for (key, parts) in [("vert_variants", &mi.vert), ("horiz_variants", &mi.horiz)] {
        let Some(ps) = parts else { continue };
        let pt = lua.create_table()?;
        for p in ps.iter() {
            let e = lua.create_table()?;
            e.set("glyph", p.code as i32)?;
            e.set("start", p.start)?;
            e.set("end", p.end)?;
            e.set("advance", p.advance)?;
            crate::otfdata::set_extender(&e, p.extender, copy)?;
            pt.push(e)?;
        }
        ct.set(key, pt)?;
    }
    if let Some(kerns) = &mi.kerns {
        let ints = |v: &[i32]| v.iter().map(|&x| Value::Integer(x.into())).collect();
        let corners = kerns
            .iter()
            .map(|k| k.as_ref().map(|k| (ints(&k.heights), ints(&k.values))));
        crate::otfdata::set_math_kerns(lua, ct, corners)?;
    }
    Ok(())
}

/// What the `characters` table of a font is built from.
struct CharsSnap {
    chars: Vec<(u32, retex_engine::fonts::CharMetrics)>,
    lig_kern: retex_engine::fonts::LigKernMap,
    right_boundary: Option<u32>,
    math_chars: Option<std::rc::Rc<HashMap<u32, retex_engine::fonts::MathCharInfo>>>,
    /// `\lpcode`, `\rpcode` and `\efcode`.
    codes: [HashMap<u32, i32, retex_engine::hash::FastHash>; 3],
}

impl CharsSnap {
    fn of(fi: &FontInfo) -> Self {
        let tfm = fi.kind == FontKind::Tfm;
        CharsSnap {
            chars: fi.chars.iter().map(|(c, m)| (*c, *m)).collect(),
            lig_kern: fi.lig_kern.clone(),
            right_boundary: fi.right_boundary,
            codes: [0, 1, 2].map(|i| fi.char_codes[i].clone()),
            math_chars: fi
                .math_chars
                .clone()
                .or_else(|| tfm.then(|| std::rc::Rc::new(Engine::tfm_math_chars(fi)))),
        }
    }
}

/// The arguments of `font.read_tfm`: a name and a size (observed errors).
fn read_tfm_args(args: &mlua::MultiValue) -> mlua::Result<(Vec<u8>, i32)> {
    let Some(Value::String(name)) = args.front() else {
        return Err(mlua::Error::runtime("expected tfm name as first argument"));
    };
    let size = match args.get(1) {
        Some(Value::Integer(n)) => *n as i32,
        Some(Value::Number(x)) => x.round() as i32,
        _ => {
            return Err(mlua::Error::runtime(
                "expected an integer size as second argument",
            ));
        }
    };
    Ok((name.as_bytes().to_vec(), size))
}

/// `font.read_tfm(name, size)`: the metrics of TFM font `name` at `size`
/// (minus a scale factor in thousandths if negative) as a table that
/// `font.define` takes, with LuaTeX's defaults for the fields a TFM file
/// does not have (observed).
fn read_tfm(lua: &Lua, args: mlua::MultiValue) -> mlua::Result<Table> {
    let (name, size) = read_tfm_args(&args)?;
    let info = with_engine(lua, |e| e.load_tfm(&name, size))?
        .ok_or_else(|| mlua::Error::runtime("font loading failed"))?;
    let t = lua.create_table()?;
    t.set("name", lua.create_string(&info.name)?)?;
    t.set("size", info.size)?;
    t.set("designsize", info.design_size)?;
    t.set("checksum", info.checksum)?;
    t.set("parameters", parameters_table(lua, &info.params)?)?;
    t.set("MathConstants", lua.create_table()?)?;
    for k in ["embedding", "format", "identity", "type", "writingmode"] {
        t.set(k, "unknown")?;
    }
    for k in [
        "direction",
        "encodingbytes",
        "mode",
        "slant",
        "streamprovider",
        "subfont",
        "tounicode",
        "units_per_em",
        "width",
    ] {
        t.set(k, 0)?;
    }
    for k in ["extend", "squeeze"] {
        t.set(k, 1000)?;
    }
    for k in ["oldmath", "used"] {
        t.set(k, false)?;
    }
    t.set(
        "characters",
        characters_table(lua, CharsSnap::of(&info), true)?,
    )?;
    Ok(t)
}

/// `font.read_vf(name, size)`: the virtual font `name` loaded at `size`,
/// as LuaTeX reports it (observed with LuaTeX 1.22): `name`, `checksum`
/// (signed), `designsize`, `size`, `header` (the preamble comment),
/// `fonts` (`{ name = …, size = … }` in definition order) and
/// `characters`, each with its `width` as the raw fix_word of the VF file
/// and its `commands` in sp (see [`retex_font::vf::Vf::commands`]).
/// Returns nothing if there is no such file.
fn read_vf(lua: &Lua, name: &str, size: i32) -> mlua::Result<Value> {
    use retex_font::vf::Command;
    let data = with_engine(lua, |e| {
        let path = e
            .kpse
            .as_ref()?
            .borrow_mut()
            .find_file(name, retex_kpath::FileFormat::Vf)?;
        e.read_file_recorded(&path)
    })?;
    let Some(vf) = data.and_then(|d| retex_font::vf::Vf::parse(&d).ok()) else {
        return Ok(Value::Nil);
    };
    let t = lua.create_table()?;
    t.set("name", name)?;
    t.set("checksum", vf.checksum as i32)?;
    t.set("designsize", vf.design_size_sp())?;
    t.set("size", size)?;
    t.set("header", lua.create_string(&vf.comment)?)?;
    let fonts = lua.create_table()?;
    for (i, f) in vf.fonts.iter().enumerate() {
        let ft = lua.create_table()?;
        ft.set("name", f.name.as_str())?;
        ft.set("size", vf.font_size(i, size))?;
        fonts.set(i + 1, ft)?;
    }
    t.set("fonts", fonts)?;
    let chars = lua.create_table()?;
    for (&c, p) in &vf.packets {
        let ct = lua.create_table()?;
        ct.set("width", p.width)?;
        let cmds = lua.create_table()?;
        for (k, cmd) in vf.commands(c, size).unwrap_or_default().iter().enumerate() {
            let e = lua.create_table()?;
            match cmd {
                Command::Font(i) => {
                    e.push("font")?;
                    e.push(i + 1)?;
                }
                Command::Char(ch) => {
                    e.push("char")?;
                    e.push(*ch)?;
                }
                Command::Rule { height, width } => {
                    e.push("rule")?;
                    e.push(*height)?;
                    e.push(*width)?;
                }
                Command::Right(x) => {
                    e.push("right")?;
                    e.push(*x)?;
                }
                Command::Down(y) => {
                    e.push("down")?;
                    e.push(*y)?;
                }
                Command::Push => e.push("push")?,
                Command::Pop => e.push("pop")?,
                Command::Special(s) => {
                    e.push("special")?;
                    e.push(lua.create_string(s)?)?;
                }
            }
            cmds.set(k + 1, e)?;
        }
        ct.set("commands", cmds)?;
        chars.set(c, ct)?;
    }
    t.set("characters", chars)?;
    Ok(Value::Table(t))
}

/// Installs `font`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "getfont",
        lua.create_function(|lua, f: i64| getfont(lua, f as u32))?,
    )?;
    t.set(
        "getparameters",
        // As observed: a new table each time, the font's dimensions
        // (\fontdimen), nothing for an id of no font.
        lua.create_function(|lua, f: i64| {
            let params = with_engine(lua, |e| {
                u32::try_from(f)
                    .ok()
                    .filter(|&f| e.font_exists(f as i32))
                    .map(|f| e.font(f).params.clone())
            })?;
            let mut out = mlua::Variadic::new();
            if let Some(p) = params {
                out.push(parameters_table(lua, &p)?);
            }
            Ok(out)
        })?,
    )?;
    t.set(
        "getcopy",
        lua.create_function(|lua, f: i64| font_table(lua, f as u32, true))?,
    )?;
    t.set(
        "current",
        // As observed: a negative id is ignored, an id of no font is an
        // error, and the current font is returned in every case.
        lua.create_function(|lua, f: Option<i64>| {
            let ok = with_engine(lua, |e| match f {
                Some(f) if f >= 0 => match usize::try_from(f) {
                    Ok(i) if i < e.fonts.fonts.len() => {
                        // A local assignment, whatever \globaldefs is
                        // (observed: the font comes back after a group).
                        e.define(
                            false,
                            retex_engine::eqtb::Loc::CurFont,
                            retex_engine::eqtb::Val::Int(i as i64),
                        );
                        true
                    }
                    _ => false,
                },
                _ => true,
            })?;
            if !ok {
                return Err(mlua::Error::runtime("expected a valid font id"));
            }
            with_engine(lua, |e| i64::from(e.eqtb.cur_font.val))
        })?,
    )?;
    // Defines font `id` from a table, the id `font.nextid` gave (the
    // typewriter package's virtual fonts), or replaces font `id`.
    t.set(
        "setfont",
        create_function_plain_errors(lua, |lua, (id, tbl): (i64, Table)| {
            if !crate::fonttable::has_name(&tbl) {
                let msg = format!("lua-loaded font '{id}' has no name!");
                match with_engine(lua, |e| e.luatex_fatal("font", &msg)) {
                    Err(e) => return Err(e),
                }
            }
            let f = u32::try_from(id)
                .map_err(|_| mlua::Error::runtime("font.setfont: invalid font id"))?;
            // Observed.
            if with_engine(lua, |e| e.font_exists(f as i32) && e.font(f).frozen)? {
                return Err(mlua::Error::runtime(
                    "that font has been accessed already, changing it is forbidden",
                ));
            }
            let font = crate::fonttable::font_from_table(lua, &tbl)?;
            let ok = with_engine(lua, |e| {
                e.nodes.lua_refs.font_defined(false);
                font.warn(e);
                e.set_font(f, font.info)
            })?;
            if !ok {
                return Err(mlua::Error::runtime("font.setfont: invalid font id"));
            }
            crate::fonttable::attach_commands(lua, &tbl, f)?;
            keep_table(lua, f, &tbl)?;
            Ok(())
        })?,
    )?;
    t.set(
        "nextid",
        lua.create_function(|lua, _reserve: Option<bool>| {
            with_engine(lua, |e| e.fonts.fonts.len() as i64)
        })?,
    )?;
    t.set(
        "max",
        lua.create_function(|lua, ()| with_engine(lua, |e| e.fonts.fonts.len() as i64 - 1))?,
    )?;
    t.set(
        "id",
        lua.create_function(|lua, name: mlua::LuaString| {
            let n = name.as_bytes().to_vec();
            with_engine(lua, |e| {
                let cs = e.hash.lookup(&n)?;
                let m = e.eqtb.meaning(cs);
                (m.cmd == retex_engine::cmd::Cmd::SetFont).then_some(i64::from(m.chr))
            })
            .map(|o| o.unwrap_or(-1))
        })?,
    )?;
    t.set(
        "define",
        lua.create_function(|lua, args: mlua::MultiValue| {
            let tbl = args.into_iter().find_map(|v| match v {
                Value::Table(t) => Some(t),
                _ => None,
            });
            let Some(tbl) = tbl else {
                return Err(mlua::Error::runtime("font.define: table expected"));
            };
            // Observed: a table without a name stops LuaTeX at once (pcall
            // does not catch it). Found by fuzzing: a document that went on
            // reached a macro that loops for ever.
            if !crate::fonttable::has_name(&tbl) {
                let msg = with_engine(lua, |e| {
                    format!("lua-loaded font '{}' has no name!", e.fonts.fonts.len())
                })?;
                match with_engine(lua, |e| e.luatex_fatal("font", &msg)) {
                    Err(e) => return Err(e),
                }
            }
            // The table built for a font (`fonts.definers.read` gives
            // one) defines a new font like it (observed: a new id each
            // time), with its outlines and math data.
            if let Some(src) = built_table_font(lua, &tbl)? {
                let f = with_engine(lua, |e| {
                    e.nodes.lua_refs.font_defined(false);
                    let info = e.font(src).clone();
                    e.register_font(info)
                })?;
                mark_callback_font(lua, f)?;
                return Ok(i64::from(f));
            }
            let font = crate::fonttable::font_from_table(lua, &tbl)?;
            // Observed: a font defined from Lua holds a Lua reference.
            let f = with_engine(lua, |e| {
                e.nodes.lua_refs.font_defined(false);
                font.register(e)
            })?;
            crate::fonttable::attach_commands(lua, &tbl, f)?;
            keep_table(lua, f, &tbl)?;
            Ok(i64::from(f))
        })?,
    )?;
    t.set(
        "read_vf",
        lua.create_function(|lua, (name, size): (mlua::LuaString, i64)| {
            read_vf(lua, &name.to_str()?, size as i32)
        })?,
    )?;
    t.set("read_tfm", create_function_plain_errors(lua, read_tfm)?)?;
    t.set(
        "addcharacters",
        create_function_plain_errors(lua, |lua, args: mlua::MultiValue| {
            let f = match args.front() {
                Some(Value::Integer(f)) => i32::try_from(*f).ok(),
                _ => None,
            };
            let f = f.filter(|&f| f > 0);
            let f = match f {
                Some(f) if with_engine(lua, |e| e.font_exists(f))? => f as u32,
                _ => {
                    return Err(mlua::Error::runtime("that integer id is not a valid font"));
                }
            };
            let Some(Value::Table(t)) = args.get(1) else {
                // Observed: the last argument is the one that is not a table.
                let got = match args.back() {
                    Some(Value::Integer(_)) => "number",
                    Some(v) => v.type_name(),
                    None => "no value",
                };
                return Err(mlua::Error::runtime(format!(
                    "bad argument #{} to 'font.addcharacters' (table expected, got {got})",
                    args.len()
                )));
            };
            crate::fonttable::add_characters(lua, t, f)
        })?,
    )?;
    // Whether font.setfont may no longer replace a font: nothing for an
    // id of no font (observed).
    t.set(
        "frozen",
        create_function_plain_errors(lua, |lua, f: Value| {
            let f = match f {
                Value::Integer(f) if f > 0 => f,
                _ => return Err(mlua::Error::runtime("expected an integer argument")),
            };
            with_engine(lua, |e| {
                let f = i32::try_from(f).ok().filter(|&f| e.font_exists(f))?;
                Some(e.font(f as u32).frozen)
            })
        })?,
    )?;
    t.set(
        "each",
        lua.create_function(|lua, ()| {
            let n = with_engine(lua, |e| e.fonts.fonts.len() as i64)?;
            let state = lua.create_table()?;
            state.set("i", 0)?;
            state.set("n", n)?;
            let iter = lua.create_function(|lua, st: Table| {
                let i: i64 = st.get("i")?;
                let n: i64 = st.get("n")?;
                let i = i + 1;
                st.set("i", i)?;
                if i >= n {
                    return Ok((Value::Nil, Value::Nil));
                }
                let t = getfont(lua, i as u32)?;
                Ok((Value::Integer(i), t.map_or(Value::Nil, Value::Table)))
            })?;
            Ok((iter, state))
        })?,
    )?;
    // font.fonts[id] is the font's table (observed: an empty table with a
    // metatable, so pairs() gives nothing).
    let fonts = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set(
        "__index",
        lua.create_function(|lua, (_t, k): (Table, Value)| match k {
            Value::Integer(i) if i >= 0 => {
                Ok(getfont(lua, i as u32)?.map_or(Value::Nil, Value::Table))
            }
            _ => Ok(Value::Nil),
        })?,
    )?;
    fonts.set_metatable(Some(meta))?;
    t.set("fonts", fonts)?;
    lua.globals().set("font", t)?;
    Ok(())
}
