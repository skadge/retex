//! The `fontloader` library: `info`, which packages use to read a font's
//! names (hyperxmp lists the document's fonts in the XMP metadata), and
//! `open`, which also gives the glyphs (texnegar).
//!
//! `open` returns a table, for OpenType fonts only: the names, the
//! dimensions, `map` and `glyphs` with their names, characters, classes,
//! widths and boxes. The features and the kerns are not in it. `to_table`
//! returns the table as it is, and `close` has nothing to do.
//!
//! Field values follow LuaTeX 1.22 (black-box): for OpenType fonts,
//! `fontname`, `familyname` and `fullname` are the English name-table
//! entries 6, 1 and 4; `version` is entry 5 without its `Version ` prefix;
//! `weight` names the OS/2 weight class (400 is `Book`). For Type 1 fonts
//! they come from the font dictionary (`/FontName`, `/FamilyName`,
//! `/FullName`, `/version`, `/Weight`, `/ItalicAngle`).

use mlua::{Lua, Table, Value};

/// The fields `fontloader.info` returns.
#[derive(Debug, Default, PartialEq)]
struct Info {
    fontname: String,
    familyname: String,
    fullname: String,
    version: String,
    weight: String,
    italicangle: f64,
    units_per_em: u16,
}

/// FontForge's names of the OS/2 weight classes.
fn weight_name(class: u16) -> &'static str {
    match class {
        0..=150 => "Thin",
        151..=250 => "Extra-Light",
        251..=350 => "Light",
        351..=450 => "Book",
        451..=550 => "Medium",
        551..=650 => "Demi-Bold",
        651..=750 => "Bold",
        751..=850 => "Heavy",
        _ => "Black",
    }
}

fn opentype_info(data: &[u8]) -> Option<Info> {
    let font = retex_font::font::OpenTypeFont::parse(data, 0).ok()?;
    let name = |id| font.name(id).unwrap_or_default().to_owned();
    let version = name(5);
    Some(Info {
        fontname: name(6),
        familyname: name(1),
        fullname: name(4),
        version: version
            .strip_prefix("Version ")
            .unwrap_or(&version)
            .to_owned(),
        weight: weight_name(font.os2.map_or(400, |o| o.weight_class)).to_owned(),
        italicangle: font.post.as_ref().map_or(0.0, |p| p.italic_angle_degrees()),
        units_per_em: font.units_per_em(),
    })
}

/// The clear-text part of a Type 1 font (`.pfb` segments or `.pfa`).
fn type1_cleartext(data: &[u8]) -> &[u8] {
    if data.first() == Some(&0x80) && data.len() >= 6 {
        let len = u32::from_le_bytes([data[2], data[3], data[4], data[5]]) as usize;
        return data.get(6..6 + len).unwrap_or(&data[6..]);
    }
    let end = data
        .windows(5)
        .position(|w| w == b"eexec")
        .unwrap_or(data.len());
    &data[..end]
}

fn type1_info(data: &[u8]) -> Option<Info> {
    let text = String::from_utf8_lossy(type1_cleartext(data));
    if !text.starts_with("%!") {
        return None;
    }
    // `/Key (string)` or `/Key /name` or `/Key number`.
    let value = |key: &str| -> Option<String> {
        let at = text.find(&format!("/{key} "))? + key.len() + 2;
        let rest = text[at..].trim_start();
        if let Some(s) = rest.strip_prefix('(') {
            return s.find(')').map(|e| s[..e].to_owned());
        }
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        let end = rest
            .find(|c: char| c.is_whitespace() || "/[{(".contains(c))
            .unwrap_or(rest.len());
        Some(rest[..end].to_owned())
    };
    Some(Info {
        fontname: value("FontName")?,
        familyname: value("FamilyName").unwrap_or_default(),
        fullname: value("FullName").unwrap_or_default(),
        version: value("version").unwrap_or_default(),
        weight: value("Weight").unwrap_or_default(),
        italicangle: value("ItalicAngle")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0),
        units_per_em: 0,
    })
}

fn info(data: &[u8]) -> Option<Info> {
    opentype_info(data).or_else(|| type1_info(data))
}

fn to_table(lua: &Lua, i: Info) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("fontname", i.fontname)?;
    t.set("familyname", i.familyname)?;
    t.set("fullname", i.fullname)?;
    t.set("version", i.version)?;
    t.set("weight", i.weight)?;
    t.set("italicangle", i.italicangle)?;
    t.set("units_per_em", i.units_per_em)?;
    Ok(t)
}

/// The number of the first character of `map` for glyphs without one.
const NO_CHARACTER: u32 = 0x1_0000;

/// What `fontloader.open` returns for the font of `path`.
fn open(lua: &Lua, path: &str, data: &[u8]) -> mlua::Result<Option<Table>> {
    let Some(info) = opentype_info(data) else {
        return Ok(None);
    };
    let Ok(font) = retex_font::font::OpenTypeFont::parse(data, 0) else {
        return Ok(None);
    };
    let t = to_table(lua, info)?;
    let upem = i64::from(font.units_per_em());
    t.set("copyright", font.name(0))?;
    t.set("origname", path)?;
    if let Some(p) = &font.post {
        // The middle of the line, where `post` has its top.
        t.set(
            "upos",
            i32::from(p.underline_position) + i32::from(p.underline_thickness) / 2,
        )?;
        t.set("uwidth", p.underline_thickness)?;
    }
    let (ascent, descent) = font
        .os2
        .map_or((font.hhea.ascender, font.hhea.descender), |o| {
            (o.typo_ascender, o.typo_descender)
        });
    t.set("ascent", ascent)?;
    t.set("descent", -i64::from(descent))?;
    let count = i64::from(font.num_glyphs);
    // Observed: one more than there are.
    t.set("glyphcnt", count + 1)?;
    t.set("glyphmin", 0)?;
    t.set("glyphmax", count - 1)?;

    // The first character of each glyph is its `unicode`.
    let mut unicode: Vec<Option<u32>> = vec![None; usize::from(font.num_glyphs)];
    let map = lua.create_table()?;
    for &(c, g) in &font.cmap.mappings {
        map.set(c, g)?;
        if let Some(u) = unicode.get_mut(usize::from(g))
            && u.is_none_or(|u| c < u)
        {
            *u = Some(c);
        }
    }
    let back = lua.create_table()?;
    let glyphs = lua.create_table()?;
    for (g, u) in (0..font.num_glyphs).zip(unicode) {
        back.set(g, u.unwrap_or(NO_CHARACTER + u32::from(g)))?;
        let glyph = lua.create_table()?;
        glyph.set("name", font.glyph_name(g))?;
        glyph.set("unicode", u.map_or(-1, i64::from))?;
        glyph.set("width", font.advance(g))?;
        glyph.set("vwidth", upem)?;
        let bbox = font.glyph_bbox(g).ok().flatten().unwrap_or([0.0; 4]);
        glyph.set(
            "boundingbox",
            lua.create_sequence_from(bbox.map(|x| x.round() as i64))?,
        )?;
        let class = font.gdef.as_ref().map_or(0, |d| d.glyph_class.get(g));
        glyph.set(
            "class",
            match class {
                1 => Some("base"),
                2 => Some("ligature"),
                3 => Some("mark"),
                4 => Some("component"),
                _ => None,
            },
        )?;
        glyphs.set(g, glyph)?;
    }
    t.set("glyphs", glyphs)?;
    let maps = lua.create_table()?;
    maps.set("map", map)?;
    maps.set("backmap", back)?;
    maps.set("backmax", count)?;
    t.set("map", maps)?;
    Ok(Some(t))
}

/// Installs `fontloader`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "info",
        lua.create_function(|lua, name: String| {
            let fail = |why: &str| {
                Ok((
                    Value::Nil,
                    Value::String(
                        lua.create_string(format!("font loading failed for {name} ({why})"))?,
                    ),
                ))
            };
            let Ok(data) = std::fs::read(&name) else {
                return fail("read error");
            };
            match info(&data) {
                Some(i) => Ok((Value::Table(to_table(lua, i)?), Value::Nil)),
                None => fail("no font"),
            }
        })?,
    )?;
    t.set(
        "open",
        lua.create_function(|lua, name: String| {
            let path = std::path::Path::new(&name);
            let data = crate::with_engine(lua, |e| e.read_file_recorded(path))?;
            let font = match data {
                Some(data) => open(lua, &name, &data)?,
                None => None,
            };
            font.ok_or_else(|| mlua::Error::runtime(format!("font loading failed for {name}")))
        })?,
    )?;
    t.set("to_table", lua.create_function(|_, t: Table| Ok(t))?)?;
    t.set("close", lua.create_function(|_, _: Value| Ok(()))?)?;
    t.set(
        "fields",
        lua.create_function(|_, t: Table| {
            t.pairs::<Value, Value>()
                .map(|p| p.map(|(k, _)| k))
                .collect::<mlua::Result<Vec<Value>>>()
        })?,
    )?;
    lua.globals().set("fontloader", t)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type1_dictionary() {
        let pfa = b"%!PS-AdobeFont-1.0: CMR10 003.002\n/FontInfo 7 dict dup begin\n\
            /version (003.002) readonly def\n/FullName (CMR10) readonly def\n\
            /FamilyName (Computer Modern) readonly def\n/Weight (Medium) readonly def\n\
            /ItalicAngle 0 def\nend readonly def\n/FontName /CMR10 def\ncurrentfile eexec";
        let i = info(pfa).unwrap();
        // LuaTeX 1.22 on cmr10.pfb.
        assert_eq!(
            (
                &*i.fontname,
                &*i.familyname,
                &*i.fullname,
                &*i.version,
                &*i.weight
            ),
            ("CMR10", "Computer Modern", "CMR10", "003.002", "Medium")
        );
    }

    #[test]
    fn weights() {
        assert_eq!(weight_name(400), "Book");
        assert_eq!(weight_name(700), "Bold");
    }
}
