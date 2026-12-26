//! The style sheets of the web formats (HTML and EPUB): what they have in
//! common, the fonts and the styles of the paragraphs and of the text.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

use retex_flow::{Align, Line, Resource, TextStyle, fixed_pitch};

use crate::markup::{Markup, Syntax, css_str};

/// The font families of a text style, for CSS: its own and a generic one.
pub fn families(t: &TextStyle) -> Option<String> {
    let name = t.family.as_deref()?;
    let lower = name.to_ascii_lowercase();
    let generic = if fixed_pitch(name) {
        "monospace"
    } else if ["sans", "helvet", "arial", "heros", "adventor"]
        .iter()
        .any(|w| lower.contains(w))
    {
        "sans-serif"
    } else {
        "serif"
    };
    Some(format!("\"{}\",{generic}", css_str(name)))
}

impl Markup<'_> {
    /// The family of most of the text.
    pub fn body_family(&self) -> Option<String> {
        if let Some(m) = self.main {
            return self.flow.text_styles[m].family.clone();
        }
        self.flow
            .text_styles
            .iter()
            .filter(|t| {
                t.size.is_some_and(|s| (s - self.base).abs() < 0.01) && !t.bold && !t.italic
            })
            .find_map(|t| t.family.clone())
    }

    /// The families of the text, for CSS.
    pub fn body_font(&self) -> String {
        let body = self.body_family();
        let styles = &self.flow.text_styles;
        body.as_ref()
            .and_then(|n| styles.iter().find(|t| t.family.as_ref() == Some(n)))
            .and_then(families)
            .unwrap_or_else(|| "serif".to_owned())
    }

    /// Adds the fonts used to the style sheet `css`, and to the files.
    pub fn font_faces(&mut self, css: &mut String) {
        let f = self.flow;
        let body_family = self.body_family();
        // The families of the text written.
        let used: Vec<&str> = f
            .text_styles
            .iter()
            .zip(&self.shown_text)
            .filter(|(_, u)| **u)
            .filter_map(|(t, _)| t.family.as_deref())
            .collect();
        for font in &f.fonts {
            let Some((file, Resource { data, .. })) = font
                .resource
                .as_ref()
                .and_then(|r| f.resources.get_key_value(r))
            else {
                continue;
            };
            if !used.contains(&font.family.as_str()) {
                continue;
            }
            // The glyphs of the characters of the text in the font (the
            // body's font: of all the text, for the navigation and the
            // labels), and of ASCII's, as WOFF.
            let mut chars: BTreeSet<char> = (' '..='~').collect();
            chars.extend(self.chars.get(&font.family).into_iter().flatten());
            if body_family.as_deref() == Some(font.family.as_str()) {
                chars.extend(self.chars.get("").into_iter().flatten());
            }
            // The vowel signs of Indic scripts have parts that are characters
            // of their own: all of a script's.
            let blocks: BTreeSet<u32> = chars
                .iter()
                .map(|c| *c as u32 / 0x80)
                .filter(|b| (0x900 / 0x80..0xe00 / 0x80).contains(b))
                .collect();
            for b in blocks {
                chars.extend((b * 0x80..(b + 1) * 0x80).filter_map(char::from_u32));
            }
            let woff = crate::webfont::subset(data, &chars)
                .or_else(|| Some(data.clone()))
                .and_then(|d| crate::webfont::woff(&d));
            let (name, mime, format, data) = match &woff {
                Some(w) => {
                    let stem = file.rsplit_once('.').map_or(file.as_str(), |s| s.0);
                    (format!("{stem}.woff"), "font/woff", "woff", w)
                }
                None if file.ends_with(".otf") => (file.clone(), "font/otf", "opentype", data),
                None => (file.clone(), "font/ttf", "truetype", data),
            };
            let url = self.assets.url(&name, mime, data);
            // The style sheet is in the files' directory.
            let url = match &self.assets.dir {
                Some(dir) => url
                    .strip_prefix(&format!("{dir}/"))
                    .map_or(url.clone(), str::to_owned),
                None => url,
            };
            let _ = writeln!(
                css,
                "@font-face{{font-family:\"{}\";font-weight:{};font-style:{};src:url({url}) format(\"{format}\")}}",
                css_str(&font.family),
                if font.bold { "bold" } else { "normal" },
                if font.italic { "italic" } else { "normal" },
            );
        }
    }

    /// Adds the styles of the paragraphs used to the style sheet `css`;
    /// `leading`: with the distances of their baselines, and what hangs in
    /// the margin there (not in an EPUB publication). Returns the rules for
    /// narrow screens.
    pub fn para_styles(&mut self, css: &mut String, leading: bool) -> String {
        let f = self.flow;
        let mut narrow = String::new();
        // One rule for the classes of the same look.
        let mut looks: BTreeMap<(usize, Option<usize>), Vec<String>> = BTreeMap::new();
        for ((s, text, _), class) in &self.para_classes {
            let classes = looks.entry((*s, *text)).or_default();
            classes.push(format!(".{class}"));
        }
        for ((style, text), classes) in looks {
            let s = &f.para_styles[style];
            let name = classes.join(",");
            let text_props = text.map(|t| self.text_props(&f.text_styles[t]));
            // (Its lengths are relative to the size of its text.)
            self.em = match (self.syntax, text.and_then(|t| f.text_styles[t].size)) {
                (Syntax::Epub, Some(size)) => size.max(1.0),
                _ => self.base,
            };
            let mut props = String::new();
            // At most two lines or so: a larger space is between parts
            // TeX put apart (a float at the top of a page, the text below).
            if s.margin_top > 0.0 {
                let top = s.margin_top.min(2.4 * self.base);
                let _ = write!(props, "margin-top:{};", self.rem(top));
            }
            // Nothing hangs in the margin of a reading system, which may
            // be narrow.
            let (left, indent) = match leading {
                true => (s.margin_left, s.indent),
                false => {
                    let left = s.margin_left.max(0.0);
                    (left, s.indent.max(-left))
                }
            };
            // (The start of a line from right to left is at the right.)
            let (start, end) = match s.rtl {
                false => ("left", "right"),
                true => ("right", "left"),
            };
            if left != 0.0 {
                let _ = write!(props, "margin-{start}:{};", self.place(left));
            }
            if s.margin_right != 0.0 {
                let _ = write!(props, "margin-{end}:{};", self.place(s.margin_right));
            }
            if indent != 0.0 {
                let _ = write!(props, "text-indent:{};", self.rem(indent));
            }
            let align = match s.align {
                Align::Center => "center",
                Align::End => end,
                Align::Start => start,
                Align::Justify => "justify",
            };
            let _ = write!(props, "text-align:{align};");
            if leading && let Some(Line::Exactly(l)) = s.line {
                let _ = write!(props, "line-height:{};", self.rem(l));
            }
            // A drop cap: the first letter over its lines, the others
            // beside it (TeX's indent for them is the letter's room).
            if let Some(d) = s.drop {
                let line = s.line.map_or(1.2 * self.base, Line::value);
                props = props
                    .split(';')
                    .filter(|p| {
                        !p.starts_with(&format!("margin-{start}")) && !p.starts_with("text-indent")
                    })
                    .collect::<Vec<_>>()
                    .join(";");
                let letter: Vec<String> = classes
                    .iter()
                    .map(|c| format!("{c}::first-letter"))
                    .collect();
                let _ = writeln!(
                    css,
                    "{}{{float:left;font-size:{};line-height:1;margin:0.05em 0.08em 0 0}}",
                    letter.join(","),
                    self.rem(d.lines as f64 * line * 0.95)
                );
            }
            props.push_str(text_props.as_deref().unwrap_or_default());
            let _ = writeln!(css, "{name}{{{}}}", props.trim_end_matches(';'));
            // On a narrow screen, text aligned left (justified, its lines
            // would have wide spaces), and headings whose number hangs
            // in the margin in it.
            let mut small = String::new();
            if align == "justify" {
                let _ = write!(small, "text-align:{start};");
            }
            if s.drop.is_none() && s.margin_left + s.indent < 0.0 {
                let _ = write!(small, "text-indent:{};", self.rem(-s.margin_left));
            }
            if !small.is_empty() {
                let _ = writeln!(narrow, "{name}{{{}}}", small.trim_end_matches(';'));
            }
        }
        self.em = self.base;
        narrow
    }

    /// Adds the styles of the text used to the style sheet `css`.
    pub fn text_styles(&self, css: &mut String) {
        for (s, class) in &self.text_classes {
            let props = self.text_props(&self.flow.text_styles[*s]);
            let _ = writeln!(css, ".{class}{{{}}}", props.trim_end_matches(';'));
        }
        css.push_str(".small-caps{font-variant:small-caps}\n");
    }

    /// What sets text of style `t` apart from the main text, in CSS.
    pub fn text_props(&self, t: &TextStyle) -> String {
        let body_family = self.body_family();
        let mut props = String::new();
        if let Some(fam) = families(t)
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
        if t.underline {
            props.push_str("text-decoration:underline;");
        }
        if let Some(b) = &t.border {
            let size = t.size.unwrap_or(self.base).max(1.0);
            if b.width > 0.0 {
                let width = self.inside(b.width.max(0.75), size);
                let _ = write!(props, "border:{width} solid {};", b.color);
            }
            // Its line is taller, so that the frames of two lines do
            // not overlap.
            let line = 1.2 + 2.0 * (b.width + b.padding) / size;
            let _ = write!(
                props,
                "padding:{};line-height:{line:.2};",
                self.inside(b.padding, size)
            );
            if let Some(back) = &b.background {
                let _ = write!(props, "background-color:{back};");
            }
        }
        if t.raise.abs() > 0.01 {
            let _ = write!(props, "vertical-align:{:.3}em;line-height:0;", t.raise);
        }
        props
    }

    /// The style sheet of the simple layout. The fonts, the sizes and the
    /// colours are the reader's; the classes are named after what they are
    /// for, so that another style sheet can set them.
    pub fn simple_sheet(&self) -> String {
        let mut css = String::new();
        if self.syntax == Syntax::Html {
            css.push_str(SIMPLE_PAGE);
        }
        css.push_str(match self.indented {
            true => "p{margin:0;text-indent:1.2em}\n",
            false => "p{margin:0.6em 0;text-indent:0}\n",
        });
        css.push_str(SIMPLE);
        css
    }
}

/// The page of the simple layout in a browser.
const SIMPLE_PAGE: &str = "\
    body{margin:0;line-height:1.45}\n\
    main{max-width:38em;margin:0 auto;padding:2em 1em 4em;overflow-wrap:break-word}\n\
    table{display:block;max-width:100%;overflow-x:auto}\n";

/// The simple layout, in a browser and in a reading system (which may know
/// neither flexible boxes nor `break-inside`).
const SIMPLE: &str = "\
    .first,.continued,.center,.right,.equation,.subtitle,.author,.date,.caption{text-indent:0}\n\
    td p,li p,figure p,blockquote p,.box p,.footnote p,.toc p{text-indent:0}\n\
    .space-above{margin-top:1.2em;text-indent:0}\n\
    h1,h2,h3,h4,h5,h6{text-align:left;text-indent:0;hyphens:none;page-break-after:avoid;break-after:avoid}\n\
    header{margin-bottom:2em;text-align:center}\n\
    .title,.center,.abstract-title{text-align:center}\n\
    .right{text-align:right}\n\
    p.center,p.center+p{margin-top:0.6em}\n\
    p.center.next{margin-top:0}\n\
    .abstract-title{font-weight:bold;text-indent:0}\n\
    .abstract{margin:1em 2em}\n\
    .quotation{margin-left:2em;margin-right:2em}\n\
    blockquote{margin:0.8em 2em}\n\
    .small-caps{font-variant:small-caps}\n\
    ul,ol{margin:0.6em 0;padding-left:2em}\n\
    figure{margin:1em 0;text-align:center;page-break-inside:avoid;break-inside:avoid}\n\
    figcaption,.caption{margin-top:0.5em;font-size:0.9em;text-align:center}\n\
    .pic{display:inline-block;max-width:100%;height:auto;line-height:0;text-indent:0}\n\
    .pic>svg{display:block;width:100%;height:100%;overflow:visible}\n\
    pre{margin:0.8em 0;font-size:0.85em;white-space:pre-wrap;overflow-wrap:anywhere;text-align:left;text-indent:0;hyphens:none}\n\
    code{hyphens:none}\n\
    table{margin:0.8em auto;border-collapse:collapse;text-indent:0}\n\
    td{padding:0.2em 0.5em;vertical-align:top;text-align:left}\n\
    td.center{text-align:center}\n\
    td.right{text-align:right}\n\
    .rule-top{border-top:1px solid}\n\
    .rule-bottom{border-bottom:1px solid}\n\
    .rule-left{border-left:1px solid}\n\
    .rule-right{border-right:1px solid}\n\
    .box,.framed{margin:0.8em 0;padding:0.5em;border:1px solid}\n\
    .box-title{margin-bottom:0.4em;font-weight:bold}\n\
    .equation{margin:0.6em 0;text-align:center}\n\
    .eq{display:table;width:100%;text-indent:0}\n\
    .eq>span{display:table-cell;vertical-align:middle;text-align:center}\n\
    .eq>span:first-child{width:12%}\n\
    .eq>span:last-child{width:12%;text-align:right;white-space:nowrap}\n\
    .tabs{text-indent:0}\n\
    .tabs>.fill+span{float:right}\n\
    .tab{display:inline-block;width:1.5em}\n\
    .toc-2{margin-left:1.5em}\n\
    .toc-3{margin-left:3em}\n\
    .toc-4{margin-left:4.5em}\n\
    .fnref{line-height:0}\n\
    .footnotes{margin-top:2em;font-size:0.9em}\n\
    .footnotes hr{width:30%;margin:0 0 0.5em;border:0;border-top:1px solid}\n\
    .footnote{margin-bottom:0.3em}\n\
    math{text-indent:0;hyphens:none}\n";

/// The style sheet `css` without the rules for elements and classes that
/// none of `pages` has.
pub fn pruned(css: &str, pages: &[&str]) -> String {
    let mut used: HashSet<String> = ["html", "body", "main"].map(str::to_owned).into();
    for tag in pages.iter().flat_map(|p| p.split('<').skip(1)) {
        let tag = tag.split('>').next().unwrap_or_default();
        let name = tag.split([' ', '/', '\n']).next().unwrap_or_default();
        if !name.is_empty() && !used.contains(name) {
            used.insert(name.to_owned());
        }
        if tag.contains(" dir=\"rtl\"") {
            used.insert("[dir=rtl]".to_owned());
        }
        let classes = tag
            .split_once(" class=\"")
            .and_then(|(_, c)| c.split('"').next());
        for c in classes.unwrap_or_default().split_whitespace() {
            used.insert(format!(".{c}"));
        }
    }
    let mut out = String::with_capacity(css.len());
    prune(css, &used, &mut out);
    out
}

/// Adds the rules of `css` for what is `used` to `out`.
fn prune(css: &str, used: &HashSet<String>, out: &mut String) {
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim();
        // Up to the brace that closes it.
        let mut depth = 0;
        let close = rest[open..].find(|c| {
            depth += match c {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            depth == 0
        });
        let end = close.map_or(rest.len(), |c| open + c);
        let body = &rest[open + 1..end];
        rest = rest.get(end + 1..).unwrap_or_default();
        if head.starts_with('@') {
            let mut inner = String::new();
            prune(body, used, &mut inner);
            if !inner.is_empty() {
                let _ = writeln!(out, "{head}{{\n{inner}}}");
            }
            continue;
        }
        let kept: Vec<&str> = head
            .split(',')
            .map(str::trim)
            .filter(|s| selected(s, used))
            .collect();
        if !kept.is_empty() && !body.trim().is_empty() {
            let _ = writeln!(out, "{}{{{}}}", kept.join(","), body.trim());
        }
    }
}

/// Whether the elements and classes of `selector` are all `used`.
fn selected(selector: &str, used: &HashSet<String>) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let mut rest = selector;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let len = match c {
            // (`:not(...)`, `::before`)
            ':' => {
                let name = after.trim_start_matches(':');
                let name = name.trim_start_matches(word);
                match name.strip_prefix('(').and_then(|a| a.split_once(')')) {
                    Some((_, end)) => rest.len() - end.len(),
                    None => rest.len() - name.len(),
                }
            }
            '[' => {
                let end = rest.find(']').map_or(rest.len(), |e| e + 1);
                if &rest[..end] == "[dir=rtl]" && !used.contains("[dir=rtl]") {
                    return false;
                }
                end
            }
            '.' => {
                let end = 1 + after.find(|c| !word(c)).unwrap_or(after.len());
                if !used.contains(&rest[..end]) {
                    return false;
                }
                end
            }
            c if c.is_ascii_alphabetic() => {
                let end = rest.find(|c| !word(c)).unwrap_or(rest.len());
                if !used.contains(&rest[..end]) {
                    return false;
                }
                end
            }
            c => c.len_utf8(),
        };
        rest = &rest[len..];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_of_what_is_there() {
        let css = "p,h1{margin:0}\n.a>:first-child{x:y}\n.b{x:y}\na:not([href]){c:d}\n\
                   ul[dir=rtl]{e:f}\n@media print {.a{g:h} .b{i:j}}\n@media screen {.b{k:l}}\n";
        let pages = [
            "<p class=\"c a\">x</p>",
            "<ul><li><a id=\"z\"></a></li></ul>",
        ];
        assert_eq!(
            pruned(css, &pages),
            "p{margin:0}\n.a>:first-child{x:y}\na:not([href]){c:d}\n@media print{\n.a{g:h}\n}\n"
        );
    }
}
