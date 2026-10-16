//! A parsed OpenType font: all tables that font loading, shaping and
//! embedding need, in owned form.

use std::sync::Arc;

use crate::Error;
use crate::cff::Cff;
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
            .map(|g| self.glyph_bbox(g).ok().flatten())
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
}
