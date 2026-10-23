//! OpenDocument output: the pages of a PDF file as an ODP presentation.
//!
//! Each page becomes a slide (`draw:page`) of the page's size. The PDF
//! content streams are interpreted by `retex-svg`:
//!
//! * the text becomes text boxes (`draw:frame` with `draw:text-box`), one
//!   per line, in the document's fonts (embedded in the package when their
//!   files are found), so that it can be edited;
//! * everything else (rules, backgrounds, pictures, mathematics drawn by
//!   glyphs that are not text) is drawn by one SVG picture per slide,
//!   under the text.

mod zip;

use std::collections::HashMap;
use std::fmt::Write as _;

use retex_font::font::OpenTypeFont;
use retex_image::pdf::PdfFile;
use retex_svg::{Hooks, Mark, TextRun};

/// How to convert.
pub struct Options<'a> {
    /// The data of a font file, by the font's PostScript name.
    pub find_font: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

/// The converted document.
pub struct Converted {
    /// The ODP package.
    pub odp: Vec<u8>,
    /// What could not be converted, one note each.
    pub warnings: Vec<String>,
}

/// A run of text on a page.
#[derive(Clone, Debug)]
struct Run {
    text: String,
    x0: f64,
    x1: f64,
    /// The baseline.
    y: f64,
    size: f64,
    font: String,
    color: [f64; 3],
}

#[derive(Default)]
struct Collector {
    pages: Vec<Vec<Run>>,
}

impl Hooks for Collector {
    fn start_page(&mut self, _number: usize) {
        self.pages.push(Vec::new());
    }

    fn begin(&mut self, _id: usize, _mark: &Mark) -> bool {
        false
    }

    fn text(&mut self, run: &TextRun) -> bool {
        // Upright, opaque text only: the rest stays in the picture.
        let upright = (run.start.1 - run.end.1).abs() < 0.01 && run.end.0 > run.start.0;
        if !run.visible || !upright || run.alpha < 1.0 || run.text.trim().is_empty() {
            return false;
        }
        let Some(page) = self.pages.last_mut() else {
            return false;
        };
        page.push(Run {
            text: run.text.clone(),
            x0: run.start.0,
            x1: run.end.0,
            y: run.start.1,
            size: run.size,
            font: run.font.to_owned(),
            color: run.color,
        });
        true
    }
}

/// A font as the document's styles use it.
struct FontFace {
    /// The name of its `style:font-face` declaration.
    decl: String,
    family: String,
    bold: bool,
    italic: bool,
    /// The ascent and descent of a line, in ems.
    ascent: f64,
    descent: f64,
    /// The font file to embed, and its name in the package.
    file: Option<(String, Vec<u8>)>,
}

impl FontFace {
    fn new(ps_name: &str, data: Option<Vec<u8>>) -> FontFace {
        let lower = ps_name.to_ascii_lowercase();
        let style_of = |s: &str| {
            let s = s.to_ascii_lowercase();
            (
                s.contains("bold") || s.contains("black") || s.contains("heavy"),
                s.contains("italic") || s.contains("oblique"),
            )
        };
        if let Some(data) = data
            && let Ok(f) = OpenTypeFont::parse(&data, 0)
        {
            let family = f.name(1).unwrap_or(ps_name).to_owned();
            let (bold, italic) = style_of(f.name(2).unwrap_or(&lower));
            let upem = f64::from(f.units_per_em().max(1));
            let (asc, desc) = (f64::from(f.hhea.ascender), f64::from(f.hhea.descender));
            let ext = if data.starts_with(b"OTTO") {
                "otf"
            } else {
                "ttf"
            };
            return FontFace {
                decl: family.clone(),
                family,
                bold,
                italic,
                ascent: asc / upem,
                descent: -desc / upem,
                file: Some((format!("Fonts/{ps_name}.{ext}"), data)),
            };
        }
        let family = ps_name.split('-').next().unwrap_or(ps_name).to_owned();
        let (bold, italic) = style_of(&lower);
        FontFace {
            decl: family.clone(),
            family,
            bold,
            italic,
            ascent: 0.8,
            descent: 0.2,
            file: None,
        }
    }
}

/// A line of text: runs on one baseline.
struct Line {
    runs: Vec<Run>,
}

impl Line {
    fn x0(&self) -> f64 {
        self.runs[0].x0
    }

    fn x1(&self) -> f64 {
        self.runs.last().map_or(0.0, |r| r.x1)
    }

    /// The baseline: that of the run with the most characters.
    fn y(&self) -> f64 {
        self.runs
            .iter()
            .max_by_key(|r| r.text.trim().chars().count())
            .map_or(0.0, |r| r.y)
    }
}

/// The runs of a page in lines (in the order shown).
fn lines(runs: &[Run]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for r in runs {
        if let Some(l) = out.last_mut() {
            let last = l.runs.last().expect("lines are not empty");
            let em = last.size.max(r.size);
            if (r.y - last.y).abs() < 0.3 * em
                && r.x0 > last.x1 - 0.3 * em
                && r.x0 < last.x1 + 2.0 * em
            {
                let mut r = r.clone();
                if r.x0 - last.x1 > 0.15 * em
                    && !last.text.ends_with(' ')
                    && !r.text.starts_with(' ')
                {
                    r.text.insert(0, ' ');
                }
                l.runs.push(r);
                continue;
            }
        }
        out.push(Line {
            runs: vec![r.clone()],
        });
    }
    out
}

/// A length in points.
fn pt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}pt", if s == "-0" { "0" } else { s })
}

fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// Text as paragraph content: runs of spaces as `text:s`.
fn text_content(s: &str) -> String {
    let mut out = String::new();
    let mut spaces = 0;
    let flush = |out: &mut String, spaces: &mut usize, at_start: bool| {
        match *spaces {
            0 => {}
            1 if !at_start => out.push(' '),
            k => {
                let _ = write!(out, "<text:s text:c=\"{k}\"/>");
            }
        }
        *spaces = 0;
    };
    for c in s.chars() {
        if c == ' ' {
            spaces += 1;
        } else {
            let at_start = out.is_empty();
            flush(&mut out, &mut spaces, at_start);
            out.push_str(&escape(&c.to_string()));
        }
    }
    let at_start = out.is_empty();
    flush(&mut out, &mut spaces, at_start);
    out
}

/// The text styles of a document.
#[derive(Default)]
struct TextStyles {
    keys: HashMap<String, String>,
    xml: String,
}

impl TextStyles {
    /// The style of text in `face` at `size`, raised by `raise` points.
    fn get(&mut self, face: &FontFace, size: f64, color: [f64; 3], raise: f64) -> String {
        let mut props = format!(
            "style:font-name=\"{}\" fo:font-size=\"{}\" fo:color=\"{}\" fo:font-weight=\"{}\" fo:font-style=\"{}\"",
            escape(&face.decl),
            pt(size),
            hex(color),
            if face.bold { "bold" } else { "normal" },
            if face.italic { "italic" } else { "normal" },
        );
        let percent = (raise / size.max(1e-6) * 100.0).round();
        if percent != 0.0 {
            let _ = write!(props, " style:text-position=\"{percent}% 100%\"");
        }
        if let Some(n) = self.keys.get(&props) {
            return n.clone();
        }
        let name = format!("T{}", self.keys.len() + 1);
        let _ = writeln!(
            self.xml,
            "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties {props}/></style:style>"
        );
        self.keys.insert(props, name.clone());
        name
    }
}

/// Whether an SVG page draws anything.
fn draws(svg: &str) -> bool {
    let body = svg.split("</defs>").nth(1).unwrap_or(svg);
    ["<path", "<use", "<rect", "<image", "<text"]
        .iter()
        .any(|t| body.contains(t))
}

/// Converts every page of `pdf`.
pub fn convert(pdf: &PdfFile, opts: &Options) -> Converted {
    let mut c = Collector::default();
    let (pages, warnings) = retex_svg::convert_pages(pdf, &mut c);
    let mut files: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    let mut faces: HashMap<String, FontFace> = HashMap::new();
    let mut styles = TextStyles::default();
    let mut body = String::new();
    for (k, page) in pages.iter().enumerate() {
        let num = k + 1;
        let _ = writeln!(
            body,
            "<draw:page draw:name=\"page{num}\" draw:style-name=\"dp1\" draw:master-page-name=\"Default\">"
        );
        if draws(&page.svg) {
            let name = format!("Pictures/page{num}.svg");
            let _ = writeln!(
                body,
                "<draw:frame draw:style-name=\"grPic\" draw:layer=\"layout\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"image/svg+xml\"/></draw:frame>",
                pt(page.width),
                pt(page.height)
            );
            files.push((name, "image/svg+xml", page.svg.clone().into_bytes()));
        }
        let runs = c.pages.get(k).map(Vec::as_slice).unwrap_or_default();
        for line in lines(runs) {
            let mut spans = String::new();
            let (mut ascent, mut descent) = (0.0f64, 0.0f64);
            let y = line.y();
            for r in &line.runs {
                let face = faces
                    .entry(r.font.clone())
                    .or_insert_with(|| FontFace::new(&r.font, (opts.find_font)(&r.font)));
                ascent = ascent.max(face.ascent * r.size);
                descent = descent.max(face.descent * r.size);
                let style = styles.get(face, r.size, r.color, y - r.y);
                let _ = write!(
                    spans,
                    "<text:span text:style-name=\"{style}\">{}</text:span>",
                    text_content(&r.text)
                );
            }
            let width = (line.x1() - line.x0()) * 1.02 + 1.0;
            let _ = writeln!(
                body,
                "<draw:frame draw:style-name=\"grText\" draw:layer=\"layout\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box><text:p text:style-name=\"P1\">{spans}</text:p></draw:text-box></draw:frame>",
                pt(line.x0()),
                pt(y - ascent),
                pt(width),
                pt(ascent + descent)
            );
        }
        body.push_str("</draw:page>\n");
    }
    let mut decls = String::new();
    let mut names: Vec<&String> = faces.keys().collect();
    names.sort();
    let mut declared: Vec<&str> = Vec::new();
    for ps in names {
        let f = &faces[ps];
        if declared.contains(&f.decl.as_str()) && f.file.is_none() {
            continue;
        }
        let src = match &f.file {
            Some((path, _)) => format!(
                "<svg:font-face-src><svg:font-face-uri xlink:href=\"{}\" xlink:type=\"simple\"><svg:font-face-format svg:string=\"{}\"/></svg:font-face-uri></svg:font-face-src>",
                escape(path),
                if path.ends_with(".otf") {
                    "opentype"
                } else {
                    "truetype"
                }
            ),
            None => String::new(),
        };
        let _ = writeln!(
            decls,
            "<style:font-face style:name=\"{0}\" svg:font-family=\"&apos;{1}&apos;\" svg:font-weight=\"{2}\" svg:font-style=\"{3}\">{src}</style:font-face>",
            escape(&f.decl),
            escape(&f.family),
            if f.bold { "bold" } else { "normal" },
            if f.italic { "italic" } else { "normal" },
        );
        declared.push(&f.decl);
    }
    for f in faces.values() {
        if let Some((path, data)) = &f.file {
            files.push((path.clone(), "application/x-font-otf", data.clone()));
        }
    }
    let content = format!(
        "{XML_HEAD}<office:document-content {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:automatic-styles>\n\
         <style:style style:name=\"dp1\" style:family=\"drawing-page\"/>\n\
         <style:style style:name=\"grPic\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:style>\n\
         <style:style style:name=\"grText\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:auto-grow-height=\"false\" draw:auto-grow-width=\"false\" fo:wrap-option=\"no-wrap\" draw:textarea-vertical-align=\"top\" fo:padding-top=\"0pt\" fo:padding-bottom=\"0pt\" fo:padding-left=\"0pt\" fo:padding-right=\"0pt\"/></style:style>\n\
         <style:style style:name=\"P1\" style:family=\"paragraph\"><style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:text-indent=\"0pt\" fo:line-height=\"100%\"/></style:style>\n\
         {}</office:automatic-styles>\n\
         <office:body><office:presentation>\n{body}</office:presentation></office:body>\n\
         </office:document-content>\n",
        styles.xml
    );
    let (w, h) = pages
        .first()
        .map_or((364.19, 273.14), |p| (p.width, p.height));
    let styles_xml = format!(
        "{XML_HEAD}<office:document-styles {NS} office:version=\"1.3\">\n\
         <office:font-face-decls>\n{decls}</office:font-face-decls>\n\
         <office:styles>\n\
         <style:default-style style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\"/></style:default-style>\n\
         </office:styles>\n\
         <office:automatic-styles>\n\
         <style:page-layout style:name=\"PM1\"><style:page-layout-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"landscape\"/></style:page-layout>\n\
         <style:style style:name=\"Mdp1\" style:family=\"drawing-page\"><style:drawing-page-properties draw:fill=\"solid\" draw:fill-color=\"#ffffff\" draw:background-size=\"full\"/></style:style>\n\
         </office:automatic-styles>\n\
         <office:master-styles>\n\
         <style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\" draw:style-name=\"Mdp1\"/>\n\
         </office:master-styles>\n\
         </office:document-styles>\n",
        pt(w),
        pt(h)
    );
    let meta = format!(
        "{XML_HEAD}<office:document-meta {NS} office:version=\"1.3\"><office:meta><meta:generator>retex/{}</meta:generator></office:meta></office:document-meta>\n",
        env!("CARGO_PKG_VERSION")
    );
    let settings = format!(
        "{XML_HEAD}<office:document-settings {NS} office:version=\"1.3\"><office:settings><config:config-item-set config:name=\"ooo:configuration-settings\"><config:config-item config:name=\"EmbedFonts\" config:type=\"boolean\">true</config:config-item></config:config-item-set></office:settings></office:document-settings>\n"
    );
    let mut manifest = format!(
        "{XML_HEAD}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\n\
         <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"{MIME}\"/>\n"
    );
    for (name, _) in [
        ("content.xml", ()),
        ("styles.xml", ()),
        ("meta.xml", ()),
        ("settings.xml", ()),
    ] {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"text/xml\"/>"
        );
    }
    for (name, mime, _) in &files {
        let _ = writeln!(
            manifest,
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{mime}\"/>",
            escape(name)
        );
    }
    manifest.push_str("</manifest:manifest>\n");
    let mut z = zip::Zip::default();
    // The media type first, stored: what identifies the package.
    z.add("mimetype", MIME.as_bytes(), false);
    z.add("META-INF/manifest.xml", manifest.as_bytes(), true);
    z.add("content.xml", content.as_bytes(), true);
    z.add("styles.xml", styles_xml.as_bytes(), true);
    z.add("meta.xml", meta.as_bytes(), true);
    z.add("settings.xml", settings.as_bytes(), true);
    for (name, _, data) in &files {
        z.add(
            name,
            data,
            !name.starts_with("Pictures/") || name.ends_with(".svg"),
        );
    }
    Converted {
        odp: z.finish(),
        warnings,
    }
}

const MIME: &str = "application/vnd.oasis.opendocument.presentation";

const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
     xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
     xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
     xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
     xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
     xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
     xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
     xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" \
     xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
     xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\" \
     xmlns:smil=\"urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0\" \
     xmlns:anim=\"urn:oasis:names:tc:opendocument:xmlns:animation:1.0\" \
     xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" \
     xmlns:xhtml=\"http://www.w3.org/1999/xhtml\"";
