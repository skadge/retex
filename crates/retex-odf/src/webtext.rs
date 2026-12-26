//! The text of the web formats: which runs have an element or a class of
//! their own. The main text has none, and what differs from it only by
//! being emphasised is `em` or `strong`.

use retex_flow::{Block, Flow, Inline, TextId, TextStyle, fixed_pitch};

use crate::markup::{Layout, Markup, Syntax, esc};

/// The style of most of the document's characters.
pub fn main_style(flow: &Flow) -> Option<TextId> {
    let mut count = vec![0usize; flow.text_styles.len()];
    let mut blocks: Vec<Block> = flow.blocks.clone();
    retex_flow::each_line(&mut blocks, &mut |l| {
        each_text(l, &mut |t, s| {
            count[s] += t.chars().filter(|c| !c.is_whitespace()).count();
        });
    });
    let most = (0..count.len()).rev().max_by_key(|&s| count[s])?;
    (count[most] > 0).then_some(most)
}

/// Calls `f` with each text of `l`, also those in links and fields.
fn each_text(l: &[Inline], f: &mut dyn FnMut(&str, TextId)) {
    for i in l {
        match i {
            Inline::Text(t, s) => f(t, *s),
            Inline::Link(_, inner) | Inline::Field(_, inner) => each_text(inner, f),
            _ => {}
        }
    }
}

/// `s`, with the emphasis of `like`.
fn emphasised_as(s: &TextStyle, like: &TextStyle) -> TextStyle {
    TextStyle {
        bold: like.bold,
        italic: like.italic,
        small_caps: like.small_caps,
        ..s.clone()
    }
}

/// Whether `s` is `around` with more emphasis.
fn emphasises(around: &TextStyle, s: &TextStyle) -> bool {
    emphasised_as(s, around) == *around
        && s.bold >= around.bold
        && s.italic >= around.italic
        && s.small_caps >= around.small_caps
}

/// `text` in the elements `tags` (the innermost last), the spaces at its
/// ends outside them.
fn wrapped(text: &str, tags: &[(&str, &str)]) -> String {
    let inner = text.trim_matches(' ');
    if tags.is_empty() || inner.is_empty() {
        return esc(text);
    }
    let start = text.len() - text.trim_start_matches(' ').len();
    let mut out = text[..start].to_owned();
    for (tag, class) in tags {
        match class.is_empty() {
            true => out.push_str(&format!("<{tag}>")),
            false => out.push_str(&format!("<{tag} class=\"{class}\">")),
        }
    }
    out.push_str(&esc(inner));
    for (tag, _) in tags.iter().rev() {
        out.push_str(&format!("</{tag}>"));
    }
    out.push_str(&text[start + inner.len()..]);
    out
}

impl Markup<'_> {
    /// Text `t` of style `s`.
    pub fn text(&mut self, t: &str, s: TextId) -> String {
        let flow = self.flow;
        let style = &flow.text_styles[s];
        // (The fonts embedded are those of the text.)
        for of in [style.family.as_deref().unwrap_or_default(), ""] {
            let chars = self.chars.entry(of.to_owned()).or_default();
            chars.extend(t.chars());
        }
        self.shown_text[s] = true;
        let around = self.around.or(self.main).map(|a| &flow.text_styles[a]);
        if self.layout == Layout::Simple {
            return wrapped(
                t,
                &simple_tags(style, around.unwrap_or(&TextStyle::default())),
            );
        }
        if self.around == Some(s) || self.around.is_none() && self.text_props(style).is_empty() {
            return esc(t);
        }
        if let Some(around) = around
            && emphasises(around, style)
        {
            let mut tags = Vec::new();
            if style.bold && !around.bold {
                tags.push(("strong", ""));
            }
            if style.italic && !around.italic {
                tags.push(("em", ""));
            }
            if style.small_caps && !around.small_caps {
                tags.push(("span", "small-caps"));
            }
            return wrapped(t, &tags);
        }
        let class = self.text_class(s);
        // (A frame and an underline have the spaces in them.)
        match style.border.is_some() || style.underline {
            true => format!("<span class=\"{class}\">{}</span>", esc(t)),
            false => wrapped(t, &[("span", class.as_str())]),
        }
    }

    /// The class of the runs of style `s`, named after what differs from
    /// the main text.
    fn text_class(&mut self, s: TextId) -> String {
        if let Some(c) = self.text_classes.get(&s) {
            return c.clone();
        }
        let t = &self.flow.text_styles[s];
        let size = t.size.unwrap_or(self.base);
        let name = if t.border.is_some() {
            "framed-text"
        } else if t.raise > 0.01 {
            "raised"
        } else if t.raise < -0.01 {
            "lowered"
        } else if t.family.as_deref().is_some_and(fixed_pitch) {
            "code"
        } else if t.small_caps {
            "small-caps"
        } else if size < self.base - 0.01 {
            "small"
        } else if size > self.base + 0.01 {
            "large"
        } else if t.color.as_deref().is_some_and(|c| c != "#000000") {
            "coloured"
        } else {
            "text"
        };
        let class = self.new_class(name);
        self.text_classes.insert(s, class.clone());
        class
    }

    /// The style of the text of line `l`, if its element can have it: that
    /// of all its text but for emphasis. `None` for the main text.
    pub fn line_style(&self, l: &[Inline]) -> Option<TextId> {
        let styles = &self.flow.text_styles;
        let mut first = None;
        let mut same = true;
        each_text(l, &mut |t, s| {
            if t.trim().is_empty() {
                return;
            }
            let of = *first.get_or_insert(s);
            same &= of == s || emphasises(&styles[of], &styles[s]);
        });
        let s = first?;
        let own = styles[s].border.is_some() || styles[s].underline || styles[s].raise != 0.0;
        (same && !own && !self.text_props(&styles[s]).is_empty()).then_some(s)
    }

    /// Writes with `f` what is in text of style `around` (the main text's
    /// if `None`).
    pub fn within<T>(&mut self, around: Option<TextId>, f: impl FnOnce(&mut Self) -> T) -> T {
        // (The lengths of an EPUB are relative to the size of the text
        // around them, but the simple layout leaves that to the reader.)
        let size = around.and_then(|s| self.flow.text_styles[s].size);
        let em = match (self.syntax, self.layout) {
            (Syntax::Epub, Layout::Accurate) => size.unwrap_or(self.base).max(1.0),
            _ => self.base,
        };
        let saved = (self.around, self.em);
        (self.around, self.em) = (around, em);
        let out = f(self);
        (self.around, self.em) = saved;
        out
    }
}

/// The style of the first text of `l`: a heading's.
pub fn first_style(l: &[Inline]) -> Option<TextId> {
    let mut first = None;
    each_text(l, &mut |t, s| {
        if !t.trim().is_empty() {
            first.get_or_insert(s);
        }
    });
    first
}

/// The simple layout: the elements of a text of style `s` in one of style
/// `around`. Fonts, sizes and colours are left to the style sheet.
fn simple_tags(s: &TextStyle, around: &TextStyle) -> Vec<(&'static str, &'static str)> {
    let fixed = |t: &TextStyle| t.family.as_deref().is_some_and(fixed_pitch);
    let mut tags = Vec::new();
    if s.strong() && !around.strong() {
        tags.push(("strong", ""));
    }
    if s.emphasis() != around.emphasis() {
        tags.push(("em", ""));
    }
    if s.underline {
        tags.push(("u", ""));
    }
    if fixed(s) && !fixed(around) {
        tags.push(("code", ""));
    }
    if s.small_caps && !around.small_caps {
        tags.push(("span", "small-caps"));
    }
    // (The letters of TeX's logo are not smaller, or raised less.)
    let smaller = matches!((s.size, around.size), (Some(a), Some(b)) if a < 0.9 * b);
    if smaller && s.raise > 0.25 {
        tags.push(("sup", ""));
    } else if smaller && s.raise < -0.1 {
        tags.push(("sub", ""));
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_are_outside_the_elements() {
        let em = [("em", "")];
        assert_eq!(wrapped(" a & b ", &em), " <em>a &amp; b</em> ");
        assert_eq!(wrapped(" ", &em), " ");
        assert_eq!(
            wrapped("a", &[("strong", ""), ("span", "small-caps")]),
            "<strong><span class=\"small-caps\">a</span></strong>"
        );
    }

    #[test]
    fn emphasis() {
        let text = TextStyle::default();
        let bold = TextStyle {
            bold: true,
            ..text.clone()
        };
        assert!(emphasises(&text, &bold));
        assert!(!emphasises(&bold, &text));
        let large = TextStyle {
            size: Some(20.0),
            ..bold.clone()
        };
        assert!(!emphasises(&text, &large));
    }
}
