//! The high-level backend API: pages, fonts and the document structure.
//!
//! # Object layout (observed in LuaTeX 1.22 output)
//!
//! * Each page allocates three numbers when it begins: resources, page,
//!   contents (in that order); fonts first used on the page get their `Type0`
//!   number while the page is built. When the page ends, the content stream
//!   is written, then the page dictionary, then the resources.
//! * Pages are grouped into leaf `Pages` nodes of at most 10 kids. A leaf's
//!   number is allocated when the first of its pages is written. At the end
//!   of the document, the fonts are written (in the reverse order of first
//!   use), then the upper levels of the page tree are allocated level by
//!   level (again in groups of 10), and all `Pages` nodes are written,
//!   leaves first and root last. The root has no `/Parent`; LuaTeX leaves
//!   two spaces in its place: `<< /Type /Pages  /Count 1 /Kids [ 2 0 R ] >>`.
//! * Then the catalog `<< /Type /Catalog /Pages n 0 R >>`, the Info
//!   dictionary, and the cross-reference section.
//! * With interactive features (see [`crate::interactive`]), a page that
//!   was referred to before it was shipped (`\pdffeedback pageref`) keeps
//!   its number, and only the resources and contents are allocated when it
//!   begins. When the page ends, the order is: contents, page dictionary
//!   (with the page attributes after `/MediaBox` and `/Annots` last, its
//!   array allocated then), the `/Annots` array, the objects referred to on
//!   the page (`\pdfextension refobj`), the annotations, the links, the
//!   destinations, the resources.
//! * At the end: destinations that were referred to but never defined (as
//!   `[ last-page 0 R /Fit ]`), the fonts, the page tree (the root with the
//!   `pagesattr` texts), the outlines, the name tree, the `/Names`
//!   dictionary, threads that were referred to but never defined, the
//!   catalog (`/Pages`, `/Threads`, `/Outlines`, `/Names`, the catalog
//!   texts, `/OpenAction`), the Info dictionary.
//! * A page dictionary is
//!   `<< /Type /Page /Contents c 0 R /Resources r 0 R /MediaBox [ 0 0 w h ] /Parent p 0 R >>`
//!   and its resources
//!   `<< /Font << /F15 4 0 R >> /ProcSet [ /PDF /Text ] >>`, fonts in order
//!   of first use on the page; a page without text has
//!   `<< /ProcSet [ /PDF ] >>`.
//! * A font's resource name is `/F<n>` with `n` the TeX font number of the
//!   first TeX font defined for that PDF font: TeX fonts that share a font
//!   file (for example the same font at two sizes) share one PDF font.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;

use crate::Error;
use crate::content::{Content, LiteralMode};
use crate::font::{FontKind, FontProgram, FontSpec, write_font};
use crate::info::InfoOptions;
use crate::interactive::{
    DestView, LinkAction, OutlineItem, annot_dict, dest_object, link_dict, write_name_tree,
    write_outlines,
};
use crate::num::{DecimalDigits, Sp, sp_to_scaled_bp, write_fixed};
use crate::object::ObjRef;
use crate::writer::{ObjCounter, PdfWriter, Trailer, WriterOptions};

/// Number of kids per `Pages` node.
pub const PAGES_PER_NODE: usize = 10;

/// Document options, mirroring the corresponding `\pdfvariable`s.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Compression and file version.
    pub writer: WriterOptions,
    /// `\pdfvariable decimaldigits`.
    pub decimal_digits: DecimalDigits,
    /// `\pdfvariable omitcidset`.
    pub omit_cidset: bool,
    /// No `/ProcSet` in resource dictionaries (`\pdfvariable omitprocset`).
    pub omit_procset: bool,
    /// Info dictionary and `/ID`.
    pub info: InfoOptions,
    /// Where object numbers come from (shared with the engine).
    pub counter: ObjCounter,
    /// Small corrections outside the compatibility mode ([`crate::tidy`]):
    /// page boxes inside the MediaBox.
    pub tidy: bool,
}

/// An object given by the document's author (`\pdfextension obj`,
/// `pdf.obj`), written as is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawObject {
    /// A non-stream object.
    Plain {
        /// The object's text.
        body: Vec<u8>,
        /// Whether it may go into an object stream (not `uncompressed`).
        objstm: bool,
    },
    /// A stream.
    Stream {
        /// Extra dictionary entries (`attr`).
        attr: Vec<u8>,
        /// The stream data.
        data: Vec<u8>,
        /// Whether the data is compressed when `compresslevel > 0`.
        compress: bool,
    },
}

/// Document-level additions, written by [`Document::finish`].
#[derive(Clone, Debug, Default)]
pub struct DocExtras {
    /// Destinations that were referred to but never defined; they are
    /// written as `[ last-page /Fit ]`, in this order.
    pub missing_dests: Vec<ObjRef>,
    /// `\pdfvariable pagesattr` and `pdf.setpagesattributes` texts, for
    /// the root of the page tree.
    pub pages_attr: (Vec<u8>, Vec<u8>),
    /// Outline entries in creation order.
    pub outlines: Vec<OutlineItem>,
    /// Named destinations, sorted by name.
    pub dest_names: Vec<(Vec<u8>, ObjRef)>,
    /// `\pdfextension names` and `pdf.setnames` texts.
    pub names: (Vec<u8>, Vec<u8>),
    /// Threads that were referred to but never defined: the thread object
    /// and its title.
    pub missing_threads: Vec<(ObjRef, Vec<u8>)>,
    /// `\pdfextension catalog` and `pdf.setcatalog` texts.
    pub catalog: (Vec<u8>, Vec<u8>),
    /// The catalog's `/OpenAction`.
    pub open_action: Option<ObjRef>,
    /// `\pdfextension trailer` text.
    pub trailer: Vec<u8>,
    /// `\pdfvariable trailerid`: replaces the computed `/ID`, verbatim.
    pub trailer_id: Vec<u8>,
    /// Glyph names to Unicode code points (`\pdfextension
    /// glyphtounicode`) when Type 1 fonts get `ToUnicode` CMaps
    /// (`\pdfvariable gentounicode`).
    pub to_unicode: Option<HashMap<String, Vec<u16>>>,
    /// `\pdfvariable omitcharset`.
    pub omit_charset: bool,
    /// `\pdfvariable omitinfodict`: no information dictionary.
    pub omit_info: bool,
}

/// `/ProcSet` entry `/ImageB` (grey images).
pub const PROCSET_B: u8 = 1;
/// `/ProcSet` entry `/ImageC` (colour images).
pub const PROCSET_C: u8 = 2;
/// `/ProcSet` entry `/ImageI` (indexed images).
pub const PROCSET_I: u8 = 4;

/// Identifies a PDF font added with [`Document::add_font`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub usize);

struct EmbeddedFont {
    spec: FontSpec,
    /// Resource number (`/F<n>`).
    res: Option<u32>,
    /// The Type0 object, allocated at first use.
    type0: Option<ObjRef>,
    used: BTreeSet<u16>,
    /// `used` as a bit set, for the per-glyph test.
    used_bits: Vec<u64>,
    /// Glyph advances (`GlyphInfo::advance`) by CID in tenths of a `/W`
    /// unit (`i32::MIN`: no such glyph), for the per-glyph lookup.
    widths: Vec<i32>,
}

struct OpenPage {
    width: Sp,
    height: Sp,
    resources: ObjRef,
    page: ObjRef,
    contents: ObjRef,
    content: Content,
    fonts: Vec<AnyFont>,
    extra_resources: Vec<u8>,
    /// Images used on the page, in order of first use: object number and
    /// resource number (`/Im<n>`).
    images: Vec<(u32, u32)>,
    /// Page attributes (`\pdfvariable pageattr`), written after `/MediaBox`.
    attr: Vec<u8>,
    /// Annotations: the object and its dictionary, or `None` for objects
    /// written by other means (`pdf.registerannot`).
    annots: Vec<(ObjRef, Option<Vec<u8>>)>,
    /// Link annotations.
    links: Vec<(ObjRef, Vec<u8>)>,
    /// Objects to write with the page (`\pdfextension refobj`).
    objects: Vec<(ObjRef, RawObject)>,
    /// Destinations on the page.
    dests: Vec<(ObjRef, Vec<u8>)>,
    /// Set when the contents and the page dictionary have been written:
    /// the `/Annots` array, if any.
    closed: Option<Option<ObjRef>>,
    /// Box resources (`\saveboxresource`) used, in order of first use:
    /// object number and resource number (`/Fm<n>`).
    box_forms: Vec<(u32, u32)>,
}

/// A resource dictionary waiting to be written: complete but for the
/// `/ProcSet` entries of its images, which are known once they are
/// written (LuaTeX writes the images a page or form uses after it).
struct PendingResources {
    text: Vec<u8>,
    images: Vec<u32>,
}

/// The program of font `f`, from `programs`.
fn font_program<F>(programs: &mut F, fid: FontId, f: &EmbeddedFont) -> Result<FontProgram, Error>
where
    F: FnMut(FontId, &FontSpec, &BTreeSet<u16>) -> Result<FontProgram, String>,
{
    programs(fid, &f.spec, &f.used).map_err(|msg| Error::FontProgram {
        font: f.spec.ps_name.clone(),
        msg,
    })
}

/// A font of either kind: added with [`Document::add_font`], or a Type 1
/// font (index in `Document::type1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnyFont {
    Ot(FontId),
    T1(usize),
}

/// A Type 1 font: the PDF font of the TeX fonts loaded from one TFM file.
struct Type1Font {
    /// Resource number (`/F<n>`): the first TeX font using it.
    res: u32,
    /// The font dictionary, numbered at first use.
    obj: Option<ObjRef>,
    spec: crate::type1::Type1Spec,
    used: BTreeSet<u8>,
}

/// A box resource being written (`\saveboxresource`): drawing goes into
/// its own content stream and resources.
struct OpenForm {
    n: u32,
    obj: ObjRef,
    size: (Sp, Sp, Sp),
    attr: Vec<u8>,
    resources: Vec<u8>,
    target: OpenPage,
}

/// What a document wrote up to some point, for splicing it with another
/// run's output ([`Document::splice`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefix {
    /// The bytes written.
    pub len: u64,
    /// Where the objects are ([`PdfWriter::xref_state`]).
    pub xref: Vec<(u8, u64, u32)>,
    /// The glyphs used in each font.
    pub glyphs: Vec<Vec<u16>>,
    /// The characters used in each Type 1 font.
    pub type1: Vec<Vec<u8>>,
}

impl Prefix {
    /// The prefix as bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        let u = |b: &mut Vec<u8>, v: u64| b.extend_from_slice(&v.to_le_bytes());
        u(&mut b, self.len);
        u(&mut b, self.xref.len() as u64);
        for (k, o, i) in &self.xref {
            b.push(*k);
            u(&mut b, *o);
            u(&mut b, (*i).into());
        }
        u(&mut b, self.glyphs.len() as u64);
        for g in &self.glyphs {
            u(&mut b, g.len() as u64);
            for c in g {
                b.extend_from_slice(&c.to_le_bytes());
            }
        }
        u(&mut b, self.type1.len() as u64);
        for g in &self.type1 {
            u(&mut b, g.len() as u64);
            b.extend_from_slice(g);
        }
        b
    }

    /// Reads what [`encode`](Self::encode) wrote.
    pub fn decode(mut b: &[u8]) -> Option<Prefix> {
        fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            if b.len() < n {
                return None;
            }
            let (x, rest) = b.split_at(n);
            *b = rest;
            Some(x)
        }
        fn u(b: &mut &[u8]) -> Option<u64> {
            Some(u64::from_le_bytes(take(b, 8)?.try_into().ok()?))
        }
        let len = u(&mut b)?;
        let n = u(&mut b)? as usize;
        let mut xref = Vec::with_capacity(n.min(1 << 24));
        for _ in 0..n {
            let k = take(&mut b, 1)?[0];
            xref.push((k, u(&mut b)?, u(&mut b)? as u32));
        }
        let mut glyphs = Vec::new();
        for _ in 0..u(&mut b)? {
            let m = u(&mut b)? as usize;
            let raw = take(&mut b, m.checked_mul(2)?)?;
            glyphs.push(
                raw.chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect(),
            );
        }
        let mut type1 = Vec::new();
        for _ in 0..u(&mut b)? {
            let m = u(&mut b)? as usize;
            type1.push(take(&mut b, m)?.to_vec());
        }
        Some(Prefix {
            len,
            xref,
            glyphs,
            type1,
        })
    }
}

#[cfg(test)]
mod prefix_tests {
    use super::Prefix;

    #[test]
    fn prefix_round_trip() {
        let p = Prefix {
            len: 1234,
            xref: vec![(0, 0, 0), (1, 15, 0), (2, 7, 3)],
            glyphs: vec![vec![1, 2, 300], vec![]],
            type1: vec![vec![65, 66]],
        };
        assert_eq!(Prefix::decode(&p.encode()), Some(p.clone()));
        assert_eq!(Prefix::decode(&p.encode()[..20]), None);
    }
}

/// How the glyphs of a TeX font are drawn: slant and horizontal extension
/// (thousandths, the text matrix), text rendering mode and stroke width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct FontEffects {
    slant: i64,
    extend: i64,
    mode: i64,
    width: i64,
}

impl Default for FontEffects {
    fn default() -> Self {
        FontEffects {
            slant: 0,
            extend: 1000,
            mode: 0,
            width: 0,
        }
    }
}

/// What LuaTeX prints while it writes the fonts at the end of the file
/// (see [`Document::finish_noting`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontNote<'a> {
    /// The first font using encoding file `name` (as its map line names
    /// it) is written.
    Encoding(&'a str),
    /// A font drawn from the PK file at this path is written.
    Bitmap(&'a str),
    /// A warning about the font map.
    Warning(&'a str),
}

/// A PDF document being written.
///
/// The engine adds the fonts it uses ([`Document::add_font`]), maps its TeX
/// fonts to them ([`Document::define_font`]), then ships out pages: between
/// [`Document::begin_page`] and [`Document::end_page`] it places glyphs,
/// rules and literals at absolute positions. [`Document::finish`] embeds
/// the fonts and writes the document structure.
///
/// Positions are in sp from the lower-left corner of the page, *y* up; see
/// the [`content`](crate::content) module for the rounding rules.
pub struct Document<W: Write> {
    w: PdfWriter<W>,
    opts: Options,
    fonts: Vec<EmbeddedFont>,
    /// The PDF font and size of each TeX font, by TeX font number.
    tex_fonts: Vec<Option<(FontId, Sp)>>,
    /// The slant and extension (thousandths) and the text rendering mode
    /// and stroke width of the TeX fonts that have them (luaotfload's
    /// `slant=`, `extend=` and `embolden=`).
    tex_font_effects: HashMap<u32, FontEffects>,
    /// Fonts in order of first use.
    font_order: Vec<AnyFont>,
    /// Leaf `Pages` nodes and their kids.
    leaves: Vec<(ObjRef, Vec<ObjRef>)>,
    /// The order index of the first page of each leaf, that of the last
    /// page, and the one set for the current page.
    leaf_order: Vec<i64>,
    last_order: i64,
    page_order: Option<i64>,
    page: Option<OpenPage>,
    /// Image XObjects written, by image number: the object and the
    /// `/ProcSet` entries its use adds ([`PROCSET_B`] …).
    images: HashMap<u32, (ObjRef, u8)>,
    /// The last page shipped: its object and size.
    last_page: Option<(ObjRef, Sp, Sp)>,
    extras: DocExtras,
    /// Box resources written.
    box_forms: std::collections::HashSet<u32>,
    /// Box resources being written, innermost last.
    open_forms: Vec<OpenForm>,
    /// Resource dictionaries of forms whose streams are written, waiting
    /// for the forms they use (innermost last).
    form_resources: Vec<(ObjRef, PendingResources)>,
    /// The resource dictionary of the page ended last, waiting likewise.
    page_resources: Option<(ObjRef, PendingResources)>,
    /// Whether [`end_page`](Self::end_page) leaves the page's resources to
    /// [`close_page_resources`](Self::close_page_resources), so that the
    /// forms the page uses can be written before them (LuaTeX's order).
    pub defer_page_resources: bool,
    /// Type 1 fonts, and the TeX fonts drawn with them (font, size).
    type1: Vec<Type1Font>,
    tex_type1: HashMap<u32, (usize, Sp)>,
    /// The TeX widths (sp) of each Type 1-drawn TeX font's characters (the
    /// fonts of one PDF font have their own sizes), for pdfTeX's text
    /// positioning.
    tex_widths: HashMap<u32, HashMap<u8, i32>>,
    /// Type 1 fonts by TFM name.
    type1_by_tfm: HashMap<String, usize>,
}

impl<W: Write> Document<W> {
    /// The output the file is written to.
    pub fn output_mut(&mut self) -> &mut W {
        self.w.output_mut()
    }

    /// What was written so far, for [`splice`](Self::splice) into the
    /// output of another run. Waits for the streams being compressed.
    pub fn prefix(&mut self) -> Prefix {
        self.w.settle_deferred();
        Prefix {
            len: self.w.pos(),
            xref: self.w.xref_state(),
            glyphs: self
                .fonts
                .iter()
                .map(|f| f.used.iter().copied().collect())
                .collect(),
            type1: self
                .type1
                .iter()
                .map(|f| f.used.iter().copied().collect())
                .collect(),
        }
    }

    /// Continues in `out` after another run's `prefix` followed by this
    /// run's output from `cut` on (see [`PdfWriter::splice`]); `out` has
    /// `len` bytes. The fonts get the glyphs used in both runs: possibly
    /// more than a single run would embed, if the other run stopped using
    /// some before the point.
    pub fn splice(&mut self, out: W, prefix: &Prefix, cut: u64, len: u64) {
        self.w.splice(out, prefix.len, &prefix.xref, cut, len);
        for (f, glyphs) in self.fonts.iter_mut().zip(&prefix.glyphs) {
            for &cid in glyphs {
                let (word, bit) = (usize::from(cid >> 6), 1u64 << (cid & 63));
                if let Some(w) = f.used_bits.get_mut(word) {
                    *w |= bit;
                }
                f.used.insert(cid);
            }
        }
        for (f, chars) in self.type1.iter_mut().zip(&prefix.type1) {
            f.used.extend(chars.iter().copied());
        }
    }

    /// Adds what decides the document's further output to `h` (see
    /// [`PdfWriter::fingerprint`](crate::writer::PdfWriter::fingerprint)):
    /// not the glyphs used so far, which only add to the font subsets.
    pub fn fingerprint(&mut self, h: &mut impl std::hash::Hasher) {
        use std::fmt::Write as _;
        self.w.fingerprint(h);
        let mut s = String::new();
        for f in &self.fonts {
            let _ = write!(s, "{:?}{:?}{};", f.res, f.type0, f.spec.ps_name);
        }
        for f in &self.type1 {
            let _ = write!(s, "{:?}{:?}{};", f.res, f.obj, f.spec.ps_name);
        }
        let _ = write!(
            s,
            "{:?}{:?}{:?}{:?}",
            self.tex_fonts,
            {
                let mut e: Vec<_> = self.tex_font_effects.iter().collect();
                e.sort();
                e
            },
            self.font_order,
            (&self.leaves, &self.leaf_order, self.last_order)
        );
        let _ = write!(
            s,
            "{}{:?}{:?}",
            self.page.is_some(),
            self.last_page,
            self.extras
        );
        let mut images: Vec<_> = self.images.iter().collect();
        images.sort();
        let mut forms: Vec<_> = self.box_forms.iter().collect();
        forms.sort();
        let _ = write!(s, "{images:?}{forms:?}{}", self.open_forms.len());
        for (r, p) in self.form_resources.iter().chain(&self.page_resources) {
            let _ = write!(s, "{r:?}{:?}{:?}", p.text, p.images);
        }
        let mut t1: Vec<_> = self.tex_type1.iter().collect();
        t1.sort();
        let mut tfm: Vec<_> = self.type1_by_tfm.iter().collect();
        tfm.sort();
        let _ = write!(s, "{t1:?}{tfm:?}{}", self.defer_page_resources);
        h.write(s.as_bytes());
    }

    /// Waits for the streams being compressed on worker threads (see
    /// [`PdfWriter::settle_deferred`](crate::writer::PdfWriter::settle_deferred)).
    pub fn settle_deferred(&mut self) {
        self.w.settle_deferred();
    }

    /// Starts a document, writing the PDF header to `out`.
    pub fn new(out: W, opts: Options) -> Result<Self, Error> {
        Ok(Document {
            w: PdfWriter::with_counter(out, opts.writer, opts.counter.clone())?,
            opts,
            fonts: Vec::new(),
            tex_fonts: Vec::new(),
            tex_font_effects: HashMap::new(),
            font_order: Vec::new(),
            leaves: Vec::new(),
            leaf_order: Vec::new(),
            last_order: 0,
            page_order: None,
            page: None,
            images: HashMap::new(),
            last_page: None,
            extras: DocExtras::default(),
            box_forms: std::collections::HashSet::new(),
            open_forms: Vec::new(),
            form_resources: Vec::new(),
            page_resources: None,
            defer_page_resources: false,
            type1: Vec::new(),
            tex_type1: HashMap::new(),
            tex_widths: HashMap::new(),
            type1_by_tfm: HashMap::new(),
        })
    }

    /// The low-level writer, for objects the engine creates itself
    /// (`\pdfextension obj`, annotations…).
    pub fn writer(&mut self) -> &mut PdfWriter<W> {
        &mut self.w
    }

    /// Adds a PDF font. Nothing is written until it is used.
    pub fn add_font(&mut self, spec: FontSpec) -> FontId {
        let n = spec.glyphs.keys().max().map_or(0, |&c| usize::from(c) + 1);
        let mut widths = vec![i32::MIN; n];
        // TrueType fonts are positioned with their `/W` widths, with one
        // decimal (DejaVu Sans at 10pt: "Hello" advances 2534.6
        // thousandths, not 2535).
        let by_widths = spec.kind == FontKind::TrueType || spec.position_by_widths;
        for (&cid, g) in &spec.glyphs {
            widths[usize::from(cid)] = if by_widths {
                g.width10
            } else {
                g.advance.saturating_mul(10)
            };
        }
        self.fonts.push(EmbeddedFont {
            spec,
            res: None,
            type0: None,
            used: BTreeSet::new(),
            used_bits: vec![0; 1024],
            widths,
        });
        FontId(self.fonts.len() - 1)
    }

    /// Declares TeX font `tex_font` as `font` at `size` (sp). The first TeX
    /// font declared for a PDF font gives it its resource name `/F<tex_font>`.
    pub fn define_font(&mut self, tex_font: u32, font: FontId, size: Sp) -> Result<(), Error> {
        let f = self
            .fonts
            .get_mut(font.0)
            .ok_or(Error::UnknownFont(tex_font))?;
        f.res.get_or_insert(tex_font);
        let i = tex_font as usize;
        if self.tex_fonts.len() <= i {
            self.tex_fonts.resize(i + 1, None);
        }
        self.tex_fonts[i] = Some((font, size));
        Ok(())
    }

    /// Draws TeX font `tex_font` slanted and extended (thousandths: the
    /// text matrix `extend 0 slant 1`), as LuaTeX does for a font table's
    /// `slant` and `extend`.
    pub fn set_font_effects(&mut self, tex_font: u32, slant: i64, extend: i64) {
        let e = self
            .tex_font_effects
            .get(&tex_font)
            .copied()
            .unwrap_or_default();
        self.put_font_effects(tex_font, FontEffects { slant, extend, ..e });
    }

    /// Draws TeX font `tex_font` with text rendering mode `mode` (`Tr`)
    /// and stroke width `width` (LuaTeX's integer units: 1000 gives
    /// `1.004 w`), as LuaTeX does for a font table's `mode` and `width`
    /// (luaotfload's `embolden=`).
    pub fn set_font_stroke(&mut self, tex_font: u32, mode: i64, width: i64) {
        let e = self
            .tex_font_effects
            .get(&tex_font)
            .copied()
            .unwrap_or_default();
        self.put_font_effects(tex_font, FontEffects { mode, width, ..e });
    }

    fn put_font_effects(&mut self, tex_font: u32, e: FontEffects) {
        if e == FontEffects::default() {
            self.tex_font_effects.remove(&tex_font);
        } else {
            self.tex_font_effects.insert(tex_font, e);
        }
    }

    /// Gives PDF font `font` the resource number and `Type0` object that
    /// TeX was told about before the font was used (`\pdffeedback
    /// fontname`, `fontobjnum`).
    pub fn preset_font(&mut self, font: FontId, res: u32, obj: ObjRef) {
        if let Some(f) = self.fonts.get_mut(font.0)
            && f.type0.is_none()
        {
            f.res = Some(res);
            f.type0 = Some(obj);
        }
    }

    /// Sets the text of glyph `gid` of PDF font `font` for its `ToUnicode`
    /// CMap (written at the end), if the font has that glyph.
    pub fn set_glyph_unicode(&mut self, font: FontId, gid: u16, text: String) {
        if let Some(g) = self
            .fonts
            .get_mut(font.0)
            .and_then(|f| f.spec.glyphs.get_mut(&gid))
        {
            g.unicode = text;
        }
    }

    /// Begins a page of the given size (`\pagewidth`, `\pageheight`).
    pub fn begin_page(&mut self, width: Sp, height: Sp) -> Result<(), Error> {
        self.begin_page_as(width, height, None)
    }

    /// Begins a page whose object number may have been allocated already
    /// (a page referred to before it is shipped).
    pub fn begin_page_as(
        &mut self,
        width: Sp,
        height: Sp,
        page: Option<ObjRef>,
    ) -> Result<(), Error> {
        if self.page.is_some() {
            return Err(Error::PageOpen);
        }
        let resources = self.w.alloc();
        let page = match page {
            Some(p) if p.0 > 0 && p.0 <= self.w.counter().get() && !self.w.is_written(p) => p,
            _ => self.w.alloc(),
        };
        let contents = self.w.alloc();
        self.page = Some(OpenPage {
            width,
            height,
            resources,
            page,
            contents,
            content: Content::new(self.opts.decimal_digits),
            fonts: Vec::new(),
            extra_resources: Vec::new(),
            images: Vec::new(),
            attr: Vec::new(),
            annots: Vec::new(),
            links: Vec::new(),
            objects: Vec::new(),
            dests: Vec::new(),
            closed: None,
            box_forms: Vec::new(),
        });
        Ok(())
    }

    /// The object of the page being built.
    pub fn page_ref(&self) -> Option<ObjRef> {
        self.page.as_ref().map(|p| p.page)
    }

    /// Adds page attributes (`\pdfvariable pageattr`, Lua's
    /// `pdf.setpageattributes`), each preceded by a space.
    pub fn add_page_attr(&mut self, raw: &[u8]) -> Result<(), Error> {
        let p = self.real_page()?;
        p.attr.push(b' ');
        p.attr.extend_from_slice(raw);
        Ok(())
    }

    /// Adds an annotation (`\pdfextension annot`) with rectangle `rect`
    /// (sp, page coordinates) to the current page.
    pub fn add_annot(&mut self, obj: ObjRef, rect: [Sp; 4], data: &[u8]) -> Result<(), Error> {
        let digits = self.opts.decimal_digits.get();
        let d = annot_dict(rect, data, digits);
        self.real_page()?.annots.push((obj, Some(d)));
        Ok(())
    }

    /// Lists an annotation written by other means in the page's `/Annots`.
    pub fn add_annot_ref(&mut self, obj: ObjRef) -> Result<(), Error> {
        self.real_page()?.annots.push((obj, None));
        Ok(())
    }

    /// Adds a link annotation (one rectangle of `\pdfextension startlink`)
    /// to the current page.
    pub fn add_link(
        &mut self,
        obj: ObjRef,
        rect: [Sp; 4],
        attr: &[u8],
        action: LinkAction<'_>,
    ) -> Result<(), Error> {
        let digits = self.opts.decimal_digits.get();
        let d = link_dict(rect, attr, action, digits);
        self.real_page()?.links.push((obj, d));
        Ok(())
    }

    /// Adds a destination on the current page.
    pub fn add_dest(&mut self, obj: ObjRef, view: DestView, named: bool) -> Result<(), Error> {
        let digits = self.opts.decimal_digits.get();
        let p = self.real_page()?;
        let d = dest_object(p.page, view, named, digits);
        p.dests.push((obj, d));
        Ok(())
    }

    /// Adds a structure destination of the current page: the array
    /// `[ elem 0 R /XYZ … ]` (observed), written with the page.
    pub fn add_struct_dest(
        &mut self,
        obj: ObjRef,
        elem: ObjRef,
        view: DestView,
    ) -> Result<(), Error> {
        let digits = self.opts.decimal_digits.get();
        let p = self.real_page()?;
        let d = dest_object(elem, view, false, digits);
        p.dests.push((obj, d));
        Ok(())
    }

    /// Writes `obj` together with the current page (`\pdfextension refobj`).
    pub fn add_page_object(&mut self, obj: ObjRef, raw: RawObject) -> Result<(), Error> {
        let p = self.real_page()?;
        if !p.objects.iter().any(|(o, _)| *o == obj) {
            p.objects.push((obj, raw));
        }
        Ok(())
    }

    /// Writes an author-given object now.
    pub fn write_raw(&mut self, obj: ObjRef, raw: &RawObject) -> Result<(), Error> {
        match raw {
            RawObject::Plain { body, objstm } => {
                if *objstm {
                    self.w.write_object(obj, body)
                } else {
                    // LuaTeX puts no further objects into object streams.
                    self.w.disable_object_streams();
                    self.w.write_object_direct(obj, body)
                }
            }
            RawObject::Stream {
                attr,
                data,
                compress,
            } => self.w.write_stream(obj, attr, data, *compress),
        }
    }

    /// Writes a non-stream object now (into an object stream if enabled).
    pub fn write_object(&mut self, obj: ObjRef, body: &[u8]) -> Result<(), Error> {
        self.w.write_object(obj, body)
    }

    /// The object-stream statistics, complete after [`Document::finish`].
    pub fn objstm_stats(&self) -> crate::writer::ObjStmStats {
        self.w.objstm_stats()
    }

    /// Allocates the object stream the next object goes into (see
    /// [`PdfWriter::start_object_stream`]).
    pub fn start_object_stream(&mut self) {
        self.w.start_object_stream();
    }

    /// Allocates an object number.
    pub fn alloc(&mut self) -> ObjRef {
        self.w.alloc()
    }

    /// Whether object `obj` has been written.
    pub fn is_written(&self, obj: ObjRef) -> bool {
        self.w.is_written(obj)
    }

    /// The document-level additions written at the end.
    pub fn extras_mut(&mut self) -> &mut DocExtras {
        &mut self.extras
    }

    /// The options the document is written with.
    pub fn options(&self) -> &Options {
        &self.opts
    }

    /// The Info dictionary's options, to change.
    pub fn info_mut(&mut self) -> &mut InfoOptions {
        &mut self.opts.info
    }

    /// Sets extra resource entries for the current page
    /// (`\pdfvariable pageresources`), written verbatim before `/Font`.
    pub fn set_page_resources(&mut self, raw: &[u8]) -> Result<(), Error> {
        let p = self.page.as_mut().ok_or(Error::NoPage)?;
        p.extra_resources = raw.to_vec();
        Ok(())
    }

    /// The page being shipped, even while a box resource is written into
    /// (annotations and destinations belong to pages).
    fn real_page(&mut self) -> Result<&mut OpenPage, Error> {
        self.page.as_mut().ok_or(Error::NoPage)
    }

    fn open(&mut self) -> Result<&mut OpenPage, Error> {
        match self.open_forms.last_mut() {
            Some(f) => Ok(&mut f.target),
            None => self.page.as_mut().ok_or(Error::NoPage),
        }
    }

    /// Draws TeX font `tex_font` (at `size`) with the Type 1 font `spec`.
    /// TeX fonts loaded from the same TFM file share one PDF font; PDF
    /// fonts with the same font file share the embedded program and
    /// descriptor (observed in LuaTeX).
    pub fn define_type1(&mut self, tex_font: u32, size: Sp, spec: crate::type1::Type1Spec) {
        self.tex_widths
            .insert(tex_font, spec.metrics.tex_widths.clone());
        // Bitmap fonts have rasters for one size.
        let key = match &spec.bitmap {
            Some(b) => format!("{}@{}", spec.tfm, b.size),
            None => spec.tfm.clone(),
        };
        let i = match self.type1_by_tfm.get(&key) {
            Some(&i) => i,
            None => {
                self.type1_by_tfm.insert(key, self.type1.len());
                self.type1.push(Type1Font {
                    res: tex_font,
                    obj: None,
                    spec,
                    used: BTreeSet::new(),
                });
                self.type1.len() - 1
            }
        };
        self.tex_type1.insert(tex_font, (i, size));
    }

    /// Sets the expansion factor (millionths of the width) of the glyphs
    /// placed next (font expansion); 0 for normal glyphs.
    pub fn set_glyph_expansion(&mut self, ef: i32) -> Result<(), Error> {
        self.open()?.content.set_expansion(ef);
        Ok(())
    }

    /// Places character `code` of a Type 1-drawn TeX font.
    pub fn glyph8(&mut self, tex_font: u32, code: u8, x: Sp, y: Sp) -> Result<(), Error> {
        let &(i, size) = self
            .tex_type1
            .get(&tex_font)
            .ok_or(Error::UnknownFont(tex_font))?;
        let in_form = !self.open_forms.is_empty();
        let f = &mut self.type1[i];
        if f.used.is_empty() {
            self.font_order.push(AnyFont::T1(i));
        }
        f.used.insert(code);
        let (res, width) = (
            f.res,
            f.spec.metrics.widths.get(&code).copied().unwrap_or(0),
        );
        let tex_width = self
            .tex_widths
            .get(&tex_font)
            .and_then(|w| w.get(&code))
            .copied();
        let (slant, extend) = (f.spec.slant, f.spec.extend);
        let page = match self.open_forms.last_mut() {
            Some(form) => &mut form.target,
            None => self.page.as_mut().ok_or(Error::NoPage)?,
        };
        page.content.set_font_effects(slant, extend);
        page.content.set_font_stroke(0, 0);
        page.content.use_tex_font(tex_font);
        if let Some(w) = tex_width {
            page.content.set_tex_width(w);
        }
        page.content.glyph8(res, size, code, width, x, y);
        page.content.set_font_effects(0, 1000);
        if !page.fonts.contains(&AnyFont::T1(i)) {
            page.fonts.push(AnyFont::T1(i));
            // As for other fonts: numbered at first use on a page, when
            // the form ends in a form.
            if !in_form && self.type1[i].obj.is_none() {
                self.type1[i].obj = Some(self.w.alloc());
            }
        }
        Ok(())
    }

    /// Writes bitmap font `i` as a Type 3 font: the glyph procedures, the
    /// font dictionary, its widths, encoding and procedures (observed
    /// order).
    fn write_type3(&mut self, i: usize) -> Result<(), Error> {
        let f = &self.type1[i];
        let Some(b) = f.spec.bitmap.clone() else {
            return Ok(());
        };
        let used = f.used.clone();
        let res = f.res;
        // In pixels at `res`, from the TeX width (sp) when there is one.
        let width = |c: u8| match f.spec.metrics.tex_widths.get(&c) {
            Some(&sp) => crate::pk::tex_pixel_width(sp, b.size, b.res),
            None => {
                let w = f.spec.metrics.widths.get(&c).copied().unwrap_or(0);
                crate::pk::pixel_width(w, b.size, b.res)
            }
        };
        let widths: Vec<(u8, f64)> = used.iter().map(|&c| (c, width(c))).collect();
        let mut procs = String::from("<<");
        let mut bbox: Option<[i32; 4]> = None;
        for &(c, wx) in &widths {
            let Some(g) = b.font.glyphs.get(&c) else {
                continue;
            };
            let r = self.w.alloc();
            self.w
                .write_stream(r, b"", &crate::pk::char_proc(g, wx), true)?;
            procs.push_str(&format!(" /a{c} {r}"));
            let gb = g.bbox();
            bbox = Some(match bbox {
                None => gb,
                Some(a) => [
                    a[0].min(gb[0]),
                    a[1].min(gb[1]),
                    a[2].max(gb[2]),
                    a[3].max(gb[3]),
                ],
            });
        }
        procs.push_str(" >>");
        let obj = match self.type1[i].obj {
            Some(o) => o,
            None => {
                let o = self.w.alloc();
                self.type1[i].obj = Some(o);
                o
            }
        };
        let (wr, er, pr) = (self.w.alloc(), self.w.alloc(), self.w.alloc());
        let dict = crate::pk::font_dict(
            &format!("F{res}"),
            bbox.unwrap_or_default(),
            b.size,
            b.res,
            &used,
            wr,
            er,
            pr,
        );
        self.w.write_object(obj, &dict)?;
        let w: HashMap<u8, f64> = widths.into_iter().collect();
        let body = crate::pk::widths_array(&used, |c| w.get(&c).copied().unwrap_or(0.0));
        self.w.write_object(wr, &body)?;
        self.w.write_object(er, &crate::pk::encoding_dict(&used))?;
        self.w.write_object(pr, procs.as_bytes())?;
        Ok(())
    }

    /// The glyph names of the characters `used` of Type 1 font `f`.
    fn type1_glyph_names(f: &Type1Font) -> BTreeSet<String> {
        f.used
            .iter()
            .filter_map(|&c| match (&f.spec.encoding, &f.spec.program) {
                (Some(enc), _) => enc.get(usize::from(c)).cloned(),
                (None, Some(p)) => p.builtin.get(usize::from(c)).cloned().flatten(),
                _ => None,
            })
            .collect()
    }

    /// Writes the Type 1 fonts at the end of the document, after their
    /// widths (`widths`, written for the fonts `order`) and the numbering
    /// of their encodings (`encodings`, by encoding file). Observed order:
    /// the font programs and descriptors by font file name, the encodings
    /// by file name, then each font's `ToUnicode` CMap and dictionary by
    /// TFM name.
    fn write_type1_fonts(
        &mut self,
        extras: &DocExtras,
        order: &[usize],
        widths: &HashMap<usize, ObjRef>,
        descriptors: &HashMap<usize, ObjRef>,
        encodings: &HashMap<String, ObjRef>,
    ) -> Result<(), Error> {
        // Fonts by font file, in `order` within each.
        let mut by_file: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for &i in order {
            let f = &self.type1[i];
            if f.spec.program.is_some()
                && let Some(file) = &f.spec.font_file
            {
                by_file.entry(file.clone()).or_default().push(i);
            }
        }
        let omit_charset = extras.omit_charset || self.w.options().major_version >= 2;
        // Base font name and descriptor by font file.
        let mut embedded: HashMap<String, (String, ObjRef)> = HashMap::new();
        for (file, members) in &by_file {
            let first = &self.type1[members[0]];
            let Some(prog) = first.spec.program.clone() else {
                continue;
            };
            let mut names = BTreeSet::new();
            for &i in members {
                names.extend(Self::type1_glyph_names(&self.type1[i]));
            }
            let names = prog.with_seac_components(&names);
            // Observed: the font is named by its file's `/FontName`, not
            // by the map line.
            let ps_name = if prog.font_name.is_empty() {
                first.spec.ps_name.clone()
            } else {
                prog.font_name.clone()
            };
            let tagged = format!("{}+{ps_name}", crate::type1::subset_tag(&names, &ps_name));
            let desc = self.w.alloc();
            let file_obj = self.w.alloc();
            let (name, program) = match prog.subset(&names, &tagged) {
                Some(sub) => (tagged, sub),
                None => (ps_name, (*prog).clone()),
            };
            let mut data = program.clear.clone();
            data.extend_from_slice(&program.encrypted);
            let entries = format!(
                "/Length1 {} /Length2 {} /Length3 0",
                program.clear.len(),
                program.encrypted.len()
            );
            self.w
                .write_stream(file_obj, entries.as_bytes(), &data, true)?;
            let charset = (!omit_charset).then_some(&names);
            let d = crate::type1::descriptor(
                &program,
                &name,
                &self.type1[members[0]].spec.metrics,
                charset,
                file_obj,
            );
            self.w.write_object(desc, &d)?;
            embedded.insert(file.clone(), (name, desc));
        }
        // The encodings: the characters used by all fonts with each.
        let mut encs: Vec<(&String, &ObjRef)> = encodings.iter().collect();
        encs.sort();
        for (e, &r) in encs {
            let mut used = BTreeSet::new();
            let mut names: Option<&Vec<String>> = None;
            for &i in order {
                let f = &self.type1[i];
                if f.spec.enc_file.as_ref() == Some(e)
                    && let Some(enc) = &f.spec.encoding
                {
                    used.extend(f.used.iter().copied());
                    names = Some(enc);
                }
            }
            let body = crate::type1::encoding_dict(&used, names.map_or(&[][..], |v| &v[..]));
            self.w.write_object(r, &body)?;
        }
        let mut fonts: Vec<usize> = order.to_vec();
        fonts.sort_by(|&a, &b| self.type1[a].spec.tfm.cmp(&self.type1[b].spec.tfm));
        for i in fonts {
            let f = &self.type1[i];
            if f.spec.bitmap.is_some() {
                self.write_type3(i)?;
                continue;
            }
            let to_unicode = match &extras.to_unicode {
                Some(table) => {
                    let (label, names): (String, Vec<Option<String>>) =
                        match (&f.spec.encoding, &f.spec.program) {
                            (Some(enc), _) => (
                                f.spec
                                    .enc_file
                                    .as_deref()
                                    .map_or("", |e| e.strip_suffix(".enc").unwrap_or(e))
                                    .to_owned(),
                                enc.iter().map(|n| Some(n.clone())).collect(),
                            ),
                            (None, Some(p)) => {
                                (format!("{}-builtin", f.spec.tfm), p.builtin.clone())
                            }
                            (None, None) => (format!("{}-builtin", f.spec.tfm), Vec::new()),
                        };
                    let r = self.w.alloc();
                    let cmap = crate::type1::type1_cmap(&label, &f.spec.tfm, &names, table);
                    self.w.write_stream(r, b"", &cmap, true)?;
                    Some(r)
                }
                None => None,
            };
            let f = &self.type1[i];
            let (base, descriptor) = match f.spec.font_file.as_ref().and_then(|e| embedded.get(e)) {
                Some((name, d)) => (name.clone(), Some(*d)),
                None => (f.spec.ps_name.clone(), descriptors.get(&i).copied()),
            };
            let encoding = f
                .spec
                .encoding
                .as_ref()
                .and(f.spec.enc_file.as_ref())
                .and_then(|e| encodings.get(e).copied());
            let refs = crate::type1::FontDictRefs {
                descriptor,
                widths: widths[&i],
                encoding,
                to_unicode,
            };
            let body = crate::type1::font_dict(&base, &f.used, refs, &f.spec.attrs);
            let obj = match f.obj {
                Some(o) => o,
                None => {
                    let o = self.w.alloc();
                    self.type1[i].obj = Some(o);
                    o
                }
            };
            self.w.write_object(obj, &body)?;
        }
        Ok(())
    }

    /// Starts writing box resource `n` (natural size `w`×`h`+`d`) as object
    /// `n`, which the engine reserved: drawing goes into the form until
    /// [`end_box_form`](Self::end_box_form).
    /// `attr` and `resources` are extra entries for its dictionary and its
    /// resources (`\saveboxresource attr {…} resources {…}`).
    pub fn begin_box_form(&mut self, n: u32, size: (Sp, Sp, Sp), attr: &[u8], resources: &[u8]) {
        let obj = ObjRef(n);
        self.open_forms.push(OpenForm {
            n,
            obj,
            size,
            attr: attr.to_vec(),
            resources: resources.to_vec(),
            target: OpenPage {
                width: size.0,
                height: size.1 + size.2,
                resources: obj,
                page: obj,
                contents: obj,
                content: Content::new(self.opts.decimal_digits),
                fonts: Vec::new(),
                extra_resources: Vec::new(),
                images: Vec::new(),
                box_forms: Vec::new(),
                attr: Vec::new(),
                annots: Vec::new(),
                links: Vec::new(),
                objects: Vec::new(),
                dests: Vec::new(),
                closed: None,
            },
        });
    }

    /// Finishes the innermost box resource and writes it as a form XObject
    /// (`/BBox [0 0 w h+d]`, identity `/Matrix`). Its resources go into an
    /// object of their own, allocated now (then the objects of fonts used
    /// for the first time), and written by
    /// [`close_box_form_resources`](Self::close_box_form_resources) after
    /// the forms it uses, as LuaTeX does.
    pub fn end_box_form(&mut self) -> Result<(), Error> {
        let f = self.open_forms.pop().ok_or(Error::NoPage)?;
        let digits = self.opts.decimal_digits.get();
        let res_obj = self.w.alloc();
        self.alloc_font_objects(&f.target.fonts);
        let mut res = self.resources_dict(&f.target);
        let data = f.target.content.finish();
        if !f.resources.is_empty() {
            // User resources go first, inside the dictionary.
            let mut user = b"<< ".to_vec();
            user.extend_from_slice(&f.resources);
            res.text.splice(0..2, user);
        }
        let mut d = b"/Type /XObject /Subtype /Form /FormType 1".to_vec();
        if !f.attr.is_empty() {
            d.push(b' ');
            d.extend_from_slice(&f.attr);
        }
        d.extend_from_slice(b" /BBox [ 0 0 ");
        write_fixed(&mut d, sp_to_scaled_bp(f.size.0 as i64, digits), digits);
        d.push(b' ');
        write_fixed(
            &mut d,
            sp_to_scaled_bp((f.size.1 + f.size.2) as i64, digits),
            digits,
        );
        d.extend_from_slice(format!(" ] /Matrix [ 1 0 0 1 0 0 ] /Resources {res_obj}").as_bytes());
        self.w.write_stream(f.obj, &d, &data, true)?;
        self.form_resources.push((res_obj, res));
        self.box_forms.insert(f.n);
        Ok(())
    }

    /// Writes the resources of the box resource finished last.
    pub fn close_box_form_resources(&mut self) -> Result<(), Error> {
        let (obj, res) = self.form_resources.pop().ok_or(Error::NoPage)?;
        let res = self.finish_resources(res);
        self.w.write_object(obj, &res)
    }

    /// Allocates the font objects of `fonts` that have none yet: LuaTeX
    /// numbers a font when a resource dictionary first refers to it.
    fn alloc_font_objects(&mut self, fonts: &[AnyFont]) {
        for &f in fonts {
            match f {
                AnyFont::Ot(fid) => {
                    if self.fonts[fid.0].type0.is_none() {
                        self.fonts[fid.0].type0 = Some(self.w.alloc());
                    }
                }
                AnyFont::T1(i) => {
                    if self.type1[i].obj.is_none() {
                        self.type1[i].obj = Some(self.w.alloc());
                    }
                }
            }
        }
    }

    /// Draws box resource `n` (natural size `size`, resource name
    /// `/Fm<name>`) with its lower-left corner at (`x`, `y`), scaled to `w`
    /// wide and `h` tall (height + depth). The form may be written later.
    #[allow(clippy::too_many_arguments)]
    pub fn box_form(
        &mut self,
        n: u32,
        name: u32,
        size: (Sp, Sp, Sp),
        x: Sp,
        y: Sp,
        w: Sp,
        h: Sp,
    ) -> Result<(), Error> {
        let (w0, h0, d0) = size;
        let ratio = |a: Sp, b: Sp| {
            if b == 0 {
                1.0
            } else {
                f64::from(a) / f64::from(b)
            }
        };
        let m = [ratio(w, w0), 0.0, 0.0, ratio(h, h0 + d0), 0.0, 0.0];
        let p = self.open()?;
        p.content.xobject("Fm", name, x, y, m);
        if !p.box_forms.iter().any(|&(k, _)| k == n) {
            p.box_forms.push((n, name));
        }
        Ok(())
    }

    /// The resource dictionary of a page or form.
    fn resources_dict(&self, p: &OpenPage) -> PendingResources {
        let mut r = b"<<".to_vec();
        if !p.extra_resources.is_empty() {
            r.push(b' ');
            r.extend_from_slice(&p.extra_resources);
        }
        if !p.fonts.is_empty() {
            r.extend_from_slice(b" /Font <<");
            for &f in &p.fonts {
                let (res, obj) = match f {
                    AnyFont::Ot(fid) => (self.fonts[fid.0].res, self.fonts[fid.0].type0),
                    AnyFont::T1(i) => (Some(self.type1[i].res), self.type1[i].obj),
                };
                if let (Some(res), Some(obj)) = (res, obj) {
                    r.extend_from_slice(format!(" /F{res} {obj}").as_bytes());
                }
            }
            r.extend_from_slice(b" >>");
        }
        // Observed: forms, then images, each in the order of first use.
        if !p.images.is_empty() || !p.box_forms.is_empty() {
            r.extend_from_slice(b" /XObject <<");
            for &(n, name) in &p.box_forms {
                r.extend_from_slice(format!(" /Fm{name} {}", ObjRef(n)).as_bytes());
            }
            for (n, name) in &p.images {
                let name = crate::content::image_name(*name);
                r.extend_from_slice(format!(" /{name} {}", ObjRef(*n)).as_bytes());
            }
            r.extend_from_slice(b" >>");
        }
        if self.opts.omit_procset {
            r.extend_from_slice(b" >>");
            return PendingResources {
                text: r,
                images: Vec::new(),
            };
        }
        r.extend_from_slice(b" /ProcSet [ /PDF");
        if !p.fonts.is_empty() {
            r.extend_from_slice(b" /Text");
        }
        PendingResources {
            text: r,
            images: p.images.iter().map(|&(n, _)| n).collect(),
        }
    }

    /// The text of a resource dictionary, with the `/ProcSet` entries of
    /// its images.
    fn finish_resources(&self, res: PendingResources) -> Vec<u8> {
        let mut r = res.text;
        if self.opts.omit_procset {
            return r;
        }
        let procset = res
            .images
            .iter()
            .fold(0, |a, n| a | self.images.get(n).map_or(0, |e| e.1));
        for (bit, name) in [
            (PROCSET_B, " /ImageB"),
            (PROCSET_C, " /ImageC"),
            (PROCSET_I, " /ImageI"),
        ] {
            if procset & bit != 0 {
                r.extend_from_slice(name.as_bytes());
            }
        }
        r.extend_from_slice(b" ] >>");
        r
    }

    /// Places glyph `cid` of TeX font `tex_font` with its reference point at
    /// (`x`, `y`).
    pub fn glyph(&mut self, tex_font: u32, cid: u16, x: Sp, y: Sp) -> Result<(), Error> {
        let (fid, size) = self
            .tex_fonts
            .get(tex_font as usize)
            .copied()
            .flatten()
            .ok_or(Error::UnknownFont(tex_font))?;
        let in_form = !self.open_forms.is_empty();
        let page = match self.open_forms.last_mut() {
            Some(form) => &mut form.target,
            None => self.page.as_mut().ok_or(Error::NoPage)?,
        };
        let f = &mut self.fonts[fid.0];
        let width = match f.widths.get(usize::from(cid)) {
            Some(&w) if w != i32::MIN => w,
            _ => {
                return Err(Error::UnknownGlyph {
                    font: tex_font,
                    cid,
                });
            }
        };
        let (word, bit) = (usize::from(cid >> 6), 1u64 << (cid & 63));
        if f.used_bits[word] & bit == 0 {
            f.used_bits[word] |= bit;
            if f.used.is_empty() {
                self.font_order.push(AnyFont::Ot(fid));
            }
            f.used.insert(cid);
        }
        if !page.fonts.contains(&AnyFont::Ot(fid)) {
            page.fonts.push(AnyFont::Ot(fid));
            // Observed: on a page, a font gets its object number when it
            // is first used (between those of destinations and the like
            // shipped around it); in a form, when the form ends.
            if !in_form && f.type0.is_none() {
                f.type0 = Some(self.w.alloc());
            }
        }
        let res = f.res.unwrap_or(tex_font);
        let upem = f.spec.glyph_space_units();
        let e = if self.tex_font_effects.is_empty() {
            FontEffects::default()
        } else {
            self.tex_font_effects
                .get(&tex_font)
                .copied()
                .unwrap_or_default()
        };
        page.content.set_font_effects(e.slant, e.extend);
        page.content.set_font_stroke(e.mode, e.width);
        page.content.use_tex_font(tex_font);
        if f.spec.vertical {
            page.content.glyph_vertical(res, size, upem, cid, x, y);
        } else {
            page.content.glyph(res, size, upem, cid, width, x, y);
        }
        Ok(())
    }

    /// Draws a rule with lower-left corner (`x`, `y`), width `w` and total
    /// height `h` (TeX height plus depth).
    pub fn rule(&mut self, x: Sp, y: Sp, w: Sp, h: Sp) -> Result<(), Error> {
        self.open()?.content.rule(x, y, w, h);
        Ok(())
    }

    /// Writes a literal (`\pdfextension literal`) at (`x`, `y`).
    pub fn literal(&mut self, mode: LiteralMode, x: Sp, y: Sp, data: &[u8]) -> Result<(), Error> {
        self.open()?.content.literal(mode, x, y, data);
        Ok(())
    }

    /// `pdf.print`: a literal without a newline after it.
    pub fn print(&mut self, mode: LiteralMode, x: Sp, y: Sp, data: &[u8]) -> Result<(), Error> {
        self.open()?.content.print(mode, x, y, data);
        Ok(())
    }

    /// `\pdfextension save` at (`x`, `y`).
    pub fn save(&mut self, x: Sp, y: Sp) -> Result<(), Error> {
        self.open()?.content.save(x, y);
        Ok(())
    }

    /// `\pdfextension restore` at (`x`, `y`).
    pub fn restore(&mut self, x: Sp, y: Sp) -> Result<(), Error> {
        self.open()?.content.restore(x, y);
        Ok(())
    }

    /// `\pdfextension setmatrix{matrix}` at (`x`, `y`).
    pub fn set_matrix(&mut self, x: Sp, y: Sp, matrix: &str) -> Result<(), Error> {
        self.open()?.content.set_matrix(x, y, matrix);
        Ok(())
    }

    /// Whether image `n` has been written.
    pub fn has_image(&self, n: u32) -> bool {
        self.images.contains_key(&n)
    }

    /// Writes image `n` as XObject `n`, which the engine reserved (once;
    /// later calls do nothing).
    pub fn write_image(
        &mut self,
        n: u32,
        img: crate::image::ImageData<'_>,
        attr: &[u8],
    ) -> Result<ObjRef, Error> {
        if let Some(r) = self.images.get(&n) {
            return Ok(r.0);
        }
        let r = ObjRef(n);
        let procset = crate::image::procset(&img);
        crate::image::write_image(&mut self.w, r, img, attr)?;
        self.images.insert(n, (r, procset));
        Ok(r)
    }

    /// Registers an XObject written by other means (e.g. an imported PDF
    /// page) as image `n`.
    pub fn set_image(&mut self, n: u32, r: ObjRef) {
        self.images.insert(n, (r, 0));
    }

    /// Draws image `n` (resource name `/Im<name>`) with lower-left corner
    /// (`x`, `y`), `w` wide and `h` tall. The image must be written before
    /// the resources of the page or form are.
    #[allow(clippy::too_many_arguments)]
    pub fn image(&mut self, n: u32, name: u32, x: Sp, y: Sp, w: Sp, h: Sp) -> Result<(), Error> {
        let p = self.open()?;
        p.content.image(name, x, y, w, h);
        if !p.images.iter().any(|&(k, _)| k == n) {
            p.images.push((n, name));
        }
        Ok(())
    }

    /// Draws form XObject `n` (an included PDF page, resource name
    /// `/Im<name>`) at (`x`, `y`) with matrix `m` (see [`Content::form`]).
    pub fn form_image(
        &mut self,
        n: u32,
        name: u32,
        x: Sp,
        y: Sp,
        m: [f64; 6],
    ) -> Result<(), Error> {
        let p = self.open()?;
        p.content.form(name, x, y, m);
        if !p.images.iter().any(|&(k, _)| k == n) {
            p.images.push((n, name));
        }
        Ok(())
    }

    /// Writes the page's content stream and dictionary (allocating its
    /// `Pages` leaf and, if `has_annots`, its `/Annots` array). Objects the
    /// page refers to that get their numbers only now (LuaTeX allocates
    /// link destinations when the links are written) can then be added
    /// before [`Document::end_page`] writes the rest.
    pub fn close_page_contents(&mut self, has_annots: bool) -> Result<(), Error> {
        let digits = self.opts.decimal_digits.get();
        let fresh = Content::new(self.opts.decimal_digits);
        let p = self.page.as_mut().ok_or(Error::NoPage)?;
        if p.closed.is_some() {
            return Ok(());
        }
        let content = std::mem::replace(&mut p.content, fresh);
        let (contents, page, resources, width, height) =
            (p.contents, p.page, p.resources, p.width, p.height);
        let fonts = p.fonts.clone();
        let mut attr = std::mem::take(&mut p.attr);
        if self.opts.tidy && !attr.is_empty() {
            let bp = |v: i32| v as f64 / 65536.0 * 72.0 / 72.27;
            attr = crate::tidy::page_boxes(&attr, [0.0, 0.0, bp(width), bp(height)]);
        }
        let data = content.finish();
        // The previous page's content stream has been compressing while
        // this page was typeset; this one compresses during the next.
        self.w.flush_deferred()?;
        self.w.write_stream_deferred(contents, b"", data)?;
        // Observed: the page's new fonts are numbered before its `Pages`
        // node.
        self.alloc_font_objects(&fonts);
        // Observed with LuaTeX's `page_order_index` callback: a page that
        // does not follow the previous one starts a leaf, and the leaves
        // are sorted at the end.
        let next = self.last_order.saturating_add(1);
        let order = self.page_order.take().unwrap_or(next);
        self.last_order = order;
        if order != next
            || self
                .leaves
                .last()
                .is_none_or(|l| l.1.len() >= PAGES_PER_NODE)
        {
            let leaf = self.w.alloc();
            self.leaves.push((leaf, Vec::new()));
            self.leaf_order.push(order);
        }
        let Some(leaf) = self.leaves.last_mut() else {
            unreachable!("a leaf was just pushed")
        };
        leaf.1.push(page);
        let parent = leaf.0;
        let mut d =
            format!("<< /Type /Page /Contents {contents} /Resources {resources} /MediaBox [ 0 0 ")
                .into_bytes();
        write_fixed(&mut d, sp_to_scaled_bp(width as i64, digits), digits);
        d.push(b' ');
        write_fixed(&mut d, sp_to_scaled_bp(height as i64, digits), digits);
        d.extend_from_slice(b" ]");
        d.extend_from_slice(&attr);
        d.extend_from_slice(format!(" /Parent {parent}").as_bytes());
        // Observed: the object stream the page dictionary goes into is
        // allocated before the /Annots array it refers to.
        self.w.start_object_stream();
        let annots = if has_annots {
            let a = self.w.alloc();
            d.extend_from_slice(format!(" /Annots {a}").as_bytes());
            Some(a)
        } else {
            None
        };
        d.extend_from_slice(b" >>");
        self.w.write_object(page, &d)?;
        if let Some(p) = self.page.as_mut() {
            p.closed = Some(annots);
        }
        Ok(())
    }

    /// Gives the current page the order index `index` (without one, a page
    /// has that of the previous page and one).
    pub fn set_page_order_index(&mut self, index: i64) {
        self.page_order = Some(index);
    }

    /// Ends the current page and writes its objects. Returns the page
    /// object.
    pub fn end_page(&mut self) -> Result<ObjRef, Error> {
        let has = self
            .page
            .as_ref()
            .is_some_and(|p| !p.annots.is_empty() || !p.links.is_empty());
        if self.page.as_ref().is_some_and(|p| p.closed.is_none()) {
            self.close_page_contents(has)?;
        }
        let p = self.page.take().ok_or(Error::NoPage)?;
        let r = self.resources_dict(&p);
        let annots = p.closed.flatten();
        if let Some(a) = annots {
            let mut arr = b"[".to_vec();
            for r in p
                .annots
                .iter()
                .map(|x| x.0)
                .chain(p.links.iter().map(|x| x.0))
            {
                arr.extend_from_slice(format!(" {r}").as_bytes());
            }
            arr.extend_from_slice(b" ]");
            self.w.write_object(a, &arr)?;
        }
        for (obj, raw) in &p.objects {
            if !self.w.is_written(*obj) {
                self.write_raw(*obj, raw)?;
            }
        }
        for (obj, body) in &p.annots {
            if let Some(body) = body {
                self.w.write_object(*obj, body)?;
            }
        }
        for (obj, body) in p.links.iter().chain(p.dests.iter()) {
            self.w.write_object(*obj, body)?;
        }

        if self.defer_page_resources {
            // Written by `close_page_resources`, after the forms the page
            // uses (or when the next page ends or the document is finished).
            self.close_page_resources()?;
            self.page_resources = Some((p.resources, r));
        } else {
            let r = self.finish_resources(r);
            self.w.write_object(p.resources, &r)?;
        }
        self.last_page = Some((p.page, p.width, p.height));
        Ok(p.page)
    }

    /// Writes the resources of the page ended last.
    pub fn close_page_resources(&mut self) -> Result<(), Error> {
        match self.page_resources.take() {
            Some((obj, res)) => {
                let res = self.finish_resources(res);
                self.w.write_object(obj, &res)
            }
            None => Ok(()),
        }
    }

    /// Finishes the document and returns the output.
    ///
    /// `programs` is called once per used font, in writing order, with the
    /// font, its spec and the set of used CIDs, and returns the (subset)
    /// font program.
    pub fn finish<F>(self, programs: F) -> Result<W, Error>
    where
        F: FnMut(FontId, &FontSpec, &BTreeSet<u16>) -> Result<FontProgram, String>,
    {
        self.finish_noting(programs, |_: FontNote| {})
    }

    /// [`finish`](Self::finish), calling `note` with what LuaTeX prints
    /// while it writes the fonts, in the order of the font programs.
    pub fn finish_noting<F, N>(mut self, mut programs: F, mut note: N) -> Result<W, Error>
    where
        F: FnMut(FontId, &FontSpec, &BTreeSet<u16>) -> Result<FontProgram, String>,
        N: FnMut(FontNote),
    {
        if self.page.is_some() {
            return Err(Error::PageOpen);
        }
        self.close_page_resources()?;
        let Some((last_page, last_w, last_h)) = self.last_page else {
            return Err(Error::NoPages);
        };
        let extras = std::mem::take(&mut self.extras);
        let digits = self.opts.decimal_digits.get();
        for &d in &extras.missing_dests {
            if !self.w.is_written(d) {
                self.w
                    .write_object(d, format!("[ {last_page} /Fit ]").as_bytes())?;
            }
        }
        let mut t1_widths: HashMap<usize, ObjRef> = HashMap::new();
        let mut t1_encodings: HashMap<String, ObjRef> = HashMap::new();
        let mut t1_order: Vec<usize> = Vec::new();
        let mut t1_descriptors: HashMap<usize, ObjRef> = HashMap::new();
        let order: Vec<AnyFont> = self.font_order.iter().rev().copied().collect();
        // Without Type 1 fonts, whose notes come in the fonts' order, the
        // programs are all made first and compressed side by side.
        let mut ready = std::collections::VecDeque::new();
        if self.w.compress_level() > 0 && order.iter().all(|f| matches!(f, AnyFont::Ot(_))) {
            for &any in &order {
                let AnyFont::Ot(fid) = any else { continue };
                let f = &self.fonts[fid.0];
                if f.type0.is_none() {
                    continue;
                }
                let mut program = font_program(&mut programs, fid, f)?;
                let data = std::mem::take(&mut program.data);
                ready.push_back((program, Some(self.w.start_compressing(data))));
            }
        }
        for any in order {
            let fid = match any {
                AnyFont::Ot(fid) => fid,
                AnyFont::T1(i) => {
                    let f = &self.type1[i];
                    if let Some(b) = &f.spec.bitmap {
                        note(FontNote::Bitmap(&b.file));
                        t1_order.push(i);
                        continue;
                    }
                    // Observed: an encoding is numbered (and its file
                    // named in the log) just before the widths of the
                    // first font (in this order) using it.
                    if f.spec.encoding.is_some()
                        && let Some(e) = &f.spec.enc_file
                        && !t1_encodings.contains_key(e)
                    {
                        let r = self.w.alloc();
                        t1_encodings.insert(e.clone(), r);
                        note(FontNote::Encoding(e));
                    }
                    let r = self.w.alloc();
                    let body = crate::type1::widths_array(&f.used, &f.spec.metrics);
                    self.w.write_object(r, &body)?;
                    t1_widths.insert(i, r);
                    t1_order.push(i);
                    // Observed: the descriptor of a font that is not
                    // embedded follows its widths.
                    if f.spec.program.is_none() {
                        let (body, warnings) = crate::type1::nonembedded_descriptor(&f.spec);
                        let d = self.w.alloc();
                        self.w.write_object(d, &body)?;
                        t1_descriptors.insert(i, d);
                        warnings.iter().for_each(|m| note(FontNote::Warning(m)));
                    }
                    continue;
                }
            };
            let f = &self.fonts[fid.0];
            let Some(type0) = f.type0 else { continue };
            let (program, compressed) = match ready.pop_front() {
                Some(p) => p,
                None => (font_program(&mut programs, fid, f)?, None),
            };
            // Observed: LuaTeX writes no `/CIDSet` in PDF 2.0 files (where
            // it is deprecated), as with `omitcidset`.
            let omit_cidset = self.opts.omit_cidset || self.w.options().major_version >= 2;
            write_font(
                &mut self.w,
                type0,
                &f.spec,
                &f.used,
                &program,
                compressed,
                omit_cidset,
            )?;
        }
        self.write_type1_fonts(
            &extras,
            &t1_order,
            &t1_widths,
            &t1_descriptors,
            &t1_encodings,
        )?;

        // Page tree: (object, kids, page count) per node, level by level.
        let mut leaves: Vec<_> = self.leaf_order.iter().zip(&self.leaves).collect();
        leaves.sort_by_key(|(order, _)| **order);
        let mut levels: Vec<Vec<(ObjRef, Vec<ObjRef>, usize)>> = vec![
            leaves
                .iter()
                .map(|(_, leaf)| leaf)
                .map(|(r, kids)| (*r, kids.clone(), kids.len()))
                .collect(),
        ];
        while levels.last().is_some_and(|l| l.len() > 1) {
            let below = &levels[levels.len() - 1];
            let mut up = Vec::new();
            for chunk in below.chunks(PAGES_PER_NODE) {
                let kids = chunk.iter().map(|n| n.0).collect();
                let count = chunk.iter().map(|n| n.2).sum();
                up.push((ObjRef(0), kids, count));
            }
            for node in &mut up {
                node.0 = self.w.alloc();
            }
            levels.push(up);
        }
        let root = levels
            .last()
            .and_then(|l| l.first())
            .map(|n| n.0)
            .ok_or(Error::NoPages)?;
        for (li, level) in levels.iter().enumerate() {
            for (ni, (obj, kids, count)) in level.iter().enumerate() {
                let parent = levels.get(li + 1).map(|up| up[ni / PAGES_PER_NODE].0);
                let mut d = b"<< /Type /Pages ".to_vec();
                match parent {
                    Some(p) => d.extend_from_slice(format!("/Parent {p}").as_bytes()),
                    None => {
                        // Observed spacing: `/Type /Pages TEX  LUA  /Count`.
                        let (tex, lua) = &extras.pages_attr;
                        if !tex.is_empty() {
                            d.extend_from_slice(tex);
                            d.extend_from_slice(b"  ");
                        }
                        if !lua.is_empty() {
                            d.extend_from_slice(lua);
                            d.push(b' ');
                        }
                    }
                }
                d.extend_from_slice(format!(" /Count {count} /Kids [").as_bytes());
                for k in kids {
                    d.extend_from_slice(format!(" {k}").as_bytes());
                }
                d.extend_from_slice(b" ] >>");
                self.w.write_object(*obj, &d)?;
            }
        }

        let outlines = write_outlines(&mut self.w, &extras.outlines)?;
        let dests = write_name_tree(&mut self.w, &extras.dest_names)?;
        let names = if dests.is_some() || !extras.names.0.is_empty() || !extras.names.1.is_empty() {
            let mut d = b"<<".to_vec();
            if let Some(t) = dests {
                d.extend_from_slice(format!(" /Dests {t}").as_bytes());
            }
            push_parts(&mut d, &extras.names);
            d.extend_from_slice(b" >>");
            let r = self.w.alloc();
            self.w.write_object(r, &d)?;
            Some(r)
        } else {
            None
        };
        let threads = if extras.missing_threads.is_empty() {
            None
        } else {
            let arr = self.w.alloc();
            let mut d = b"[".to_vec();
            for (t, _) in &extras.missing_threads {
                d.extend_from_slice(format!(" {t}").as_bytes());
            }
            d.extend_from_slice(b" ]");
            self.w.write_object(arr, &d)?;
            for (t, title) in &extras.missing_threads {
                // A thread with one bead covering the last page.
                let bead = self.w.alloc();
                let mut b = format!("<< /T {t} /V {bead} /N {bead} /P {last_page} /R").into_bytes();
                crate::interactive::write_rect(&mut b, [0, 0, last_w, last_h], digits);
                b.extend_from_slice(b" >>");
                self.w.write_object(bead, &b)?;
                let mut d = b"<< /I << /Title(".to_vec();
                d.extend_from_slice(title);
                d.extend_from_slice(format!(") >> /F {bead} >>").as_bytes());
                self.w.write_object(*t, &d)?;
            }
            Some(arr)
        };

        let catalog = self.w.alloc();
        let mut c = format!("<< /Type /Catalog /Pages {root}").into_bytes();
        if let Some(t) = threads {
            c.extend_from_slice(format!(" /Threads {t}").as_bytes());
        }
        if let Some(o) = outlines {
            c.extend_from_slice(format!(" /Outlines {o}").as_bytes());
        }
        if let Some(n) = names {
            c.extend_from_slice(format!(" /Names {n}").as_bytes());
        }
        push_parts(&mut c, &extras.catalog);
        if let Some(a) = extras.open_action {
            c.extend_from_slice(format!(" /OpenAction {a}").as_bytes());
        }
        c.extend_from_slice(b" >>");
        self.w.write_object(catalog, &c)?;
        let info = if extras.omit_info {
            None
        } else {
            let info = self.w.alloc();
            self.w
                .write_object_direct(info, &self.opts.info.dictionary())?;
            Some(info)
        };
        let trailer = Trailer {
            root: Some(catalog),
            info,
            id: self.opts.info.id(),
            extra: extras.trailer.clone(),
            raw_id: (!extras.trailer_id.is_empty()).then(|| extras.trailer_id.clone()),
        };
        self.w.finish(&trailer)
    }
}

/// Appends the TeX and Lua parts of a dictionary text, each preceded by a
/// space when present.
fn push_parts(out: &mut Vec<u8>, parts: &(Vec<u8>, Vec<u8>)) {
    for part in [&parts.0, &parts.1] {
        if !part.is_empty() {
            out.push(b' ');
            out.extend_from_slice(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT: Sp = 65536;

    fn next(c: &ObjCounter) -> ObjRef {
        c.set(c.get() + 1);
        ObjRef(c.get())
    }

    #[test]
    fn page_and_document_extras_in_luatex_order() {
        let opts = Options {
            writer: WriterOptions {
                compress_level: 0,
                obj_compress_level: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let counter = opts.counter.clone();
        let mut doc = Document::new(Vec::new(), opts).unwrap();
        // Numbers handed out before the page: an annotation, a link, a
        // reserved object, a page reference and an outline entry.
        let (annot, link, obj, page) = (
            next(&counter),
            next(&counter),
            next(&counter),
            next(&counter),
        );
        let outline = OutlineItem {
            obj: next(&counter),
            title: next(&counter),
            action: next(&counter),
            attr: Vec::new(),
            count: 0,
        };
        doc.begin_page_as(100 * PT, 100 * PT, Some(page)).unwrap();
        assert_eq!(doc.page_ref(), Some(page));
        doc.add_page_attr(b"/Rotate 0").unwrap();
        doc.add_link(
            link,
            [0, 0, PT, PT],
            b"",
            LinkAction::Action(b"<< /S /GoTo /D (a) >>"),
        )
        .unwrap();
        doc.add_annot(annot, [0, 0, PT, PT], b"/Subtype /Text")
            .unwrap();
        doc.add_page_object(
            obj,
            RawObject::Plain {
                body: b"[ 1 ]".to_vec(),
                objstm: true,
            },
        )
        .unwrap();
        let dest = doc.alloc();
        doc.add_dest(dest, DestView::Fit, true).unwrap();
        doc.end_page().unwrap();
        let missing = doc.alloc();
        let e = doc.extras_mut();
        e.missing_dests.push(missing);
        e.outlines.push(outline);
        e.dest_names = vec![(b"a".to_vec(), dest), (b"m".to_vec(), missing)];
        e.catalog.0 = b"/PageMode /UseOutlines".to_vec();
        e.trailer = b"/X 1".to_vec();
        let out = doc.finish(|_, _, _| unreachable!()).unwrap();
        let s = String::from_utf8_lossy(&out);
        let order: Vec<&str> = s
            .lines()
            .filter(|l| l.ends_with(" 0 obj"))
            .map(|l| l.trim_end_matches(" 0 obj"))
            .collect();
        // contents 9, page 4, annots 12, refobj 3, annot 1, link 2,
        // dest 10, resources 8, missing dest 13, pages 11, outlines 14,
        // outline 5, name tree 15, names 16, catalog 17, info 18
        assert_eq!(
            order,
            [
                "9", "4", "12", "3", "1", "2", "10", "8", "13", "11", "14", "5", "15", "16", "17",
                "18"
            ]
        );
        assert!(s.contains(
            "<< /Type /Page /Contents 9 0 R /Resources 8 0 R /MediaBox [ 0 0 99.626 99.626 ] \
             /Rotate 0 /Parent 11 0 R /Annots 12 0 R >>"
        ));
        assert!(s.contains("12 0 obj\n[ 1 0 R 2 0 R ]"));
        assert!(s.contains("13 0 obj\n[ 4 0 R /Fit ]"));
        assert!(s.contains("16 0 obj\n<< /Dests 15 0 R >>"));
        assert!(s.contains(
            "<< /Type /Catalog /Pages 11 0 R /Outlines 14 0 R /Names 16 0 R /PageMode /UseOutlines >>"
        ));
        assert!(s.contains("/Info 18 0 R /X 1 /ID"));
        // Objects 6 and 7 (the outline's title and action) were not written.
        assert!(s.contains("xref\n0 19\n0000000006 65535 f "));
    }

    #[test]
    fn omit_procset() {
        // As LuaTeX writes an empty page of a PDF 2.0 file.
        let opts = Options {
            writer: WriterOptions {
                compress_level: 0,
                obj_compress_level: 0,
                ..Default::default()
            },
            omit_procset: true,
            ..Default::default()
        };
        let mut doc = Document::new(Vec::new(), opts).unwrap();
        doc.begin_page(100 * PT, 100 * PT).unwrap();
        doc.end_page().unwrap();
        let out = doc
            .finish(|_, _, _| {
                Ok(FontProgram {
                    tag: None,
                    data: Vec::new(),
                })
            })
            .unwrap();
        let s = String::from_utf8_lossy(&out);
        assert!(s.contains("1 0 obj\n<< >>\n"), "{s}");
    }

    #[test]
    fn glyphs_in_forms_use_the_form_resources() {
        use crate::font::{FontDescriptor, FontKind, FontSpec, GlyphInfo};
        let opts = Options {
            writer: WriterOptions {
                compress_level: 0,
                obj_compress_level: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let counter = opts.counter.clone();
        let mut doc = Document::new(Vec::new(), opts).unwrap();
        let mut glyphs = HashMap::new();
        glyphs.insert(
            0x3e,
            GlyphInfo {
                width10: 7500,
                advance: 750,
                unicode: "H".into(),
            },
        );
        let font = doc.add_font(FontSpec {
            kind: FontKind::CidCff,
            ps_name: "Test".into(),
            descriptor: FontDescriptor {
                flags: 4,
                bbox: [0, 0, 1000, 1000],
                italic_angle: 0,
                ascent: 800,
                descent: -200,
                cap_height: 700,
                x_height: 500,
                stem_v: 90,
            },
            glyphs,
            units_per_em: 1000,
            position_by_widths: false,
            vertical: false,
        });
        doc.define_font(15, font, 10 * PT).unwrap();
        // A form reserved by the engine (1), written while no page is open.
        let form = next(&counter);
        doc.begin_box_form(form.0, (10 * PT, 7 * PT, 2 * PT), b"", b"");
        doc.glyph(15, 0x3e, 0, 2 * PT).unwrap();
        doc.end_box_form().unwrap();
        doc.close_box_form_resources().unwrap();
        doc.begin_page(100 * PT, 100 * PT).unwrap();
        doc.box_form(form.0, 1, (10 * PT, 7 * PT, 2 * PT), 0, 0, 10 * PT, 9 * PT)
            .unwrap();
        doc.end_page().unwrap();
        let out = doc
            .finish(|_, _, _| {
                Ok(FontProgram {
                    tag: None,
                    data: Vec::new(),
                })
            })
            .unwrap();
        let s = String::from_utf8_lossy(&out);
        // The form's resources (2) come first, then the font's object (3).
        assert!(s.contains("/Resources 2 0 R"), "{s}");
        assert!(s.contains("2 0 obj\n<< /Font << /F15 3 0 R >> /ProcSet [ /PDF /Text ] >>"));
        assert!(s.contains("<< /XObject << /Fm1 1 0 R >> /ProcSet [ /PDF ] >>"));
        let form_stream = &s[s.find("1 0 obj").unwrap()..];
        assert!(form_stream[..form_stream.find("endstream").unwrap()].contains("/F15"));
    }
}
