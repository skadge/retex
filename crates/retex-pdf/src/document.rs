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
use crate::font::{FontProgram, FontSpec, write_font};
use crate::info::InfoOptions;
use crate::num::{DecimalDigits, Sp, sp_to_scaled_bp, write_fixed};
use crate::object::ObjRef;
use crate::writer::{PdfWriter, Trailer, WriterOptions};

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
    /// Info dictionary and `/ID`.
    pub info: InfoOptions,
}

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
}

struct OpenPage {
    width: Sp,
    height: Sp,
    resources: ObjRef,
    page: ObjRef,
    contents: ObjRef,
    content: Content,
    fonts: Vec<FontId>,
    extra_resources: Vec<u8>,
    /// Images used on the page, in order of first use.
    images: Vec<u32>,
    /// Box resources (`\saveboxresource`) used, in order of first use.
    box_forms: Vec<u32>,
    /// Type 1 fonts used, in order of first use.
    type1_fonts: Vec<usize>,
}

/// A Type 1 font used by TFM-based TeX fonts.
struct Type1Font {
    /// Resource number (`/F<n>`): the first TeX font using it.
    res: u32,
    obj: ObjRef,
    ps_name: String,
    program: Option<std::sync::Arc<crate::type1::Type1>>,
    encoding: Option<Vec<String>>,
    metrics: crate::type1::SimpleMetrics,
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
    tex_fonts: HashMap<u32, (FontId, Sp)>,
    font_order: Vec<FontId>,
    /// Leaf `Pages` nodes and their kids.
    leaves: Vec<(ObjRef, Vec<ObjRef>)>,
    page: Option<OpenPage>,
    /// Image XObjects written, by image number.
    images: HashMap<u32, ObjRef>,
    /// Box resources written: object and natural size (w, h, d).
    box_forms: HashMap<u32, (ObjRef, (Sp, Sp, Sp))>,
    /// Box resources being written, innermost last.
    open_forms: Vec<OpenForm>,
    /// Type 1 fonts, and the TeX fonts drawn with them (font, size).
    type1: Vec<Type1Font>,
    tex_type1: HashMap<u32, (usize, Sp)>,
    /// Type 1 fonts by (font file, encoding file), for sharing.
    type1_by_file: HashMap<(String, String), usize>,
}

impl<W: Write> Document<W> {
    /// Starts a document, writing the PDF header to `out`.
    pub fn new(out: W, opts: Options) -> Result<Self, Error> {
        Ok(Document {
            w: PdfWriter::new(out, opts.writer)?,
            opts,
            fonts: Vec::new(),
            tex_fonts: HashMap::new(),
            font_order: Vec::new(),
            leaves: Vec::new(),
            page: None,
            images: HashMap::new(),
            box_forms: HashMap::new(),
            open_forms: Vec::new(),
            type1: Vec::new(),
            tex_type1: HashMap::new(),
            type1_by_file: HashMap::new(),
        })
    }

    /// The low-level writer, for objects the engine creates itself
    /// (`\pdfextension obj`, annotations…).
    pub fn writer(&mut self) -> &mut PdfWriter<W> {
        &mut self.w
    }

    /// Adds a PDF font. Nothing is written until it is used.
    pub fn add_font(&mut self, spec: FontSpec) -> FontId {
        self.fonts.push(EmbeddedFont {
            spec,
            res: None,
            type0: None,
            used: BTreeSet::new(),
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
        self.tex_fonts.insert(tex_font, (font, size));
        Ok(())
    }

    /// Begins a page of the given size (`\pagewidth`, `\pageheight`).
    pub fn begin_page(&mut self, width: Sp, height: Sp) -> Result<(), Error> {
        if self.page.is_some() {
            return Err(Error::PageOpen);
        }
        let resources = self.w.alloc();
        let page = self.w.alloc();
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
            box_forms: Vec::new(),
            type1_fonts: Vec::new(),
        });
        Ok(())
    }

    /// Sets extra resource entries for the current page
    /// (`\pdfvariable pageresources`), written verbatim before `/Font`.
    pub fn set_page_resources(&mut self, raw: &[u8]) -> Result<(), Error> {
        let p = self.page.as_mut().ok_or(Error::NoPage)?;
        p.extra_resources = raw.to_vec();
        Ok(())
    }

    fn open(&mut self) -> Result<&mut OpenPage, Error> {
        match self.open_forms.last_mut() {
            Some(f) => Ok(&mut f.target),
            None => self.page.as_mut().ok_or(Error::NoPage),
        }
    }

    /// Whether TeX font `tex_font` is drawn with a Type 1 font.
    pub fn has_type1(&self, tex_font: u32) -> bool {
        self.tex_type1.contains_key(&tex_font)
    }

    /// Draws TeX font `tex_font` (at `size`) with a Type 1 font. TeX fonts
    /// with the same font file and encoding (`key`) share one PDF font.
    #[allow(clippy::too_many_arguments)]
    pub fn define_type1(
        &mut self,
        tex_font: u32,
        size: Sp,
        key: (String, String),
        ps_name: &str,
        program: Option<std::sync::Arc<crate::type1::Type1>>,
        encoding: Option<Vec<String>>,
        metrics: crate::type1::SimpleMetrics,
    ) {
        let i = match self.type1_by_file.get(&key) {
            Some(&i) => i,
            None => {
                let obj = self.w.alloc();
                self.type1.push(Type1Font {
                    res: tex_font,
                    obj,
                    ps_name: ps_name.to_owned(),
                    program,
                    encoding,
                    metrics,
                    used: BTreeSet::new(),
                });
                self.type1_by_file.insert(key, self.type1.len() - 1);
                self.type1.len() - 1
            }
        };
        self.tex_type1.insert(tex_font, (i, size));
    }

    /// Sets the expansion factor (millionths of the width) of the glyphs
    /// placed next (font expansion); 0 for normal glyphs.
    pub fn set_glyph_expansion(&mut self, ef: i32) -> Result<(), Error> {
        // CID glyphs go to the page, Type 1 glyphs to the open target.
        if let Some(p) = self.page.as_mut() {
            p.content.set_expansion(ef);
        }
        self.open()?.content.set_expansion(ef);
        Ok(())
    }

    /// Places character `code` of a Type 1-drawn TeX font.
    pub fn glyph8(&mut self, tex_font: u32, code: u8, x: Sp, y: Sp) -> Result<(), Error> {
        let &(i, size) = self
            .tex_type1
            .get(&tex_font)
            .ok_or(Error::UnknownFont(tex_font))?;
        let f = &mut self.type1[i];
        f.used.insert(code);
        let (res, width) = (f.res, f.metrics.widths.get(&code).copied().unwrap_or(0));
        let p = self.open()?;
        p.content.glyph8(res, size, code, width, x, y);
        if !p.type1_fonts.contains(&i) {
            p.type1_fonts.push(i);
        }
        Ok(())
    }

    /// Writes the Type 1 fonts (at the end of the document).
    fn write_type1_fonts(&mut self) -> Result<(), Error> {
        for i in 0..self.type1.len() {
            let f = &self.type1[i];
            if f.used.is_empty() {
                continue;
            }
            // Glyph names of the characters used, for subsetting.
            let names: BTreeSet<String> = f
                .used
                .iter()
                .filter_map(|&c| match (&f.encoding, &f.program) {
                    (Some(enc), _) => enc.get(usize::from(c)).cloned(),
                    (None, Some(p)) => p.builtin.get(usize::from(c)).cloned().flatten(),
                    _ => None,
                })
                .collect();
            let subset = f.program.as_ref().and_then(|p| p.subset(&names));
            let name = match &subset {
                Some(_) => format!(
                    "{}+{}",
                    crate::type1::subset_tag(&names, &f.ps_name),
                    f.ps_name
                ),
                None => f.ps_name.clone(),
            };
            let descriptor = match subset.as_ref().or(f.program.as_deref()) {
                Some(prog) => {
                    let file = self.w.alloc();
                    let desc = self.w.alloc();
                    let mut data = prog.clear.clone();
                    data.extend_from_slice(&prog.encrypted);
                    let entries = format!(
                        "/Length1 {} /Length2 {} /Length3 0",
                        prog.clear.len(),
                        prog.encrypted.len()
                    );
                    self.w.write_stream(file, entries.as_bytes(), &data, true)?;
                    let d = crate::type1::descriptor(prog, &name, &f.metrics, file);
                    self.w.write_object(desc, &d)?;
                    Some(desc)
                }
                None => None,
            };
            let f = &self.type1[i];
            let body = crate::type1::font_dict(
                &name,
                &f.used,
                &f.metrics,
                f.encoding.as_deref(),
                descriptor,
            );
            self.w.write_object(f.obj, &body)?;
        }
        Ok(())
    }

    /// Whether box resource `n` has been written.
    pub fn has_box_form(&self, n: u32) -> bool {
        self.box_forms.contains_key(&n)
    }

    /// Starts writing box resource `n` (natural size `w`×`h`+`d`): drawing
    /// goes into the form until [`end_box_form`](Self::end_box_form).
    /// `attr` and `resources` are extra entries for its dictionary and its
    /// resources (`\saveboxresource attr {…} resources {…}`).
    pub fn begin_box_form(&mut self, n: u32, size: (Sp, Sp, Sp), attr: &[u8], resources: &[u8]) {
        let obj = self.w.alloc();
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
                type1_fonts: Vec::new(),
            },
        });
    }

    /// Finishes the innermost box resource and writes it as a form XObject
    /// (`/BBox [0 0 w h+d]`, identity `/Matrix`, its own resources).
    pub fn end_box_form(&mut self) -> Result<(), Error> {
        let f = self.open_forms.pop().ok_or(Error::NoPage)?;
        let digits = self.opts.decimal_digits.get();
        let mut res = self.resources_dict(&f.target);
        let data = f.target.content.finish();
        if !f.resources.is_empty() {
            // User resources go first, inside the dictionary.
            let mut user = b"<< ".to_vec();
            user.extend_from_slice(&f.resources);
            res.splice(0..2, user);
        }
        let mut d = b"/Type /XObject /Subtype /Form /BBox [ 0 0 ".to_vec();
        write_fixed(&mut d, sp_to_scaled_bp(f.size.0 as i64, digits), digits);
        d.push(b' ');
        write_fixed(
            &mut d,
            sp_to_scaled_bp((f.size.1 + f.size.2) as i64, digits),
            digits,
        );
        d.extend_from_slice(b" ] /FormType 1 /Matrix [ 1 0 0 1 0 0 ] /Resources ");
        d.extend_from_slice(&res);
        if !f.attr.is_empty() {
            d.push(b' ');
            d.extend_from_slice(&f.attr);
        }
        self.w.write_stream(f.obj, &d, &data, true)?;
        self.box_forms.insert(f.n, (f.obj, f.size));
        Ok(())
    }

    /// Draws box resource `n` with its lower-left corner at (`x`, `y`),
    /// scaled to `w` wide and `h` tall (height + depth).
    pub fn box_form(&mut self, n: u32, x: Sp, y: Sp, w: Sp, h: Sp) -> Result<(), Error> {
        let &(_, (w0, h0, d0)) = self.box_forms.get(&n).ok_or(Error::NoPage)?;
        let ratio = |a: Sp, b: Sp| {
            if b == 0 {
                1.0
            } else {
                f64::from(a) / f64::from(b)
            }
        };
        let m = [ratio(w, w0), 0.0, 0.0, ratio(h, h0 + d0), 0.0, 0.0];
        let p = self.open()?;
        p.content.xobject("Fm", n, x, y, m);
        if !p.box_forms.contains(&n) {
            p.box_forms.push(n);
        }
        Ok(())
    }

    /// The resource dictionary of a page or form.
    fn resources_dict(&self, p: &OpenPage) -> Vec<u8> {
        let mut r = b"<<".to_vec();
        if !p.extra_resources.is_empty() {
            r.push(b' ');
            r.extend_from_slice(&p.extra_resources);
        }
        if !p.images.is_empty() || !p.box_forms.is_empty() {
            r.extend_from_slice(b" /XObject <<");
            for n in &p.images {
                r.extend_from_slice(format!(" /Im{n} {}", self.images[n]).as_bytes());
            }
            for n in &p.box_forms {
                r.extend_from_slice(format!(" /Fm{n} {}", self.box_forms[n].0).as_bytes());
            }
            r.extend_from_slice(b" >>");
        }
        if !p.fonts.is_empty() || !p.type1_fonts.is_empty() {
            r.extend_from_slice(b" /Font <<");
            for fid in &p.fonts {
                let f = &self.fonts[fid.0];
                if let (Some(res), Some(t0)) = (f.res, f.type0) {
                    r.extend_from_slice(format!(" /F{res} {t0}").as_bytes());
                }
            }
            for &i in &p.type1_fonts {
                let f = &self.type1[i];
                r.extend_from_slice(format!(" /F{} {}", f.res, f.obj).as_bytes());
            }
            r.extend_from_slice(b" >>");
        }
        r.extend_from_slice(b" /ProcSet [ /PDF");
        if !p.fonts.is_empty() || !p.type1_fonts.is_empty() {
            r.extend_from_slice(b" /Text");
        }
        if !p.images.is_empty() {
            r.extend_from_slice(b" /ImageB /ImageC /ImageI");
        }
        r.extend_from_slice(b" ] >>");
        r
    }

    /// Places glyph `cid` of TeX font `tex_font` with its reference point at
    /// (`x`, `y`).
    pub fn glyph(&mut self, tex_font: u32, cid: u16, x: Sp, y: Sp) -> Result<(), Error> {
        let &(fid, size) = self
            .tex_fonts
            .get(&tex_font)
            .ok_or(Error::UnknownFont(tex_font))?;
        let page = self.page.as_mut().ok_or(Error::NoPage)?;
        let f = &mut self.fonts[fid.0];
        let width = f
            .spec
            .glyphs
            .get(&cid)
            .ok_or(Error::UnknownGlyph {
                font: tex_font,
                cid,
            })?
            .width;
        f.used.insert(cid);
        if f.type0.is_none() {
            f.type0 = Some(self.w.alloc());
            self.font_order.push(fid);
        }
        if !page.fonts.contains(&fid) {
            page.fonts.push(fid);
        }
        let res = f.res.unwrap_or(tex_font);
        page.content.glyph(res, size, cid, width, x, y);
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

    /// Writes image `n` as an XObject (once; later calls do nothing).
    pub fn write_image(
        &mut self,
        n: u32,
        img: crate::image::ImageData<'_>,
        attr: &[u8],
    ) -> Result<ObjRef, Error> {
        if let Some(r) = self.images.get(&n) {
            return Ok(*r);
        }
        let r = self.w.alloc();
        crate::image::write_image(&mut self.w, r, img, attr)?;
        self.images.insert(n, r);
        Ok(r)
    }

    /// Registers an XObject written by other means (e.g. an imported PDF
    /// page) as image `n`.
    pub fn set_image(&mut self, n: u32, r: ObjRef) {
        self.images.insert(n, r);
    }

    /// Draws written image `n` with lower-left corner (`x`, `y`), `w` wide
    /// and `h` tall.
    pub fn image(&mut self, n: u32, x: Sp, y: Sp, w: Sp, h: Sp) -> Result<(), Error> {
        if !self.images.contains_key(&n) {
            return Err(Error::NoPage);
        }
        let p = self.open()?;
        p.content.image(n, x, y, w, h);
        if !p.images.contains(&n) {
            p.images.push(n);
        }
        Ok(())
    }

    /// Draws written form XObject `n` (an included PDF page) at (`x`, `y`)
    /// with matrix `m` (see [`Content::form`]).
    pub fn form_image(&mut self, n: u32, x: Sp, y: Sp, m: [f64; 6]) -> Result<(), Error> {
        if !self.images.contains_key(&n) {
            return Err(Error::NoPage);
        }
        let p = self.open()?;
        p.content.form(n, x, y, m);
        if !p.images.contains(&n) {
            p.images.push(n);
        }
        Ok(())
    }

    /// Ends the current page and writes its objects. Returns the page
    /// object.
    pub fn end_page(&mut self) -> Result<ObjRef, Error> {
        let p = self.page.take().ok_or(Error::NoPage)?;
        let digits = self.opts.decimal_digits.get();
        let r = self.resources_dict(&p);
        let data = p.content.finish();
        self.w.write_stream(p.contents, b"", &data, true)?;

        if self
            .leaves
            .last()
            .is_none_or(|l| l.1.len() >= PAGES_PER_NODE)
        {
            let leaf = self.w.alloc();
            self.leaves.push((leaf, Vec::new()));
        }
        let Some(leaf) = self.leaves.last_mut() else {
            unreachable!("a leaf was just pushed")
        };
        leaf.1.push(p.page);
        let parent = leaf.0;

        let mut d = format!(
            "<< /Type /Page /Contents {} /Resources {} /MediaBox [ 0 0 ",
            p.contents, p.resources
        )
        .into_bytes();
        write_fixed(&mut d, sp_to_scaled_bp(p.width as i64, digits), digits);
        d.push(b' ');
        write_fixed(&mut d, sp_to_scaled_bp(p.height as i64, digits), digits);
        d.extend_from_slice(format!(" ] /Parent {parent} >>").as_bytes());
        self.w.write_object(p.page, &d)?;

        self.w.write_object(p.resources, &r)?;
        Ok(p.page)
    }

    /// Finishes the document and returns the output.
    ///
    /// `programs` is called once per used font, in writing order, with the
    /// font, its spec and the set of used CIDs, and returns the (subset)
    /// font program.
    pub fn finish<F>(mut self, mut programs: F) -> Result<W, Error>
    where
        F: FnMut(FontId, &FontSpec, &BTreeSet<u16>) -> Result<FontProgram, String>,
    {
        if self.page.is_some() {
            return Err(Error::PageOpen);
        }
        if self.leaves.is_empty() {
            return Err(Error::NoPages);
        }
        self.write_type1_fonts()?;
        for &fid in self.font_order.iter().rev() {
            let f = &self.fonts[fid.0];
            let Some(type0) = f.type0 else { continue };
            let program = programs(fid, &f.spec, &f.used).map_err(|msg| Error::FontProgram {
                font: f.spec.ps_name.clone(),
                msg,
            })?;
            write_font(
                &mut self.w,
                type0,
                &f.spec,
                &f.used,
                &program,
                self.opts.omit_cidset,
            )?;
        }

        // Page tree: (object, kids, page count) per node, level by level.
        let mut levels: Vec<Vec<(ObjRef, Vec<ObjRef>, usize)>> = vec![
            self.leaves
                .iter()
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
                // The root has no /Parent; LuaTeX leaves two spaces.
                let mut d = match parent {
                    Some(p) => format!("<< /Type /Pages /Parent {p} /Count {count} /Kids ["),
                    None => format!("<< /Type /Pages  /Count {count} /Kids ["),
                }
                .into_bytes();
                for k in kids {
                    d.extend_from_slice(format!(" {k}").as_bytes());
                }
                d.extend_from_slice(b" ] >>");
                self.w.write_object(*obj, &d)?;
            }
        }

        let catalog = self.w.alloc();
        self.w.write_object(
            catalog,
            format!("<< /Type /Catalog /Pages {root} >>").as_bytes(),
        )?;
        let info = self.w.alloc();
        self.w
            .write_object_direct(info, &self.opts.info.dictionary())?;
        let trailer = Trailer {
            root: Some(catalog),
            info: Some(info),
            id: self.opts.info.id(),
        };
        self.w.finish(&trailer)
    }
}
