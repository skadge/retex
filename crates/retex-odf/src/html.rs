//! The HTML front end: the flowing document (`flow.rs`) as one HTML
//! file. Headings are headings, the title, authors and abstract the
//! document's header, lists lists, tables tables, floats figures with
//! their captions, footnotes notes at the end with links both ways,
//! references links to their labels' anchors. The text is in the
//! document's fonts (embedded) and sizes, the paragraphs keep TeX's
//! alignment, indents, spaces and baselines, two-column text is in two
//! columns (one on narrow screens); lengths are relative to the size of
//! most of the text, so that the page scales with the browser's font
//! size. Pictures (formulas, TikZ pictures, PDF figures) are SVG in the
//! page, images (PNG, JPEG) data URLs.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::flow::{Block, Flow, Inline, Label, ParaStyle, TabKind, TextStyle, plain};

/// The size of most of the text, in CSS pixels.
const TEXT_PX: f64 = 18.0;

/// Writes `flow` as an HTML document.
pub fn write(flow: &Flow) -> String {
    let mut h = Html {
        flow,
        base: flow.text_size().max(1.0),
        notes: Vec::new(),
        pictures: 0,
        lists: HashMap::new(),
        list_css: String::new(),
        used_text: vec![false; flow.text_styles.len()],
        used_para: vec![false; flow.para_styles.len()],
    };
    let body = h.blocks(&flow.joined_blocks(), true);
    let mut notes = String::new();
    if !h.notes.is_empty() {
        notes.push_str("<section class=\"footnotes\">\n<hr>\n");
        for (k, (label, body)) in h.notes.iter().enumerate() {
            let back = format!(
                "<a class=\"back\" href=\"#fnref{}\">{}</a> ",
                k + 1,
                esc(label)
            );
            // The label in the note's first paragraph.
            let body = match body
                .find("<p")
                .and_then(|p| body[p..].find('>').map(|e| p + e + 1))
            {
                Some(at) => format!("{}{back}{}", &body[..at], &body[at..]),
                None => format!("<p>{back}</p>{body}"),
            };
            let _ = writeln!(
                notes,
                "<div class=\"footnote\" id=\"fn{}\">{body}</div>",
                k + 1
            );
        }
        notes.push_str("</section>\n");
    }
    let title = flow.title.clone().unwrap_or_else(|| "Document".to_owned());
    let lang = flow
        .lang
        .as_deref()
        .map_or(String::new(), |l| format!(" lang=\"{}\"", esc(l)));
    format!(
        "<!DOCTYPE html>\n<html{lang}>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"generator\" content=\"retex {}\">\n<title>{}</title>\n<style>\n{}</style>\n</head>\n\
         <body>\n<main>\n{body}{notes}</main>\n</body>\n</html>\n",
        env!("CARGO_PKG_VERSION"),
        esc(&title),
        h.css(),
    )
}

struct Html<'a> {
    flow: &'a Flow,
    /// The size of most of the text, in points: the unit of lengths.
    base: f64,
    /// The footnotes: label and text.
    notes: Vec<(String, String)>,
    pictures: usize,
    /// The class of each list's labels.
    lists: HashMap<String, String>,
    list_css: String,
    used_text: Vec<bool>,
    used_para: Vec<bool>,
}

/// What a paragraph is in the page.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Title,
    Subtitle,
    Author,
    Abstract,
    Caption,
    Other,
}

fn role(s: &ParaStyle) -> Role {
    match s.parent.as_str() {
        "Title" => Role::Title,
        "Subtitle" => Role::Subtitle,
        "Author" | "Date" => Role::Author,
        "Abstract" => Role::Abstract,
        "Caption" => Role::Caption,
        _ => Role::Other,
    }
}

impl Html<'_> {
    /// A length in points, relative to the text's size.
    fn rem(&self, v: f64) -> String {
        let r = v / self.base;
        let s = format!("{r:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "0" || s == "-0" {
            "0".to_owned()
        } else {
            format!("{s}rem")
        }
    }

    fn para_role(&self, b: &Block) -> Option<Role> {
        match b {
            Block::Para(s, _) => Some(role(&self.flow.para_styles[*s])),
            _ => None,
        }
    }

    /// Whether a block is kept with the next (a float's part).
    fn keep(&self, b: &Block) -> bool {
        match b {
            Block::Para(s, _) | Block::Heading(_, s, _) => self.flow.para_styles[*s].keep,
            Block::Table { keep, .. } => *keep,
            _ => false,
        }
    }

    /// Blocks; `top`: of the document (its header).
    fn blocks(&mut self, blocks: &[Block], top: bool) -> String {
        let mut out = String::new();
        let mut k = 0;
        // The title, authors and date first: the header.
        if top {
            let n = blocks
                .iter()
                .take_while(|b| {
                    matches!(
                        self.para_role(b),
                        Some(Role::Title | Role::Subtitle | Role::Author)
                    )
                })
                .count();
            if n > 0 {
                out.push_str("<header>\n");
                out.push_str(&self.blocks(&blocks[..n], false));
                out.push_str("</header>\n");
                k = n;
            }
        }
        while k < blocks.len() {
            // A float: blocks kept together, with a caption.
            let mut end = k;
            while end + 1 < blocks.len() && self.keep(&blocks[end]) {
                end += 1;
            }
            if end > k
                && blocks[k..=end]
                    .iter()
                    .any(|b| self.para_role(b) == Some(Role::Caption))
            {
                out.push_str("<figure>\n");
                for b in &blocks[k..=end] {
                    if let Block::Para(s, l) = b
                        && role(&self.flow.para_styles[*s]) == Role::Caption
                    {
                        let class = self.para_class(*s);
                        let content = self.paragraph_content(*s, l);
                        let _ =
                            writeln!(out, "<figcaption class=\"{class}\">{content}</figcaption>");
                    } else {
                        out.push_str(&self.block(b));
                    }
                }
                out.push_str("</figure>\n");
                k = end + 1;
                continue;
            }
            // The abstract's paragraphs together.
            if self.para_role(&blocks[k]) == Some(Role::Abstract) {
                let n = blocks[k..]
                    .iter()
                    .take_while(|b| self.para_role(b) == Some(Role::Abstract))
                    .count();
                out.push_str("<section class=\"abstract\">\n");
                for b in &blocks[k..k + n] {
                    out.push_str(&self.block(b));
                }
                out.push_str("</section>\n");
                k += n;
                continue;
            }
            out.push_str(&self.block(&blocks[k]));
            k += 1;
        }
        out
    }

    fn para_class(&mut self, s: usize) -> String {
        self.used_para[s] = true;
        let st = &self.flow.para_styles[s];
        let mut class = format!("p{s}");
        if st.page_break {
            class.push_str(" pb");
        }
        class
    }

    fn block(&mut self, b: &Block) -> String {
        match b {
            Block::Para(s, l) => {
                if l.is_empty() {
                    return String::new();
                }
                let st = &self.flow.para_styles[*s];
                let tag = match role(st) {
                    Role::Title => "h1",
                    _ => "p",
                };
                let mut class = self.para_class(*s);
                match role(st) {
                    Role::Subtitle => class.push_str(" subtitle"),
                    Role::Author => class.push_str(" author"),
                    Role::Caption => class.push_str(" caption"),
                    _ => {}
                }
                let tabbed = l.iter().any(|i| matches!(i, Inline::Tab)) && !st.tabs.is_empty();
                let content = if tabbed {
                    let (extra, content) = self.tabbed(*s, l);
                    class.push_str(extra);
                    content
                } else {
                    self.paragraph_content(*s, l)
                };
                format!("<{tag} class=\"{class}\">{content}</{tag}>\n")
            }
            Block::Heading(level, s, l) => {
                // The document's title is the first level.
                let level = (*level + 1).min(6);
                let class = self.para_class(*s);
                let content = self.inlines(l);
                format!("<h{level} class=\"{class}\">{content}</h{level}>\n")
            }
            Block::List(labels, items, _) => self.list(labels, items),
            Block::Table {
                widths,
                margin,
                header_rows,
                heights,
                rows,
                ..
            } => self.table(widths, *margin, *header_rows, heights, rows),
            Block::Columns(n, gap, blocks) => {
                let inner = self.blocks(blocks, false);
                format!(
                    "<div class=\"cols\" style=\"column-count:{n};column-gap:{}\">\n{inner}</div>\n",
                    self.rem(*gap)
                )
            }
        }
    }

    /// A paragraph's content (its drop cap).
    fn paragraph_content(&mut self, _s: usize, l: &[Inline]) -> String {
        self.inlines(l)
    }

    /// A paragraph with tabs: a displayed formula and its number, a
    /// table of contents' line; its extra classes and content.
    fn tabbed(&mut self, s: usize, l: &[Inline]) -> (&'static str, String) {
        let mut segments: Vec<&[Inline]> = Vec::new();
        let mut start = 0;
        for (k, i) in l.iter().enumerate() {
            if matches!(i, Inline::Tab) {
                segments.push(&l[start..k]);
                start = k + 1;
            }
        }
        segments.push(&l[start..]);
        let tabs = self.flow.para_styles[s].tabs.clone();
        // A formula centred, its number at the right edge.
        if segments.len() == 3
            && segments[0].is_empty()
            && tabs.first().is_some_and(|t| t.kind == TabKind::Center)
        {
            let c = self.inlines(segments[1]);
            let r = self.inlines(segments[2]);
            return (
                " eq",
                format!("<span></span><span>{c}</span><span>{r}</span>"),
            );
        }
        let mut out = String::new();
        for (k, seg) in segments.iter().enumerate() {
            if k > 0 {
                let stop = tabs.get(k - 1);
                match stop {
                    Some(t) if t.kind == TabKind::Right => {
                        let leader = if t.leader { " leader" } else { "" };
                        let _ = write!(out, "<span class=\"fill{leader}\"></span>");
                    }
                    _ => out.push_str("<span class=\"tab\"></span>"),
                }
            }
            let _ = write!(out, "<span>{}</span>", self.inlines(seg));
        }
        (" tabs", out)
    }

    fn inlines(&mut self, l: &[Inline]) -> String {
        let mut out = String::new();
        for i in &plain(l) {
            match i {
                Inline::Text(t, s) => {
                    self.used_text[*s] = true;
                    let _ = write!(out, "<span class=\"t{s}\">{}</span>", esc(t));
                }
                Inline::Link(href, inner) => {
                    let inner = self.inlines(inner);
                    let _ = write!(out, "<a href=\"{}\">{inner}</a>", esc(href));
                }
                Inline::Picture {
                    file,
                    width,
                    height,
                    above,
                    alt,
                } => out.push_str(&self.picture(file, *width, *height, *above, alt)),
                Inline::Note(label, blocks) => {
                    let body = self.blocks(blocks, false);
                    self.notes.push((label.clone(), body));
                    let k = self.notes.len();
                    let _ = write!(
                        out,
                        "<sup class=\"fnref\"><a href=\"#fn{k}\" id=\"fnref{k}\">{}</a></sup>",
                        esc(label)
                    );
                }
                Inline::Anchor(name) => {
                    let _ = write!(out, "<a id=\"{}\"></a>", esc(name));
                }
                Inline::Break => out.push_str("<br>"),
                Inline::Tab => out.push_str("<span class=\"tab\"></span>"),
                Inline::Field(_, inner) => out.push_str(&self.inlines(inner)),
            }
        }
        out
    }

    /// A picture in a line: SVG in the page, an image as a data URL.
    fn picture(&mut self, file: &str, w: f64, h: f64, above: f64, alt: &str) -> String {
        let Some((mime, data)) = self.flow.files.get(file) else {
            return esc(alt);
        };
        let style = format!(
            "width:{};aspect-ratio:{:.4};vertical-align:{}",
            self.rem(w),
            w / h.max(0.01),
            self.rem(above - h)
        );
        if *mime == "image/svg+xml" {
            self.pictures += 1;
            let svg = inline_svg(data, self.pictures);
            let label = if alt.trim().is_empty() {
                String::new()
            } else {
                format!(" aria-label=\"{}\"", esc(alt.trim()))
            };
            format!("<span class=\"pic\" role=\"img\"{label} style=\"{style}\">{svg}</span>")
        } else {
            format!(
                "<img class=\"pic\" src=\"data:{mime};base64,{}\" alt=\"{}\" style=\"{style}\">",
                base64(data),
                esc(alt)
            )
        }
    }

    fn list(&mut self, labels: &[Label], items: &[Vec<Block>]) -> String {
        let label = labels
            .first()
            .cloned()
            .unwrap_or(Label::Bullet("\u{2022}".into()));
        let (tag, class, start) = self.list_class(&label);
        let start = match start {
            Some(s) if s != 1 => format!(" start=\"{s}\""),
            _ => String::new(),
        };
        let mut out = format!("<{tag} class=\"{class}\"{start}>\n");
        for item in items {
            out.push_str("<li>");
            out.push_str(self.blocks(item, false).trim_end());
            out.push_str("</li>\n");
        }
        let _ = writeln!(out, "</{tag}>");
        out
    }

    /// The element, class and first number of a list with `label`s.
    fn list_class(&mut self, label: &Label) -> (&'static str, String, Option<u32>) {
        let (tag, key, css, start) = match label {
            Label::Number {
                format,
                prefix,
                suffix,
                start,
            } => {
                let style = match format.as_str() {
                    "a" => "lower-alpha",
                    "A" => "upper-alpha",
                    "i" => "lower-roman",
                    "I" => "upper-roman",
                    _ => "decimal",
                };
                let key = format!("n{format}|{prefix}|{suffix}");
                let css = format!(
                    "list-style-type:{style}}}\n.CLASS>li::marker{{content:\"{}\" counter(list-item, {style}) \"{}\\a0\\a0\"",
                    css_str(prefix),
                    css_str(suffix)
                );
                ("ol", key, css, Some(*start))
            }
            Label::Bullet(c) => (
                "ul",
                format!("b{c}"),
                format!("list-style-type:\"{}\\a0\\a0\"", css_str(c)),
                None,
            ),
            Label::Image(file, _) => {
                let url = self
                    .flow
                    .files
                    .get(file)
                    .map(|(m, d)| format!("data:{m};base64,{}", base64(d)))
                    .unwrap_or_default();
                (
                    "ul",
                    format!("i{file}"),
                    format!("list-style-image:url(\"{url}\")"),
                    None,
                )
            }
        };
        let n = self.lists.len();
        let class = self
            .lists
            .entry(key)
            .or_insert_with(|| {
                let class = format!("l{n}");
                let _ = writeln!(
                    self.list_css,
                    ".{class}{{{}}}",
                    css.replace("CLASS", &class)
                );
                class
            })
            .clone();
        (tag, class, start)
    }

    fn table(
        &mut self,
        widths: &[f64],
        margin: Option<f64>,
        header_rows: usize,
        heights: &[Option<f64>],
        rows: &[Vec<crate::flow::Cell>],
    ) -> String {
        let place = match margin {
            Some(m) => format!("margin-left:{}", self.rem(m)),
            None => "margin-left:auto;margin-right:auto".to_owned(),
        };
        // The columns as wide as their cells (in the browser's fonts).
        let _ = widths;
        let mut out = format!("<table style=\"{place}\">\n");
        let header_rows = header_rows.min(rows.len());
        for (k, row) in rows.iter().enumerate() {
            // A longtable's head: repeated on each page when printed.
            if k == 0 && header_rows > 0 {
                out.push_str("<thead>\n");
            }
            if k == header_rows && header_rows > 0 {
                out.push_str("<tbody>\n");
            }
            // A row's height in a table is its least height.
            match heights.get(k).copied().flatten() {
                Some(h) => {
                    let _ = write!(out, "<tr style=\"height:{}\">", self.rem(h));
                }
                None => out.push_str("<tr>"),
            }
            for c in row {
                let mut span = if c.span > 1 {
                    format!(" colspan=\"{}\"", c.span)
                } else {
                    String::new()
                };
                if c.rows > 1 {
                    let _ = write!(span, " rowspan=\"{}\"", c.rows);
                }
                let mut style = String::new();
                for (on, side) in c.rules.iter().zip(["top", "bottom", "left", "right"]) {
                    if *on {
                        let _ = write!(style, "border-{side}:1px solid;");
                    }
                }
                if c.padding != (0.0, 0.0) {
                    let _ = write!(
                        style,
                        "padding-left:{};padding-right:{};",
                        self.rem(c.padding.0),
                        self.rem(c.padding.1)
                    );
                }
                if let Some(bg) = &c.background {
                    let _ = write!(style, "background-color:{bg};");
                }
                let style = if style.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{style}\"")
                };
                let body = self.blocks(&c.blocks, false);
                let _ = write!(out, "<td{span}{style}>{}</td>", body.trim_end());
            }
            out.push_str("</tr>\n");
            if k + 1 == header_rows {
                out.push_str("</thead>\n");
            }
        }
        if header_rows > 0 && header_rows < rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
        out
    }

    /// The fonts, the styles of the paragraphs and text used, the page.
    fn css(&self) -> String {
        let f = self.flow;
        let mut css = String::new();
        for font in &f.fonts {
            let Some((_, data)) = f.files.get(&font.file) else {
                continue;
            };
            let (mime, format) = if font.file.ends_with(".otf") {
                ("font/otf", "opentype")
            } else {
                ("font/ttf", "truetype")
            };
            let _ = writeln!(
                css,
                "@font-face{{font-family:\"{}\";font-weight:{};font-style:{};src:url(data:{mime};base64,{}) format(\"{format}\")}}",
                css_str(&font.family),
                if font.bold { "bold" } else { "normal" },
                if font.italic { "italic" } else { "normal" },
                base64(data)
            );
        }
        // The family of most of the text.
        let body_family = f
            .text_styles
            .iter()
            .filter(|t| {
                t.size.is_some_and(|s| (s - self.base).abs() < 0.01) && !t.bold && !t.italic
            })
            .find_map(|t| t.family.clone());
        let family = |t: &TextStyle| -> Option<String> {
            let name = t.family.as_deref()?;
            let lower = name.to_ascii_lowercase();
            let generic = if t.mono() {
                "monospace"
            } else if lower.contains("sans") || lower.contains("helvet") || lower.contains("arial")
            {
                "sans-serif"
            } else {
                "serif"
            };
            Some(format!("\"{}\",{generic}", css_str(name)))
        };
        let width = self.rem(f.text_width);
        let _ = write!(
            css,
            "html{{font-size:{TEXT_PX}px;-webkit-text-size-adjust:100%}}\n\
             body{{margin:0;background:#fff;color:#000;color-scheme:light}}\n\
             main{{box-sizing:content-box;max-width:{width};margin:0 auto;padding:2.5rem 1rem 4rem;font-family:{};line-height:1.2;text-align:justify;hyphens:auto;-webkit-hyphens:auto;overflow-wrap:break-word}}\n\
             p,h1,h2,h3,h4,h5,h6,figure,figcaption,table,ul,ol{{margin:0;font-size:inherit;font-weight:inherit}}\n\
             h1,h2,h3,h4,h5,h6{{break-after:avoid;hyphens:manual}}\n\
             header{{margin-bottom:1rem}}\n\
             a{{color:inherit;text-decoration-color:#7a8cbf;text-underline-offset:0.15em}}\n\
             a:not([href]){{text-decoration:none}}\n\
             ul,ol{{padding-left:2em}}\n\
             figure{{break-inside:avoid;margin:0.6rem 0}}\n\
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
             .tab{{display:inline-block;width:1.5em}}\n\
             .fnref{{line-height:0}}\n\
             .footnotes{{margin-top:2rem;font-size:0.9rem}}\n\
             .footnotes hr{{width:30%;margin:0 0 0.5rem;border:0;border-top:1px solid}}\n\
             .footnote{{margin-bottom:0.3rem}}\n\
             .footnote .back{{text-decoration:none;margin-right:0.3em}}\n\
             @media (max-width:{}) {{.cols{{column-count:1!important}}}}\n\
             @media print {{main{{max-width:none;padding:0}} .pb{{break-before:page}}}}\n",
            body_family
                .as_ref()
                .and_then(|n| f.text_styles.iter().find(|t| t.family.as_ref() == Some(n)))
                .and_then(family)
                .unwrap_or_else(|| "serif".to_owned()),
            self.rem(f.text_width * 0.9),
        );
        for (k, s) in f.para_styles.iter().enumerate() {
            if !self.used_para[k] {
                continue;
            }
            let mut props = String::new();
            // At most two lines or so: a larger space is between parts
            // TeX put apart (a float at the top of a page, the text below).
            if s.margin_top > 0.0 {
                let top = s.margin_top.min(2.4 * self.base);
                let _ = write!(props, "margin-top:{};", self.rem(top));
            }
            if s.margin_left != 0.0 {
                let _ = write!(props, "margin-left:{};", self.rem(s.margin_left));
            }
            if s.margin_right != 0.0 {
                let _ = write!(props, "margin-right:{};", self.rem(s.margin_right));
            }
            if s.indent != 0.0 {
                let _ = write!(props, "text-indent:{};", self.rem(s.indent));
            }
            let align = match s.align.as_str() {
                "center" => "center",
                "end" | "right" => "right",
                "start" | "left" => "left",
                _ => "justify",
            };
            let _ = write!(props, "text-align:{align};");
            if let Some(l) = s.line
                && !s.line_at_least
            {
                let _ = write!(props, "line-height:{};", self.rem(l));
            }
            // A drop cap: the first letter over its lines, the others
            // beside it (TeX's indent for them is the letter's room).
            if let Some((lines, _)) = s.drop {
                let line = s.line.unwrap_or(1.2 * self.base);
                props = props
                    .split(';')
                    .filter(|p| !p.starts_with("margin-left") && !p.starts_with("text-indent"))
                    .collect::<Vec<_>>()
                    .join(";");
                let _ = writeln!(
                    css,
                    ".p{k}::first-letter{{float:left;font-size:{};line-height:1;margin:0.05em 0.08em 0 0}}",
                    self.rem(lines as f64 * line * 0.95)
                );
            }
            let _ = writeln!(css, ".p{k}{{{props}}}");
        }
        for (k, t) in f.text_styles.iter().enumerate() {
            if !self.used_text[k] {
                continue;
            }
            let mut props = String::new();
            if let Some(fam) = family(t)
                && t.family != body_family
            {
                let _ = write!(props, "font-family:{fam};");
            }
            if let Some(size) = t.size
                && (size - self.base).abs() > 0.01
            {
                let _ = write!(props, "font-size:{};", self.rem(size));
            }
            if let Some(c) = &t.color
                && c != "#000000"
            {
                let _ = write!(props, "color:{c};");
            }
            if t.bold {
                props.push_str("font-weight:bold;");
            }
            if t.italic {
                props.push_str("font-style:italic;");
            }
            if t.small_caps {
                props.push_str("font-variant:small-caps;");
            }
            if t.raise.abs() > 0.01 {
                let _ = write!(props, "vertical-align:{:.3}em;line-height:0;", t.raise);
            }
            if !props.is_empty() {
                let _ = writeln!(css, ".t{k}{{{props}}}");
            }
        }
        css.push_str(&self.list_css);
        css
    }
}

/// An SVG picture to put in the page: its size its box's, its ids its
/// own (prefixed with the picture's number).
fn inline_svg(data: &[u8], k: usize) -> String {
    let s = String::from_utf8_lossy(data);
    let Some(start) = s.find("<svg") else {
        return String::new();
    };
    let s = &s[start..];
    let end = s.find('>').unwrap_or(s.len());
    let mut root = s[..end].to_owned();
    for a in ["width", "height"] {
        let key = format!(" {a}=\"");
        if let Some(p) = root.find(&key) {
            let v0 = p + key.len();
            if let Some(len) = root[v0..].find('"') {
                root.replace_range(v0..v0 + len, "100%");
            }
        }
    }
    let rest = &s[end..];
    let p = format!("i{k}-");
    let rest = rest
        .replace(" id=\"", &format!(" id=\"{p}"))
        .replace("href=\"#", &format!("href=\"#{p}"))
        .replace("url(#", &format!("url(#{p}"));
    let mut out = root;
    out.push_str(&rest);
    out.trim_end().to_owned()
}

/// Text in HTML.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// Text in a CSS string.
fn css_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Data in base64.
pub fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
