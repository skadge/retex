//! The Markdown front end: the flowing document ([`retex_flow::Flow`]) as
//! CommonMark with GitHub's extensions (tables, footnotes). Headings are
//! headings (the title the first level), lists lists, tables pipe
//! tables, footnotes footnotes; bold, italic and typewriter text are
//! emphasis, strong emphasis and code; references are links to the
//! labels' anchors. Pictures (formulas, TikZ pictures, PDF figures)
//! become PNG files, images keep theirs, in a directory beside the
//! document.

use std::collections::HashMap;
use std::fmt::Write as _;

use resvg::{tiny_skia, usvg};

use crate::groups::blank_lines;
use crate::headings::line_text;
use crate::markup::esc;
use retex_flow::{
    Block, Flow, Group, GroupKind, Heading, Inline, Label, List, Para, Picture, Resource, Role,
    Table, plain,
};

/// Pictures are drawn at this many pixels per CSS pixel.
const SCALE: f32 = 2.0;

/// A Markdown document and the files it refers to (name in the media
/// directory, data).
pub struct Markdown {
    pub text: String,
    pub files: Vec<(String, Vec<u8>)>,
}

/// Writes `flow` as Markdown, its pictures in directory `media` (a name
/// relative to the document).
pub fn write(flow: &Flow, media: &str) -> Markdown {
    let titled = flow
        .blocks
        .iter()
        .any(|b| matches!(b, Block::Para(p) if p.role == Role::Title));
    let mut m = Md {
        flow,
        media: media.trim_end_matches('/').to_owned(),
        files: Vec::new(),
        written: HashMap::new(),
        notes: Vec::new(),
        shift: usize::from(titled),
        title_seen: false,
    };
    let mut text = m.blocks(&flow.blocks);
    for (k, body) in m.notes.iter().enumerate() {
        let mut lines = body.trim_end().lines();
        let _ = write!(text, "\n[^{}]: {}", k + 1, lines.next().unwrap_or(""));
        for l in lines {
            text.push('\n');
            if !l.is_empty() {
                text.push_str("    ");
                text.push_str(l);
            }
        }
        text.push('\n');
    }
    let text = text.trim().to_owned() + "\n";
    Markdown {
        text,
        files: m.files,
    }
}

/// Verbatim lines as a fenced block of code.
fn code(blocks: &[Block], flow: &Flow) -> String {
    let blank = blank_lines(blocks, &flow.para_styles, &flow.text_styles);
    let text = |i: &Inline| match i {
        Inline::Tab => "  ".to_owned(),
        i => line_text(std::slice::from_ref(i)),
    };
    let lines: Vec<String> = blocks
        .iter()
        .zip(blank)
        .map(|(b, blank)| match b {
            Block::Para(p) => {
                let line = p.content.iter().map(text).collect::<String>();
                "\n".repeat(blank.unwrap_or(0)) + line.trim_end()
            }
            _ => String::new(),
        })
        .map(|l| l.replace('\u{a0}', " "))
        .collect();
    // A fence longer than those in the text.
    let ticks = lines
        .iter()
        .flat_map(|l| l.split(|c| c != '`'))
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat((ticks + 1).max(3));
    format!("{fence}\n{}\n{fence}", lines.join("\n"))
}

struct Md<'a> {
    flow: &'a Flow,
    media: String,
    files: Vec<(String, Vec<u8>)>,
    /// The file each picture became, and its size in CSS pixels.
    written: HashMap<String, (String, Option<(u32, u32)>)>,
    notes: Vec<String>,
    /// Headings are this many levels below the title.
    shift: usize,
    title_seen: bool,
}

/// A piece of a line, for emphasis.
struct Piece {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    raise: i8,
}

impl Md<'_> {
    /// Blocks, separated by blank lines.
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let mut out = String::new();
        let mut list = false;
        for b in blocks {
            let s = self.block(b);
            if s.trim().is_empty() {
                continue;
            }
            // Two lists in a row: CommonMark would join them, unless
            // something is between them.
            let is_list = matches!(b, Block::List(..));
            if list && is_list {
                out.push_str("<!-- -->\n\n");
            }
            list = is_list;
            out.push_str(s.trim_end_matches('\n'));
            out.push_str("\n\n");
        }
        out
    }

    fn block(&mut self, b: &Block) -> String {
        match b {
            Block::Para(Para {
                role, content: l, ..
            }) => {
                if *role == Role::Title {
                    let t = self.inlines(l, false).replace("\\\n", " ");
                    if self.title_seen {
                        return t;
                    }
                    self.title_seen = true;
                    return format!("# {}", t.trim());
                }
                // A picture alone: an image of its own.
                let text = self.inlines(l, true);
                guard_start(text.trim())
            }
            Block::Heading(Heading {
                level, content: l, ..
            }) => {
                let level = (level + self.shift).clamp(1, 6);
                let t = self.inlines(l, false).replace("\\\n", " ");
                format!("{} {}", "#".repeat(level), t.trim())
            }
            Block::List(l) => self.list(l),
            Block::Table(t) => self.table(t),
            Block::Group(Group { kind, blocks }) => match kind {
                GroupKind::Quotation => {
                    let text = self.blocks(blocks);
                    let quoted = text.trim_end().lines().map(|l| match l {
                        "" => ">".to_owned(),
                        l => format!("> {l}"),
                    });
                    quoted.collect::<Vec<_>>().join("\n")
                }
                GroupKind::Code => code(blocks, self.flow),
                _ => self.blocks(blocks),
            },
        }
    }

    fn list(&mut self, list: &List) -> String {
        let mut out = String::new();
        let (ordered, mut n) = match self.flow.levels(list).first().map(|l| &l.label) {
            Some(Label::Number { start, .. }) => (true, *start),
            _ => (false, 1),
        };
        // (A letter as a bullet, `\item[x]`, is text.)
        let letter = match self.flow.levels(list).first().map(|l| &l.label) {
            Some(Label::Bullet(b)) if b.chars().all(char::is_alphanumeric) => format!("{b} "),
            _ => String::new(),
        };
        let tight = list.items.iter().all(|i| {
            let rest = i.blocks.iter().skip(1);
            rest.into_iter().all(|b| matches!(b, Block::List(..)))
        });
        for item in &list.items {
            n = item.value.unwrap_or(n);
            let marker = if ordered {
                format!("{n}. ")
            } else {
                "- ".to_owned()
            };
            n += 1;
            let body = letter.clone() + &self.blocks(&item.blocks);
            let body = if tight {
                body.replace("\n\n", "\n")
            } else {
                body
            };
            let indent = " ".repeat(marker.len());
            let mut lines = body.trim_end().lines();
            out.push_str(&marker);
            out.push_str(lines.next().unwrap_or(""));
            out.push('\n');
            for l in lines {
                if !l.is_empty() {
                    out.push_str(&indent);
                    out.push_str(l);
                }
                out.push('\n');
            }
            if !tight {
                out.push('\n');
            }
        }
        out
    }

    fn table(&mut self, table: &Table) -> String {
        let rows = &table.rows;
        let n = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.columns).sum::<usize>())
            .max()
            .unwrap_or(0)
            .max(table.columns.len())
            .max(1);
        let mut out = String::new();
        for (k, row) in rows.iter().enumerate() {
            let mut cells: Vec<String> = Vec::new();
            for c in &row.cells {
                let text = self.blocks(&c.blocks);
                let text = text
                    .trim()
                    .replace("\\\n", "<br>")
                    .replace("\n\n", "<br>")
                    .replace('\n', " ")
                    .replace('|', "\\|");
                cells.push(text);
                for _ in 1..c.columns {
                    cells.push(String::new());
                }
            }
            cells.resize(n, String::new());
            let _ = writeln!(out, "| {} |", cells.join(" | "));
            if k == 0 {
                let _ = writeln!(out, "|{}", "---|".repeat(n));
            }
        }
        out
    }

    /// Some inlines as Markdown; `emphasis`: bold and italic text marked
    /// (not in headings).
    fn inlines(&mut self, l: &[Inline], emphasis: bool) -> String {
        let l = &plain(l)[..];
        let mut out = String::new();
        let mut pieces: Vec<Piece> = Vec::new();
        let only_picture = l.iter().filter(|i| !matches!(i, Inline::Anchor(_))).count() == 1
            && matches!(
                l.iter().find(|i| !matches!(i, Inline::Anchor(_))),
                Some(Inline::Picture(_))
            );
        for i in l {
            match i {
                Inline::Text(t, s) => {
                    let st = &self.flow.text_styles[*s];
                    pieces.push(Piece {
                        text: t.clone(),
                        bold: emphasis && st.strong(),
                        italic: emphasis && st.emphasis(),
                        code: self.flow.fixed(*s),
                        raise: if st.raise > 0.05 {
                            1
                        } else if st.raise < -0.05 {
                            -1
                        } else {
                            0
                        },
                    });
                }
                other => {
                    flush(&mut pieces, &mut out);
                    match other {
                        Inline::Link(to, inner) => {
                            let href = to.href();
                            let inner = self.inlines(inner, emphasis);
                            let href = if href.contains([' ', '(', ')']) {
                                format!("<{href}>")
                            } else {
                                href.into_owned()
                            };
                            // (Its spaces around it.)
                            let text = inner.trim_start();
                            out.push_str(&inner[..inner.len() - text.len()]);
                            let _ = write!(out, "[{}]({href})", text.trim_end());
                            out.push_str(&text[text.trim_end().len()..]);
                        }
                        Inline::Picture(p) => out.push_str(&self.picture(p, only_picture)),
                        Inline::Page(_) => {}
                        Inline::Note(n) => {
                            let body = self.blocks(&n.blocks);
                            self.notes.push(body);
                            let _ = write!(out, "[^{}]", self.notes.len());
                        }
                        Inline::Anchor(name) => {
                            let _ = write!(out, "<a id=\"{}\"></a>", esc(name));
                        }
                        Inline::Formula(_) => {} // (shown: `with_shown_formulas`)
                        Inline::Break => out.push_str("\\\n"),
                        Inline::Tab => out.push(' '),
                        Inline::Field(_, inner) => out.push_str(&self.inlines(inner, emphasis)),
                        Inline::Text(..) => {}
                    }
                }
            }
        }
        flush(&mut pieces, &mut out);
        out
    }

    /// A picture: a PNG file of an SVG one, an image's file.
    fn picture(&mut self, p: &Picture, alone: bool) -> String {
        let (file, w, h) = (p.resource.as_str(), p.width, p.height);
        let alt = p.text().split_whitespace().collect::<Vec<_>>().join(" ");
        // A formula of one letter: the letter; a drawn symbol: the symbol.
        let mut letters = alt.chars();
        if let (Some(c), None) = (letters.next(), letters.next())
            && (c.is_alphabetic() || !c.is_ascii() && !c.is_control())
            && self
                .flow
                .resources
                .get(file)
                .is_some_and(|r| r.media_type == "image/svg+xml")
        {
            return match c.is_alphabetic() {
                true => format!("*{c}*"),
                false => c.to_string(),
            };
        }
        if !self.written.contains_key(file) {
            let Some(Resource {
                media_type: mime,
                data,
            }) = self.flow.resources.get(file)
            else {
                return md_escape(&alt);
            };
            let n = self.files.len() + 1;
            let written = if *mime == "image/svg+xml" {
                match png(data) {
                    Some((png, size)) => {
                        let name = format!("picture{n}.png");
                        self.files.push((name.clone(), png));
                        (name, Some(size))
                    }
                    None => return md_escape(&alt),
                }
            } else {
                let ext = file.rsplit('.').next().unwrap_or("png");
                let name = format!("image{n}.{ext}");
                self.files.push((name.clone(), data.clone()));
                (name, None)
            };
            self.written.insert(file.to_owned(), written);
        }
        let (name, size) = self.written[file].clone();
        let path = format!("{}/{name}", self.media);
        match size {
            // An image alone: Markdown's.
            None if alone => format!("![{}]({path})", md_escape(&alt)),
            _ => {
                let (pw, ph) = size.unwrap_or((
                    (w * 4.0 / 3.0).round() as u32,
                    (h * 4.0 / 3.0).round() as u32,
                ));
                format!(
                    "<img src=\"{}\" alt=\"{}\" width=\"{pw}\" height=\"{ph}\">",
                    esc(&path),
                    esc(&alt)
                )
            }
        }
    }
}

/// The pieces of text so far, with their emphasis.
fn flush(pieces: &mut Vec<Piece>, out: &mut String) {
    // The TeX and LaTeX logos: their raised and lowered letters are
    // letters of the word.
    for k in 1..pieces.len().saturating_sub(1) {
        let (prev, next) = (&pieces[k - 1], &pieces[k + 1]);
        if prev.raise != 0 || next.raise != 0 {
            continue;
        }
        let cur = &pieces[k];
        let letter = if cur.text == "E"
            && cur.raise < 0
            && prev.text.ends_with('T')
            && next.text.starts_with('X')
        {
            "e"
        } else if cur.text == "A"
            && cur.raise > 0
            && prev.text.ends_with('L')
            && next.text.starts_with('T')
        {
            "a"
        } else {
            continue;
        };
        pieces[k].text = letter.to_owned();
        pieces[k].raise = 0;
    }
    let mut k = 0;
    while k < pieces.len() {
        let p = &pieces[k];
        let mut text = String::new();
        let mut j = k;
        while j < pieces.len()
            && pieces[j].bold == p.bold
            && pieces[j].italic == p.italic
            && pieces[j].code == p.code
            && pieces[j].raise == p.raise
        {
            text.push_str(&pieces[j].text);
            j += 1;
        }
        let lead = &text[..text.len() - text.trim_start().len()];
        let trail = &text[text.trim_end().len()..];
        let core = text.trim();
        if core.is_empty() {
            out.push_str(if text.is_empty() { "" } else { " " });
            k = j;
            continue;
        }
        let mut body = if p.code {
            let ticks = if core.contains('`') { "``" } else { "`" };
            format!("{ticks}{core}{ticks}")
        } else {
            md_escape(core)
        };
        if !p.code {
            body = match (p.bold, p.italic) {
                (true, true) => format!("***{body}***"),
                (true, false) => format!("**{body}**"),
                (false, true) => format!("*{body}*"),
                _ => body,
            };
        }
        body = match p.raise {
            1 => format!("<sup>{body}</sup>"),
            -1 => format!("<sub>{body}</sub>"),
            _ => body,
        };
        out.push_str(if lead.is_empty() { "" } else { " " });
        out.push_str(&body);
        out.push_str(if trail.is_empty() { "" } else { " " });
        k = j;
    }
    pieces.clear();
}

/// Text in Markdown: the characters that would mark it up escaped.
fn md_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' => {
                out.push('\\');
                out.push(c);
            }
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            c => out.push(c),
        }
    }
    out
}

/// A paragraph that does not start a list, a quote or a heading.
fn guard_start(s: &str) -> String {
    let mut chars = s.chars();
    let first = chars.next();
    let numbered = {
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        !digits.is_empty()
            && matches!(s[digits.len()..].chars().next(), Some('.' | ')'))
            && s[digits.len() + 1..].starts_with([' ', '\t'])
    };
    if matches!(first, Some('-' | '+' | '=') if chars.next().is_none_or(|c| c == ' ')) || numbered {
        let at = s.find(['.', ')']).filter(|_| numbered).unwrap_or(0);
        if numbered {
            return format!("{}\\{}", &s[..at], &s[at..]);
        }
        return format!("\\{s}");
    }
    s.to_owned()
}

/// An SVG picture as a PNG image, on white, and its size in CSS pixels.
fn png(svg: &[u8]) -> Option<(Vec<u8>, (u32, u32))> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size().to_int_size();
    let scaled = size.scale_by(SCALE)?;
    let mut pixmap = tiny_skia::Pixmap::new(scaled.width(), scaled.height())?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(SCALE, SCALE),
        &mut pixmap.as_mut(),
    );
    Some((pixmap.encode_png().ok()?, (size.width(), size.height())))
}
