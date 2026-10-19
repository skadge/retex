//! A font name database for `name:` requests.
//!
//! luaotfload resolves font names through an index of the `name` tables of
//! all installed fonts. This module builds a similar index by scanning
//! directories. Matching rules, from black-box tests:
//!
//! * Names are compared case-insensitively, ignoring spaces, hyphens and
//!   underscores, against the family name (name ids 16 and 1), the full
//!   name (4), the PostScript name (6) and the file name stem.
//! * A family name selects the member whose subfamily matches the style
//!   modifier (`/B`, `/I`, `/BI`; regular otherwise). Without such a
//!   member the regular one is used (`Latin Modern Roman Demi/BI` is
//!   the demi regular, not its oblique).
//! * Among optical sizes of one family (the `GPOS` `size` feature) the
//!   font whose size range `(start, end]` contains the requested size
//!   wins; otherwise the one with the closest design size. The range is in
//!   decipoints of PostScript points, so 9.5pt (94.65 dp) selects the
//!   range (85, 95] but 9.54pt (95.04 dp) selects (95, 110]. A `scaled`
//!   size counts as 10pt.

use std::path::{Path, PathBuf};

use crate::reader::Reader;
use crate::request::Style;
use crate::sfnt::{TableDirectory, Tag, parse_name};

/// One indexed font.
#[derive(Debug, Clone, PartialEq)]
pub struct NameEntry {
    /// The font file.
    pub path: PathBuf,
    /// Normalized family names (typographic and legacy).
    pub families: Vec<String>,
    /// Normalized full name.
    pub fullname: String,
    /// Normalized PostScript name.
    pub psname: String,
    /// Normalized file stem.
    pub stem: String,
    /// The style, from the subfamily name.
    pub style: Style,
    /// Design size and range in decipoints (`[size, start, end]`), if
    /// the font has a `size` feature.
    pub size: Option<[u16; 3]>,
}

/// An index of installed fonts.
#[derive(Debug, Clone, Default)]
pub struct NameDatabase {
    /// The entries.
    pub entries: Vec<NameEntry>,
}

/// Normalizes a name for matching.
pub fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn style_of(subfamily: &str) -> Style {
    let s = subfamily.to_ascii_lowercase();
    let bold = s.contains("bold");
    let italic = s.contains("italic") || s.contains("oblique");
    match (bold, italic) {
        (true, true) => Style::BoldItalic,
        (true, false) => Style::Bold,
        (false, true) => Style::Italic,
        (false, false) => Style::Regular,
    }
}

/// Reads the design size parameters from a `GPOS` table without parsing
/// its lookups.
fn gpos_size(data: &[u8]) -> Option<[u16; 3]> {
    let mut r = Reader::new(data);
    r.skip(6).ok()?;
    let fl = r.u16().ok()? as usize;
    let mut f = Reader::at(data, fl).ok()?;
    let n = f.u16().ok()?;
    for _ in 0..n {
        let tag = f.bytes(4).ok()?;
        let off = fl + f.u16().ok()? as usize;
        if tag == b"size" {
            let p = Reader::at(data, off).ok()?.u16().ok()? as usize;
            for base in [off + p, fl + p] {
                let mut q = Reader::at(data, base).ok()?;
                let v = [
                    q.u16().ok()?,
                    q.u16().ok()?,
                    q.u16().ok()?,
                    q.u16().ok()?,
                    q.u16().ok()?,
                ];
                if p != 0 && v[0] > 0 && v[0] < 10000 && v[3] <= v[4] {
                    return Some([v[0], v[3], v[4]]);
                }
            }
        }
    }
    None
}

impl NameEntry {
    /// Indexes one font file (the first font of a collection).
    pub fn read(path: &Path) -> Option<NameEntry> {
        let data = std::fs::read(path).ok()?;
        let dir = TableDirectory::parse(&data, 0).ok()?;
        let names = parse_name(dir.table(&data, Tag::new("name")).ok()??).ok()?;
        let get = |id: u16| {
            names
                .iter()
                .filter(|n| n.name_id == id)
                .min_by_key(|n| (n.platform_id != 3, n.language_id != 0x409))
                .map(|n| n.value.clone())
        };
        let mut families = Vec::new();
        for id in [16, 1] {
            if let Some(f) = get(id) {
                let f = normalize(&f);
                if !families.contains(&f) {
                    families.push(f);
                }
            }
        }
        let sub = get(17).or_else(|| get(2)).unwrap_or_default();
        let size = dir
            .table(&data, Tag::new("GPOS"))
            .ok()
            .flatten()
            .and_then(gpos_size);
        Some(NameEntry {
            path: path.to_path_buf(),
            families,
            fullname: normalize(&get(4).unwrap_or_default()),
            psname: normalize(&get(6).unwrap_or_default()),
            stem: normalize(
                &path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            style: style_of(&sub),
            size,
        })
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out, depth + 1);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str())
            && matches!(ext.to_ascii_lowercase().as_str(), "otf" | "ttf")
        {
            out.push(p);
        }
    }
}

impl NameDatabase {
    /// Scans `dirs` recursively for `.otf` and `.ttf` files.
    pub fn scan(dirs: &[PathBuf]) -> NameDatabase {
        // The directories in their order of precedence: a font found in
        // several (the TeX tree and the system fonts) is the first one's,
        // as with luaotfload (observed: DejaVu Sans from texmf-dist, not
        // /usr/share/fonts). Files are sorted within each directory.
        let mut files = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for d in dirs {
            if d.as_os_str().is_empty() || d == Path::new(".") {
                continue;
            }
            let mut found = Vec::new();
            walk(d, &mut found, 0);
            found.sort();
            files.extend(found.into_iter().filter(|p| seen.insert(p.clone())));
        }
        NameDatabase {
            entries: files.iter().filter_map(|p| NameEntry::read(p)).collect(),
        }
    }

    /// Finds the file for font name `name` with `style` at `size` (scaled
    /// points; non-positive for a `scaled` request).
    pub fn lookup(&self, name: &str, style: Style, size: i32) -> Option<&Path> {
        let n = normalize(name);
        // Exact full-name, PostScript-name or file matches first.
        if let Some(e) = self
            .entries
            .iter()
            .find(|e| style == Style::Regular && (e.fullname == n || e.psname == n || e.stem == n))
        {
            return Some(&e.path);
        }
        let mut cands: Vec<&NameEntry> = self
            .entries
            .iter()
            .filter(|e| e.families.contains(&n) && e.style == style)
            .collect();
        if cands.is_empty() {
            // "Family Style" written out, e.g. "TeX Gyre Pagella Bold".
            cands = self
                .entries
                .iter()
                .filter(|e| {
                    e.fullname == n
                        || e.families.iter().any(|f| {
                            n.starts_with(f.as_str())
                                && style_of(&n[f.len()..]) == e.style
                                && !n[f.len()..].is_empty()
                                && e.style != Style::Regular
                        })
                })
                .collect();
        }
        if cands.is_empty() {
            // A family without the requested style falls back to its
            // regular member (e.g. "Latin Modern Math/B").
            if style != Style::Regular {
                return self.lookup(name, Style::Regular, size);
            }
            return None;
        }
        // The `size` feature counts in decipoints of PostScript points
        // (1/720 in), while TeX sizes are in TeX points (1/72.27 in).
        let pt = if size > 0 {
            f64::from(size) / 65536.0
        } else {
            10.0
        };
        let dp = pt * 720.0 / 72.27;
        let sized: Vec<&&NameEntry> = cands.iter().filter(|e| e.size.is_some()).collect();
        if sized.is_empty() {
            return Some(&cands[0].path);
        }
        if let Some(e) = sized.iter().find(|e| {
            let [_, lo, hi] = e.size.unwrap_or_default();
            hi > 0 && f64::from(lo) < dp && dp <= f64::from(hi)
        }) {
            return Some(&e.path);
        }
        sized
            .iter()
            .min_by(|a, b| {
                let da = (f64::from(a.size.unwrap_or_default()[0]) - dp).abs();
                let db = (f64::from(b.size.unwrap_or_default()[0]) - dp).abs();
                da.total_cmp(&db)
            })
            .map(|e| e.path.as_path())
    }
}
