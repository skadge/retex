//! A parsed OpenType font: all tables that font loading, shaping and
//! embedding need, in owned form.

use std::sync::Arc;

use crate::Error;
use crate::cff::Cff;
use crate::cff::charstring::NullSink;
use crate::cmap::Cmap;
use crate::layout::{Gdef, Gpos, Gsub, parse_gpos, parse_gsub};
use crate::sfnt::{Head, Hhea, Hmtx, NameRecord, Os2, Post, TableDirectory, Tag};

/// A parsed OpenType (CFF or TrueType outlines) font.
#[derive(Debug, Clone)]
pub struct OpenTypeFont {
    /// The table directory.
    pub directory: TableDirectory,
    /// `head`.
    pub head: Head,
    /// `hhea`.
    pub hhea: Hhea,
    /// The number of glyphs (`maxp`).
    pub num_glyphs: u16,
    /// `hmtx`.
    pub hmtx: Hmtx,
    /// `cmap` (Unicode subtables).
    pub cmap: Cmap,
    /// `OS/2`, if present.
    pub os2: Option<Os2>,
    /// `post`, if present.
    pub post: Option<Post>,
    /// `name` records.
    pub names: Vec<NameRecord>,
    /// The `CFF ` table, for fonts with PostScript outlines.
    pub cff: Option<Arc<Cff>>,
    /// `GSUB`, if present.
    pub gsub: Option<Gsub>,
    /// `GPOS`, if present.
    pub gpos: Option<Gpos>,
    /// `GDEF`, if present.
    pub gdef: Option<Gdef>,
    /// Glyph bounding boxes from `glyf` (TrueType outlines only).
    pub glyf_bboxes: Option<Vec<Option<[i16; 4]>>>,
    /// The boxes of colour bitmap glyphs (`CBLC`/`CBDT`, see
    /// [`crate::cbdt`], else `sbix`, see [`crate::sbix`]) in font units,
    /// for fonts without outlines.
    pub bitmap_bboxes: Option<Vec<Option<[i16; 4]>>>,
    /// The boxes of the `sbix` images of a font that also has outlines,
    /// in font units: in mode=harf, its glyphs are drawn as their
    /// outlines and then as their images.
    pub image_bboxes: Option<Vec<Option<[i16; 4]>>>,
    /// The colour layers of the glyphs (`COLR` version 0 and `CPAL`, see
    /// [`crate::colr`]); malformed tables are ignored.
    pub color_layers: Option<crate::colr::ColorLayers>,
    /// The paint graphs of `COLR` version 1 (see [`crate::colrv1`]),
    /// which give their glyphs' boxes in mode=harf; malformed tables are
    /// ignored.
    pub paint_graphs: Option<Arc<crate::colrv1::PaintGraphs>>,
    /// The `MATH` table (a malformed one is ignored).
    pub math: Option<crate::math::MathTable>,
    /// Advance widths with fractions of a unit, which an instance of a
    /// variable font may have (see [`crate::variations`]), in place of
    /// `hmtx`'s for the TeX font.
    pub fractional_advances: Option<Arc<Vec<f64>>>,
}

impl OpenTypeFont {
    /// Parses font number `index` (0 unless `data` is a collection).
    pub fn parse(data: &[u8], index: u32) -> Result<OpenTypeFont, Error> {
        let directory = TableDirectory::parse(data, index)?;
        let req = |t: &str| -> Result<&[u8], Error> {
            directory
                .table(data, Tag::new(t))?
                .ok_or(Error::MissingTable(Tag::new(t)))
        };
        let opt = |t: &str| directory.table(data, Tag::new(t));
        let head = Head::parse(req("head")?)?;
        let hhea = Hhea::parse(req("hhea")?)?;
        let num_glyphs = crate::sfnt::parse_maxp(req("maxp")?)?;
        let hmtx = Hmtx::parse(req("hmtx")?, hhea.number_of_h_metrics, num_glyphs)?;
        let cmap = match opt("cmap")? {
            Some(d) => Cmap::parse(d)?,
            None => Cmap::default(),
        };
        let os2 = opt("OS/2")?.map(Os2::parse).transpose()?;
        let post = opt("post")?.map(Post::parse).transpose()?;
        let names = match opt("name")? {
            Some(d) => crate::sfnt::parse_name(d)?,
            None => Vec::new(),
        };
        let cff = opt("CFF ")?.map(Cff::parse).transpose()?.map(Arc::new);
        let gsub = opt("GSUB")?.map(parse_gsub).transpose()?;
        let gpos = opt("GPOS")?.map(parse_gpos).transpose()?;
        let gdef = opt("GDEF")?.map(Gdef::parse).transpose()?;
        let glyf_bboxes = match (opt("glyf")?, opt("loca")?) {
            (Some(glyf), Some(loca)) if cff.is_none() => Some(crate::glyf::bboxes(
                glyf,
                loca,
                head.index_to_loc_format,
                num_glyphs,
            )?),
            _ => None,
        };
        let outlines = glyf_bboxes.is_some() || cff.is_some();
        let cbdt = match (outlines, opt("CBLC")?, opt("CBDT")?) {
            (false, Some(cblc), Some(cbdt)) => {
                crate::cbdt::ColorBitmaps::parse(cblc, cbdt, num_glyphs)
                    .ok()
                    .flatten()
                    .map(|b| b.bboxes(head.units_per_em))
            }
            _ => None,
        };
        let sbix = match (&cbdt, opt("sbix")?) {
            (None, Some(t)) => crate::sbix::Sbix::parse(t, num_glyphs)
                .ok()
                .flatten()
                .map(|s| s.bboxes(head.units_per_em)),
            _ => None,
        };
        let (bitmap_bboxes, image_bboxes) = match (cbdt, sbix) {
            (Some(b), _) => (Some(b), None),
            (None, Some(s)) if outlines => (None, Some(s)),
            (None, s) => (s, None),
        };
        let color_layers = match (opt("COLR")?, opt("CPAL")?) {
            (Some(colr), Some(cpal)) => crate::colr::ColorLayers::parse(colr, cpal).ok().flatten(),
            _ => None,
        };
        let cpal = opt("CPAL")?;
        let paint_graphs = opt("COLR")?
            .and_then(|c| crate::colrv1::PaintGraphs::parse(c).ok().flatten())
            .map(|g| Arc::new(g.with_palette(cpal)));
        let math = opt("MATH")?.and_then(|d| crate::math::MathTable::parse(d).ok());
        Ok(OpenTypeFont {
            directory,
            head,
            hhea,
            num_glyphs,
            hmtx,
            cmap,
            os2,
            post,
            names,
            cff,
            gsub,
            gpos,
            gdef,
            glyf_bboxes,
            bitmap_bboxes,
            image_bboxes,
            color_layers,
            paint_graphs,
            math,
            fractional_advances: None,
        })
    }

    /// Units per em.
    pub fn units_per_em(&self) -> u16 {
        self.head.units_per_em
    }

    /// The advance width of glyph `gid` in font units.
    pub fn advance(&self, gid: u16) -> u16 {
        self.hmtx.advances.get(gid as usize).copied().unwrap_or(0)
    }

    /// The advance width of glyph `gid`, with its fraction if it has one.
    pub fn advance_exact(&self, gid: u16) -> f64 {
        match self
            .fractional_advances
            .as_ref()
            .and_then(|a| a.get(gid as usize))
        {
            Some(&a) => a,
            None => f64::from(self.advance(gid)),
        }
    }

    /// The advance width of glyph `gid` that luaotfload gives a font
    /// loaded in node or base mode: that of `hmtx` or, if it is 0 in a CFF
    /// font, the width in the glyph's charstring, rounded to an integer.
    /// It can be negative, which `hmtx` cannot express (observed: the
    /// `\underbrace` of Concrete Math, 0 in `hmtx`, is -600 units wide).
    pub fn charstring_advance(&self, gid: u16) -> f64 {
        let advance = self.advance_exact(gid);
        if advance != 0.0 {
            return advance;
        }
        self.cff
            .as_ref()
            .and_then(|c| c.outline(gid, &mut NullSink).ok())
            // The arithmetic of a malformed charstring has no such bounds.
            .map_or(0.0, |w| (w + 0.5).floor().clamp(-65535.0, 65535.0))
    }

    /// The first `name` record with the given name id, preferring
    /// Windows English (US) records.
    pub fn name(&self, name_id: u16) -> Option<&str> {
        self.names
            .iter()
            .filter(|n| n.name_id == name_id)
            .min_by_key(|n| match (n.platform_id, n.language_id) {
                (3, 0x409) => 0,
                (3, _) => 1,
                (0, _) => 2,
                _ => 3,
            })
            .map(|n| n.value.as_str())
    }

    /// The PostScript name (`name` id 6, else the CFF name).
    pub fn postscript_name(&self) -> String {
        if let Some(n) = self.name(6) {
            return n.to_string();
        }
        self.cff
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default()
    }

    /// The glyph name of `gid`, from CFF or `post`.
    pub fn glyph_name(&self, gid: u16) -> Option<&str> {
        if let Some(c) = &self.cff {
            return c.glyph_name(gid);
        }
        self.post
            .as_ref()
            .and_then(|p| p.glyph_names.get(gid as usize))
            .map(String::as_str)
    }

    /// The control-point bounding boxes of all glyphs (see
    /// [`OpenTypeFont::glyph_bbox`]); glyphs whose outline cannot be
    /// interpreted count as empty.
    pub fn glyph_bboxes(&self) -> Vec<Option<[f64; 4]>> {
        (0..self.num_glyphs)
            .map(|g| match &self.cff {
                Some(c) => c.cached_control_box(g),
                None => self.glyph_bbox(g).ok().flatten(),
            })
            .collect()
    }

    /// The control-point bounding box of glyph `gid` in font units
    /// (`[xmin, ymin, xmax, ymax]`), or `None` for an empty glyph. For CFF
    /// fonts this is the box of all outline points including off-curve
    /// control points; for TrueType fonts it is the box stored in `glyf`.
    pub fn glyph_bbox(&self, gid: u16) -> Result<Option<[f64; 4]>, Error> {
        if let Some(c) = &self.cff {
            return c.control_box(gid);
        }
        Ok(self
            .glyf_bboxes
            .as_ref()
            .and_then(|b| b.get(gid as usize).copied().flatten())
            .map(|b| b.map(f64::from)))
    }

    /// Whether the `GSUB` or `GPOS` table has script `script` (compared
    /// case-insensitively; `dflt` names `DFLT`), as luaotfload's
    /// `aux.provides_script` reports it.
    pub fn provides_script(&self, script: &str) -> bool {
        self.find_scripts(script).next().is_some()
    }

    /// Whether `script` has language system `lang` (case-insensitive;
    /// `dflt` is the default language system, which every script has), as
    /// `aux.provides_language` reports it.
    pub fn provides_language(&self, script: &str, lang: &str) -> bool {
        if tag_eq(lang, "dflt") {
            return self.provides_script(script);
        }
        self.find_scripts(script)
            .any(|(_, s)| s.langs.iter().any(|(t, _)| tag_eq(lang, &t.as_str())))
    }

    /// Whether `feature` (case-sensitive) is enabled for `script` and
    /// `lang` in `GSUB` or `GPOS`, as `aux.provides_feature` reports it.
    /// A language the script does not list has no features.
    pub fn provides_feature(&self, script: &str, lang: &str, feature: &str) -> bool {
        let tag = crate::Tag::new(feature);
        let mut tables: Vec<(
            &[crate::layout::common::Feature],
            &crate::layout::common::Script,
        )> = Vec::new();
        if let Some(t) = &self.gsub {
            for s in t.scripts.iter().filter(|s| script_eq(script, s.tag)) {
                tables.push((&t.features, s));
            }
        }
        if let Some(t) = &self.gpos {
            for s in t.scripts.iter().filter(|s| script_eq(script, s.tag)) {
                tables.push((&t.features, s));
            }
        }
        tables.into_iter().any(|(features, s)| {
            let ls = if tag_eq(lang, "dflt") {
                s.default.as_ref()
            } else {
                s.langs
                    .iter()
                    .find(|(t, _)| tag_eq(lang, &t.as_str()))
                    .map(|(_, l)| l)
            };
            ls.is_some_and(|ls| {
                ls.required
                    .iter()
                    .chain(&ls.features)
                    .any(|&fi| features.get(fi as usize).is_some_and(|f| f.tag == tag))
            })
        })
    }

    fn find_scripts<'a>(
        &'a self,
        script: &'a str,
    ) -> impl Iterator<Item = (usize, &'a crate::layout::common::Script)> + 'a {
        let g = self
            .gsub
            .as_ref()
            .map(|t| t.scripts.as_slice())
            .unwrap_or(&[]);
        let p = self
            .gpos
            .as_ref()
            .map(|t| t.scripts.as_slice())
            .unwrap_or(&[]);
        g.iter()
            .map(|s| (0, s))
            .chain(p.iter().map(|s| (1, s)))
            .filter(move |(_, s)| script_eq(script, s.tag))
    }

    /// The glyph id of the glyph named `name`.
    pub fn glyph_by_name(&self, name: &str) -> Option<u16> {
        (0..self.num_glyphs).find(|&g| self.glyph_name(g) == Some(name))
    }
}

/// Compares an OpenType tag (padded with spaces) with a user-given name,
/// ignoring case and padding.
fn tag_eq(user: &str, tag: &str) -> bool {
    user.trim().eq_ignore_ascii_case(tag.trim_end())
}

/// [`tag_eq`] for scripts, where `dflt` also names `DFLT`.
fn script_eq(user: &str, tag: crate::Tag) -> bool {
    tag_eq(user, &tag.as_str())
}
