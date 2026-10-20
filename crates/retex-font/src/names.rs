//! A font name database for `name:` requests.
//!
//! luaotfload resolves font names through an index of the `name` tables of
//! all installed fonts. This module builds a similar index by scanning
//! directories. Matching rules, from black-box tests:
//!
//! * Names are compared case-insensitively, ignoring spaces, hyphens and
//!   underscores, against the family name, the full name (name id 4), the
//!   PostScript name (6) and the file name stem. The family and subfamily
//!   are the typographic ones (ids 16 and 17) when the font has them, else
//!   ids 1 and 2: `LM Roman 10` (id 1 of `lmroman10-regular`, whose id 16
//!   is `Latin Modern Roman`) is not found.
//! * A family name selects the member whose subfamily matches the style
//!   modifier (`/B`, `/I`, `/BI`; regular otherwise). Only plain style
//!   names match, after a leading size (`10 Regular`): `Regular`, `Book`,
//!   `Normal`, `Roman`, `Bold`, `Italic`, `Oblique`, `Bold Italic`, `Bold
//!   Oblique`; `Black`, `Light` or `SemiBold` members are found by their
//!   full names only (`Noto Sans` is `NotoSans-Regular`, not
//!   `NotoSans-Black`). Without a member of the requested style the
//!   regular one is used (`Latin Modern Roman Demi/BI` is the demi
//!   regular, not its oblique).
//! * Fonts without optical sizes come first: `EB Garamond` at 8pt is the
//!   TeX tree's (or a user's) `EBGaramond-Regular`, not the installed
//!   `EBGaramond08-Regular`, whose size range contains 8pt. Among optical
//!   sizes of one family (the `GPOS` `size` feature) the font whose size
//!   range `(start, end]` contains the requested size wins; otherwise the
//!   one with the closest design size. The range is in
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
    /// The style, from the subfamily name (`None`: not a plain style).
    pub style: Option<Style>,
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

/// The style a subfamily name stands for, if it is a plain one (after a
/// leading optical size, as in `10 Regular`).
fn style_of(subfamily: &str) -> Option<Style> {
    let s = normalize(subfamily);
    match s.trim_start_matches(|c: char| c.is_ascii_digit()) {
        "" | "regular" | "book" | "normal" | "roman" => Some(Style::Regular),
        "bold" => Some(Style::Bold),
        "italic" | "oblique" => Some(Style::Italic),
        "bolditalic" | "boldoblique" => Some(Style::BoldItalic),
        _ => None,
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
        let (family, sub) = match get(16) {
            Some(f) => (Some(f), get(17).or_else(|| get(2))),
            None => (get(1), get(2)),
        };
        let families: Vec<String> = family.iter().map(|f| normalize(f)).collect();
        let sub = sub.unwrap_or_default();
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
    /// The database of `dirs`, scanned once per process (the font loader
    /// and SVG text share it).
    pub fn shared(dirs: Vec<PathBuf>) -> std::sync::Arc<NameDatabase> {
        type Cache = Vec<(Vec<PathBuf>, std::sync::Arc<NameDatabase>)>;
        static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
        let mut c = CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, db)) = c.iter().find(|(d, _)| *d == dirs) {
            return db.clone();
        }
        let db = std::sync::Arc::new(NameDatabase::scan(&dirs));
        c.push((dirs, db.clone()));
        db
    }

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

    /// The files of every member of family `name` (all weights, widths
    /// and styles), in index order. Of a family with optical sizes, only
    /// the size closest to 10pt (as a browser chooses `Latin Modern
    /// Roman`, from `lmroman10-regular`, not `lmroman5-regular`).
    pub fn family_files(&self, name: &str) -> Vec<&Path> {
        let n = normalize(name);
        let members: Vec<&NameEntry> = self
            .entries
            .iter()
            .filter(|e| e.families.contains(&n))
            .collect();
        let best = members
            .iter()
            .filter_map(|e| e.size.map(|[size, ..]| size))
            .min_by_key(|&size| size.abs_diff(100));
        members
            .into_iter()
            .filter(|e| e.size.is_none_or(|[size, ..]| Some(size) == best))
            .map(|e| e.path.as_path())
            .collect()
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
            .filter(|e| e.families.contains(&n) && e.style == Some(style))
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
                                && e.style.is_some()
                                && style_of(&n[f.len()..]) == e.style
                                && !n[f.len()..].is_empty()
                                && e.style != Some(Style::Regular)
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
        if let Some(e) = cands.iter().find(|e| e.size.is_none()) {
            return Some(&e.path);
        }
        let sized: Vec<&&NameEntry> = cands.iter().collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, family: &str, style: Option<Style>, size: Option<[u16; 3]>) -> NameEntry {
        NameEntry {
            path: PathBuf::from(path),
            families: vec![normalize(family)],
            fullname: normalize(path),
            psname: String::new(),
            stem: normalize(path),
            style,
            size,
        }
    }

    #[test]
    fn plain_style_names_only() {
        assert_eq!(style_of("Regular"), Some(Style::Regular));
        assert_eq!(style_of("Book"), Some(Style::Regular));
        assert_eq!(style_of("10 Regular"), Some(Style::Regular));
        assert_eq!(style_of("Bold Italic"), Some(Style::BoldItalic));
        assert_eq!(style_of("Oblique"), Some(Style::Italic));
        assert_eq!(style_of("Black"), None);
        assert_eq!(style_of("SemiBold"), None);
        assert_eq!(style_of("Medium Italic"), None);
    }

    #[test]
    fn fonts_without_optical_sizes_come_first() {
        let db = NameDatabase {
            entries: vec![
                entry(
                    "a08",
                    "EB Garamond",
                    Some(Style::Regular),
                    Some([80, 0, 94]),
                ),
                entry("b", "EB Garamond", Some(Style::Regular), None),
                entry("black", "EB Garamond", None, None),
            ],
        };
        assert_eq!(
            db.lookup("EB Garamond", Style::Regular, 8 * 65536),
            Some(Path::new("b"))
        );
        // Optical sizes only: by range.
        let db = NameDatabase {
            entries: vec![
                entry(
                    "lm10",
                    "Latin Modern Roman",
                    Some(Style::Regular),
                    Some([100, 95, 110]),
                ),
                entry(
                    "lm8",
                    "Latin Modern Roman",
                    Some(Style::Regular),
                    Some([80, 0, 85]),
                ),
            ],
        };
        assert_eq!(
            db.lookup("Latin Modern Roman", Style::Regular, 8 * 65536),
            Some(Path::new("lm8"))
        );
    }

    #[test]
    fn family_files_take_the_10pt_optical_size() {
        let db = NameDatabase {
            entries: vec![
                entry(
                    "lmroman5-regular.otf",
                    "Latin Modern Roman",
                    Some(Style::Regular),
                    Some([50, 0, 55]),
                ),
                entry(
                    "lmroman10-regular.otf",
                    "Latin Modern Roman",
                    Some(Style::Regular),
                    Some([100, 95, 110]),
                ),
                entry(
                    "lmroman10-bold.otf",
                    "Latin Modern Roman",
                    Some(Style::Bold),
                    Some([100, 95, 110]),
                ),
                entry(
                    "lmroman17-regular.otf",
                    "Latin Modern Roman",
                    Some(Style::Regular),
                    Some([173, 150, 300]),
                ),
                entry("DejaVuSans.ttf", "DejaVu Sans", Some(Style::Regular), None),
            ],
        };
        let names = |f: &str| -> Vec<String> {
            db.family_files(f)
                .iter()
                .map(|p| p.display().to_string())
                .collect()
        };
        assert_eq!(
            names("Latin Modern Roman"),
            ["lmroman10-regular.otf", "lmroman10-bold.otf"]
        );
        assert_eq!(names("dejavu sans"), ["DejaVuSans.ttf"]);
        assert!(names("Nothing").is_empty());
    }
}
