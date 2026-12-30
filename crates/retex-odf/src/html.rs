//! The HTML front end: the flowing document ([`retex_flow::Flow`]) as one HTML
//! file. Headings are headings, the title, authors and abstract the
//! document's header, lists lists, tables tables, floats figures with
//! their captions, footnotes notes at the end with links both ways,
//! references links to their labels' anchors. The text is in the
//! document's fonts (embedded) and sizes, the paragraphs keep TeX's
//! alignment, indents, spaces and baselines, two-column text is in two
//! columns (one on narrow screens); lengths are relative to the size of
//! most of the text, so that the page scales with the browser's font
//! size. Pictures (formulas, TikZ pictures, PDF figures) are SVG in the
//! page, images (PNG, JPEG) data URLs; large pictures are images.
//!
//! As [`HtmlOptions`] say, the fonts, images and pictures can instead be
//! files beside the page, and the document pages of its own per chapter
//! or section, with links between them.

use std::fmt::Write as _;

use retex_flow::Flow;

use crate::inlines::number_notes_by_page;
use crate::markup::{
    LIST_CSS, Layout, Markup, PageHeading, Split, Syntax, TEXT_PX, esc, link_pages, no_start,
    owners, page_tops, split,
};
use crate::webreferences::PageReferences;
use crate::webstyle::pruned;

/// How to write the HTML document.
#[derive(Clone, Debug)]
pub struct HtmlOptions {
    /// How much of the look of the document it keeps.
    pub layout: Layout,
    /// A style sheet after the writer's own.
    pub css: Option<String>,
    /// What becomes of references to pages (by default, they are replaced
    /// in the simple layout only).
    pub page_references: Option<PageReferences>,
    /// Where the document is split into pages.
    pub split: Split,
    /// The fonts, images, pictures and style sheet as files in
    /// `<stem>_files/` (otherwise in the page). Splitting implies it.
    pub files: bool,
    /// SVG pictures larger than this (in bytes) are drawn as PNG or JPEG
    /// images, at twice their size in CSS pixels.
    pub raster_above: usize,
}

impl Default for HtmlOptions {
    fn default() -> Self {
        HtmlOptions {
            layout: Layout::Accurate,
            css: None,
            page_references: None,
            split: Split::None,
            files: false,
            raster_above: 500_000,
        }
    }
}

/// Writes `flow` as HTML: the files (path relative to the output
/// directory, data), the first page `<stem>.html` first; the others are
/// the pages `<stem>-N.html` and the files of `<stem>_files/`.
/// `by_page`: the notes are numbered from 1 on each page.
pub fn write_files(
    flow: &Flow,
    opts: &HtmlOptions,
    by_page: bool,
    stem: &str,
) -> Vec<(String, Vec<u8>)> {
    let files = opts.files || opts.split != Split::None;
    let dir = files.then(|| format!("{stem}_files"));
    let mut h = Markup::new(flow, Syntax::Html, opts.layout, dir, opts.raster_above);
    let mut blocks = page_tops(flow, flow.blocks.clone());
    no_start(&mut blocks);
    let mut pages = split(&h, blocks, opts.split);
    if by_page {
        number_notes_by_page(&mut pages);
    }
    let paged = pages.len() > 1;
    h.heading_ids = paged;
    let title = flow
        .metadata
        .title
        .clone()
        .unwrap_or_else(|| "Document".to_owned());
    let lang = flow
        .metadata
        .language
        .as_deref()
        .map_or(String::new(), |l| format!(" lang=\"{}\"", esc(l)));
    let names: Vec<String> = (0..pages.len())
        .map(|k| {
            if k == 0 {
                format!("{stem}.html")
            } else {
                format!("{stem}-{k}.html")
            }
        })
        .collect();
    // The pages' bodies (with their footnotes) and headings.
    let mut bodies = Vec::with_capacity(pages.len());
    let mut headings = Vec::with_capacity(pages.len());
    for (k, page) in pages.iter().enumerate() {
        let first_note = h.notes.len();
        let body = h.blocks(page, k == 0);
        let notes = h.notes_html(first_note);
        headings.push(std::mem::take(&mut h.headings));
        bodies.push(format!("{body}{notes}"));
    }
    // The page of each id, for the links between pages.
    let owner = if paged {
        owners(&bodies)
    } else {
        Default::default()
    };
    let meta = meta_html(&flow.metadata);
    // (With the navigation, for the rules that the pages need.)
    let mut pages: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let (side, top, bottom) = match paged {
        true => navigation(1, &names, &headings, &title),
        false => Default::default(),
    };
    pages.extend([side.as_str(), &top, &bottom]);
    if paged {
        pages.push("<body class=\"paged\">");
    }
    let css = style_sheet(&mut h, paged, &pages);
    let mut style = match &h.assets.dir {
        Some(dir) => {
            h.assets
                .files
                .push((format!("{dir}/style.css"), css.into_bytes()));
            format!("<link rel=\"stylesheet\" href=\"{dir}/style.css\">\n")
        }
        None => format!("<style>\n{css}</style>\n"),
    };
    // The user's style sheet, apart from the other.
    if let Some(own) = &opts.css {
        match &h.assets.dir {
            Some(dir) => {
                let file = format!("{dir}/custom.css");
                let _ = writeln!(style, "<link rel=\"stylesheet\" href=\"{file}\">");
                h.assets.files.push((file, own.clone().into_bytes()));
            }
            // (Its text cannot end the element.)
            None => {
                let own = own.replace("</", "<\\/");
                let _ = writeln!(style, "<style>\n{}\n</style>", own.trim_end());
            }
        }
    }
    let mut out = Vec::with_capacity(names.len() + h.assets.files.len());
    for (k, body) in bodies.into_iter().enumerate() {
        let (body, page_title, (side, top, bottom)) = if paged {
            let page_title = match headings[k].first() {
                Some(head) if k > 0 => format!("{} \u{b7} {title}", head.text),
                _ => title.clone(),
            };
            (
                link_pages(&body, k, &owner, &names),
                page_title,
                navigation(k, &names, &headings, &title),
            )
        } else {
            (body, title.clone(), Default::default())
        };
        let html = format!(
            "<!DOCTYPE html>\n<html{lang}>\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <meta name=\"generator\" content=\"retex {}\">\n<title>{}</title>\n{meta}{style}</head>\n\
             <body{}>\n{side}<main>\n{top}{body}{bottom}</main>\n</body>\n</html>\n",
            env!("CARGO_PKG_VERSION"),
            esc(&page_title),
            if paged { " class=\"paged\"" } else { "" },
        );
        out.push((names[k].clone(), html.into_bytes()));
    }
    out.append(&mut h.assets.files);
    out
}

/// The authors, the subject and the keywords, for the head of a page.
fn meta_html(m: &retex_flow::Metadata) -> String {
    let mut out = String::new();
    let mut meta = |name: &str, content: &str| {
        let _ = writeln!(out, "<meta name=\"{name}\" content=\"{}\">", esc(content));
    };
    m.authors.iter().for_each(|a| meta("author", a));
    if let Some(s) = &m.subject {
        meta("description", s);
    }
    if !m.keywords.is_empty() {
        meta("keywords", &m.keywords.join(", "));
    }
    out
}

/// The navigation of page `k`: the contents beside it, and the links to
/// the previous and next pages above and below it.
fn navigation(
    k: usize,
    names: &[String],
    headings: &[Vec<PageHeading>],
    title: &str,
) -> (String, String, String) {
    let label = |p: usize| -> String {
        match headings[p].first() {
            Some(h) if p > 0 => h.html.clone(),
            _ => esc(title),
        }
    };
    let mut side = String::from("<nav class=\"contents\" aria-label=\"Contents\">\n<ul>\n");
    for (p, name) in names.iter().enumerate() {
        let current = if p == k { " aria-current=\"page\"" } else { "" };
        let _ = write!(side, "<li><a href=\"{name}\"{current}>{}</a>", label(p));
        // The current page's headings of the next level.
        if p == k
            && k > 0
            && let Some(top) = headings[k].first().map(|h| h.level)
        {
            let subs: Vec<&PageHeading> = headings[k]
                .iter()
                .skip(1)
                .filter(|h| h.level == top + 1)
                .collect();
            if !subs.is_empty() {
                side.push_str("\n<ul>\n");
                for head in subs {
                    let _ = writeln!(
                        side,
                        "<li><a href=\"#{}\">{}</a></li>",
                        esc(&head.id),
                        head.html
                    );
                }
                side.push_str("</ul>\n");
            }
        }
        side.push_str("</li>\n");
    }
    side.push_str("</ul>\n</nav>\n");
    let link = |p: Option<usize>, rel: &str| -> String {
        match p {
            Some(p) => format!("<a rel=\"{rel}\" href=\"{}\">{}</a>", names[p], label(p)),
            None => "<span></span>".to_owned(),
        }
    };
    let prev = link(k.checked_sub(1), "prev");
    let next = link((k + 1 < names.len()).then_some(k + 1), "next");
    let contents = format!("<a class=\"up\" href=\"{}\">Contents</a>", names[0]);
    let top = format!("<nav class=\"pager top\">{prev}{contents}{next}</nav>\n");
    let bottom = format!("<nav class=\"pager\">{prev}{contents}{next}</nav>\n");
    (side, top, bottom)
}

/// The style sheet: the fonts, the page, the styles of the paragraphs and
/// text used in `pages`; `paged`: of pages with links between them.
fn style_sheet(h: &mut Markup, paged: bool, pages: &[&str]) -> String {
    let mut fonts = String::new();
    let mut css = String::new();
    if h.layout == Layout::Simple {
        css = h.simple_sheet();
        if paged {
            css.push_str(&paged_css(h));
        }
        css.push_str(LIST_CSS);
        return pruned(&css, pages);
    }
    h.font_faces(&mut fonts);
    let f = h.flow;
    let width = h.rem(f.page.text_width);
    // Screens narrower than the text block.
    let narrow_px = format!("{:.0}px", (f.page.text_width / h.base + 2.0) * TEXT_PX);
    let body_font = h.body_font();
    let _ = write!(
        css,
        "html{{font-size:{TEXT_PX}px;-webkit-text-size-adjust:100%}}\n\
         body{{margin:0;background:#fff;color:#000;color-scheme:light}}\n\
         main{{box-sizing:content-box;max-width:{width};margin:0 auto;padding:2.5rem 1rem 4rem;font-family:{};line-height:1.2;text-align:justify;hyphens:auto;-webkit-hyphens:auto;overflow-wrap:break-word}}\n\
         p,h1,h2,h3,h4,h5,h6,figure,figcaption,table,ul,ol,blockquote{{margin:0;font-size:inherit;font-weight:inherit}}\n\
         h1,h2,h3,h4,h5,h6{{break-after:avoid;hyphens:manual}}\n\
         header{{margin-bottom:1rem}}\n\
         a{{color:inherit;text-decoration-color:#7a8cbf;text-underline-offset:0.15em}}\n\
         a:not([href]){{text-decoration:none}}\n\
         ul,ol{{padding-left:2em}}\n\
         figure{{break-inside:avoid;margin:0.6rem 0}}\n\
         .box{{break-inside:avoid-page}}\n\
         .box-title>:first-child,.box-body>:first-child{{margin-top:0}}\n\
         pre{{margin:0;font:inherit;white-space:pre-wrap;overflow-wrap:anywhere;text-align:left;text-indent:0;hyphens:none;-webkit-hyphens:none}}\n\
         .framed .pic{{outline:1px solid;outline-offset:3px}}\n\
         .cols{{column-fill:balance}}\n\
         .pic{{display:inline-block;max-width:100%;height:auto;line-height:0;text-indent:0}}\n\
         .pic>svg{{display:block;width:100%;height:100%;overflow:visible}}\n\
         table{{border-collapse:collapse;margin-top:0.3rem;margin-bottom:0.3rem}}\n\
         td{{padding:0.1rem 0.45rem;vertical-align:top;text-align:left}}\n\
         .eq{{display:flex;align-items:center;text-indent:0}}\n\
         .eq>:first-child{{flex:1 1 0}}\n\
         .eq>:nth-child(2){{flex:0 1 auto;min-width:0}}\n\
         .eq>:last-child{{flex:1 0 0;text-align:right;white-space:nowrap;padding-left:0.5em}}\n\
         .tabs{{display:flex;align-items:baseline;text-indent:0}}\n\
         .tabs>.fill{{flex:1;min-width:1em}}\n\
         .tabs>.leader{{border-bottom:1px dotted;margin:0 0.3em}}\n\
         .tabs>.line{{border-bottom-style:solid}}\n\
         .tab{{display:inline-block;width:1.5em}}\n\
         .fnref{{line-height:0}}\n\
         .footnotes{{margin-top:2rem;font-size:0.9rem}}\n\
         .footnotes hr{{width:30%;margin:0 0 0.5rem;border:0;border-top:1px solid}}\n\
         .footnote{{margin-bottom:0.3rem}}\n\
         .footnote .back{{text-decoration:none;margin-right:0.3em}}\n\
         @media (max-width:{}) {{.cols{{column-count:1!important}} table{{display:block;max-width:100%;overflow-x:auto}}}}\n\
         @media screen {{h2.pb,h3.pb,h4.pb{{padding-top:1.5rem}}}}\n\
         @media print {{main{{max-width:none;padding:0}} .pb{{break-before:page}}}}\n",
        body_font, narrow_px,
    );
    if paged {
        css.push_str(&paged_css(h));
    }
    if h.used_math {
        css.push_str("math{text-indent:0;hyphens:manual;-webkit-hyphens:manual}\n");
    }
    let narrow = h.para_styles(&mut css, true);
    // Wide and short pictures alone in their paragraphs (boxes of
    // code) keep their size and scroll.
    let _ = writeln!(
        css,
        "@media (max-width:{narrow_px}) {{\n{narrow}.wide{{overflow-x:auto;overflow-y:hidden}}\n.wide>.pic{{max-width:none}}\n}}"
    );
    h.text_styles(&mut css);
    css.push_str(LIST_CSS);
    fonts + &pruned(&css, pages)
}

/// The rules of the navigation between pages.
fn paged_css(h: &Markup) -> String {
    let f = h.flow;
    let font = match h.layout {
        Layout::Simple => "inherit".to_owned(),
        _ => h.body_font(),
    };
    // The contents beside the text where the screen is wide
    // enough for both.
    let wide = (f.page.text_width / h.base + 2.0 + 16.0) * TEXT_PX;
    format!(
        "nav.contents{{display:none;font-size:0.8rem;line-height:1.3;text-align:left;font-family:{}}}\n\
             nav.contents ul{{list-style:none;margin:0;padding:0}}\n\
             nav.contents ul ul{{padding-left:1em;margin:0.3rem 0 0.5rem}}\n\
             nav.contents li{{margin:0.3rem 0}}\n\
             nav.contents a,.pager a{{text-decoration:none}}\n\
             nav.contents a[aria-current]{{font-weight:bold}}\n\
             nav.contents span,.pager span{{font-size:inherit;font-weight:inherit;font-style:inherit}}\n\
             .pager{{display:flex;justify-content:space-between;align-items:baseline;gap:1rem;margin-top:3rem;padding-top:0.6rem;border-top:1px solid #ccc;font-size:0.85rem;line-height:1.3;text-align:left;hyphens:manual}}\n\
             .pager.top{{margin:0 0 2rem;padding:0 0 0.6rem;border-top:0;border-bottom:1px solid #ccc}}\n\
             .pager>*{{flex:1 1 0}}\n\
             .pager>.up{{flex:0 0 auto}}\n\
             .pager>[rel=next]{{text-align:right}}\n\
             .pager>[rel=prev]::before{{content:\"\\2190\\a0\"}}\n\
             .pager>[rel=next]::after{{content:\"\\a0\\2192\"}}\n\
             @media (min-width:{wide:.0}px) {{body.paged{{padding-left:16rem}} \
             nav.contents{{display:block;position:fixed;top:0;left:0;bottom:0;width:13.5rem;overflow-y:auto;padding:2.5rem 1rem 2rem 1.5rem;border-right:1px solid #ddd;background:#f7f7f5}}}}\n\
             .pager.top~h2.pb:first-of-type,.pager.top~h3.pb:first-of-type{{padding-top:0}}\n\
             @media print {{nav.contents,.pager{{display:none}} body.paged{{padding:0}}}}\n",
        font,
    )
}
