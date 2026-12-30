//! The EPUB front end: the flowing document ([`retex_flow::Flow`]) as an
//! EPUB 3.3 publication, a file of XHTML per chapter (or section, without
//! chapters). The markup is that of the HTML writer (`markup`), without
//! columns and without the distances of TeX's baselines: the reading system
//! sets the page. The contents are made from the headings, the pages of the
//! PDF file are the list of pages, and formulas are MathML.

use std::collections::HashMap;
use std::fmt::Write as _;

use retex_flow::{
    Block, ContentsKind, Flow, Group, GroupKind, Inline, Para, PictureKind, Role, each_line,
};
use sha2::{Digest, Sha256};

use crate::headings::line_text;
use crate::inlines::number_notes_by_page;
use crate::markup::{
    LIST_CSS, Layout, Markup, PageHeading, Split, Syntax, esc, link_pages, no_start, owners,
    page_tops, split,
};
use crate::webreferences::PageReferences;
use crate::webstyle::pruned;
use crate::zip::Zip;

/// SVG pictures larger than this (in bytes) are images.
const RASTER_ABOVE: usize = 500_000;

/// The directory of the fonts, pictures and style sheet, beside the text.
const MEDIA: &str = "media";

/// How to write the EPUB publication.
#[derive(Clone, Debug)]
pub struct EpubOptions {
    /// How much of the look of the document it keeps.
    pub layout: Layout,
    /// A style sheet after the writer's own.
    pub css: Option<String>,
    /// What becomes of references to pages.
    pub page_references: PageReferences,
}

impl Default for EpubOptions {
    fn default() -> Self {
        EpubOptions {
            layout: Layout::Simple,
            css: None,
            page_references: PageReferences::Replace,
        }
    }
}

/// Writes `flow` as an EPUB publication as `opts` says, of a job named
/// `job`, made at `modified` (UTC, `2026-12-25T10:00:00Z`): its data, and what the reader
/// should know. `by_chapter`: the notes are numbered from 1 in each file.
pub fn write(
    flow: &Flow,
    opts: &EpubOptions,
    by_chapter: bool,
    job: &str,
    modified: &str,
) -> (Vec<u8>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut blocks = Vec::new();
    reflowed(page_tops(flow, flow.blocks.clone()), &mut blocks);
    no_start(&mut blocks);
    let mut h = Markup::new(
        flow,
        Syntax::Epub,
        opts.layout,
        Some(MEDIA.to_owned()),
        RASTER_ABOVE,
    );
    h.heading_ids = true;
    each_line(&mut blocks, &mut |l| {
        let anchors = l.iter().filter_map(|i| match i {
            Inline::Anchor(a) => Some(a.clone()),
            _ => None,
        });
        h.anchors.extend(anchors);
    });
    let meta = &flow.metadata;
    let title = meta.title.clone().or_else(|| title_of(&blocks));
    let title = title.unwrap_or_else(|| {
        warnings.push(format!("the document has no title: it is named `{job}`"));
        job.to_owned()
    });
    let lang = meta.language.clone().unwrap_or_else(|| {
        warnings.push("the language of the document is not known".to_owned());
        "und".to_owned()
    });

    let mut chapters = split(&h, blocks, Split::Chapter);
    chapters.retain(|c| !c.is_empty());
    if chapters.is_empty() {
        chapters.push(Vec::new());
    }
    if by_chapter {
        number_notes_by_page(&mut chapters);
    }
    let mut bodies = Vec::with_capacity(chapters.len());
    let mut headings = Vec::with_capacity(chapters.len());
    for (k, chapter) in chapters.iter().enumerate() {
        let first_note = h.notes.len();
        let body = h.blocks(chapter, k == 0);
        let notes = h.notes_html(first_note);
        headings.push(std::mem::take(&mut h.headings));
        bodies.push(format!("{body}{notes}"));
    }
    let names: Vec<String> = (1..=bodies.len())
        .map(|k| format!("text-{k:03}.xhtml"))
        .collect();
    let owner = owners(&bodies);

    let pages: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let css = style_sheet(&mut h, &pages);
    let mut files = vec![(format!("{MEDIA}/style.css"), css.into_bytes())];
    if let Some(own) = &opts.css {
        files.push((format!("{MEDIA}/custom.css"), own.clone().into_bytes()));
    }
    files.append(&mut h.assets.files);
    let page = Page {
        title: &title,
        lang: &lang,
        custom: opts.css.is_some(),
    };
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut texts = Vec::with_capacity(bodies.len());
    for (k, body) in bodies.iter().enumerate() {
        let name = &names[k];
        let mut properties = Vec::new();
        for (element, property) in [("<math", "mathml"), ("<svg", "svg")] {
            if body.contains(element) {
                properties.push(property);
            }
        }
        let properties = match properties.is_empty() {
            true => String::new(),
            false => format!(" properties=\"{}\"", properties.join(" ")),
        };
        let _ = writeln!(
            manifest,
            "<item id=\"text{k}\" href=\"{name}\" media-type=\"application/xhtml+xml\"{properties}/>"
        );
        let _ = writeln!(spine, "<itemref idref=\"text{k}\"/>");
        texts.push(page.xhtml(
            headings[k].first().map(|h| h.text.as_str()),
            &link_pages(body, k, &owner, &names),
        ));
    }
    for (k, (name, _)) in files.iter().enumerate() {
        let _ = writeln!(
            manifest,
            "<item id=\"file{k}\" href=\"{}\" media-type=\"{}\"/>",
            esc(name),
            media_type(name)
        );
    }
    let nav = page.xhtml(None, &navigation(&h, &title, &headings, &owner, &names));
    let package = package(&h, &page, &identifier(flow, &title, job), modified);
    let package = format!(
        "{package}<manifest>\n\
         <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
         {manifest}</manifest>\n<spine{}>\n{spine}</spine>\n</package>\n",
        if right_to_left(flow) {
            // (The next page is on the left.)
            " page-progression-direction=\"rtl\""
        } else {
            ""
        }
    );

    let mut z = Zip::default();
    z.add("mimetype", b"application/epub+zip", false);
    z.add("META-INF/container.xml", CONTAINER.as_bytes(), true);
    z.add("EPUB/package.opf", package.as_bytes(), true);
    z.add("EPUB/nav.xhtml", nav.as_bytes(), true);
    for (name, text) in names.iter().zip(&texts) {
        z.add(&format!("EPUB/{name}"), text.as_bytes(), true);
    }
    for (name, data) in &files {
        z.add(&format!("EPUB/{name}"), data, true);
    }
    (z.finish(), warnings)
}

const CONTAINER: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
    <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
    <rootfiles><rootfile full-path=\"EPUB/package.opf\" \
    media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n";

/// Adds `blocks` to `out` without columns, and without the table of
/// contents, which the navigation document gives.
fn reflowed(blocks: Vec<Block>, out: &mut Vec<Block>) {
    for b in blocks {
        match b {
            Block::Group(Group {
                kind: GroupKind::Columns { .. },
                blocks,
            }) => reflowed(blocks, out),
            Block::Group(Group {
                kind: GroupKind::Contents(ContentsKind::Headings),
                ..
            }) => {}
            b => out.push(b),
        }
    }
}

/// The text of the document's title.
fn title_of(blocks: &[Block]) -> Option<String> {
    blocks.iter().find_map(|b| match b {
        Block::Para(Para {
            role: Role::Title,
            content,
            ..
        }) => Some(line_text(content)),
        _ => None,
    })
}

/// What the XHTML documents have in common.
struct Page<'a> {
    title: &'a str,
    lang: &'a str,
    /// Whether there is a style sheet of the user's.
    custom: bool,
}

impl Page<'_> {
    /// A document of content `body`; `chapter`: its heading.
    fn xhtml(&self, chapter: Option<&str>, body: &str) -> String {
        let (title, lang) = (esc(chapter.unwrap_or(self.title)), esc(self.lang));
        let link = |file: &str| {
            format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{MEDIA}/{file}\"/>\n")
        };
        let mut links = link("style.css");
        if self.custom {
            links.push_str(&link("custom.css"));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\" \
             xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n\
             <head>\n<title>{title}</title>\n\
             {links}</head>\n\
             <body>\n{body}</body>\n</html>\n"
        )
    }
}

/// The contents, from the headings of each file, and the list of the pages
/// of the PDF file.
fn navigation(
    h: &Markup,
    title: &str,
    headings: &[Vec<PageHeading>],
    owner: &HashMap<String, usize>,
    names: &[String],
) -> String {
    let mut out = format!(
        "<nav epub:type=\"toc\" role=\"doc-toc\" id=\"toc\">\n<h1>{}</h1>\n<ol>\n",
        esc(title)
    );
    // The levels of the entries open, the outermost first.
    let mut open: Vec<usize> = Vec::new();
    for (k, page) in headings.iter().enumerate() {
        for head in page.iter().filter(|h| !h.text.is_empty()) {
            if open.last().is_some_and(|&l| head.level > l) {
                out.push_str("\n<ol>\n");
            } else if open.pop().is_some() {
                out.push_str("</li>\n");
                // The entries around it that are not above this one end.
                while open.last().is_some_and(|&l| l >= head.level) {
                    out.push_str("</ol>\n</li>\n");
                    open.pop();
                }
            }
            open.push(head.level);
            let _ = write!(
                out,
                "<li><a href=\"{}#{}\">{}</a>",
                names[k],
                esc(&crate::markup::id_of(&head.id)),
                esc(&head.text)
            );
        }
    }
    if open.is_empty() {
        let _ = write!(out, "<li><a href=\"{}\">{}</a>", names[0], esc(title));
        open.push(1);
    }
    for k in (0..open.len()).rev() {
        out.push_str("</li>\n");
        if k > 0 {
            out.push_str("</ol>\n");
        }
    }
    out.push_str("</ol>\n</nav>\n");
    if !h.printed.is_empty() {
        out.push_str("<nav epub:type=\"page-list\" role=\"doc-pagelist\" hidden=\"\">\n<ol>\n");
        for (id, number) in &h.printed {
            let file = owner.get(id).map_or("", |&k| names[k].as_str());
            let _ = writeln!(out, "<li><a href=\"{file}#{id}\">{}</a></li>", esc(number));
        }
        out.push_str("</ol>\n</nav>\n");
    }
    out
}

/// The start of the package document, with the metadata.
fn package(h: &Markup, page: &Page, identifier: &str, modified: &str) -> String {
    let meta = &h.flow.metadata;
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" \
         unique-identifier=\"id\" xml:lang=\"{}\">\n\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:identifier id=\"id\">{}</dc:identifier>\n",
        esc(page.lang),
        esc(identifier)
    );
    let mut dc = |name: &str, value: &str| {
        let _ = writeln!(out, "<dc:{name}>{}</dc:{name}>", esc(value));
    };
    dc("title", page.title);
    dc("language", page.lang);
    meta.authors.iter().for_each(|a| dc("creator", a));
    if let Some(s) = &meta.subject {
        dc("description", s);
    }
    meta.keywords.iter().for_each(|k| dc("subject", k));
    if let Some(d) = &meta.date {
        dc("date", d);
    }
    let mut property = |name: &str, value: &str| {
        let _ = writeln!(out, "<meta property=\"{name}\">{}</meta>", esc(value));
    };
    property("dcterms:modified", modified);
    property("schema:accessMode", "textual");
    if shows_pictures(h.flow) {
        property("schema:accessMode", "visual");
    }
    let mut features = vec!["tableOfContents", "structuralNavigation"];
    if h.used_math {
        features.push("MathML");
    }
    if !h.alt_missing {
        features.push("alternativeText");
    }
    if !h.printed.is_empty() {
        features.extend(["pageBreakMarkers", "pageNavigation"]);
    }
    for f in features {
        property("schema:accessibilityFeature", f);
    }
    property("schema:accessibilityHazard", "none");
    let _ = writeln!(
        out,
        "<meta name=\"generator\" content=\"retex {}\"/>\n</metadata>",
        env!("CARGO_PKG_VERSION")
    );
    out
}

/// Whether the document has images or drawings.
fn shows_pictures(flow: &Flow) -> bool {
    let mut found = false;
    each_line(&mut flow.blocks.clone(), &mut |l| {
        found |= l.iter().any(|i| {
            matches!(i, Inline::Picture(p)
                if matches!(p.kind, PictureKind::Image | PictureKind::Drawing))
        });
    });
    found
}

/// The document's identifier, or a UUID that stays the same for later
/// builds: of version 8 (RFC 9562), from its title, its authors and the
/// name of the job.
fn identifier(flow: &Flow, title: &str, job: &str) -> String {
    if let Some(id) = &flow.metadata.identifier {
        return id.clone();
    }
    let mut hash = Sha256::new();
    hash.update("retex EPUB\0");
    for part in [title, job]
        .into_iter()
        .chain(flow.metadata.authors.iter().map(String::as_str))
    {
        hash.update(part);
        hash.update("\0");
    }
    let digest = hash.finalize();
    let mut b = [0; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let mut out = String::from("urn:uuid:");
    for (k, v) in b.iter().enumerate() {
        if matches!(k, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{v:02x}");
    }
    out
}

/// The media type of file `name`.
fn media_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "css" => "text/css",
        "woff" => "font/woff",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => "image/svg+xml",
    }
}

/// Whether most of the document's paragraphs run from right to left.
fn right_to_left(flow: &Flow) -> bool {
    fn count(blocks: &[Block], flow: &Flow, n: &mut (usize, usize)) {
        for b in blocks {
            match b {
                Block::Para(Para { style, .. }) => match flow.para_styles[*style].rtl {
                    true => n.1 += 1,
                    false => n.0 += 1,
                },
                Block::List(l) => l.items.iter().for_each(|i| count(&i.blocks, flow, n)),
                Block::Group(g) => count(&g.blocks, flow, n),
                Block::Heading(_) | Block::Table(_) => {}
            }
        }
    }
    let mut n = (0, 0);
    count(&flow.blocks, flow, &mut n);
    n.1 > n.0
}

/// The style sheet. The size of the text, its width and the distances of
/// the lines are the reading system's. Its own style sheet may indent
/// paragraphs, and it may not know flexible boxes: numbered equations are
/// rows of a table, and what follows a tab to the right edge floats there
/// (which flexible boxes ignore).
fn style_sheet(h: &mut Markup, pages: &[&str]) -> String {
    let mut fonts = String::new();
    let mut css = String::new();
    if h.layout == Layout::Simple {
        css = h.simple_sheet();
        css.push_str(LIST_CSS);
        return pruned(&css, pages);
    }
    h.font_faces(&mut fonts);
    let _ = writeln!(css, "body{{font-family:{}}}", h.body_font());
    css.push_str(
        "p,h1,h2,h3,h4,h5,h6,figure,figcaption,table,ul,ol,blockquote{margin:0;text-indent:0;font-size:inherit;font-weight:inherit}\n\
         h1,h2,h3,h4,h5,h6{break-after:avoid;page-break-after:avoid;hyphens:none}\n\
         header{margin-bottom:1em}\n\
         a{color:inherit;text-decoration-color:#7a8cbf}\n\
         ul,ol{padding-left:2em}\n\
         figure{break-inside:avoid;page-break-inside:avoid;margin:0.6em 0}\n\
         .box{break-inside:avoid;page-break-inside:avoid}\n\
         .box-title>:first-child,.box-body>:first-child{margin-top:0}\n\
         pre{margin:0;font:inherit;white-space:pre-wrap;overflow-wrap:anywhere;text-align:left;text-indent:0;hyphens:none}\n\
         .framed .pic{outline:1px solid;outline-offset:3px}\n\
         .pic{display:inline-block;max-width:100%;height:auto;line-height:0;text-indent:0}\n\
         .pic>svg{display:block;width:100%;height:100%;overflow:visible}\n\
         table{border-collapse:collapse;margin-top:0.3em;margin-bottom:0.3em}\n\
         td{padding:0.1em 0.45em;vertical-align:top;text-align:left}\n\
         .eq{display:table;width:100%;text-indent:0}\n\
         .eq>span{display:table-cell;vertical-align:middle}\n\
         .eq>:first-child{width:12%}\n\
         .eq>:last-child{width:12%;text-align:right;white-space:nowrap;padding-left:0.5em}\n\
         .row>:last-child{width:auto}\n\
         .tabs{display:flex;align-items:baseline;text-indent:0}\n\
         .tabs>.fill{flex:1;min-width:1em}\n\
         .tabs>.fill+span{float:right}\n\
         .tabs>.leader{border-bottom:1px dotted;margin:0 0.3em}\n\
         .tabs>.line{border-bottom-style:solid}\n\
         .tab{display:inline-block;width:1.5em}\n\
         .fnref{line-height:0}\n\
         .footnotes{margin-top:2em}\n\
         .footnotes hr{width:30%;margin:0 0 0.5em;border:0;border-top:1px solid}\n\
         .footnote{margin-bottom:0.3em}\n\
         .footnote .back{text-decoration:none;margin-right:0.3em}\n\
         math{text-indent:0;hyphens:none}\n",
    );
    h.para_styles(&mut css, false);
    h.text_styles(&mut css);
    css.push_str(LIST_CSS);
    fonts + &pruned(&css, pages)
}
