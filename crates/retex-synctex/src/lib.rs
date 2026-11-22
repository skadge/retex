//! Reads SyncTeX data (`-synctex`, `man 5 synctex`) in both directions:
//! from a source line to the rectangles of the PDF where its text is
//! ([`Synctex::forward`]), and from a point of a PDF page to the source
//! line that made it ([`Synctex::inverse`]).
//!
//! Positions are PDF points with the origin at the top left corner of
//! the page, and pages are numbered from 0. File names are those of the
//! document: SyncTeX names an input file `<directory>/./<name>`, where
//! the directory is the one the engine ran in, and `<name>` is the file
//! as the document named it; that part is used. Files named with an
//! absolute path (those of the TeX tree) keep it. A file that a retex
//! worker overlaid (`.retex/overlay/<job>/<name>`, an unsaved buffer of
//! an editor) is named `<name>`, as the project's file it stands for.
//!
//! The heuristics are those of retex's browser editor:
//!
//! * from the PDF, the line box (an hbox record) under the point, else
//!   the nearest one, the smallest on a tie; boxes taller than a few
//!   lines (those of the output routine) count only when no line box is
//!   near. In the box, the nearest glyph, glue or kern at or left of the
//!   point, of the box's file and not after the box's own line (a
//!   paragraph's lines carry the line where it ended);
//! * from the source, the line itself, else the nearest line below with
//!   output (up to 40 lines), else above; on the first page that has it,
//!   the stretch of line boxes holding it, not the same line's text
//!   elsewhere on the page (a footnote).

use std::collections::BTreeMap;
use std::io::Read;

/// Scaled points per PDF point.
const SP_PER_BP: f64 = 65536.0 * 72.27 / 72.0;

/// A rectangle of a page, in PDF points from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

/// A place in a source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The file, as the document named it (see the crate's
    /// documentation).
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1, when the data has columns (retex's, LuaTeX's
    /// and pdfTeX's do not).
    pub column: Option<u32>,
}

/// Why SyncTeX data could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data is compressed, but not readable as gzip.
    Gzip(String),
    /// The data does not start as SyncTeX data does.
    NotSynctex,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Gzip(e) => write!(f, "the SyncTeX data is not readable gzip: {e}"),
            Error::NotSynctex => write!(f, "this is not SyncTeX data"),
        }
    }
}

impl std::error::Error for Error {}

/// A glyph, glue, kern, math or empty box record, in scaled points.
#[derive(Clone, Debug)]
struct Leaf {
    tag: u32,
    line: u32,
    h: f64,
    width: f64,
}

/// An hbox record (a line box) with the leaves directly inside it.
#[derive(Clone, Debug)]
struct LineBox {
    tag: u32,
    line: u32,
    h: f64,
    v: f64,
    width: f64,
    height: f64,
    depth: f64,
    leaves: Vec<Leaf>,
}

/// Parsed SyncTeX data.
#[derive(Clone, Debug, Default)]
pub struct Synctex {
    /// Input files by tag, as the document named them.
    inputs: BTreeMap<u32, String>,
    /// The line boxes of each page, by page from 0.
    pages: Vec<Vec<LineBox>>,
}

impl Synctex {
    /// Reads SyncTeX data, compressed (`.synctex.gz`) or not.
    pub fn parse(data: &[u8]) -> Result<Synctex, Error> {
        let text = if data.starts_with(&[0x1f, 0x8b]) {
            let mut out = Vec::new();
            flate2::read::MultiGzDecoder::new(data)
                .read_to_end(&mut out)
                .map_err(|e| Error::Gzip(e.to_string()))?;
            String::from_utf8_lossy(&out).into_owned()
        } else {
            String::from_utf8_lossy(data).into_owned()
        };
        if !text.starts_with("SyncTeX Version:") {
            return Err(Error::NotSynctex);
        }
        Ok(Synctex::parse_text(&text))
    }

    fn parse_text(text: &str) -> Synctex {
        let mut sync = Synctex::default();
        // The page being read, and the boxes open in it: for each, the
        // index of its line box in the page when it is an hbox.
        let mut page: Option<usize> = None;
        let mut stack: Vec<Option<usize>> = Vec::new();
        for l in text.lines() {
            if let Some(rest) = l.strip_prefix("Input:") {
                if let Some((tag, name)) = rest.split_once(':')
                    && let Ok(tag) = tag.parse()
                {
                    sync.inputs.insert(tag, document_name(name));
                }
                continue;
            }
            let Some(c) = l.chars().next() else {
                continue;
            };
            match c {
                '{' => {
                    let n: usize = l[1..].parse().unwrap_or(0);
                    let index = n.saturating_sub(1);
                    if sync.pages.len() <= index {
                        sync.pages.resize_with(index + 1, Vec::new);
                    }
                    sync.pages[index].clear();
                    page = Some(index);
                    stack.clear();
                }
                '}' => page = None,
                ')' | ']' => {
                    stack.pop();
                }
                '[' | '(' | 'h' | 'x' | 'k' | 'g' | '$' => {
                    let Some(p) = page else {
                        continue;
                    };
                    let Some(r) = record(&l[1..]) else {
                        continue;
                    };
                    match c {
                        '[' => stack.push(None),
                        '(' => {
                            let boxes = &mut sync.pages[p];
                            boxes.push(LineBox {
                                tag: r.tag,
                                line: r.line,
                                h: r.h,
                                v: r.v,
                                width: r.w,
                                height: r.ht,
                                depth: r.dp,
                                leaves: Vec::new(),
                            });
                            stack.push(Some(boxes.len() - 1));
                        }
                        _ => {
                            if let Some(Some(b)) = stack.last() {
                                sync.pages[p][*b].leaves.push(Leaf {
                                    tag: r.tag,
                                    line: r.line,
                                    h: r.h,
                                    width: r.w,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        sync
    }

    /// The number of pages.
    pub fn pages(&self) -> u32 {
        self.pages.len() as u32
    }

    /// The input files, as the document named them.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.inputs.values().map(String::as_str)
    }

    /// Where line `line` (from 1) of `file` is in the PDF: the page (from
    /// 0) and the rectangles of the line boxes holding its text, on the
    /// first page that has it. A line without output gives the nearest
    /// line below it that has some (up to 40 lines), else above. `file`
    /// is matched as the document named it, or by its end (`ch1.tex`
    /// finds `chapters/ch1.tex`). `column` is used when the data has
    /// columns (retex's does not).
    pub fn forward(&self, file: &str, line: u32, column: Option<u32>) -> Vec<(u32, Rect)> {
        let _ = column;
        let tags = self.tags_of(file);
        if tags.is_empty() {
            return Vec::new();
        }
        // A line before everything the file put on the pages (the
        // preamble, before `\begin{document}`) has no place.
        if self.first_line(&tags).is_none_or(|first| line < first) {
            return Vec::new();
        }
        let below = (0..40).map(|d| i64::from(line) + d);
        let above = (0..40).map(|d| i64::from(line) - d - 1);
        for want in below.chain(above) {
            let Ok(want) = u32::try_from(want) else {
                continue;
            };
            if want == 0 {
                continue;
            }
            for (index, boxes) in self.pages.iter().enumerate() {
                let rects = stretch(boxes, want, &tags);
                if !rects.is_empty() {
                    return rects.into_iter().map(|r| (index as u32, r)).collect();
                }
            }
        }
        Vec::new()
    }

    /// The first line of the files of `tags` that has something on a
    /// page.
    fn first_line(&self, tags: &[u32]) -> Option<u32> {
        self.pages
            .iter()
            .flatten()
            .flat_map(|b| {
                std::iter::once((b.tag, b.line)).chain(b.leaves.iter().map(|l| (l.tag, l.line)))
            })
            .filter(|(t, l)| *l > 0 && tags.contains(t))
            .map(|(_, l)| l)
            .min()
    }

    /// The source place of point (`x`, `y`) of page `page` (from 0; PDF
    /// points from the top left corner), `None` if the page has no line
    /// boxes or the place is in no input file.
    pub fn inverse(&self, page: u32, x: f32, y: f32) -> Option<Place> {
        let boxes = self.pages.get(page as usize)?;
        let px = f64::from(x) * SP_PER_BP;
        let py = f64::from(y) * SP_PER_BP;
        let tall = 30.0 * SP_PER_BP;
        let mut best: Option<(&LineBox, f64, f64)> = None;
        for b in boxes {
            let top = b.v - b.height;
            let bottom = b.v + b.depth;
            let dy = if py < top {
                top - py
            } else if py > bottom {
                py - bottom
            } else {
                0.0
            };
            let dx = if px < b.h {
                b.h - px
            } else if px > b.h + b.width {
                px - b.h - b.width
            } else {
                0.0
            };
            let score = dy * 4.0 + dx + if b.height + b.depth > tall { tall } else { 0.0 };
            let area = b.width * (b.height + b.depth);
            let better = match best {
                None => true,
                Some((_, s, a)) => score < s || (score == s && area < a),
            };
            if better {
                best = Some((b, score, area));
            }
        }
        let (b, _, _) = best?;
        let usable: Vec<&Leaf> = b
            .leaves
            .iter()
            .filter(|r| r.line > 0 && (r.tag != b.tag || b.line == 0 || r.line <= b.line))
            .collect();
        // The leaves of the file most of them are from (the box's on a
        // tie): a paragraph of an included file often ends in the
        // including one (at its next blank line or `\section`), so that
        // its line boxes carry the including file while most of their glue
        // and kerns carry the paragraph's own; a few leaves of other files
        // (a macro's) do not count.
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for r in &usable {
            match counts.iter_mut().find(|(t, _)| *t == r.tag) {
                Some((_, n)) => *n += 1,
                None => counts.push((r.tag, 1)),
            }
        }
        let most = counts
            .iter()
            .map(|&(t, n)| (n, t == b.tag, t))
            .max()
            .map(|(_, _, t)| t);
        let leaves: Vec<&Leaf> = usable
            .iter()
            .copied()
            .filter(|r| Some(r.tag) == most)
            .collect();
        let mut leaf: Option<(&Leaf, f64)> = None;
        for r in leaves {
            let d = if r.h <= px {
                px - r.h
            } else {
                (r.h - px) * 4.0
            };
            if leaf.is_none_or(|(_, best)| d < best) {
                leaf = Some((r, d));
            }
        }
        let (tag, line) = leaf.map_or((b.tag, b.line), |(r, _)| (r.tag, r.line));
        let file = self.inputs.get(&tag)?;
        (line > 0).then(|| Place {
            file: file.clone(),
            line,
            column: None,
        })
    }

    /// The tags of the input files `file` names.
    fn tags_of(&self, file: &str) -> Vec<u32> {
        let file = file.replace('\\', "/");
        let file = file.strip_prefix("./").unwrap_or(&file);
        let exact: Vec<u32> = self
            .inputs
            .iter()
            .filter(|(_, n)| *n == file)
            .map(|(t, _)| *t)
            .collect();
        if !exact.is_empty() {
            return exact;
        }
        self.inputs
            .iter()
            .filter(|(_, n)| n.ends_with(&format!("/{file}")) || file.ends_with(&format!("/{n}")))
            .map(|(t, _)| *t)
            .collect()
    }
}

/// The rectangles of the line boxes of `boxes` that hold line `want` of
/// the files of `tags`: the first stretch of them (boxes more than 6 pt
/// below the last one start another stretch, which is left out).
fn stretch(boxes: &[LineBox], want: u32, tags: &[u32]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    let mut bottom: Option<f64> = None;
    for b in boxes {
        let hits: Vec<&Leaf> = b
            .leaves
            .iter()
            .filter(|r| r.line == want && tags.contains(&r.tag))
            .collect();
        let empty_box = b.line == want && tags.contains(&b.tag) && b.leaves.is_empty();
        if hits.is_empty() && !empty_box {
            continue;
        }
        let (x1, x2) = if hits.is_empty() {
            (b.h, b.h + b.width)
        } else {
            let x1 = hits.iter().map(|r| r.h).fold(f64::INFINITY, f64::min);
            let x2 = hits
                .iter()
                .map(|r| r.h + r.width.max(0.0))
                .fold(f64::NEG_INFINITY, f64::max);
            (x1, x2)
        };
        let x2 = x2.max(x1 + 4.0 * SP_PER_BP);
        let (y1, y2) = (b.v - b.height, b.v + b.depth);
        if let Some(last) = bottom
            && y1 - last > 6.0 * SP_PER_BP
        {
            continue;
        }
        bottom = Some(bottom.map_or(y2, |l: f64| l.max(y2)));
        let bp = |v: f64| (v / SP_PER_BP) as f32;
        out.push(Rect {
            x: bp(x1),
            y: bp(y1),
            width: bp(x2 - x1),
            height: bp(y2 - y1),
        });
    }
    out
}

/// The fields of a record after its letter: `tag,line:h,v[:w[,ht,dp]]`.
struct Fields {
    tag: u32,
    line: u32,
    h: f64,
    v: f64,
    w: f64,
    ht: f64,
    dp: f64,
}

fn record(s: &str) -> Option<Fields> {
    let mut parts = s.split(':');
    let (tag, line) = parts.next()?.split_once(',')?;
    let (h, v) = parts.next()?.split_once(',')?;
    let mut size = parts
        .next()
        .map(|p| {
            p.split(',')
                .map(|x| x.parse::<f64>().unwrap_or(0.0))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_iter();
    Some(Fields {
        tag: tag.parse().ok()?,
        line: line.parse().ok()?,
        h: h.parse().ok()?,
        v: v.parse().ok()?,
        w: size.next().unwrap_or(0.0),
        ht: size.next().unwrap_or(0.0),
        dp: size.next().unwrap_or(0.0),
    })
}

/// The name of an `Input:` line as the document named the file: the part
/// after the last `/./` (the engine's directory comes before it), with
/// forward slashes; an absolute name otherwise.
fn document_name(name: &str) -> String {
    let name = name.replace('\\', "/");
    let name = match name.rfind("/./") {
        Some(i) => name[i + 3..].to_owned(),
        None => name,
    };
    // A file a retex worker overlaid (an unsaved editor buffer) stands for
    // the project's file of the same name.
    let rest = name.strip_prefix(".retex/overlay/").or_else(|| {
        name.find("/.retex/overlay/")
            .map(|i| &name[i + "/.retex/overlay/".len()..])
    });
    if let Some((_, file)) = rest.and_then(|r| r.split_once('/')) {
        return file.to_owned();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page with two line boxes of `doc.tex` (lines 3 and 4, the
    /// paragraph ending on line 4) and one of a footnote of line 3 lower
    /// on the page. 1 pt = 65536 sp, close to a PDF point.
    const DATA: &str = "SyncTeX Version:1
Input:1:/home/u/paper/./doc.tex
Input:2:/usr/share/texlive/texmf-dist/tex/latex/base/article.cls
Output:pdf
Magnification:1000
Unit:1
X Offset:0
Y Offset:0
Content:
{1
[1,4:4736286,4736286:22609920,43234099,0
(1,4:4736286,6553600:22609920,455111,127431
g1,3:5000000,6553600
x1,3:6000000,6553600
k1,3:9000000,6553600:-30000
x1,4:12000000,6553600
)
(1,4:4736286,7340032:22609920,455111,127431
x1,4:5000000,7340032
g1,4:8000000,7340032
)
(1,3:4736286,40000000:22609920,400000,100000
x1,3:5000000,40000000
)
]
}1
Postamble:
";

    fn sync() -> Synctex {
        Synctex::parse(DATA.as_bytes()).expect("parsed")
    }

    #[test]
    fn names_as_the_document_gives_them() {
        let s = sync();
        let files: Vec<&str> = s.files().collect();
        assert_eq!(
            files,
            [
                "doc.tex",
                "/usr/share/texlive/texmf-dist/tex/latex/base/article.cls"
            ]
        );
        assert_eq!(s.pages(), 1);
    }

    #[test]
    fn inverse_finds_the_leaf_left_of_the_point() {
        let s = sync();
        let bp = |sp: f64| (sp / SP_PER_BP) as f32;
        // On the first line, just right of the glyph of line 3 at 6000000.
        let p = s
            .inverse(0, bp(6_100_000.0), bp(6_500_000.0))
            .expect("a place");
        assert_eq!(
            p,
            Place {
                file: "doc.tex".into(),
                line: 3,
                column: None
            }
        );
        // Right of the glyph of line 4 on the same line.
        let p = s
            .inverse(0, bp(12_100_000.0), bp(6_500_000.0))
            .expect("a place");
        assert_eq!(p.line, 4);
        // Between the lines, nearer the second.
        let p = s
            .inverse(0, bp(5_100_000.0), bp(7_300_000.0))
            .expect("a place");
        assert_eq!(p.line, 4);
        assert!(s.inverse(1, 10.0, 10.0).is_none());
    }

    #[test]
    fn forward_gives_the_first_stretch() {
        let s = sync();
        let r = s.forward("doc.tex", 3, None);
        // The first line box only: the footnote's box is far below.
        assert_eq!(r.len(), 1, "{r:?}");
        let (page, rect) = r[0];
        assert_eq!(page, 0);
        let bp = |sp: f64| (sp / SP_PER_BP) as f32;
        assert!((rect.x - bp(5_000_000.0)).abs() < 0.01, "{rect:?}");
        assert!(
            (rect.y - bp(6_553_600.0 - 455_111.0)).abs() < 0.01,
            "{rect:?}"
        );
        // Line 4: both line boxes.
        assert_eq!(s.forward("doc.tex", 4, None).len(), 2);
        // A path that ends with the name; a line without output after the
        // file's first output (the nearest line above), and one before it
        // (the preamble: no place).
        assert_eq!(s.forward("/elsewhere/paper/doc.tex", 4, None).len(), 2);
        assert_eq!(s.forward("doc.tex", 5, None)[0].0, 0);
        assert!(s.forward("doc.tex", 1, None).is_empty());
        assert!(s.forward("other.tex", 1, None).is_empty());
    }

    #[test]
    fn overlaid_files_by_their_project_names() {
        assert_eq!(
            document_name("/p/./.retex/overlay/paper/ch/1.tex"),
            "ch/1.tex"
        );
        assert_eq!(
            document_name("/p/.retex/overlay/paper/body.tex"),
            "body.tex"
        );
        assert_eq!(document_name("/p/./body.tex"), "body.tex");
    }

    #[test]
    fn gzip_and_errors() {
        let mut gz = Vec::new();
        {
            use std::io::Write;
            let mut e = flate2::write::GzEncoder::new(&mut gz, flate2::Compression::fast());
            e.write_all(DATA.as_bytes()).unwrap();
        }
        assert_eq!(Synctex::parse(&gz).unwrap().pages(), 1);
        assert_eq!(Synctex::parse(b"hello").unwrap_err(), Error::NotSynctex);
        assert!(matches!(
            Synctex::parse(&[0x1f, 0x8b, 0, 0]),
            Err(Error::Gzip(_))
        ));
    }
}
