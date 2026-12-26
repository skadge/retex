//! The style sheets of the web formats (HTML and EPUB): what they have in
//! common, the fonts and the styles of the paragraphs and of the text.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use retex_flow::{Align, Line, Resource, TextStyle, fixed_pitch};

use crate::markup::{Markup, css_str};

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
            .zip(&self.used_text)
            .filter(|(_, u)| **u)
            .filter_map(|(t, _)| t.family.as_deref())
            .collect();
        // The characters of the lists' labels.
        let labels: BTreeSet<char> = self.list_css.chars().collect();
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
                chars.extend(&labels);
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
    pub fn para_styles(&self, css: &mut String, leading: bool) -> String {
        let f = self.flow;
        let mut narrow = String::new();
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
                let _ = writeln!(
                    css,
                    ".p{k}::first-letter{{float:left;font-size:{};line-height:1;margin:0.05em 0.08em 0 0}}",
                    self.rem(d.lines as f64 * line * 0.95)
                );
            }
            let _ = writeln!(css, ".p{k}{{{props}}}");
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
                let _ = writeln!(narrow, ".p{k}{{{small}}}");
            }
        }
        narrow
    }

    /// Adds the styles of the text used to the style sheet `css`.
    pub fn text_styles(&self, css: &mut String) {
        let f = self.flow;
        let body_family = self.body_family();
        for (k, t) in f.text_styles.iter().enumerate() {
            if !self.used_text[k] {
                continue;
            }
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
            if !props.is_empty() {
                let _ = writeln!(css, ".t{k}{{{props}}}");
            }
        }
    }
}
