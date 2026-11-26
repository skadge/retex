//! The style coverage of `odt-check`: how much of an ODT or DOCX
//! document's formatting comes from named styles.
//!
//! A paragraph is *named* when its style is a named (common) style
//! without overrides, *structural* when its automatic style (ODT) or its
//! direct properties (DOCX) only start a page, keep it with the next
//! paragraph or set a page number, and *formatted* otherwise. The text
//! of a paragraph is counted by characters: *named* where no automatic
//! text style (ODT) or direct run property (DOCX) applies to it. Both are
//! reported for each role (the paragraph's named style) and in total.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use roxmltree::{Document, Node};

const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// The counts of one role, or of a document.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub paragraphs: usize,
    /// Of named styles without overrides, and of overrides that only
    /// start a page or keep the paragraph with the next.
    pub named: usize,
    pub structural: usize,
    /// Characters, and those without direct formatting.
    pub chars: usize,
    pub named_chars: usize,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        self.paragraphs += o.paragraphs;
        self.named += o.named;
        self.structural += o.structural;
        self.chars += o.chars;
        self.named_chars += o.named_chars;
    }

    /// The share of paragraphs without formatting of their own (named or
    /// structural), in percent.
    pub fn paragraph_share(&self) -> f64 {
        if self.paragraphs == 0 {
            return 100.0;
        }
        100.0 * (self.named + self.structural) as f64 / self.paragraphs as f64
    }

    /// The share of characters without direct formatting, in percent.
    pub fn char_share(&self) -> f64 {
        if self.chars == 0 {
            return 100.0;
        }
        100.0 * self.named_chars as f64 / self.chars as f64
    }
}

/// A document's coverage: by role, and in total.
#[derive(Clone, Debug, Default)]
pub struct Coverage {
    pub roles: BTreeMap<String, Counts>,
    pub total: Counts,
}

impl Coverage {
    fn count(&mut self, role: &str, c: Counts) {
        self.roles.entry(role.to_owned()).or_default().add(&c);
        self.total.add(&c);
    }

    /// One line: the total shares.
    pub fn summary(&self) -> String {
        format!(
            "styles {:.0}% of {} paragraphs, {:.0}% of {} characters",
            self.total.paragraph_share(),
            self.total.paragraphs,
            self.total.char_share(),
            self.total.chars
        )
    }

    /// A line a role, worst first.
    pub fn by_role(&self) -> String {
        let mut roles: Vec<(&String, &Counts)> = self.roles.iter().collect();
        roles.sort_by(|a, b| {
            a.1.paragraph_share()
                .total_cmp(&b.1.paragraph_share())
                .then(a.0.cmp(b.0))
        });
        let mut out = String::new();
        for (r, c) in roles {
            out.push_str(&format!(
                "{r}: {}/{} paragraphs ({} structural), {}/{} characters\n",
                c.named + c.structural,
                c.paragraphs,
                c.structural,
                c.named_chars,
                c.chars
            ));
        }
        out
    }
}

/// A part of a ZIP package, by `unzip -p`.
fn part(file: &Path, name: &str) -> Option<String> {
    let out = Command::new("unzip")
        .arg("-p")
        .arg(file)
        .arg(name)
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// The coverage of an ODT or DOCX file.
pub fn of_file(file: &Path) -> Result<Coverage, String> {
    if file.extension().is_some_and(|e| e == "docx") {
        let doc = part(file, "word/document.xml").ok_or("no word/document.xml")?;
        let mut c = Coverage::default();
        docx(&doc, &mut c)?;
        if let Some(notes) = part(file, "word/footnotes.xml") {
            docx(&notes, &mut c)?;
        }
        Ok(c)
    } else {
        let content = part(file, "content.xml").ok_or("no content.xml")?;
        odt(&content)
    }
}

/// The paragraph properties that only place a paragraph (a page break,
/// a page number, kept with the next).
const STRUCTURAL: &[&str] = &[
    "break-before",
    "break-after",
    "page-number",
    "keep-with-next",
];

/// The coverage of an ODT document's `content.xml`.
pub fn odt(content: &str) -> Result<Coverage, String> {
    let doc = Document::parse(content).map_err(|e| format!("content.xml: {e}"))?;
    let root = doc.root_element();
    // The automatic styles: paragraph styles (their parent, whether they
    // only place the paragraph) and text styles.
    let mut para: HashMap<&str, (&str, bool)> = HashMap::new();
    let mut text: HashSet<&str> = HashSet::new();
    if let Some(a) = root
        .children()
        .find(|c| c.has_tag_name((OFFICE, "automatic-styles")))
    {
        for s in a.children().filter(|c| c.has_tag_name((STYLE, "style"))) {
            let name = s.attribute((STYLE, "name")).unwrap_or("");
            match s.attribute((STYLE, "family")) {
                Some("paragraph") => {
                    let structural = s.children().filter(|c| c.is_element()).all(|c| {
                        c.has_tag_name((STYLE, "paragraph-properties"))
                            && c.children().all(|e| !e.is_element())
                            && c.attributes().all(|a| STRUCTURAL.contains(&a.name()))
                    });
                    let parent = s
                        .attribute((STYLE, "parent-style-name"))
                        .unwrap_or("Standard");
                    para.insert(name, (parent, structural));
                }
                Some("text") => {
                    text.insert(name);
                }
                _ => {}
            }
        }
    }
    let mut cov = Coverage::default();
    let Some(body) = root.children().find(|c| c.has_tag_name((OFFICE, "body"))) else {
        return Ok(cov);
    };
    for p in body
        .descendants()
        .filter(|n| n.has_tag_name((TEXT, "p")) || n.has_tag_name((TEXT, "h")))
    {
        let style = p.attribute((TEXT, "style-name")).unwrap_or("Standard");
        let (role, named, structural) = match para.get(style) {
            Some((parent, s)) => (*parent, false, *s),
            None => (style, true, false),
        };
        let mut c = Counts {
            paragraphs: 1,
            named: usize::from(named),
            structural: usize::from(structural),
            ..Counts::default()
        };
        odt_chars(p, false, &text, &mut c);
        cov.count(role, c);
    }
    Ok(cov)
}

/// Counts the characters of `n` (not those of notes and frames in it):
/// `styled` where an automatic text style applies.
fn odt_chars(n: Node, styled: bool, auto: &HashSet<&str>, c: &mut Counts) {
    for k in n.children() {
        if k.is_text() {
            let chars = k
                .text()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_whitespace())
                .count();
            c.chars += chars;
            if !styled {
                c.named_chars += chars;
            }
            continue;
        }
        if k.has_tag_name((TEXT, "note")) || k.has_tag_name((DRAW, "frame")) {
            continue;
        }
        let own = k
            .attribute((TEXT, "style-name"))
            .is_some_and(|s| auto.contains(s));
        odt_chars(k, styled || own, auto, c);
    }
}

/// The paragraph properties of DOCX that are no formatting: the style,
/// list membership, the section, a page break; the paragraph mark's run
/// properties.
const DOCX_STRUCTURAL: &[&str] = &["pStyle", "numPr", "sectPr", "rPr"];
const DOCX_PLACING: &[&str] = &["pageBreakBefore", "keepNext"];

/// Adds the coverage of a WordprocessingML part (`document.xml`,
/// `footnotes.xml`).
pub fn docx(xml: &str, cov: &mut Coverage) -> Result<(), String> {
    let doc = Document::parse(xml).map_err(|e| format!("DOCX part: {e}"))?;
    for p in doc.descendants().filter(|n| n.has_tag_name((W, "p"))) {
        let ppr = p.children().find(|c| c.has_tag_name((W, "pPr")));
        let role = ppr
            .and_then(|x| x.children().find(|c| c.has_tag_name((W, "pStyle"))))
            .and_then(|s| s.attribute((W, "val")))
            .unwrap_or("Normal");
        let props: Vec<&str> = ppr
            .map(|x| {
                x.children()
                    .filter(|c| c.is_element())
                    .map(|c| c.tag_name().name())
                    .filter(|n| !DOCX_STRUCTURAL.contains(n))
                    .collect()
            })
            .unwrap_or_default();
        let mut c = Counts {
            paragraphs: 1,
            ..Counts::default()
        };
        if props.is_empty() {
            c.named = 1;
        } else if props.iter().all(|n| DOCX_PLACING.contains(n)) {
            c.structural = 1;
        }
        for r in p.descendants().filter(|n| n.has_tag_name((W, "r"))) {
            // Runs of nested paragraphs (text boxes) are theirs.
            if r.ancestors().skip(1).find(|a| a.has_tag_name((W, "p"))) != Some(p) {
                continue;
            }
            let chars: usize = r
                .children()
                .filter(|t| t.has_tag_name((W, "t")))
                .map(|t| {
                    t.text()
                        .unwrap_or("")
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .count()
                })
                .sum();
            let direct = r
                .children()
                .find(|c| c.has_tag_name((W, "rPr")))
                .is_some_and(|x| {
                    x.children()
                        .filter(|c| c.is_element())
                        .any(|c| c.tag_name().name() != "rStyle")
                });
            c.chars += chars;
            if !direct {
                c.named_chars += chars;
            }
        }
        cov.count(role, c);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odt_paragraphs_and_characters() {
        let content = "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\">\
            <office:automatic-styles>\
            <style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Text_20_body\"><style:paragraph-properties fo:break-before=\"page\"/></style:style>\
            <style:style style:name=\"P2\" style:family=\"paragraph\" style:parent-style-name=\"Text_20_body\"><style:paragraph-properties fo:text-align=\"center\"/></style:style>\
            <style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:color=\"#ff0000\"/></style:style>\
            </office:automatic-styles><office:body><office:text>\
            <text:p text:style-name=\"Text_20_body\">abcd<text:span text:style-name=\"Emphasis\">ef</text:span></text:p>\
            <text:p text:style-name=\"P1\">ab<text:span text:style-name=\"T1\">cd</text:span></text:p>\
            <text:p text:style-name=\"P2\">ab</text:p>\
            </office:text></office:body></office:document-content>";
        let c = odt(content).unwrap();
        let t = c.roles["Text_20_body"];
        assert_eq!((t.paragraphs, t.named, t.structural), (3, 1, 1));
        assert_eq!((t.chars, t.named_chars), (12, 10));
    }

    #[test]
    fn docx_paragraphs_and_runs() {
        let xml = "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
            <w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Head</w:t></w:r></w:p>\
            <w:p><w:pPr><w:pStyle w:val=\"BodyText\"/><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:rStyle w:val=\"Emphasis\"/></w:rPr><w:t>ab</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>cd</w:t></w:r></w:p>\
            </w:body></w:document>";
        let mut c = Coverage::default();
        docx(xml, &mut c).unwrap();
        assert_eq!(c.roles["Heading1"].named, 1);
        let b = c.roles["BodyText"];
        assert_eq!((b.named, b.chars, b.named_chars), (0, 4, 2));
    }
}
