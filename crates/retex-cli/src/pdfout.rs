//! Connects the engine's shipout to the PDF writer: engine fonts become
//! CID-keyed CFF fonts, glyph and rule drawing goes to `retex_pdf`.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use retex_engine::Engine;
use retex_engine::backend as bk;
use retex_engine::pdfext::{DestPos, PageItems, PdfObject};
use retex_engine::shipout::{Backend, FinishNote, Finished, Resume};
use retex_font::LoadedFont;
use retex_pdf::{
    DecimalDigits, Document, FontDescriptor, FontId, FontKind, FontProgram, FontSpec, GlyphInfo,
    ImageData, InfoOptions, LinkAction, LiteralMode, ObjRef, Options, OutlineItem, RawObject,
    WriterOptions, interactive::DestView,
};

/// The PDF backend.
pub struct PdfBackend {
    path: PathBuf,
    /// Where the file was first opened (`--watch` moves it, see
    /// [`Resume::divert`]).
    first_path: PathBuf,
    display_name: String,
    doc: Option<Document<BufWriter<File>>>,
    /// The length of the file at the preamble snapshot, if it was open.
    snapshot_len: Option<u64>,
    /// PDF font of each engine font, and the font data.
    fonts: HashMap<u32, (FontId, Arc<LoadedFont>), retex_engine::hash::FastHash>,
    /// Font data by PDF font id (for subsetting at the end).
    by_pdf_font: HashMap<FontId, Arc<LoadedFont>>,
    /// The PDF fonts for vertical writing (`Identity-V`).
    vertical_pdf_fonts: std::collections::HashSet<FontId>,
    /// The glyphs of each PDF font that several characters share (Harano
    /// Aji's U+6599 and U+F9BE), and of those shown, the lowest character
    /// that showed each one: its text is the glyph's in the `ToUnicode`
    /// CMap (see `glyph`).
    shared_glyphs: HashMap<FontId, std::collections::HashSet<u16>>,
    lowest_shown: HashMap<(FontId, u16), u32>,
    patched_texts: crate::patched_texts::PatchedTexts,
    /// TFM fonts already set up for Type 1 drawing (true if usable).
    type1_fonts: HashMap<u32, bool>,
    /// Whether `ps2pk35.map` was looked up for a PostScript base font.
    base35_map: bool,
    /// Type 1 font programs by file, and the files embedded (for the log).
    type1_programs: HashMap<PathBuf, Arc<retex_font::type1::Type1>>,
    type1_files: Vec<String>,
    /// The encoding file of each Type 1 font, in the order of first use.
    type1_encs: Vec<String>,
    /// Log notes for the engine to print (see `Backend::take_log_notes`).
    log_notes: Vec<String>,
    /// PK files drawn as Type 3 fonts (for the log).
    pk_files: Vec<String>,
    /// Included PDF files, parsed once, with the objects already copied.
    pdf_files: HashMap<
        PathBuf,
        (
            std::rc::Rc<retex_pdf_reader::PdfFile>,
            retex_pdf::import::PdfImport,
        ),
    >,
    /// The `/JBIG2Globals` stream of each JBIG2 file that needs one,
    /// written with the file's first page.
    jbig2_globals: HashMap<PathBuf, ObjRef>,
    /// Images drawn but not written yet, by open page or form (innermost
    /// last): observed, LuaTeX writes them when the first page or form
    /// using them is closed, before its resources.
    pending_images: Vec<Vec<u32>>,
    /// Images written that way since the engine last asked.
    written_images: Vec<u32>,
    /// Images that could not be written (a file damaged past its header,
    /// say), reported when the PDF is finished.
    image_errors: Vec<String>,
    /// Fonts without a Type 1 font of their own: drawn with a substitute,
    /// or not at all (reported when the PDF is written).
    font_problems: Vec<FontProblem>,
    /// Colour bitmap fonts' images (see [`draws_bitmaps`]), by font file,
    /// read when first drawn.
    bitmaps: HashMap<usize, Option<Bitmaps>>,
    /// The image XObject and resource number of each colour bitmap glyph
    /// drawn, by font file and glyph.
    glyph_images: HashMap<(usize, u16), (u32, u32)>,
    /// The same, by the image's PNG data: identical images of different
    /// fonts are written once (observed with two fonts of the same `sbix`
    /// images).
    glyph_pngs: HashMap<Vec<u8>, (u32, u32)>,
    /// The form XObject and resource number of each colour glyph drawn
    /// from an SVG document (see [`draws_colour_svg`]), by font file and
    /// glyph; `None` for a glyph drawn as its base glyph.
    colour_forms: HashMap<(usize, u16), Option<(u32, u32)>>,
    /// The SVG glyphs and TrueType outlines of colour fonts, by font file,
    /// read when first drawn.
    colour_sources: HashMap<usize, Arc<ColourSource>>,
    /// The resource numbers given to glyph images and forms so far.
    glyph_xobjects: u32,
    /// Whether `COLR` version 1 glyphs and SVG glyphs are drawn in colour
    /// (outside the compatibility mode; LuaTeX draws their base glyphs).
    pub colour_glyphs: bool,
    error: Option<String>,
    /// Small corrections outside the compatibility mode
    /// ([`retex_pdf::tidy`]): page boxes inside the MediaBox, no empty
    /// Info entries.
    pub tidy: bool,
    /// Whether the PDF lists its fonts' files (see [`crate::fontlist`]).
    pub font_list: bool,
}

impl PdfBackend {
    /// A backend writing `path`; `display_name` is how the file is reported.
    pub fn new(path: PathBuf, display_name: String) -> Self {
        PdfBackend {
            first_path: path.clone(),
            path,
            display_name,
            doc: None,
            snapshot_len: None,
            fonts: HashMap::default(),
            by_pdf_font: HashMap::new(),
            vertical_pdf_fonts: std::collections::HashSet::new(),
            shared_glyphs: HashMap::new(),
            lowest_shown: HashMap::new(),
            patched_texts: Default::default(),
            type1_fonts: HashMap::new(),
            base35_map: false,
            type1_programs: HashMap::new(),
            type1_files: Vec::new(),
            type1_encs: Vec::new(),
            log_notes: Vec::new(),
            pk_files: Vec::new(),
            pdf_files: HashMap::new(),
            jbig2_globals: HashMap::new(),
            pending_images: Vec::new(),
            written_images: Vec::new(),
            image_errors: Vec::new(),
            font_problems: Vec::new(),
            bitmaps: HashMap::new(),
            glyph_images: HashMap::new(),
            glyph_pngs: HashMap::new(),
            colour_forms: HashMap::new(),
            colour_sources: HashMap::new(),
            glyph_xobjects: 0,
            colour_glyphs: false,
            error: None,
            tidy: false,
            font_list: false,
        }
    }

    /// Draws glyph `gid` (character `chr`) of colour bitmap font `font`
    /// (see [`draws_bitmaps`] and [`draws_image`]) as an image filling
    /// the character's box.
    #[allow(clippy::too_many_arguments)]
    fn bitmap_glyph(
        &mut self,
        engine: &Engine,
        font: u32,
        lf: &Arc<LoadedFont>,
        chr: u32,
        gid: u16,
        x: i32,
        y: i32,
    ) {
        let file = Arc::as_ptr(&lf.file) as usize;
        let (n, name) = match self.glyph_images.get(&(file, gid)) {
            Some(&e) => e,
            None => {
                let bitmaps = self
                    .bitmaps
                    .entry(file)
                    .or_insert_with(|| {
                        let data = lf.data().ok()?;
                        let (b, at) = retex_font::sbix::GlyphImages::load(
                            &data,
                            lf.data_index(),
                            lf.file.num_glyphs,
                        )
                        .ok()
                        .flatten()?;
                        Some(Arc::new((data[at].to_vec(), b)))
                    })
                    .clone();
                let Some(png) = bitmaps.as_ref().and_then(|b| b.1.png(&b.0, gid)) else {
                    return;
                };
                if let Some(&e) = self.glyph_pngs.get(png) {
                    self.glyph_images.insert((file, gid), e);
                    return self.draw_glyph_image(engine, font, chr, e, x, y);
                }
                let Some(doc) = self.doc.as_mut() else {
                    return;
                };
                let n = doc.alloc().0;
                if let Err(e) = write_png(doc, n, png, b"") {
                    self.image_errors.push(format!(
                        "Glyph {gid} of `{}' could not be written: {e}",
                        lf.tex.path.display()
                    ));
                    return;
                }
                self.glyph_xobjects += 1;
                let name = retex_pdf::content::GLYPH_IMAGE | self.glyph_xobjects;
                self.glyph_images.insert((file, gid), (n, name));
                self.glyph_pngs.insert(png.to_vec(), (n, name));
                (n, name)
            }
        };
        self.draw_glyph_image(engine, font, chr, (n, name), x, y);
    }

    /// Draws image `n`, named `name`, filling the box of character `chr`
    /// of font `font` at `(x, y)`.
    fn draw_glyph_image(
        &mut self,
        engine: &Engine,
        font: u32,
        chr: u32,
        (n, name): (u32, u32),
        x: i32,
        y: i32,
    ) {
        let Some(m) = engine.font(font).chars.get(&chr) else {
            return;
        };
        let (w, h, d) = (m.width, m.height, m.depth);
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.image(n, name, x, y - d, w, h + d)
        {
            self.error = Some(e.to_string());
        }
    }

    /// The form XObject of colour glyph `gid` of `lf` (see
    /// [`draws_colour_svg`]) and its resource number, written when first
    /// drawn: its SVG document (of `SVG ` or made from the `COLR` paint
    /// graph) converted to PDF in thousandths of an em.
    fn colour_form(&mut self, lf: &Arc<LoadedFont>, gid: u16) -> Option<(u32, u32)> {
        let file = Arc::as_ptr(&lf.file) as usize;
        if let Some(&f) = self.colour_forms.get(&(file, gid)) {
            return f;
        }
        let source = self
            .colour_sources
            .entry(file)
            .or_insert_with(|| Arc::new(ColourSource::read(lf)))
            .clone();
        let svg = match &lf.file.paint_graphs {
            Some(g) if g.has_graph(gid) => {
                let outline = |g: u16| source.outline(lf, g);
                let bbox = |g: u16| lf.file.glyph_bbox(g).ok().flatten();
                g.svg(gid, &outline, &bbox)
                    .map(|s| (std::borrow::Cow::Owned(s.into_bytes()), None))
            }
            _ => None,
        };
        let svg = svg.or_else(|| {
            let d = source.svg.as_ref()?.document(gid)?;
            Some((std::borrow::Cow::Borrowed(d), Some(format!("glyph{gid}"))))
        });
        let form = svg.and_then(|(data, id)| {
            let scale = 1000.0 / f64::from(lf.file.units_per_em().max(1));
            let converted = retex_image::svg::glyph_to_pdf(&data, id.as_deref(), scale)
                .ok()
                .flatten()?;
            let pdf = retex_pdf_reader::PdfFile::from_vec(converted.pdf).ok()?;
            let doc = self.doc.as_mut()?;
            let form = doc.alloc();
            let opts = retex_pdf::import::ImportOptions {
                page_number: false,
                info_dict: false,
                ..retex_pdf::import::ImportOptions::default()
            };
            retex_pdf::import::PdfImport::new()
                .write_page(doc.writer(), &pdf, 1, &opts, form)
                .ok()?;
            self.glyph_xobjects += 1;
            Some((
                form.0,
                retex_pdf::content::GLYPH_IMAGE | self.glyph_xobjects,
            ))
        });
        self.colour_forms.insert((file, gid), form);
        form
    }

    /// Draws character `chr` of font `font` as form `form` (see
    /// [`PdfBackend::colour_form`]) at its position, within an
    /// `/ActualText` span of the character.
    fn draw_colour_form(
        &mut self,
        engine: &Engine,
        font: u32,
        chr: u32,
        form: (u32, u32),
        x: i32,
        y: i32,
    ) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let s = f64::from(engine.font(font).size) / 65_781.76 / 1000.0;
        let open = actual_text(chr);
        let r = doc
            .literal(LiteralMode::Font, x, y, open.as_bytes())
            .and_then(|_| doc.form_image(form.0, form.1, x, y, [s, 0.0, 0.0, s, 0.0, 0.0]))
            .and_then(|_| doc.literal(LiteralMode::Page, x, y, b"EMC"));
        if let Err(e) = r {
            self.error = Some(e.to_string());
        }
    }

    /// The colour layers of glyph `gid` of font `font`, if the font has
    /// a `COLR` table and is drawn in mode=harf (observed: luaotfload
    /// draws the layers with HarfBuzz's renderer only; in node mode
    /// LuaTeX draws the base glyph).
    fn color_layers_of(&mut self, font: u32, gid: u16) -> Option<Vec<retex_font::colr::Layer>> {
        let (_, lf) = self.fonts.get(&font)?;
        if lf.request.mode != retex_font::Mode::Harf {
            return None;
        }
        lf.file
            .color_layers
            .as_ref()?
            .layers(gid)
            .map(<[_]>::to_vec)
    }

    /// Draws character `chr` of font `font` as its colour layers, as
    /// LuaTeX with luaotfload's HarfBuzz renderer does (observed): within
    /// an `/ActualText` span of the character, `q`, each layer's glyph at
    /// the character's position filled with its palette colour (the
    /// alpha is not used), `Q`.
    fn color_glyph(
        &mut self,
        font: u32,
        chr: u32,
        layers: &[retex_font::colr::Layer],
        x: i32,
        y: i32,
    ) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let mut open = actual_text(chr);
        open.push_str("\nq");
        // `Font` mode: the origin is reset outside the `q`.
        let mut r = doc.literal(LiteralMode::Font, x, y, open.as_bytes());
        for &(gid, colour) in layers {
            if let Some([red, g, b, _]) = colour {
                let fill = format!("{} {} {} rg", lua_number(red), lua_number(g), lua_number(b));
                r = r.and_then(|_| doc.literal(LiteralMode::Page, x, y, fill.as_bytes()));
            }
            r = r.and_then(|_| doc.glyph(font, gid, x, y));
        }
        r = r.and_then(|_| doc.literal(LiteralMode::Page, x, y, b"Q\nEMC"));
        if let Err(e) = r {
            self.error = Some(e.to_string());
        }
    }

    fn open(&mut self, engine: &Engine) {
        if self.doc.is_some() || self.error.is_some() {
            return;
        }
        let int = |i: u32| engine.eqtb.int(i);
        let major = int(bk::MAJOR_VERSION).max(1) as u32;
        let minor = int(bk::MINOR_VERSION).max(0) as u32;
        // Observed: no object streams before PDF 1.5.
        let objstm_ok = major > 1 || minor >= 5;
        let writer = WriterOptions {
            compress_level: int(bk::COMPRESS_LEVEL).clamp(0, 9) as u32,
            obj_compress_level: if objstm_ok {
                int(bk::OBJ_COMPRESS_LEVEL).clamp(0, 3) as u32
            } else {
                0
            },
            major_version: major,
            minor_version: minor,
        };
        let (producer, banner) = identity(engine, self.tidy);
        let info = InfoOptions {
            producer,
            creator: "TeX".into(),
            banner,
            date: engine.pdf_creation_date(),
            suppress: int(156).max(0) as u32,
            extra: Vec::new(),
            file_name: self.display_name.clone(),
            pdftex: engine.pdftex,
            ..Default::default()
        };
        let opts = Options {
            writer,
            decimal_digits: if engine.pdftex {
                DecimalDigits::pdftex(i64::from(int(bk::DECIMAL_DIGITS)))
            } else {
                DecimalDigits::new(i64::from(int(bk::DECIMAL_DIGITS)))
            },
            omit_cidset: int(157) != 0,
            // Observed: PDF 2.0 files have no `/ProcSet` either.
            omit_procset: int(163) != 0 || major >= 2,
            info,
            counter: engine.pdf.counter.clone(),
            tidy: self.tidy,
        };
        match File::create(&self.path) {
            Ok(f) => match Document::new(BufWriter::new(f), opts) {
                Ok(mut d) => {
                    // The engine writes the forms a page uses before the
                    // page's resources (`close_page_resources`).
                    d.defer_page_resources = true;
                    self.doc = Some(d);
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Err(e) => self.error = Some(format!("{}: {e}", self.path.display())),
        }
    }

    /// The PDF font for engine font `f`, created on first use.
    fn pdf_font(&mut self, engine: &Engine, f: u32) -> Option<(FontId, Arc<LoadedFont>)> {
        if let Some(x) = self.fonts.get(&f) {
            return Some(x.clone());
        }
        let lf = retex_lua::luaotfload::loaded_font(engine, f)?;
        let vertical = engine.font(f).vertical;
        let doc = self.doc.as_mut()?;
        // Reuse the PDF font if another size of the same font file with
        // the same glyphs exists (LuaTeX embeds a math font once per set
        // of substitutions such as +ssty=0, as observed), in the same
        // writing mode.
        let existing = self
            .by_pdf_font
            .iter()
            .find(|(id, other)| {
                Arc::ptr_eq(&other.file, &lf.file)
                    && other.tex.same_glyph_mapping(&lf.tex)
                    && self.vertical_pdf_fonts.contains(id) == vertical
            })
            .map(|(id, _)| *id);
        let id = match existing {
            Some(id) => id,
            None => {
                let mut spec = font_spec(&lf);
                spec.vertical = vertical;
                let id = doc.add_font(spec);
                self.by_pdf_font.insert(id, lf.clone());
                let shared = shared_glyphs(&lf.tex);
                if !shared.is_empty() && lf.request.mode != retex_font::Mode::Harf {
                    self.shared_glyphs.insert(id, shared);
                }
                if vertical {
                    self.vertical_pdf_fonts.insert(id);
                }
                id
            }
        };
        let size = engine.font(f).size;
        if let Err(e) = doc.define_font(f, id, size) {
            self.error = Some(e.to_string());
            return None;
        }
        // luaotfload's slant= and extend= (observed: the text matrix).
        let slant = lf.request.number_option("slant").unwrap_or(0.0);
        let extend = lf
            .request
            .number_option("extend")
            .filter(|e| *e > 0.0)
            .unwrap_or(1.0);
        doc.set_font_effects(
            f,
            (slant * 1000.0).round() as i64,
            (extend * 1000.0).round() as i64,
        );
        // luaotfload's embolden= (observed: mode 2 and the stroke width).
        if let Some(w) = lf.request.embolden_width(lf.tex.size) {
            doc.set_font_stroke(f, 2, w.round() as i64);
        }
        if let Some(&(res, obj)) = engine.pdf.fonts.get(&f) {
            doc.preset_font(id, res, retex_pdf::ObjRef(obj as u32));
        }
        self.fonts.insert(f, (id, lf.clone()));
        Some((id, lf))
    }
}

/// Builds the PDF font description of a loaded OpenType font.
///
/// For a font with 1000 units per em, the `/W` widths are the `hmtx`
/// advances, unless its first use is extended. Otherwise LuaTeX keeps the glyph space in font units (see
/// [`FontSpec::units_per_em`]), and the widths come from the TeX font of
/// the first use of the PDF font, as observed for Inter at 0.33pt and
/// 7.3pt: the TeX width in thousandths of the font size, rounded to one
/// decimal as for Type 1 `/Widths`, converted to font units and rounded
/// to one decimal again (Inter's 1413-unit "A" is written 1412.9).
/// Descriptor values in thousandths of an em are truncated toward zero
/// (Inter's `hhea` ascender 1984 gives `/Ascent 968`).
fn font_spec(lf: &LoadedFont) -> FontSpec {
    if lf.file.cff.is_none() {
        return truetype_spec(lf);
    }
    let file = &lf.file;
    let units_per_em = file.head.units_per_em.max(1);
    let upem = f64::from(units_per_em);
    let scale = |v: i32| {
        let x = f64::from(v) * 1000.0 / upem;
        (if units_per_em == 1000 {
            x.round()
        } else {
            x.trunc()
        }) as i32
    };
    let size = i64::from(lf.tex.size.max(1));
    // An extended font (extend=) has its TeX widths too, also with 1000
    // units per em (observed: Latin Modern Italic's 743-unit "A" is
    // written 1017.9 when the first use is extended by 1.37).
    let extended = lf
        .request
        .number_option("extend")
        .is_some_and(|e| e > 0.0 && e != 1.0);
    let width10 = |advance: i32, width: i32| -> i32 {
        if units_per_em == 1000 && !extended {
            return advance.saturating_mul(10);
        }
        let thousandths10 = round_div(i64::from(width) * 10_000, size);
        round_div(thousandths10 * i64::from(units_per_em), 1000) as i32
    };
    let mut glyphs = HashMap::new();
    for (code, m) in lf.tex.chars() {
        let text: String = lf
            .tex
            .tounicode(code)
            .into_iter()
            .filter_map(char::from_u32)
            .collect();
        glyphs.insert(
            m.glyph,
            GlyphInfo {
                width10: width10(lf.tex.advance(m.glyph), m.width),
                advance: lf.tex.advance(m.glyph),
                unicode: text,
            },
        );
    }
    let b = file.head.bbox;
    let os2 = file.os2.as_ref();
    let (cap_height, x_height) = if units_per_em == 1000 {
        (
            scale(os2.map_or(0, |o| o.cap_height.into())),
            scale(os2.map_or(0, |o| o.x_height.into())),
        )
    } else {
        // Observed for fonts with other units per em: the height of "H"
        // (0 without one, even if OS/2 has a cap height) and the TeX x-height
        // (`\fontdimen5`), in thousandths of the size, rounded.
        let em = |sp: i32| round_div(i64::from(sp) * 1000, size) as i32;
        (
            lf.tex.char('H' as u32).map_or(0, |m| em(m.height)),
            lf.tex.params.get(4).map_or(0, |&x| em(x)),
        )
    };
    FontSpec {
        kind: FontKind::CidCff,
        ps_name: lf.pdf_name(),
        descriptor: FontDescriptor {
            flags: 4,
            bbox: [
                scale(b[0].into()),
                scale(b[1].into()),
                scale(b[2].into()),
                scale(b[3].into()),
            ],
            italic_angle: retex_pdf::font::italic_angle(
                file.post.as_ref().map_or(0, |p| p.italic_angle),
            ),
            ascent: scale(file.hhea.ascender.into()),
            descent: scale(file.hhea.descender.into()),
            cap_height,
            x_height,
            // Observed in LuaTeX's PDF files: a third of the width of the
            // full stop (all Latin Modern faces), the glyph the TeX font
            // uses for it (period.st in Latin Modern Math with ssty=1).
            stem_v: lf
                .tex
                .char('.' as u32)
                .map(|m| m.glyph)
                .or_else(|| file.cmap.glyph('.' as u32))
                .map_or(0, |g| {
                    (f64::from(scale(lf.tex.advance(g))) / 3.0).round() as i32
                }),
        },
        glyphs,
        units_per_em,
        position_by_widths: extended,
        vertical: false,
    }
}

/// The glyphs that more than one character of a font maps to.
fn shared_glyphs(tex: &retex_font::texfont::TexFont) -> std::collections::HashSet<u16> {
    let mut seen = std::collections::HashSet::new();
    let mut shared = std::collections::HashSet::new();
    for (_, m) in tex.chars() {
        if !seen.insert(m.glyph) {
            shared.insert(m.glyph);
        }
    }
    shared
}

/// Builds the PDF font description of a font with TrueType outlines.
///
/// Observed in LuaTeX's output (DejaVu, Liberation, Tinos, Open Sans, Lato,
/// Gentium, Lexend): the glyph space is in thousandths of an em whatever
/// the units per em, and the `/W` widths are the TeX widths of the first
/// use of the PDF font in thousandths of its size, rounded to one decimal
/// (DejaVu Sans "1", 1303 of 2048 units: 636.2). The descriptor does not
/// come from the font tables but from the TeX font: `Ascent` is the height
/// of "h", `Descent` minus the depth of "y", `CapHeight` the height of "H",
/// `XHeight` `\fontdimen5`, all in thousandths of the size, rounded;
/// `FontBBox` is `[0 Descent 1000 Ascent]`, `ItalicAngle` 0 (also for
/// italic fonts), and `StemV` is 50 + (w/65)² with w the `OS/2` weight
/// class and w/65 truncated (86 for 400, 150 for 700, established by
/// varying the weight class of one font from 1 to 1000).
fn truetype_spec(lf: &LoadedFont) -> FontSpec {
    let file = &lf.file;
    let size = i64::from(lf.tex.size.max(1));
    let em = |sp: i32| round_div(i64::from(sp) * 1000, size) as i32;
    let mut glyphs = HashMap::new();
    for (code, m) in lf.tex.chars() {
        let text: String = lf
            .tex
            .tounicode(code)
            .into_iter()
            .filter_map(char::from_u32)
            .collect();
        let width10 = round_div(i64::from(m.width) * 10_000, size) as i32;
        glyphs.insert(
            m.glyph,
            GlyphInfo {
                width10,
                advance: round_div(i64::from(width10), 10) as i32,
                unicode: text,
            },
        );
    }
    let ch = |c: char| lf.tex.char(c as u32);
    let ascent = ch('h').map_or(0, |m| em(m.height));
    let descent = ch('y').map_or(0, |m| -em(m.depth));
    let weight = i32::from(file.os2.as_ref().map_or(400, |o| o.weight_class));
    FontSpec {
        kind: FontKind::TrueType,
        ps_name: lf.pdf_name(),
        descriptor: FontDescriptor {
            flags: 4,
            bbox: [0, descent, 1000, ascent],
            italic_angle: 0,
            ascent,
            descent,
            cap_height: ch('H').map_or(0, |m| em(m.height)),
            x_height: lf.tex.params.get(4).map_or(0, |&x| em(x)),
            stem_v: 50 + (weight / 65) * (weight / 65),
        },
        glyphs,
        units_per_em: file.head.units_per_em.max(1),
        position_by_widths: true,
        vertical: false,
    }
}

/// The PK file of font `tfm` at `dpi`, found by `kpsewhich` or made by
/// `mktexpk` (base resolution `bdpi`).
fn find_pk(tfm: &str, dpi: u32, bdpi: u32) -> Option<PathBuf> {
    let run = |cmd: &mut std::process::Command| {
        let out = cmd.stdin(std::process::Stdio::null()).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let path = PathBuf::from(text.lines().last()?.trim());
        (out.status.success() && path.is_file()).then_some(path)
    };
    let name = format!("{tfm}.{dpi}pk");
    run(std::process::Command::new("kpsewhich").arg(&name)).or_else(|| {
        let mag = format!("{}+{}/{bdpi}", dpi / bdpi, dpi % bdpi);
        run(std::process::Command::new("mktexpk")
            .args(["--mfmode", "/", "--bdpi", &bdpi.to_string(), "--mag", &mag])
            .args(["--dpi", &dpi.to_string(), tfm])
            .stderr(std::process::Stdio::null()))
    })
}

/// `n / d` rounded to the nearest integer, halves away from zero (`d` > 0).
fn round_div(n: i64, d: i64) -> i64 {
    let q = (2 * n.abs() + d) / (2 * d);
    if n < 0 { -q } else { q }
}

/// A TFM font that has no Type 1 font of its own (issue #70).
enum FontProblem {
    /// Drawn with Latin Modern's Type 1 font `by`.
    Substituted { tfm: String, by: String },
    /// Drawn with nothing: its glyphs are not in the PDF.
    Missing(String),
}

impl FontProblem {
    fn diagnostic(&self) -> retex_engine::diag::Diagnostic {
        use retex_engine::diag::{Diagnostic, Severity};
        let ec = |tfm: &str| tfm.starts_with("ec") || tfm.starts_with("tc");
        let mut d = match self {
            FontProblem::Substituted { tfm, by } => {
                let mut d = Diagnostic::new(
                    Severity::Warning,
                    format!(
                        "font `{tfm}` has no Type 1 font: its glyphs are drawn with Latin \
                         Modern's (`{by}`)"
                    ),
                );
                d.notes.push(
                    "the outlines of Computer Modern in the T1 encoding (the EC fonts) are in \
                     the TeX Live package `cm-super` (65 MB), which is not installed; the \
                     text keeps the EC fonts' metrics"
                        .to_owned(),
                );
                d.help.push(
                    "`\\usepackage{lmodern}` sets the text in Latin Modern, whose T1 fonts \
                     have outlines"
                        .to_owned(),
                );
                d.help
                    .push("or install cm-super: `retex packages install cm-super`".to_owned());
                d
            }
            FontProblem::Missing(tfm) => {
                let mut d = Diagnostic::new(
                    Severity::Error,
                    format!(
                        "font `{tfm}` cannot be drawn: it has no Type 1 font in the font map \
                         and no bitmap font, so its glyphs are left out of the PDF"
                    ),
                );
                if ec(tfm) {
                    d.notes.push(
                        "the outlines of Computer Modern in the T1 encoding (the EC fonts) are \
                         in the TeX Live package `cm-super`, which is not installed, and \
                         Latin Modern's font for it, which retex draws it with otherwise, \
                         was not found (or Latin Modern has none for this font)"
                            .to_owned(),
                    );
                    d.help.push(
                        "`\\usepackage{lmodern}` sets the text in Latin Modern, whose T1 \
                         fonts have outlines"
                            .to_owned(),
                    );
                } else {
                    d.help.push(
                        "install the TeX Live package that has its Type 1 font (and its map \
                         file), or use another font"
                            .to_owned(),
                    );
                }
                d
            }
        };
        // Not TeX's own message: its help is kept (`explain::tex_help`).
        d.origin = Some("PDF".to_owned());
        d
    }
}

/// Whether `tfm` names one of the 35 PostScript base fonts in the
/// Karl Berry scheme (`phvr8r`, `ptmri8t`, `psyr`, `pzdr`): the names
/// `ps2pk35.map` gives map lines.
fn base35_name(tfm: &str) -> bool {
    const FAMILIES: [&str; 10] = [
        "pag", "pbk", "pcr", "phv", "pnc", "ppl", "psy", "ptm", "pzc", "pzd",
    ];
    FAMILIES.iter().any(|f| tfm.starts_with(f))
}

/// The TeX name of font `f`.
fn fi_name(engine: &Engine, f: u32) -> String {
    String::from_utf8_lossy(&engine.font(f).name).into_owned()
}

/// Latin Modern's font for the EC (T1) or TC (TS1) Computer Modern font
/// `tfm` (`ecrm1000`, `ecbx1200`, `tcrm1000`): its family, at the design
/// size nearest the EC font's that `exists` (in the font map) says Latin
/// Modern has (`ec-lmr10`, `ec-lmbx12`, `ts1-lmr10`).
fn ec_substitute(tfm: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    let (prefix, rest) = if let Some(r) = tfm.strip_prefix("ec") {
        ("ec-lm", r)
    } else if let Some(r) = tfm.strip_prefix("tc") {
        ("ts1-lm", r)
    } else {
        return None;
    };
    if rest.len() != 6 || !rest[2..].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let family = match &rest[..2] {
        "rm" => "r",
        "bx" => "bx",
        "ti" => "ri",
        "sl" => "ro",
        "bi" => "bxi",
        "bl" => "bxo",
        "rb" => "b",
        "cc" => "csc",
        "sc" => "csco",
        "tt" => "tt",
        "it" => "tti",
        "st" => "tto",
        "tc" => "tcsc",
        "ss" => "ss",
        "si" => "sso",
        "sx" => "ssbx",
        "dh" => "dunh",
        "ui" => "u",
        "vt" => "vtt",
        _ => return None,
    };
    // The design size in points (`1095` is 10.95 pt).
    let size = f64::from(rest[2..].parse::<u32>().ok()?) / 100.0;
    let mut sizes = [5.0f64, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 17.0];
    sizes.sort_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs()));
    sizes
        .iter()
        .map(|s| format!("{prefix}{family}{s}"))
        .find(|name| exists(name))
}

impl PdfBackend {
    /// Sets up TFM font `f` to be drawn with the Type 1 font its map line
    /// names. Returns whether that worked.
    fn ensure_type1(&mut self, engine: &Engine, f: u32) -> bool {
        if let Some(&ok) = self.type1_fonts.get(&f) {
            return ok;
        }
        let ok = self.setup_type1(engine, f).is_some();
        self.type1_fonts.insert(f, ok);
        if !ok {
            let tfm = String::from_utf8_lossy(&engine.font(f).name).into_owned();
            self.font_problems.push(FontProblem::Missing(tfm));
        }
        ok
    }

    fn setup_type1(&mut self, engine: &Engine, f: u32) -> Option<()> {
        use retex_kpath::FileFormat;
        self.open(engine);
        let find = |name: &str, fmt: FileFormat| -> Option<PathBuf> {
            engine.kpse.as_ref()?.borrow_mut().find_file(name, fmt)
        };
        let fi = engine.font(f);
        let tfm = String::from_utf8_lossy(&fi.name).into_owned();
        let mut entry = engine.with_font_map(|m| m.get(&tfm));
        // In retex's own tree, the font map lists the map files of the
        // packages installed so far: the Type 1 font of the same name
        // brings its package, and with it its map lines.
        if entry.is_none()
            && crate::texlive::own_tree().is_some()
            && find(&format!("{tfm}.pfb"), FileFormat::Type1).is_some()
            && let Some((_, text)) = engine.read_map_file("pdftex.map")
        {
            entry = engine.with_font_map(|m| {
                m.merge(&text);
                m.get(&tfm)
            });
        }
        // Beside an installed TeX Live or a bundle, packages downloaded
        // have their map lines in the download tree's map.
        if entry.is_none()
            && crate::texlive::downloads_beside_root()
            && find(&format!("{tfm}.pfb"), FileFormat::Type1).is_some()
            && let Some(text) = crate::texlive::downloaded_font_map()
        {
            entry = engine.with_font_map(|m| {
                m.merge(&text);
                m.get(&tfm)
            });
        }
        // The PostScript base fonts under their TeX names (`phvr8r`,
        // `ptmr8r`) have their lines in `ps2pk35.map` (texlive-scripts),
        // which updmap puts first in TeX Live's pdftex.map, not in their
        // packages' maps. In retex's tree, looking it up downloads it
        // (#101).
        if entry.is_none()
            && base35_name(&tfm)
            && (crate::texlive::own_tree().is_some() || crate::texlive::downloads_beside_root())
            && !std::mem::replace(&mut self.base35_map, true)
            && let Some((_, text)) = engine.read_map_file("ps2pk35.map")
        {
            entry = engine.with_font_map(|m| {
                m.merge(&text);
                m.get(&tfm)
            });
        }
        // Without a map line: the bitmap font (pdfTeX's way, with
        // mktexpk), else, for a Computer Modern font of the T1 or TS1
        // encoding (EC, whose outlines are in cm-super), Latin Modern's
        // Type 1 font of that encoding and the nearest design size. The
        // text keeps the EC font's metrics.
        let mut substitute = None;
        let entry = match entry {
            Some(e) => e,
            None => {
                if self.setup_pk(engine, f, &tfm).is_some() {
                    return Some(());
                }
                let (name, e) =
                    ec_substitute(&tfm, |n| engine.with_font_map(|m| m.get(n)).is_some())
                        .and_then(|n| engine.with_font_map(|m| m.get(&n)).map(|e| (n, e)))?;
                substitute = Some(name);
                e
            }
        };
        let pdftex = engine.pdftex;
        let encoding = entry.encoding.as_ref().and_then(|e| {
            let p = find(e, FileFormat::Enc)?;
            let text = std::fs::read(&p).ok()?;
            let path = p.to_string_lossy().into_owned();
            // Observed: pdfTeX notes an encoding file when it reads it, at
            // the font's first use (`[1{…/pdftex.map}{…/lm-ec.enc}]`),
            // once; LuaTeX when it writes the fonts at the end.
            if pdftex && !self.type1_encs.contains(&path) {
                self.log_notes.push(format!("{{{path}}}"));
            }
            self.type1_encs.push(path);
            Some(retex_font::fontmap::parse_encoding(
                &String::from_utf8_lossy(&text),
            ))
        });
        let program = match &entry.font_file {
            Some(file) => {
                let path = find(file, FileFormat::Type1)?;
                let prog = match self.type1_programs.get(&path) {
                    Some(p) => p.clone(),
                    None => {
                        let data = std::fs::read(&path).ok()?;
                        let p = Arc::new(retex_font::type1::Type1::parse(&data)?);
                        self.type1_programs.insert(path.clone(), p.clone());
                        self.type1_files.push(path.to_string_lossy().into_owned());
                        p
                    }
                };
                Some(prog)
            }
            None => None,
        };
        let size = fi.size.max(1);
        let em = |sp: i32| (f64::from(sp) * 1000.0 / f64::from(size)).round() as i32;
        // Widths in tenths of a unit (LuaTeX writes one decimal).
        let em10 = |sp: i32| (f64::from(sp) * 10000.0 / f64::from(size)).round() as i32;
        // pdfTeX's widths are thousandths of the font size it takes, `N`
        // sp: the TeX size plus the difference to the size `Tf` writes (in
        // bp, 4 decimals), truncated towards zero (the unit of its text
        // positioning, see retex-pdf's `PdftexPen`); rounded to a tenth.
        // Observed: ec-lmr10's "b" (5.5555pt) is 555.6, where LuaTeX
        // writes 555.5; cmbxti10's "A" is 865.5 (865.54982 of 655358 sp,
        // 865.55066 of the exact Tf size).
        let pdftex_size = engine.pdftex.then(|| {
            // The size in bp, 4 decimals, as an integer (×10⁴).
            let den = 7227i128 * 65536;
            let s4 = (i128::from(size) * 7200 * 10_000 * 2 + den) / (2 * den);
            // N: the size plus the difference truncated.
            let d = 7200 * 10_000;
            i128::from(size) + (s4 * den - i128::from(size) * d) / d
        });
        let mut metrics = retex_pdf::type1::SimpleMetrics {
            pdftex: engine.pdftex,
            ..Default::default()
        };
        for (&c, m) in &fi.chars {
            if c < 256 {
                let w = match pdftex_size.filter(|&n| n > 0) {
                    Some(n) => {
                        // width × 1000 / N, in tenths, rounded.
                        let num = i128::from(m.width) * 10_000 * 2;
                        let q = (num.abs() + n) / (2 * n);
                        (if m.width < 0 { -q } else { q }) as i32
                    }
                    None => em10(m.width),
                };
                metrics.widths.insert(c as u8, w);
                metrics.tex_widths.insert(c as u8, m.width);
            }
        }
        // Observed: the heights of `h` and `H`, the depth of `y` and the
        // x-height parameter. pdfTeX rounds the glyphs' twice, to a tenth
        // as its widths and then to a unit: ptmri8r's `h` (668.4998) is
        // 669, while sfrm1000's x-height (430.4...) stays 430.
        let em_param = em;
        let em = |sp: i32| match pdftex_size.filter(|&n| n > 0) {
            Some(n) => {
                let num = i128::from(sp) * 10_000 * 2;
                let tenths = (num.abs() + n) / (2 * n);
                let units = ((tenths + 5) / 10) as i32;
                if sp < 0 { -units } else { units }
            }
            None => em(sp),
        };
        let ch = |c: char| fi.chars.get(&(c as u32));
        metrics.ascent = ch('h').map_or(0, |m| em(m.height));
        metrics.descent = -ch('y').map_or(0, |m| em(m.depth));
        metrics.cap_height = ch('H').map_or(0, |m| em(m.height));
        metrics.x_height = fi.params.get(5).map_or(0, |&x| em_param(x));
        metrics.quad = fi.params.get(6).map_or(0, |&x| em_param(x));
        metrics.period = ch('.').map_or(0, |m| em_param(m.width));
        let doc = self.doc.as_mut()?;
        let thousandths =
            |v: Option<f64>, default: f64| (v.unwrap_or(default) * 1000.0).round() as i64;
        let spec = retex_pdf::type1::Type1Spec {
            tfm,
            ps_name: entry.ps_name.clone(),
            flags: entry.flags,
            font_file: entry.font_file.clone(),
            program,
            enc_file: entry.encoding.clone(),
            encoding,
            metrics,
            slant: thousandths(entry.slant, 0.0),
            extend: thousandths(entry.extend, 1.0),
            attrs: engine.pdf.font_attrs.get(&f).cloned().unwrap_or_default(),
            bitmap: None,
        };
        doc.define_type1(f, fi.size, spec);
        if let Some(name) = substitute {
            self.font_problems.push(FontProblem::Substituted {
                tfm: fi_name(engine, f),
                by: name,
            });
        }
        Some(())
    }

    /// Sets up TFM font `f` (named `tfm`), which has no Type 1 font, to be
    /// drawn from its PK file at `\pdfvariable pkresolution` (scaled by
    /// the font's size over its design size, unless `pkfixeddpi` is set),
    /// made by `mktexpk` if it does not exist yet.
    fn setup_pk(&mut self, engine: &Engine, f: u32, tfm: &str) -> Option<()> {
        let fi = engine.font(f);
        let res = engine.eqtb.int(retex_engine::backend::PK_RESOLUTION);
        let res = if res > 0 { res } else { 72 };
        let dpi =
            if engine.eqtb.int(retex_engine::backend::PK_FIXED_DPI) != 0 || fi.design_size <= 0 {
                res
            } else {
                (f64::from(res) * f64::from(fi.size) / f64::from(fi.design_size)).round() as i32
            };
        let dpi = u32::try_from(dpi).ok().filter(|&d| d > 0)?;
        let path = find_pk(tfm, dpi, res as u32)?;
        let data = std::fs::read(&path).ok()?;
        let font = Arc::new(retex_pdf::pk::parse(&data)?);
        let mut metrics = retex_pdf::type1::SimpleMetrics::default();
        let size = fi.size.max(1);
        let scale = retex_pdf::pk::font_scale(size, res as u32);
        for (&c, m) in &fi.chars {
            if c < 256 {
                let w = if engine.pdftex {
                    // pdfTeX advances by the width it writes, in pixels
                    // with two decimals, times the font matrix (observed:
                    // the kerns after bbm10's `2`, 50.06 × 0.01204).
                    let px = retex_pdf::pk::tex_pixel_width(m.width, size, res as u32);
                    ((px * 100.0).round() / 100.0 * scale * 10000.0).round() as i32
                } else {
                    (f64::from(m.width) * 10000.0 / f64::from(size)).round() as i32
                };
                metrics.widths.insert(c as u8, w);
                metrics.tex_widths.insert(c as u8, m.width);
            }
        }
        let path = path.to_string_lossy().into_owned();
        if !self.pk_files.contains(&path) {
            self.pk_files.push(path.clone());
        }
        let spec = retex_pdf::type1::Type1Spec {
            tfm: tfm.to_owned(),
            ps_name: tfm.to_owned(),
            flags: None,
            font_file: None,
            program: None,
            enc_file: None,
            encoding: None,
            metrics,
            slant: 0,
            extend: 1000,
            attrs: Vec::new(),
            bitmap: Some(retex_pdf::pk::Bitmap {
                font,
                dpi,
                res: res as u32,
                size: fi.size,
                file: path,
            }),
        };
        self.doc.as_mut()?.define_type1(f, fi.size, spec);
        Some(())
    }

    /// Writes engine image `n` unless it was written already.
    /// Writes the images the page or form being closed drew first.
    fn write_pending_images(&mut self, engine: &Engine) {
        for n in self.pending_images.pop().unwrap_or_default() {
            if self.doc.as_ref().is_some_and(|d| !d.has_image(n)) {
                self.ensure_image(engine, n);
                self.written_images.push(n);
            }
        }
    }

    fn ensure_image(&mut self, engine: &Engine, n: u32) {
        self.open(engine);
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if doc.has_image(n) {
            return;
        }
        let Some(img) = engine.image(n) else {
            return;
        };
        if img.info.kind == retex_image::Kind::Pdf {
            let result = self.write_pdf_page(engine, n);
            if let Err(e) = result {
                self.error = Some(format!("{}: {e}", img.path.display()));
            }
            return;
        }
        let data = match std::fs::read(&img.path) {
            Ok(d) => d,
            Err(e) => {
                self.error = Some(format!("{}: {e}", img.path.display()));
                return;
            }
        };
        // A JPEG XL file made from a JPEG: that JPEG, as it is.
        let jxl_jpeg = (img.info.kind == retex_image::Kind::Jxl)
            .then(|| retex_image::jxl::reconstructed_jpeg(&data))
            .flatten();
        let result = match img.info.kind {
            retex_image::Kind::Jxl if jxl_jpeg.is_some() => {
                let jpeg = jxl_jpeg.as_deref().unwrap_or_default();
                retex_image::jpeg::header(jpeg)
                    .map_err(|e| e.to_string())
                    .and_then(|header| {
                        doc.write_image(n, ImageData::Jpeg { data: jpeg, header }, &img.attr)
                            .map_err(|e| e.to_string())
                    })
            }
            retex_image::Kind::Jpeg => retex_image::jpeg::header(&data)
                .map_err(|e| e.to_string())
                .and_then(|header| {
                    doc.write_image(
                        n,
                        ImageData::Jpeg {
                            data: &data,
                            header,
                        },
                        &img.attr,
                    )
                    .map_err(|e| e.to_string())
                }),
            retex_image::Kind::Jpx => doc
                .write_image(
                    n,
                    ImageData::Jpx {
                        data: &data,
                        width: img.info.width_px,
                        height: img.info.height_px,
                    },
                    &img.attr,
                )
                .map_err(|e| e.to_string()),
            retex_image::Kind::Jbig2 => retex_image::jbig2::embed(&data, img.page)
                .map_err(|e| e.to_string())
                .and_then(|page| {
                    let globals = match &page.globals {
                        Some(g) => Some(match self.jbig2_globals.get(&img.path) {
                            Some(&r) => r,
                            None => {
                                let r = doc.alloc();
                                doc.writer()
                                    .write_stream(r, b"", g, false)
                                    .map_err(|e| e.to_string())?;
                                self.jbig2_globals.insert(img.path.clone(), r);
                                r
                            }
                        }),
                        None => None,
                    };
                    doc.write_image(
                        n,
                        ImageData::Jbig2 {
                            page: &page,
                            globals,
                        },
                        &img.attr,
                    )
                    .map_err(|e| e.to_string())
                }),
            k @ (retex_image::Kind::Gif
            | retex_image::Kind::Webp
            | retex_image::Kind::Tiff
            | retex_image::Kind::Jxl) => {
                let decode = |d: &[u8]| retex_image::raster::decode(k, d);
                if doc.writer().compress_level() > 0 {
                    // A lossy WebP or JPEG XL image as a JPEG: as Flate
                    // data it is several times larger.
                    let jpeg = match k {
                        retex_image::Kind::Webp => retex_image::raster::is_lossy_webp(&data),
                        retex_image::Kind::Jxl => retex_image::jxl::is_lossy(&data),
                        _ => false,
                    };
                    compressed_raster(doc.writer(), &data, decode, jpeg).and_then(|c| {
                        doc.write_image(n, ImageData::CompressedRaster(&c), &img.attr)
                            .map_err(|e| e.to_string())
                    })
                } else {
                    decode(&data).map_err(|e| e.to_string()).and_then(|r| {
                        doc.write_image(n, ImageData::Raster(&r), &img.attr)
                            .map_err(|e| e.to_string())
                    })
                }
            }
            retex_image::Kind::Png => write_png(doc, n, &data, &img.attr),
            retex_image::Kind::Pdf => unreachable!("PDF pages are handled above"),
        };
        if let Err(e) = result {
            self.image_errors.push(format!(
                "Image file `{}' could not be written: {e}",
                img.name
            ));
            // An image mask that paints nothing in its place, so that the
            // pages using it stay valid.
            let r = ObjRef(n);
            if !doc.is_written(r) {
                let blank = b"/Type /XObject /Subtype /Image /Width 1 /Height 1 /ImageMask true \
                              /BitsPerComponent 1";
                if let Err(e) = doc.writer().write_stream(r, blank, &[0xff], false) {
                    self.error = Some(e.to_string());
                }
                doc.set_image(n, r);
            }
        }
    }
}

impl PdfBackend {
    /// Writes engine image `n`, a page of a PDF file, as a form XObject.
    /// Each file is read and parsed once; objects shared between its pages
    /// are written once.
    fn write_pdf_page(&mut self, engine: &Engine, n: u32) -> Result<(), String> {
        let (Some(doc), Some(img)) = (self.doc.as_mut(), engine.image(n)) else {
            return Ok(());
        };
        if !self.pdf_files.contains_key(&img.path) {
            let file = retex_image::pdf::open_cached(&img.path)
                .map_err(|e| e.to_string())?
                .file;
            self.pdf_files.insert(
                img.path.clone(),
                (
                    file,
                    retex_pdf::import::PdfImport::with_cache(crate::cache_dir().join("pdfpages")),
                ),
            );
        }
        let Some((file, import)) = self.pdf_files.get_mut(&img.path) else {
            unreachable!("inserted above")
        };
        let suppress = suppress_mask(engine);
        let opts = retex_pdf::import::ImportOptions {
            page_box: img.page_box,
            attr: &img.attr,
            page_number: suppress & 4 == 0,
            info_dict: suppress & 8 == 0,
        };
        // The engine reserved object `n` for the image.
        let form = retex_pdf::ObjRef(n);
        // LuaTeX prints these while shipping out; the backend cannot print
        // yet, so they are dropped.
        let _warnings = import
            .write_page(doc.writer(), file, img.page, &opts, form)
            .map_err(|e| e.to_string())?;
        doc.set_image(n, form);
        Ok(())
    }
}

impl Resume for PdfBackend {
    fn fingerprint(&mut self) -> u64 {
        use std::hash::Hasher;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some(doc) = self.doc.as_mut() {
            doc.fingerprint(&mut h);
        }
        let mut fonts: Vec<_> = self.fonts.iter().map(|(k, (id, _))| (*k, id.0)).collect();
        fonts.sort();
        let mut t1: Vec<_> = self.type1_fonts.iter().collect();
        t1.sort();
        let mut files: Vec<_> = self.pdf_files.iter().collect();
        files.sort_by(|a, b| a.0.cmp(b.0));
        let mut globals: Vec<_> = self.jbig2_globals.iter().collect();
        globals.sort();
        let text = format!(
            "{fonts:?}{t1:?}{:?}{:?}{:?}{:?}{globals:?}{:?}",
            self.type1_encs,
            self.pending_images,
            self.written_images,
            self.error,
            self.image_errors
        );
        h.write(text.as_bytes());
        for (path, (_, import)) in files {
            h.write(path.as_os_str().as_encoded_bytes());
            import.fingerprint(&mut h);
        }
        h.finish()
    }

    fn prefix(&mut self) -> Option<Vec<u8>> {
        let doc = self.doc.as_mut()?;
        let prefix = doc.prefix();
        doc.output_mut().flush().ok()?;
        Some(prefix.encode())
    }

    fn output_file(&self) -> Option<(PathBuf, PathBuf)> {
        self.doc
            .as_ref()
            .map(|_| (self.path.clone(), self.first_path.clone()))
    }

    fn divert(&mut self, to: &std::path::Path) -> std::io::Result<()> {
        // A second name for the file: its first name stays until another
        // file replaces it.
        std::fs::hard_link(&self.path, to)?;
        self.path = to.to_path_buf();
        Ok(())
    }

    fn splice(
        &mut self,
        prefix: &[u8],
        from: &std::path::Path,
        saved: &[u8],
        cut: u64,
        to: &std::path::Path,
    ) -> std::io::Result<()> {
        use std::io::Read;
        let bad = || std::io::Error::other("bad splice data");
        let prefix = retex_pdf::Prefix::decode(prefix).ok_or_else(bad)?;
        let doc = self.doc.as_mut().ok_or_else(bad)?;
        let tail = saved
            .get(usize::try_from(cut).map_err(|_| bad())?..)
            .ok_or_else(bad)?;
        let mut head = vec![0; usize::try_from(prefix.len).map_err(|_| bad())?];
        File::open(from)?.read_exact(&mut head)?;
        let mut f = File::create(to)?;
        f.write_all(&head)?;
        f.write_all(tail)?;
        let len = prefix.len + tail.len() as u64;
        doc.splice(BufWriter::new(f), &prefix, cut, len);
        self.path = to.to_path_buf();
        Ok(())
    }

    fn suspend(&mut self) -> std::io::Result<()> {
        self.snapshot_len = None;
        if let Some(doc) = self.doc.as_mut() {
            doc.settle_deferred();
            doc.output_mut().flush()?;
            self.snapshot_len = Some(std::fs::metadata(&self.path)?.len());
        }
        Ok(())
    }

    fn resumable(&self) -> bool {
        match (&self.doc, self.snapshot_len) {
            (Some(_), Some(len)) => {
                std::fs::metadata(&self.first_path).is_ok_and(|m| m.len() >= len)
            }
            _ => true,
        }
    }

    fn resume(&mut self) -> std::io::Result<()> {
        if let (Some(doc), Some(len)) = (self.doc.as_mut(), self.snapshot_len) {
            // A file moved for `--watch` is back under its first name, with
            // the same content, by the time a pass resumes.
            self.path = self.first_path.clone();
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .open(&self.path)
                .map_err(|e| {
                    std::io::Error::new(e.kind(), format!("{}: {e}", self.path.display()))
                })?;
            f.set_len(len)?;
            f.seek(std::io::SeekFrom::End(0))?;
            *doc.output_mut().get_mut() = f;
        }
        Ok(())
    }
}

impl Backend for PdfBackend {
    fn begin_box_form(
        &mut self,
        engine: &Engine,
        index: u32,
        size: (i32, i32, i32),
        attr: &[u8],
        resources: &[u8],
    ) {
        self.open(engine);
        self.pending_images.push(Vec::new());
        if let Some(doc) = self.doc.as_mut() {
            doc.begin_box_form(index, size, attr, resources);
        }
    }

    fn end_box_form(&mut self, _engine: &Engine) {
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.end_box_form()
        {
            self.error = Some(e.to_string());
        }
    }

    fn close_page_resources(&mut self, engine: &Engine) {
        self.write_pending_images(engine);
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.close_page_resources()
        {
            self.error = Some(e.to_string());
        }
    }

    fn close_box_form_resources(&mut self, engine: &Engine) {
        self.write_pending_images(engine);
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.close_box_form_resources()
        {
            self.error = Some(e.to_string());
        }
    }

    fn box_form(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        let Some((res, name)) = engine.box_resource(index) else {
            return;
        };
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.box_form(index, name, res.size, x, y, width, height)
        {
            self.error = Some(e.to_string());
        }
    }

    fn write_image(&mut self, engine: &Engine, index: u32) {
        self.ensure_image(engine, index);
    }

    fn written_images(&mut self) -> Option<Vec<u32>> {
        Some(std::mem::take(&mut self.written_images))
    }

    fn image(&mut self, engine: &Engine, index: u32, x: i32, y: i32, width: i32, height: i32) {
        if self.doc.as_ref().is_some_and(|d| !d.has_image(index))
            && let Some(list) = self.pending_images.last_mut()
            && !list.contains(&index)
        {
            list.push(index);
        }
        let pdf = engine
            .image(index)
            .filter(|img| img.info.kind == retex_image::Kind::Pdf)
            .and_then(|img| Some((img.info.bbox?, img.info.rotate)));
        let name = engine.image_name(index);
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = match pdf {
                Some((bbox, rotate)) => {
                    let bp = |sp: i32| f64::from(sp) / 65_781.76;
                    let m = retex_pdf::import::form_matrix(bbox, rotate, bp(width), bp(height));
                    doc.form_image(index, name, x, y, m)
                }
                None => doc.image(index, name, x, y, width, height),
            }
        {
            self.error = Some(e.to_string());
        }
    }

    fn begin_page(&mut self, engine: &Engine, width: i32, height: i32) {
        self.open(engine);
        self.pending_images = vec![Vec::new()];
        let pre = engine
            .pdf
            .page_refs
            .get(&(engine.total_pages as i32 + 1))
            .map(|&n| ObjRef(n as u32));
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.begin_page_as(width, height, pre)
        {
            self.error = Some(e.to_string());
        }
    }

    fn abandon(&mut self, remove: bool) {
        if self.doc.take().is_none() {
            return;
        }
        // The buffered document is dropped; what reached the file goes.
        let _ = if remove {
            std::fs::remove_file(&self.path)
        } else {
            std::fs::write(&self.path, b"")
        };
    }

    fn begin_object(&mut self, engine: &Engine) {
        self.open(engine);
        if let Some(doc) = self.doc.as_mut() {
            doc.start_object_stream();
        }
    }

    fn current_page_object(&self) -> Option<i32> {
        Some(self.doc.as_ref()?.page_ref()?.0 as i32)
    }

    fn write_object(&mut self, engine: &Engine, obj: &PdfObject) {
        self.open(engine);
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if let Err(e) = doc.write_raw(
            ObjRef(obj.num.max(0) as u32),
            &raw_object(engine, obj, self.tidy),
        ) {
            self.error = Some(e.to_string());
        }
    }

    fn close_page_contents(&mut self, _engine: &Engine, items: &PageItems) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let mut r = Ok(());
        for part in [&items.attr.0, &items.attr.1] {
            if !part.is_empty() {
                r = r.and_then(|_| doc.add_page_attr(part));
            }
        }
        let mut res = items.resources.0.clone();
        if !items.resources.1.is_empty() {
            if !res.is_empty() {
                res.push(b' ');
            }
            res.extend_from_slice(&items.resources.1);
        }
        if !res.is_empty() {
            r = r.and_then(|_| doc.set_page_resources(&res));
        }
        let has = !items.annots.is_empty() || !items.links.is_empty();
        if let Err(e) = r.and_then(|_| doc.close_page_contents(has)) {
            self.error = Some(e.to_string());
        }
    }

    fn page_items(&mut self, engine: &Engine, items: &PageItems) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let obj = |n: i32| ObjRef(n.max(0) as u32);
        let mut r = Ok(());
        for (n, a) in &items.annots {
            r = r.and_then(|_| match a {
                Some((rect, data)) => doc.add_annot(obj(*n), *rect, data),
                None => doc.add_annot_ref(obj(*n)),
            });
        }
        for l in &items.links {
            let action = if l.user {
                LinkAction::User(&l.action)
            } else {
                LinkAction::Action(&l.action)
            };
            r = r.and_then(|_| doc.add_link(obj(l.objnum), l.rect, &l.attr, action));
        }
        for o in &items.objects {
            r = r.and_then(|_| doc.add_page_object(obj(o.num), raw_object(engine, o, self.tidy)));
        }
        for (n, named, pos, structure) in &items.dests {
            r = r.and_then(|_| match structure {
                Some(e) => doc.add_struct_dest(obj(*n), obj(*e), dest_view(*pos)),
                None => doc.add_dest(obj(*n), dest_view(*pos), *named),
            });
        }
        if let Err(e) = r {
            self.error = Some(e.to_string());
        }
    }

    fn take_log_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log_notes)
    }

    fn glyph(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32) {
        // The common case first, without cloning the font data.
        let (id, gid, bitmaps, image) = match self.fonts.get(&font) {
            Some((id, lf)) => {
                let gid = glyph_of(engine, font, lf, chr);
                (*id, gid, draws_bitmaps(lf), draws_image(lf, gid))
            }
            None => match self.pdf_font(engine, font) {
                Some((id, lf)) => {
                    let gid = glyph_of(engine, font, &lf, chr);
                    (id, gid, draws_bitmaps(&lf), draws_image(&lf, gid))
                }
                None => {
                    // A TFM font: draw it with its Type 1 font.
                    if chr < 256
                        && self.ensure_type1(engine, font)
                        && let Some(doc) = self.doc.as_mut()
                        && let Err(e) = doc.glyph8(font, chr as u8, x, y)
                    {
                        self.error = Some(e.to_string());
                    }
                    return;
                }
            },
        };
        let Some(gid) = gid else {
            return;
        };
        if bitmaps && let Some((_, lf)) = self.fonts.get(&font) {
            let lf = lf.clone();
            return self.bitmap_glyph(engine, font, &lf, chr, gid, x, y);
        }
        if self.colour_glyphs
            && let Some((_, lf)) = self.fonts.get(&font)
            && draws_colour_svg(lf, gid)
        {
            let lf = lf.clone();
            if let Some(form) = self.colour_form(&lf, gid) {
                return self.draw_colour_form(engine, font, chr, form, x, y);
            }
        }
        if let Some(layers) = self.color_layers_of(font, gid) {
            return self.color_glyph(font, chr, &layers, x, y);
        }
        // A glyph that several characters share is extracted as the
        // lowest of those the document shows with it (observed with
        // lualatex: U+6599 when both U+6599 and U+F9BE are shown, in
        // either order; U+F9BE when it is shown alone).
        if let Some(shared) = self.shared_glyphs.get(&id)
            && shared.contains(&gid)
        {
            self.lowest_shown
                .entry((id, gid))
                .and_modify(|c| *c = (*c).min(chr))
                .or_insert(chr);
        }
        self.patched_texts.shown(engine.font(font), chr, (id, gid));
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.glyph(font, gid, x, y)
        {
            self.error = Some(e.to_string());
        }
        if image && let Some((_, lf)) = self.fonts.get(&font) {
            let lf = lf.clone();
            self.bitmap_glyph(engine, font, &lf, chr, gid, x, y);
        }
    }

    fn glyph_expanded(&mut self, engine: &Engine, font: u32, chr: u32, x: i32, y: i32, ef: i32) {
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.set_glyph_expansion(ef)
        {
            self.error = Some(e.to_string());
        }
        self.glyph(engine, font, chr, x, y);
        if let Some(doc) = self.doc.as_mut() {
            let _ = doc.set_glyph_expansion(0);
        }
    }

    fn rule(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.rule(x, y, width, height)
        {
            self.error = Some(e.to_string());
        }
    }

    fn literal(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        let Some(m) = LiteralMode::from_index(i64::from(mode)) else {
            return;
        };
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.literal(m, x, y, data)
        {
            self.error = Some(e.to_string());
        }
    }

    fn print(&mut self, mode: u8, data: &[u8], x: i32, y: i32) {
        let Some(m) = LiteralMode::from_index(i64::from(mode)) else {
            return;
        };
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.print(m, x, y, data)
        {
            self.error = Some(e.to_string());
        }
    }

    fn page_order_index(&mut self, index: i64) {
        if let Some(doc) = self.doc.as_mut() {
            doc.set_page_order_index(index);
        }
    }

    fn end_page(&mut self, _engine: &Engine) {
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = doc.end_page()
        {
            self.error = Some(e.to_string());
        }
    }

    fn finish(&mut self, engine: &mut Engine) -> Option<Finished> {
        let mut doc = self.doc.take()?;
        for p in std::mem::take(&mut self.font_problems) {
            let d = p.diagnostic();
            engine.luatex_warning("pdf backend", &d.message);
            // A font whose glyphs are not in the PDF fails the build, as
            // an error message would (pdfTeX stops at such a font).
            if d.severity == retex_engine::diag::Severity::Error
                && engine.err.history < retex_engine::error::History::ErrorMessageIssued
            {
                engine.err.history = retex_engine::error::History::ErrorMessageIssued;
            }
            if let Some(list) = engine.diagnostics.as_mut() {
                list.push(d);
            }
        }
        for e in std::mem::take(&mut self.image_errors) {
            engine.luatex_warning("pdf backend", &e);
            if let Some(list) = engine.diagnostics.as_mut() {
                let severity = retex_engine::diag::Severity::Error;
                list.push(retex_engine::diag::Diagnostic::new(severity, e));
            }
        }
        // The font map and the font files the PDF embeds are files the job
        // depends on, as luatex's -recorder lists them (observed).
        let map_files = engine
            .pdf
            .font_map
            .borrow()
            .as_ref()
            .map(|m| m.files.clone())
            .unwrap_or_default();
        let used = map_files.into_iter().chain(
            self.type1_encs
                .iter()
                .chain(&self.type1_files)
                .chain(&self.pk_files)
                .map(PathBuf::from),
        );
        for p in used {
            if !engine.files.watched.contains(&p) {
                engine.files.watched.push(p);
            }
        }
        set_extras(&mut doc, engine);
        let fonts = self.by_pdf_font.clone();
        if self.font_list {
            let entry = crate::fontlist::catalog_entry(fonts.values());
            doc.extras_mut().catalog.1.extend(entry);
        }
        // Observed order: the notes of the fonts as they are written (an
        // encoding file with the first font using it, PK files, OpenType
        // and TrueType fonts, warnings), then Type 1 font files by name.
        let embedded: std::cell::RefCell<Vec<FinishNote>> = Default::default();
        let mut type1 = self.type1_files.clone();
        type1.sort_by(|a, b| {
            let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
            name(a).cmp(&name(b))
        });
        // mode=harf glyphs: the text of their first use, as luaotfload
        // (see `retex_lua::otfactual`), unless that is a character the
        // font maps to the glyph (Noto Naskh's alef keeps its U+FE8D);
        // glyphs without a character of their own and never used alone
        // get U+FFFD (observed).
        for (&id, lf) in &fonts {
            if lf.request.mode != retex_font::Mode::Harf {
                continue;
            }
            let table = engine
                .pdf
                .harf_tounicode
                .get(&(lf.tex.path.clone(), lf.index()));
            for (code, m) in lf.tex.chars() {
                let text = match table.and_then(|t| t.get(&m.glyph)).map(Vec::as_slice) {
                    Some(&[c]) if lf.tex.glyph(c) == Some(m.glyph) => continue,
                    Some(t) => t.iter().filter_map(|&c| char::from_u32(c)).collect(),
                    None if code >= retex_font::harf::HARF_PRIVATE_BASE => "\u{FFFD}".to_owned(),
                    None => continue,
                };
                doc.set_glyph_unicode(id, m.glyph, text);
            }
        }
        for (&(id, gid), &code) in &self.lowest_shown {
            if let Some(lf) = fonts.get(&id) {
                let text = lf
                    .tex
                    .tounicode(code)
                    .into_iter()
                    .filter_map(char::from_u32)
                    .collect();
                doc.set_glyph_unicode(id, gid, text);
            }
        }
        self.patched_texts.write(&mut doc);
        let stats = doc.objstm_stats();
        let file_note = |p: &Path| FinishNote::File(format!("<{}>", p.to_string_lossy()));
        let programs = |id, spec: &retex_pdf::FontSpec, used: &BTreeSet<u16>| {
            let lf = fonts.get(&id).ok_or("unknown font")?;
            embedded.borrow_mut().push(file_note(&lf.tex.path));
            if spec.kind == FontKind::TrueType {
                let data = lf.data().map_err(|e| e.to_string())?;
                let sub = retex_font::glyf_subset::subset_glyf(&data, lf.data_index(), used)
                    .map_err(|e| e.to_string())?;
                return Ok(FontProgram {
                    tag: None,
                    data: sub.data,
                });
            }
            // Observed: luatex lists the file of a CFF font of a
            // collection twice, unless HarfBuzz shapes it (and that of a
            // TrueType one once).
            if lf.request.mode != retex_font::Mode::Harf
                && crate::fontlist::is_collection(&lf.tex.path)
            {
                embedded.borrow_mut().push(file_note(&lf.tex.path));
            }
            let cff = lf.file.cff.as_ref().ok_or("font has no CFF outlines")?;
            let glyphs: Vec<u16> = used.iter().copied().collect();
            let sub = retex_font::cff::subset::subset_cid(cff, &spec.ps_name, &glyphs)
                .map_err(|e| e.to_string())?;
            let tag = sub.font_name.split('+').next().map(str::to_owned);
            Ok(FontProgram {
                tag,
                data: sub.data,
            })
        };
        let encs = &self.type1_encs;
        let pdftex = engine.pdftex;
        let note = |n: retex_pdf::FontNote| {
            let n = match n {
                // pdfTeX noted it when it read it.
                retex_pdf::FontNote::Encoding(_) if pdftex => return,
                retex_pdf::FontNote::Encoding(e) => {
                    // The path found for the encoding file.
                    let file = |p: &&String| p.rsplit('/').next() == Some(e);
                    let path = encs.iter().find(file).map_or(e, String::as_str);
                    FinishNote::File(format!("{{{path}}}"))
                }
                retex_pdf::FontNote::Bitmap(p) => FinishNote::File(format!("<<{p}>>")),
                retex_pdf::FontNote::Warning(w) => FinishNote::MapWarning(w.to_owned()),
            };
            embedded.borrow_mut().push(n);
        };
        let result = doc.finish_noting(programs, note);
        match result {
            Ok(mut w) => {
                use std::io::Write;
                let _ = w.flush();
            }
            Err(e) => {
                // A PDF that could not be finished is no output: the
                // truncated file goes, and the job fails.
                let msg = format!("PDF output failed: {e}");
                engine.printer.print_nl("! error:  (pdf backend): ");
                engine.printer.print_str(&msg);
                engine
                    .printer
                    .print_nl("!  ==> Fatal error occurred, no output PDF file produced!");
                engine.printer.print_ln();
                engine.printer.update_terminal();
                if let Some(list) = engine.diagnostics.as_mut() {
                    let severity = retex_engine::diag::Severity::Error;
                    list.push(retex_engine::diag::Diagnostic::new(severity, msg));
                }
                engine.pdf.fatal = true;
                engine.err.history = retex_engine::error::History::FatalErrorStop;
                let _ = std::fs::remove_file(&self.path);
                return None;
            }
        }
        let mut embedded = embedded.into_inner();
        embedded.extend(type1.iter().map(|f| FinishNote::File(format!("<{f}>"))));
        let size = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        Some(Finished {
            objstm: stats.get(),
            file: self.display_name.clone(),
            size,
            embedded,
        })
    }
}

/// The writer's view of an engine object. In the default mode (`retex`),
/// the XMP packet that LaTeX writes with `\DocumentMetadata` names retex as
/// the Info dictionary does.
fn raw_object(engine: &Engine, obj: &PdfObject, retex: bool) -> RawObject {
    if obj.stream {
        let xmp = obj.attr.windows(9).any(|w| w == b"/Metadata");
        RawObject::Stream {
            attr: obj.attr.clone(),
            data: if retex && xmp {
                retex_pdf::tidy::xmp_producer(&obj.data, &identity(engine, true).0)
            } else {
                obj.data.clone()
            },
            // `uncompressed` also leaves a stream's data as it is
            // (observed: the XMP packet of `\DocumentMetadata`).
            compress: !obj.uncompressed && engine.eqtb.int(bk::COMPRESS_LEVEL) > 0,
        }
    } else {
        RawObject::Plain {
            body: obj.data.clone(),
            objstm: !obj.uncompressed,
        }
    }
}

/// The writer's view of a destination.
fn dest_view(p: DestPos) -> DestView {
    match p {
        DestPos::Xyz { x, y, zoom } => DestView::Xyz { x, y, zoom },
        DestPos::Fit => DestView::Fit,
        DestPos::FitB => DestView::FitB,
        DestPos::FitH(y) => DestView::FitH(y),
        DestPos::FitBH(y) => DestView::FitBH(y),
        DestPos::FitV(x) => DestView::FitV(x),
        DestPos::FitBV(x) => DestView::FitBV(x),
        DestPos::FitR(r) => DestView::FitR(r),
    }
}

/// LuaTeX's `\pdfvariable suppressoptionalinfo` with, in the pdfTeX
/// identity, `\pdfsuppressptexinfo` (whose bits 1 to 8 are the same) and
/// `\pdfinfoomitdate` (the dates' bits).
fn suppress_mask(engine: &Engine) -> u32 {
    use retex_engine::backend::pdftex_par as pp;
    let int = |i: u32| engine.eqtb.int(i);
    let mut s = int(bk::SUPPRESS_OPTIONAL_INFO).max(0) as u32;
    if engine.pdftex {
        s |= (int(pp::SUPPRESS_PTEX_INFO) & 15) as u32;
        if int(pp::INFO_OMIT_DATE) != 0 {
            s |= 32 | 64;
        }
        // `\pdftrailerid{}` leaves the `/ID` out.
        if engine.pdftex_state.trailer_id.as_deref() == Some(b"") {
            s |= 512;
        }
    }
    s
}

/// Hands the document-level texts and structures to the writer.
fn set_extras(doc: &mut Document<BufWriter<File>>, engine: &Engine) {
    let pdf = &engine.pdf;
    let r = |n: i32| ObjRef(n.max(0) as u32);
    let lua = |t: &Option<Vec<u8>>| t.clone().unwrap_or_default();
    let mut info = pdf.info.clone();
    if let Some(l) = &pdf.lua.info {
        if !info.is_empty() && !l.is_empty() {
            info.push(b' ');
        }
        info.extend_from_slice(l);
    }
    if doc.options().tidy {
        info = retex_pdf::tidy::info_entries(&info);
        info = retex_pdf::tidy::info_producer(&info, &doc.info_mut().producer);
    }
    doc.info_mut().extra = info;
    doc.info_mut().suppress = suppress_mask(engine);
    if let Some(seed) = engine.pdftex_state.trailer_id.as_deref()
        && !seed.is_empty()
    {
        // Observed: both parts are the MD5 of the texts.
        let d = retex_pdf::md5::md5(seed);
        doc.info_mut().trailer_id = Some((d, d));
    }
    let e = doc.extras_mut();
    let int = |i: u32| engine.eqtb.int(i);
    e.omit_charset = int(bk::OMIT_CHARSET) != 0;
    e.omit_info = int(bk::OMIT_INFO_DICT) != 0;
    e.to_unicode = (int(154) > 0).then(|| {
        let mut t = std::collections::HashMap::new();
        for (name, value) in &pdf.glyph_to_unicode {
            // `tfm:<font>/<glyph>` entries are pdfTeX's; LuaTeX ignores
            // them (observed: cmsy10's `diamond` stays U+2666).
            if !engine.pdftex && name.starts_with(b"tfm:") {
                continue;
            }
            if let Some(v) = retex_pdf::type1::parse_unicode_value(&String::from_utf8_lossy(value))
            {
                t.insert(String::from_utf8_lossy(name).into_owned(), v);
            }
        }
        t
    });
    e.missing_dests = pdf.doc.missing_dests.iter().map(|&n| r(n)).collect();
    e.missing_threads = pdf
        .doc
        .missing_threads
        .iter()
        .map(|(n, t)| (r(*n), t.clone()))
        .collect();
    e.dest_names = pdf
        .doc
        .dest_names
        .iter()
        .map(|(k, n)| (k.clone(), r(*n)))
        .collect();
    e.outlines = pdf
        .outlines
        .iter()
        .map(|o| OutlineItem {
            obj: r(o.objnum),
            title: r(o.title),
            action: r(o.action),
            attr: o.attr.clone(),
            count: o.count,
        })
        .collect();
    e.pages_attr = (pdf.doc.pages_attr.clone(), lua(&pdf.lua.pages_attributes));
    e.names = (pdf.names.clone(), lua(&pdf.lua.names));
    e.catalog = (pdf.catalog.clone(), lua(&pdf.lua.catalog));
    e.open_action = pdf.open_action.map(r);
    e.trailer = pdf.trailer.clone();
    let mut id = pdf.doc.trailer_id.clone();
    if id.is_empty() {
        id = lua(&pdf.lua.trailer_id);
    }
    e.trailer_id = id;
}

/// Whether the PDF banner names LuaHBTeX: `lualatex` runs LuaHBTeX, while
/// `luatex` (also with `--fmt=lualatex`, as l3build calls it) and ini runs
/// are LuaTeX.
/// The `/Producer` and `/PTEX.FullBanner` of the Info dictionary.
///
/// In the default mode (`retex`) they name retex, the banner as on the
/// log's first line. In the compatibility mode they are those of the
/// engine retex stands in for, in its version ([`Engine::luatex_version`]);
/// observed with TeX Live 2025 (Debian's build, the reference) and TeX
/// Live 2026 (#109).
fn identity(engine: &Engine, retex: bool) -> (String, String) {
    let version = env!("CARGO_PKG_VERSION");
    if retex {
        return (
            format!("retex-{version}"),
            format!(
                "This is retex, Version {version} ({} compatible)",
                engine.compatible_with()
            ),
        );
    }
    if engine.pdftex {
        return (
            format!("pdfTeX-1.40.{}", engine.pdftex_revision()),
            engine.pdftex_banner(),
        );
    }
    (
        format!("LuaTeX-{}", engine.luatex_version_text()),
        engine.luatex_banner(),
    )
}

/// An image that has to be decoded (a PNG with transparency or
/// interlacing, GIF, WebP, TIFF), decoded by `decode` and compressed for
/// `w` (as a JPEG if `jpeg`, see [`CompressedRaster::jpeg`]): from the
/// image cache (`<cache>/images`, keyed by the file content, the
/// compression level and the JPEG quality), or made and stored there.
/// Decoding and compressing are the costly part of embedding.
///
/// [`CompressedRaster::jpeg`]: retex_pdf::image::CompressedRaster::jpeg
fn compressed_raster<W: std::io::Write>(
    w: &retex_pdf::writer::PdfWriter<W>,
    data: &[u8],
    decode: impl FnOnce(&[u8]) -> Result<retex_image::png::Raster, retex_image::Error>,
    jpeg: bool,
) -> Result<retex_pdf::image::CompressedRaster, String> {
    use retex_pdf::image::{CompressedRaster, JPEG_QUALITY};
    let quality = if jpeg {
        format!("-q{JPEG_QUALITY}")
    } else {
        String::new()
    };
    cached_raster(w, data, &quality, || {
        let raster = decode(data).map_err(|e| e.to_string())?;
        let jpeg = if jpeg {
            CompressedRaster::jpeg(&raster, w).map_err(|e| e.to_string())?
        } else {
            None
        };
        match jpeg {
            Some(c) => Ok(c),
            None => CompressedRaster::new(&raster, w)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "streams are not compressed".to_owned()),
        }
    })
}

/// The image cache of [`compressed_raster`]: the image made by `make`
/// for file `data`, `suffix` telling apart the forms of one file.
fn cached_raster<W: std::io::Write>(
    w: &retex_pdf::writer::PdfWriter<W>,
    data: &[u8],
    suffix: &str,
    make: impl FnOnce() -> Result<retex_pdf::image::CompressedRaster, String>,
) -> Result<retex_pdf::image::CompressedRaster, String> {
    use retex_pdf::image::CompressedRaster;
    let dir = crate::cache_dir().join("images");
    let key = format!(
        "{:016x}-{:x}-{}{suffix}.img",
        retex_engine::files::content_hash(data),
        data.len(),
        w.compress_level()
    );
    let path = dir.join(&key);
    if let Ok(b) = std::fs::read(&path)
        && let Some(c) = CompressedRaster::from_bytes(&b)
    {
        return Ok(c);
    }
    let c = make()?;
    // Written under a temporary name and renamed, so that concurrent runs
    // never read a partial file.
    let tmp = dir.join(format!("{key}.{}", retex_kpath::process_id()));
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&tmp, c.to_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
    Ok(c)
}

/// Writes PNG file `data` as image XObject `n`.
fn write_png(
    doc: &mut Document<BufWriter<File>>,
    n: u32,
    data: &[u8],
    attr: &[u8],
) -> Result<ObjRef, String> {
    let r = if doc.writer().compress_level() > 0
        && retex_image::png::needs_decoding(data).unwrap_or(false)
    {
        let big = retex_image::png::probe(data).is_ok_and(|i| {
            u64::from(i.width_px) * u64::from(i.height_px) > retex_image::MAX_PIXELS
        });
        let c = if big {
            // Decoded and compressed row by row (as lualatex, it embeds
            // images of any size).
            let w = doc.writer();
            cached_raster(w, data, "-rows", || {
                let d = retex_image::png::decode_deflated(data, w.compress_level())
                    .map_err(|e| e.to_string())?;
                Ok(retex_pdf::image::CompressedRaster {
                    width: d.width,
                    height: d.height,
                    components: d.components,
                    bits: d.bits,
                    data: d.data,
                    dct: false,
                    alpha: d.alpha,
                })
            })?
        } else {
            compressed_raster(doc.writer(), data, retex_image::png::decode, false)?
        };
        doc.write_image(n, ImageData::CompressedRaster(&c), attr)
    } else {
        match retex_image::png::embed(data).map_err(|e| e.to_string())? {
            retex_image::png::Embed::Copy(c) => doc.write_image(n, ImageData::PngCopy(&c), attr),
            retex_image::png::Embed::Raster(r) => doc.write_image(n, ImageData::Raster(&r), attr),
        }
    };
    r.map_err(|e| e.to_string())
}

/// The glyph of character `chr` of OpenType font `font`: the font file's,
/// or the `index` that `font.addcharacters` gave it.
fn glyph_of(engine: &Engine, font: u32, lf: &LoadedFont, chr: u32) -> Option<u16> {
    let fi = engine.font(font);
    if fi.amended
        && let Some(m) = fi.chars.get(&chr)
        && m.index < u32::from(lf.file.num_glyphs)
    {
        return Some(m.index as u16);
    }
    lf.tex.glyph(chr)
}

/// Whether `lf` draws its glyphs as colour bitmaps: a font without
/// outlines but with `CBDT` images, in mode=harf (observed: luaotfload
/// draws each glyph as a PNG image, with the glyph's width, height and
/// depth; in node mode LuaTeX fails to embed the font).
fn draws_bitmaps(lf: &LoadedFont) -> bool {
    lf.file.bitmap_bboxes.is_some() && lf.request.mode == retex_font::Mode::Harf
}

/// Whether glyph `gid` of `lf` is drawn as its outline and then as its
/// `sbix` image: a font with outlines and `sbix` images, in mode=harf
/// (observed: luaotfload draws the glyph as text, then the image with the
/// glyph's width, height and depth).
fn draws_image(lf: &LoadedFont, gid: Option<u16>) -> bool {
    lf.request.mode == retex_font::Mode::Harf
        && gid.is_some_and(|g| {
            lf.file
                .image_bboxes
                .as_ref()
                .is_some_and(|b| b.get(usize::from(g)).is_some_and(Option::is_some))
        })
}

/// Whether glyph `gid` of `lf` is drawn from an SVG document when colour
/// glyphs are drawn ([`PdfBackend::colour_glyphs`]), in mode=harf (the
/// mode in which LuaTeX draws colour layers and bitmaps): a glyph with a
/// `COLR` version 1 paint graph, or a glyph of a font with SVG glyphs
/// that has no `COLR` version 0 layers (LuaTeX draws those, as in
/// MezenetsUnicode, whose glyphs are in both tables).
fn draws_colour_svg(lf: &LoadedFont, gid: u16) -> bool {
    let f = &lf.file;
    lf.request.mode == retex_font::Mode::Harf
        && (f.paint_graphs.as_ref().is_some_and(|g| g.has_graph(gid))
            || (f
                .directory
                .tables
                .iter()
                .any(|t| t.tag == retex_font::sfnt::Tag::new("SVG "))
                && f.color_layers
                    .as_ref()
                    .is_none_or(|c| c.layers(gid).is_none())))
}

/// What colour glyphs are drawn from, besides the parsed font: its SVG
/// glyphs, and its TrueType outlines for `COLR` paint graphs.
struct ColourSource {
    svg: Option<retex_font::otsvg::SvgGlyphs>,
    truetype: Option<retex_svg::outline::TrueType>,
}

impl ColourSource {
    fn read(lf: &LoadedFont) -> ColourSource {
        let Ok(data) = lf.data().map(|d| d.as_ref().clone()) else {
            return ColourSource {
                svg: None,
                truetype: None,
            };
        };
        let svg = retex_font::otsvg::SvgGlyphs::load(&data, lf.data_index())
            .ok()
            .flatten();
        let truetype = if lf.file.cff.is_none() && lf.file.paint_graphs.is_some() {
            retex_svg::outline::TrueType::parse_font(data, lf.data_index())
        } else {
            None
        };
        ColourSource { svg, truetype }
    }

    /// The outline of glyph `gid` of `lf` as SVG path data, in font units
    /// (y upwards); `None` if it has none.
    fn outline(&self, lf: &LoadedFont, gid: u16) -> Option<String> {
        let d = match &lf.file.cff {
            Some(cff) => {
                let mut p = retex_svg::outline::PathData::default();
                cff.outline(gid, &mut p).ok()?;
                p.finish()
            }
            None => self.truetype.as_ref()?.outline(gid),
        };
        (!d.is_empty()).then_some(d)
    }
}

/// The opening of a marked-content span giving character `chr` as the
/// text of what follows: `/Span<</ActualText<FEFF…>>>BDC`.
fn actual_text(chr: u32) -> String {
    let mut open = String::from("/Span<</ActualText<FEFF");
    for u in char::from_u32(chr)
        .unwrap_or('\u{FFFD}')
        .encode_utf16(&mut [0; 2])
    {
        open.push_str(&format!("{u:04X}"));
    }
    open.push_str(">>>BDC");
    open
}

/// A colour component `v`/255 as Lua writes a float (`%.14g`, with `.0`
/// for a whole number): `0.30196078431373`, `1.0`.
fn lua_number(v: u8) -> String {
    let x = f64::from(v) / 255.0;
    if v == 0 || v == 255 {
        return format!("{x:.1}");
    }
    let digits = (13 - x.log10().floor() as i32).max(0) as usize;
    let s = format!("{x:.digits$}");
    let s = s.trim_end_matches('0');
    if s.ends_with('.') {
        format!("{s}0")
    } else {
        s.to_owned()
    }
}

/// The `CBDT` or `sbix` table of a font and where its glyph images are.
type Bitmaps = Arc<(Vec<u8>, retex_font::sbix::GlyphImages)>;

#[cfg(test)]
mod tests {

    #[test]
    fn ec_fonts_drawn_with_latin_modern() {
        // Latin Modern's T1 and TS1 fonts, as the font map lists them.
        let lm = [
            "ec-lmr10",
            "ec-lmr12",
            "ec-lmr17",
            "ec-lmr5",
            "ec-lmr7",
            "ec-lmbx12",
            "ec-lmri10",
            "ec-lmro10",
            "ec-lmcsc10",
            "ec-lmtt10",
            "ts1-lmr10",
        ];
        let exists = |n: &str| lm.contains(&n);
        let sub = |t: &str| ec_substitute(t, exists);
        assert_eq!(sub("ecrm1000").as_deref(), Some("ec-lmr10"));
        // The nearest design size Latin Modern has.
        assert_eq!(sub("ecrm1095").as_deref(), Some("ec-lmr10"));
        assert_eq!(sub("ecrm1440").as_deref(), Some("ec-lmr12"));
        assert_eq!(sub("ecrm2074").as_deref(), Some("ec-lmr17"));
        assert_eq!(sub("ecrm0600").as_deref(), Some("ec-lmr5"));
        assert_eq!(sub("ecbx1200").as_deref(), Some("ec-lmbx12"));
        assert_eq!(sub("ecti1000").as_deref(), Some("ec-lmri10"));
        assert_eq!(sub("ecsl1000").as_deref(), Some("ec-lmro10"));
        assert_eq!(sub("eccc1000").as_deref(), Some("ec-lmcsc10"));
        assert_eq!(sub("ectt1000").as_deref(), Some("ec-lmtt10"));
        assert_eq!(sub("tcrm1000").as_deref(), Some("ts1-lmr10"));
        // A family Latin Modern lacks, and fonts that are not EC.
        assert_eq!(sub("ecxc1000"), None);
        assert_eq!(sub("cmr10"), None);
        assert_eq!(sub("ecrm10"), None);
    }
    use super::*;

    #[test]
    fn colours_as_lua_writes_them() {
        // From LuaTeX's PDF of Twemoji Mozilla's U+1F600.
        assert_eq!(lua_number(255), "1.0");
        assert_eq!(lua_number(0), "0.0");
        assert_eq!(lua_number(204), "0.8");
        assert_eq!(lua_number(77), "0.30196078431373");
        assert_eq!(lua_number(102), "0.4");
        assert_eq!(lua_number(69), "0.27058823529412");
    }

    #[test]
    fn stem_v_is_a_third_of_the_full_stop() {
        let Ok(k) = retex_kpath::Kpathsea::new(retex_kpath::Options::lualatex()) else {
            return;
        };
        let mut loader = retex_font::FontLoader::new(retex_kpath::shared(k));
        // Values written by LuaTeX 1.22.
        for (font, stem_v) in [("lmroman10-regular", 93), ("lmroman10-italic", 102)] {
            let Ok(lf) = loader.load(&format!("[{font}]:"), 655360) else {
                return;
            };
            assert_eq!(font_spec(&lf).descriptor.stem_v, stem_v, "{font}");
        }
        // The script size of Latin Modern Math uses period.st (339 wide).
        if let Ok(lf) = loader.load(
            "[latinmodern-math.otf]:mode=base;script=math;+ssty=0",
            655360,
        ) {
            assert_eq!(font_spec(&lf).descriptor.stem_v, 113);
        }
    }
}
