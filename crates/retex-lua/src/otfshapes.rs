//! `fonts.handlers.otf.readers.loadshapes(path)`: the outlines of a font's
//! glyphs, for packages that draw glyphs themselves.
//!
//! The format was established black-box with lualatex (luaotfload 3.29):
//!
//! * The result has `units` (units per em), `format` (`"opentype"`),
//!   `filename` and `glyphs`, indexed by glyph id from 0 (so `glyphs[0]`
//!   is `.notdef` and `#glyphs` is the last glyph id). The real reader
//!   also copies header tables (`fontheader`, `horizontalheader`,
//!   `names`, …); of these only `fontheader` is given here, with its
//!   `units` and bounding box.
//! * A glyph has `name`, `width` (the advance; absent when 0 in TrueType
//!   fonts), `boundingbox` (the box of the outline's points, control
//!   points included; `{0, 0, 0, 0}` when empty), `segments` and, when
//!   the `cmap` maps a character to it, `unicode` (the lowest such code
//!   point).
//! * The segments of a CFF outline are `{x, y, "m"}`, `{x, y, "l"}` and
//!   `{x1, y1, x2, y2, x3, y3, "c"}` in font units, integers where the
//!   coordinates are. Contours are not closed explicitly.
//!
//! TrueType outlines (quadratic, which the real reader converts to cubic
//! segments) are not read yet: their glyphs have no `segments`.

use mlua::{Lua, Table, Value};
use retex_font::cff::charstring::OutlineSink;
use retex_font::font::OpenTypeFont;

/// A coordinate as LuaTeX gives it: an integer when it is one.
fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Integer(v as i64)
    } else {
        Value::Number(v)
    }
}

/// Collects segments into a Lua sequence.
struct Segments<'a> {
    lua: &'a Lua,
    out: Vec<Table>,
    err: Option<mlua::Error>,
}

impl Segments<'_> {
    fn push(&mut self, coords: &[f64], op: &str) {
        if self.err.is_some() {
            return;
        }
        let r = (|| {
            let t = self.lua.create_table()?;
            for &c in coords {
                t.raw_push(number(c))?;
            }
            t.raw_push(op)?;
            Ok(t)
        })();
        match r {
            Ok(t) => self.out.push(t),
            Err(e) => self.err = Some(e),
        }
    }
}

impl OutlineSink for Segments<'_> {
    fn move_to(&mut self, x: f64, y: f64) {
        self.push(&[x, y], "m");
    }
    fn line_to(&mut self, x: f64, y: f64) {
        self.push(&[x, y], "l");
    }
    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        self.push(&[x1, y1, x2, y2, x, y], "c");
    }
}

fn load_shapes(lua: &Lua, path: &str) -> mlua::Result<Value> {
    let Ok(data) = std::fs::read(path) else {
        return Ok(Value::Nil);
    };
    let Ok(font) = OpenTypeFont::parse(&data, 0) else {
        return Ok(Value::Nil);
    };
    let mut unicode = vec![None; usize::from(font.num_glyphs)];
    // The mappings are sorted by code point: the first one wins.
    for &(c, g) in &font.cmap.mappings {
        if let Some(u @ None) = unicode.get_mut(usize::from(g)) {
            *u = Some(c);
        }
    }
    let glyphs = lua.create_table()?;
    for gid in 0..font.num_glyphs {
        let g = lua.create_table()?;
        if let Some(name) = font.glyph_name(gid) {
            g.set("name", name)?;
        }
        if let Some(c) = unicode[usize::from(gid)] {
            g.set("unicode", c)?;
        }
        let advance = font.charstring_advance(gid);
        if font.cff.is_some() || advance != 0.0 {
            g.set("width", number(advance))?;
        }
        let bbox = font.glyph_bbox(gid).ok().flatten().unwrap_or([0.0; 4]);
        g.set("boundingbox", lua.create_sequence_from(bbox.map(number))?)?;
        if let Some(cff) = &font.cff {
            let mut s = Segments {
                lua,
                out: Vec::new(),
                err: None,
            };
            // A charstring that cannot be interpreted gives what was drawn.
            let _ = cff.outline(gid, &mut s);
            if let Some(e) = s.err {
                return Err(e);
            }
            g.set("segments", lua.create_sequence_from(s.out)?)?;
        }
        glyphs.raw_set(gid, g)?;
    }
    let units = font.units_per_em();
    let header = lua.create_table()?;
    header.set("units", units)?;
    for (k, v) in ["xmin", "ymin", "xmax", "ymax"].iter().zip(font.head.bbox) {
        header.set(*k, v)?;
    }
    let t = lua.create_table()?;
    t.set("units", units)?;
    t.set("format", "opentype")?;
    t.set("filename", path)?;
    t.set("fontheader", header)?;
    t.set("glyphs", glyphs)?;
    Ok(Value::Table(t))
}

/// Adds `load_shapes` to the native luaotfload functions.
pub fn install(lua: &Lua, native: &Table) -> mlua::Result<()> {
    native.set(
        "load_shapes",
        lua.create_function(|lua, path: Option<mlua::LuaString>| match path {
            Some(p) => load_shapes(lua, &p.to_str()?),
            None => Ok(Value::Nil),
        })?,
    )
}
