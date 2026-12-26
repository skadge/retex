//! A font name database for `name:` requests.
//!
//! luaotfload resolves font names through an index of the `name` tables of
//! all installed fonts. This module builds a similar index by scanning
//! directories. Matching rules, from black-box tests:
//!
//! * Names are compared case-insensitively, ignoring spaces, hyphens and
//!   underscores, against the family name, the full name (name id 4), the
//!   PostScript name (6) and the file name stem. Of fonts with the same
//!   full name, the regular one is found. The family and subfamily
//!   are the typographic ones (ids 16 and 17) when the font has them, else
//!   ids 1 and 2: `LM Roman 10` (id 1 of `lmroman10-regular`, whose id 16
//!   is `Latin Modern Roman`) is not found.
//! * A family name selects the member whose subfamily matches the style
//!   modifier (`/B`, `/I`, `/BI`; regular otherwise). Only plain style
//!   names match, after a leading size (`10 Regular`): `Regular`, `Book`,
//!   `Normal`, `Roman`, `Bold`, `Italic`, `Oblique`, `Bold Italic`, `Bold
//!   Oblique`; `Black`, `Light` or `SemiBold` members are found by their
//!   full names only (`Noto Sans` is `NotoSans-Regular`, not
//!   `NotoSans-Black`). Of several regular members, the one whose full or
//!   PostScript name ends in `Regular` wins (`Fira Sans` is
//!   `FiraSans-Regular`, not `FiraSans-Book`). Without a member of the
//!   requested style the regular one is used (`Latin Modern Roman
//!   Demi/BI` is the demi regular, not its oblique).
//! * Fonts without optical sizes come first: `EB Garamond` at 8pt is the
//!   TeX tree's (or a user's) `EBGaramond-Regular`, not the installed
//!   `EBGaramond08-Regular`, whose size range contains 8pt. Among optical
//!   sizes of one family (the `GPOS` `size` feature) the font whose size
//!   range `(start, end]` contains the requested size wins; otherwise the
//!   one with the closest design size. The range is in
//!   decipoints of PostScript points, so 9.5pt (94.65 dp) selects the
//!   range (85, 95] but 9.54pt (95.04 dp) selects (95, 110]. A `scaled`
//!   size counts as 10pt.
//! * Every member of a collection (`.ttc`, `.otc`) is indexed, under the
//!   collection's path and its number in it: `Noto Serif CJK SC` is font
//!   2 of `NotoSerifCJK-Regular.ttc` (luaotfload reports `subfont` 3, the
//!   number plus one). All members share the file stem; a request for the
//!   file without a subfont is its first member.

use std::path::{Path, PathBuf};

use crate::reader::Reader;
use crate::request::Style;
use crate::sfnt::{TableDirectory, Tag, parse_name};

/// One indexed font.
#[derive(Debug, Clone, PartialEq)]
pub struct NameEntry {
    /// The font file.
    pub path: PathBuf,
    /// The font's number in its file (0 unless it is a collection).
    pub index: u32,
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
    /// The weight class of the `OS/2` table (0 without one).
    pub weight: u16,
    /// Whether the font is italic or oblique (`OS/2` or subfamily name).
    pub italic: bool,
    /// Whether the subfamily name says that it is slanted.
    pub slanted: bool,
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
        "italic" | "oblique" | "slanted" => Some(Style::Italic),
        "bolditalic" | "boldoblique" | "boldslanted" => Some(Style::BoldItalic),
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
    /// Whether the font is one of a collection (a `.ttc` or `.otc` file).
    pub fn in_collection(&self) -> bool {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"))
    }

    /// Indexes one font file: its font, or every member of a collection.
    pub fn read(path: &Path) -> Vec<NameEntry> {
        let Ok(data) = std::fs::read(path) else {
            return Vec::new();
        };
        (0..collection_size(&data))
            .filter_map(|i| NameEntry::parse(path, &data, i))
            .collect()
    }

    /// Indexes font number `index` of the file `path`, whose contents are
    /// `data`.
    fn parse(path: &Path, data: &[u8], index: u32) -> Option<NameEntry> {
        let dir = TableDirectory::parse(data, index).ok()?;
        let names = parse_name(dir.table(data, Tag::new("name")).ok()??).ok()?;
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
        // The bold Theano fonts are `Regular` in one name, `Bold` in the
        // other.
        let style = match (style_of(&sub), get(2).and_then(|s| style_of(&s))) {
            (Some(Style::Regular), Some(Style::Bold)) => Some(Style::Bold),
            (style, _) => style,
        };
        let size = dir
            .table(data, Tag::new("GPOS"))
            .ok()
            .flatten()
            .and_then(gpos_size);
        let os2 = dir.table(data, Tag::new("OS/2")).ok().flatten();
        let weight = os2
            .and_then(|t| t.get(4..6))
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        let lower = sub.to_lowercase();
        let slanted = lower.contains("slanted");
        let italic = os2
            .and_then(|t| t.get(62..64))
            .is_some_and(|b| b[1] & 1 != 0)
            || lower.contains("italic")
            || lower.contains("oblique")
            || slanted;
        Some(NameEntry {
            path: path.to_path_buf(),
            index,
            families,
            fullname: normalize(&get(4).unwrap_or_default()),
            psname: normalize(&get(6).unwrap_or_default()),
            stem: normalize(
                &path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            style,
            size,
            weight,
            italic,
            slanted,
        })
    }
}

/// The number of fonts in `data`: that of a collection's header (at most
/// 1024), else 1.
fn collection_size(data: &[u8]) -> u32 {
    if !data.starts_with(b"ttcf") {
        return 1;
    }
    data.get(8..12).map_or(0, |b| {
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]).min(1024)
    })
}

/// The number of the font of file `path` that the subfont selector of a
/// request names (`file.ttc(2)`): a number, or a PostScript name compared
/// as font names are (`NotoSerifCJKkr-Regular` and `Noto Serif CJK KR
/// Regular` both select font 1 of `NotoSerifCJK-Regular.ttc`). Observed:
/// a name no member has (such as a full name) selects the first font.
pub fn subfont_index(path: &Path, subfont: &str) -> u32 {
    if let Ok(n) = subfont.trim().parse() {
        return n;
    }
    let n = normalize(subfont);
    NameEntry::read(path)
        .into_iter()
        .find(|e| e.psname == n)
        .map_or(0, |e| e.index)
}

/// The font files of `dirs`, in their order of precedence (files are
/// sorted within each directory). A file found through several
/// directories keeps the place of the first and the path of the last: in
/// Debian's TeX Live, whose fonts are links to the system's, luaotfload
/// gives the TeX tree's path (`…/texmf-dist/…/DejaVuSans.ttf`, observed).
fn font_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut place: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for d in dirs {
        if d.as_os_str().is_empty() || d == Path::new(".") {
            continue;
        }
        let mut found = Vec::new();
        walk(d, &mut found, 0);
        found.sort_by(|a, b| path_order(&a.path, &b.path));
        // The directory of the previous file, resolved: only links are
        // resolved one by one, as there are thousands of files.
        let mut resolved: Option<(PathBuf, Option<PathBuf>)> = None;
        for Found { path: p, link } in found {
            if !seen.insert(p.clone()) {
                continue;
            }
            let real = match (p.parent(), p.file_name()) {
                (Some(dir), Some(name)) if !link => {
                    if resolved.as_ref().is_none_or(|(d, _)| d != dir) {
                        resolved = Some((dir.to_path_buf(), std::fs::canonicalize(dir).ok()));
                    }
                    resolved
                        .as_ref()
                        .and_then(|(_, real)| real.as_ref())
                        .map(|real| real.join(name))
                }
                _ => std::fs::canonicalize(&p).ok(),
            }
            .unwrap_or_else(|| p.clone());
            match place.get(&real) {
                Some(&i) => files[i] = p,
                None => {
                    place.insert(real, files.len());
                    files.push(p);
                }
            }
        }
    }
    files
}

// The cache file: a magic number, then per font file its path, size,
// modification time (ns), the number of its fonts (0 if it is none) and
// their entries, each with the font's number in the file.

const CACHE_MAGIC: &[u8; 8] = b"RTXNAME4";

/// Size and modification time of a font file.
type Stamp = (u64, u64);

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| {
        (h ^ u64::from(x)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn write_cache(path: &Path, records: &[(PathBuf, Stamp, Vec<NameEntry>)]) {
    let mut out = CACHE_MAGIC.to_vec();
    for (p, (len, time), entries) in records {
        let Some(ps) = p.to_str() else {
            continue;
        };
        put_str(&mut out, ps);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in entries {
            out.extend_from_slice(&e.index.to_le_bytes());
            out.extend_from_slice(&(e.families.len() as u32).to_le_bytes());
            for f in &e.families {
                put_str(&mut out, f);
            }
            put_str(&mut out, &e.fullname);
            put_str(&mut out, &e.psname);
            put_str(&mut out, &e.stem);
            out.push(match e.style {
                None => 0,
                Some(Style::Regular) => 1,
                Some(Style::Bold) => 2,
                Some(Style::Italic) => 3,
                Some(Style::BoldItalic) => 4,
            });
            match e.size {
                Some(s) => {
                    out.push(1);
                    for v in s {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                }
                None => out.push(0),
            }
            out.extend_from_slice(&e.weight.to_le_bytes());
            out.push(u8::from(e.italic) | u8::from(e.slanted) << 1);
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Through a temporary file and a rename; failures are ignored (the
    // cache is an optimization).
    let tmp = path.with_extension(format!("tmp{}", retex_kpath::process_id()));
    if std::fs::write(&tmp, out).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

type CacheMap = std::collections::HashMap<PathBuf, (Stamp, Vec<NameEntry>)>;

fn read_cache(b: &[u8]) -> Option<CacheMap> {
    let mut r = b.strip_prefix(CACHE_MAGIC)?;
    fn take<'a>(r: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, b) = r.split_at_checked(n)?;
        *r = b;
        Some(a)
    }
    fn u32_(r: &mut &[u8]) -> Option<u32> {
        Some(u32::from_le_bytes(take(r, 4)?.try_into().ok()?))
    }
    fn u64_(r: &mut &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(take(r, 8)?.try_into().ok()?))
    }
    fn str_(r: &mut &[u8]) -> Option<String> {
        let n = u32_(r)? as usize;
        String::from_utf8(take(r, n)?.to_vec()).ok()
    }
    let mut map = CacheMap::new();
    while !r.is_empty() {
        let path = PathBuf::from(str_(&mut r)?);
        let stamp = (u64_(&mut r)?, u64_(&mut r)?);
        let count = u32_(&mut r)? as usize;
        let mut entries = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            let index = u32_(&mut r)?;
            let n = u32_(&mut r)? as usize;
            let mut families = Vec::with_capacity(n.min(64));
            for _ in 0..n {
                families.push(str_(&mut r)?);
            }
            let fullname = str_(&mut r)?;
            let psname = str_(&mut r)?;
            let stem = str_(&mut r)?;
            let style = match take(&mut r, 1)?[0] {
                1 => Some(Style::Regular),
                2 => Some(Style::Bold),
                3 => Some(Style::Italic),
                4 => Some(Style::BoldItalic),
                _ => None,
            };
            let size = match take(&mut r, 1)?[0] {
                0 => None,
                _ => {
                    let mut s = [0u16; 3];
                    for v in &mut s {
                        *v = u16::from_le_bytes(take(&mut r, 2)?.try_into().ok()?);
                    }
                    Some(s)
                }
            };
            let weight = u16::from_le_bytes(take(&mut r, 2)?.try_into().ok()?);
            let slant = take(&mut r, 1)?[0];
            entries.push(NameEntry {
                path: path.clone(),
                index,
                families,
                fullname,
                psname,
                stem,
                style,
                size,
                weight,
                italic: slant & 1 != 0,
                slanted: slant & 2 != 0,
            });
        }
        map.insert(path, (stamp, entries));
    }
    Some(map)
}

/// A font file of a directory tree.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    path: PathBuf,
    /// Whether it is a symbolic link (or its type is not known).
    link: bool,
}

/// The order of [`Path`]s of one tree (names joined to the same root):
/// by components. Comparing bytes, with the separator before any other,
/// gives the same order much faster.
fn path_order(a: &Path, b: &Path) -> std::cmp::Ordering {
    let (x, y) = (
        a.as_os_str().as_encoded_bytes(),
        b.as_os_str().as_encoded_bytes(),
    );
    let key = |c: u8| {
        if std::path::is_separator(char::from(c)) {
            0
        } else {
            u16::from(c) + 1
        }
    };
    match x.iter().zip(y).position(|(p, q)| p != q) {
        Some(i) => key(x[i]).cmp(&key(y[i])),
        None => x.len().cmp(&y.len()),
    }
}

fn walk(dir: &Path, out: &mut Vec<Found>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        // The type is in the directory: only links need another look.
        let kind = e.file_type().ok();
        let link = kind.is_none_or(|t| t.is_symlink());
        let path = e.path();
        if kind.is_some_and(|t| t.is_dir()) || link && path.is_dir() {
            walk(&path, out, depth + 1);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && matches!(
                ext.to_ascii_lowercase().as_str(),
                "otf" | "ttf" | "otc" | "ttc"
            )
        {
            out.push(Found { path, link });
        }
    }
}

/// The cache file of the database of `dirs` in `cache_dir`.
fn cache_file(dirs: &[PathBuf], cache_dir: &Path) -> PathBuf {
    let key: Vec<u8> = dirs
        .iter()
        .flat_map(|d| {
            d.to_string_lossy()
                .into_owned()
                .into_bytes()
                .into_iter()
                .chain([0])
        })
        .collect();
    // The file of each format version is its own (versions of retex that
    // share a cache directory do not rewrite each other's).
    cache_dir.join(format!("fontnames4-{:016x}.idx", fnv(&key)))
}

/// The databases of [`NameDatabase::shared`], by directories.
type Shared = Vec<(Vec<PathBuf>, std::sync::Arc<NameDatabase>)>;
static SHARED: std::sync::Mutex<Shared> = std::sync::Mutex::new(Vec::new());
/// The thread of [`NameDatabase::prepare_shared`].
static PREPARING: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> =
    std::sync::Mutex::new(None);

impl NameDatabase {
    /// The database of `dirs`, scanned once per process (the font loader
    /// and SVG text share it), through the cache file in `cache_dir`.
    pub fn shared(dirs: Vec<PathBuf>, cache_dir: Option<&Path>) -> std::sync::Arc<NameDatabase> {
        let mut c = SHARED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, db)) = c.iter().find(|(d, _)| *d == dirs) {
            return db.clone();
        }
        let db = std::sync::Arc::new(NameDatabase::scan_cached(&dirs, cache_dir));
        c.push((dirs, db.clone()));
        db
    }

    /// Starts scanning `dirs` for [`NameDatabase::shared`] in a thread of
    /// its own, if a cache file makes this quick: a LuaLaTeX run needs the
    /// database for its first OpenType font, and has other work before.
    /// [`NameDatabase::finish_preparing`] ends the thread.
    pub fn prepare_shared(dirs: Vec<PathBuf>, cache_dir: Option<&Path>) {
        let Some(cache_dir) = cache_dir else {
            return;
        };
        let known = SHARED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|(d, _)| *d == dirs);
        if known || !cache_file(&dirs, cache_dir).is_file() {
            return;
        }
        let mut t = PREPARING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if t.is_some() {
            return;
        }
        let cache_dir = cache_dir.to_path_buf();
        // Without threads, the first font waits for the scan.
        *t = std::thread::Builder::new()
            .name("retex font names".to_owned())
            .spawn(move || {
                NameDatabase::shared(dirs, Some(&cache_dir));
            })
            .ok();
    }

    /// Waits for the thread of [`NameDatabase::prepare_shared`] (before
    /// the process forks).
    pub fn finish_preparing() {
        let t = PREPARING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }

    /// Forgets the databases of [`NameDatabase::shared`]: the next one
    /// is scanned again (after fonts were installed), reading only the
    /// files that are new or changed.
    pub fn forget_shared() {
        SHARED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// The database with its entries ordered by `rank` (lowest first),
    /// keeping their order within a rank.
    pub fn reordered(&self, rank: impl Fn(&Path) -> usize) -> NameDatabase {
        let mut entries = self.entries.clone();
        entries.sort_by_key(|e| rank(&e.path));
        NameDatabase { entries }
    }

    /// Scans `dirs` recursively for `.otf`, `.ttf`, `.otc` and `.ttc`
    /// files.
    pub fn scan(dirs: &[PathBuf]) -> NameDatabase {
        NameDatabase::scan_cached(dirs, None)
    }

    /// Like [`NameDatabase::scan`], reading again only the files whose
    /// size or modification time changed since the cache file in
    /// `cache_dir` was written (all files without one).
    pub fn scan_cached(dirs: &[PathBuf], cache_dir: Option<&Path>) -> NameDatabase {
        let files = font_files(dirs);
        let cache_file = cache_dir.map(|d| cache_file(dirs, d));
        let mut old = cache_file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| read_cache(&b))
            .unwrap_or_default();
        let mut changed = old.len() != files.len();
        let mut records = Vec::with_capacity(files.len());
        for p in files {
            let stamp = std::fs::metadata(&p).ok().map(|m| {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos() as u64);
                (m.len(), t)
            });
            let entry = match (old.remove(&p), stamp) {
                (Some((s, e)), Some(now)) if s == now => e,
                _ => {
                    changed = true;
                    NameEntry::read(&p)
                }
            };
            records.push((p, stamp.unwrap_or_default(), entry));
        }
        if changed && let Some(f) = &cache_file {
            write_cache(f, &records);
        }
        NameDatabase {
            entries: records.into_iter().flat_map(|(_, _, e)| e).collect(),
        }
    }

    /// The files of every member of family `name` (all weights, widths
    /// and styles), in index order. Of a family with optical sizes, only
    /// the size closest to 10pt (as a browser chooses `Latin Modern
    /// Roman`, from `lmroman10-regular`, not `lmroman5-regular`). Of a
    /// collection, only its first font (the one its readers take).
    pub fn family_files(&self, name: &str) -> Vec<&Path> {
        let n = normalize(name);
        let members: Vec<&NameEntry> = self
            .entries
            .iter()
            .filter(|e| e.index == 0 && e.families.contains(&n))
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

    /// Finds the font for font name `name` with `style` at `size` (scaled
    /// points; non-positive for a `scaled` request): its file and its
    /// number in it.
    pub fn lookup(&self, name: &str, style: Style, size: i32) -> Option<&NameEntry> {
        let n = normalize(name);
        // Exact full-name, PostScript-name or file matches first; among
        // fonts sharing a full name, the regular one (`Fira Mono` is the
        // full name of both FiraMono-Regular and FiraMono-Oblique).
        if style == Style::Regular {
            let mut exact = self
                .entries
                .iter()
                .filter(|e| e.fullname == n || e.psname == n || e.stem == n);
            if let Some(first) = exact.next() {
                let e = std::iter::once(first)
                    .chain(exact)
                    .find(|e| e.style == Some(Style::Regular))
                    .unwrap_or(first);
                return Some(e);
            }
        }
        let mut cands: Vec<&NameEntry> = self
            .entries
            .iter()
            .filter(|e| e.families.contains(&n) && e.style == Some(style))
            .collect();
        // A slanted font is the italic of a family without one (AlgolRevived).
        // Where there are both, luaotfload takes either: in copies of TeX
        // Gyre PagellaX under other file names, the later one in the
        // directory's order on the disk. Here it is always the italic.
        if cands.iter().any(|e| !e.slanted) {
            cands.retain(|e| !e.slanted);
        }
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
                                // Latin Modern Roman Slanted is a family.
                                && !n.ends_with("slanted")
                                && !n[f.len()..].is_empty()
                                && e.style != Some(Style::Regular)
                        })
                })
                .collect();
        }
        // Observed: `EB Garamond 12 Italic` with the style I is the font of
        // that full name, not the italic of the family `EB Garamond`.
        if cands.iter().any(|e| e.fullname == n) {
            cands.retain(|e| e.fullname == n);
        }
        if style == Style::Regular {
            // Of several regular members, the one whose weight class is
            // nearest to 400, the first of equal ones (observed with
            // luaotfload: FiraSans-Regular, 400, before FiraSans-Book,
            // 350; NewCM10-Book before NewCM10-Regular, both 400, #88).
            // A font without an `OS/2` table counts as 400.
            cands.sort_by_key(|e| match e.weight {
                0 => 0,
                w => (i32::from(w) - 400).abs(),
            });
        }
        if cands.is_empty() {
            // A family whose members have other weights (culmus's Frank
            // Ruehl CLM: Medium, MediumOblique, Bold, BoldOblique): the
            // member of the requested slant nearest to the weight
            // (observed in luaotfload: Medium for the regular style,
            // MediumOblique for the italic).
            // For the bold italic, only a font heavier than the regular that
            // is not another plain style (observed: the regular of Latin
            // Modern Roman Caps, which has an oblique).
            let slanted = matches!(style, Style::Italic | Style::BoldItalic);
            let fits = |e: &NameEntry| {
                style != Style::BoldItalic || (e.style.is_none() && e.weight >= 500)
            };
            let target: i32 = if matches!(style, Style::Bold | Style::BoldItalic) {
                700
            } else {
                400
            };
            if let Some(e) = self
                .entries
                .iter()
                .filter(|e| e.families.contains(&n) && e.italic == slanted && e.weight > 0)
                .filter(|e| fits(e))
                .min_by_key(|e| ((i32::from(e.weight) - target).abs(), e.weight))
            {
                return Some(e);
            }
            // A family without the requested style falls back to its
            // regular member (e.g. "Latin Modern Math/B").
            if style != Style::Regular
                && let Some(e) = self.lookup(name, Style::Regular, size)
            {
                return Some(e);
            }
            // A family of italics alone (CMU Classical Serif): the nearest
            // weight.
            return self
                .entries
                .iter()
                .filter(|e| e.families.contains(&n))
                .min_by_key(|e| ((i32::from(e.weight) - target).abs(), e.weight));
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
            return Some(e);
        }
        let sized: Vec<&&NameEntry> = cands.iter().collect();
        if let Some(e) = sized.iter().find(|e| {
            let [_, lo, hi] = e.size.unwrap_or_default();
            hi > 0 && f64::from(lo) < dp && dp <= f64::from(hi)
        }) {
            return Some(e);
        }
        sized
            .iter()
            .min_by(|a, b| {
                let da = (f64::from(a.size.unwrap_or_default()[0]) - dp).abs();
                let db = (f64::from(b.size.unwrap_or_default()[0]) - dp).abs();
                da.total_cmp(&db)
            })
            .map(|e| **e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font reached through several directories keeps the place of the
    /// first and the path of the last, whether the file or its directory
    /// is a link.
    #[cfg(unix)]
    #[test]
    fn linked_files_are_listed_once() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("retex-names-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sys, tex) = (root.join("sys"), root.join("tex"));
        std::fs::create_dir_all(sys.join("sub")).unwrap();
        std::fs::create_dir_all(&tex).unwrap();
        for f in ["a.otf", "b.ttf", "sub/c.otf", "readme.txt"] {
            std::fs::write(sys.join(f), "").unwrap();
        }
        symlink(sys.join("a.otf"), tex.join("z.otf")).unwrap();
        symlink(sys.join("sub"), tex.join("linked")).unwrap();
        symlink(root.join("missing.otf"), tex.join("broken.otf")).unwrap();
        let files = font_files(&[sys.clone(), tex.clone(), sys.clone()]);
        assert_eq!(
            files,
            [
                tex.join("z.otf"),
                sys.join("b.ttf"),
                tex.join("linked/c.otf"),
                tex.join("broken.otf"),
            ]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// `reordered` sorts by rank and keeps the order within a rank
    /// (`fonts.names.set_location_precedence{"local", "texmf", "system"}`).
    #[test]
    fn reordered_keeps_order_within_a_rank() {
        let db = NameDatabase {
            entries: vec![
                entry("/sys/a.otf", "A", None, None),
                entry("/tex/a.otf", "A", None, None),
                entry("/sys/b.otf", "B", None, None),
                entry("/tex/b.otf", "B", None, None),
            ],
        };
        let texmf_first = db.reordered(|p| usize::from(p.starts_with("/sys")));
        let paths: Vec<&Path> = texmf_first
            .entries
            .iter()
            .map(|e| e.path.as_path())
            .collect();
        assert_eq!(
            paths,
            [
                Path::new("/tex/a.otf"),
                Path::new("/tex/b.otf"),
                Path::new("/sys/a.otf"),
                Path::new("/sys/b.otf")
            ]
        );
    }

    /// Files in their directories' order; a file linked from a later
    /// directory keeps its first place and takes the later path (Debian's
    /// TeX tree links to the system's fonts).
    #[cfg(unix)]
    #[test]
    fn font_files_order_and_links() {
        let root = std::env::temp_dir().join(format!("retex-names-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sys, tex) = (root.join("sys"), root.join("tex"));
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(sys.join("a.otf"), "a").unwrap();
        std::fs::write(sys.join("b.otf"), "b").unwrap();
        std::fs::write(tex.join("b.otf"), "other b").unwrap();
        std::os::unix::fs::symlink(sys.join("a.otf"), tex.join("a.otf")).unwrap();
        let files = font_files(&[sys.clone(), tex.clone()]);
        assert_eq!(
            files,
            [tex.join("a.otf"), sys.join("b.otf"), tex.join("b.otf")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn path_order_is_by_components() {
        let paths = [
            "/f/a.otf",
            "/f/a/b.otf",
            "/f/a-b/c.otf",
            "/f/a b/c.otf",
            "/f/ab.otf",
            "/f/a",
            "/f/A.otf",
            "/f/é/x.otf",
            "/f/a!/x.otf",
        ];
        for a in paths.map(Path::new) {
            for b in paths.map(Path::new) {
                assert_eq!(path_order(a, b), a.cmp(b), "{a:?} {b:?}");
            }
        }
    }

    fn path(e: Option<&NameEntry>) -> Option<&Path> {
        e.map(|e| e.path.as_path())
    }

    fn entry(path: &str, family: &str, style: Option<Style>, size: Option<[u16; 3]>) -> NameEntry {
        NameEntry {
            path: PathBuf::from(path),
            index: 0,
            families: vec![normalize(family)],
            fullname: normalize(path),
            psname: String::new(),
            stem: normalize(path),
            style,
            size,
            weight: 0,
            italic: false,
            slanted: path.contains("Slanted"),
        }
    }

    #[test]
    fn full_name_with_another_style() {
        let face = |path: &str, family, full: &str, style| NameEntry {
            fullname: normalize(full),
            ..entry(path, family, Some(style), None)
        };
        let db = NameDatabase {
            entries: vec![
                face("It.otf", "EB Garamond", "EB Garamond Italic", Style::Italic),
                face(
                    "It12.ttf",
                    "EB Garamond",
                    "EB Garamond 12 Italic",
                    Style::Italic,
                ),
            ],
        };
        let find = |n, style| path(db.lookup(n, style, 0)).map(Path::to_path_buf);
        let it12 = Some("It12.ttf".into());
        assert_eq!(find("EB Garamond 12 Italic", Style::Italic), it12);
        assert_eq!(find("EB Garamond 12 Italic", Style::Regular), it12);
        assert_eq!(find("EB Garamond", Style::Italic), Some("It.otf".into()));
    }

    #[test]
    fn family_without_a_regular_member() {
        let face = |path: &str, style, weight, italic| NameEntry {
            weight,
            italic,
            ..entry(path, "Frank Ruehl CLM", style, None)
        };
        let db = NameDatabase {
            entries: vec![
                face("FrankRuehlCLM-Bold.ttf", Some(Style::Bold), 700, false),
                face("FrankRuehlCLM-BoldOblique.ttf", None, 700, true),
                face("FrankRuehlCLM-Medium.ttf", None, 500, false),
                face("FrankRuehlCLM-MediumOblique.ttf", None, 500, true),
            ],
        };
        let find = |style| path(db.lookup("Frank Ruehl CLM", style, 0)).map(Path::to_path_buf);
        assert_eq!(
            find(Style::Regular),
            Some("FrankRuehlCLM-Medium.ttf".into())
        );
        assert_eq!(
            find(Style::Italic),
            Some("FrankRuehlCLM-MediumOblique.ttf".into())
        );
        assert_eq!(find(Style::Bold), Some("FrankRuehlCLM-Bold.ttf".into()));
        assert_eq!(
            find(Style::BoldItalic),
            Some("FrankRuehlCLM-BoldOblique.ttf".into())
        );
    }

    #[test]
    fn slanted_fonts_and_missing_bold_italics() {
        let it = Some(Style::Italic);
        let face = |path: &str, family, weight, italic| NameEntry {
            weight,
            italic,
            ..entry(
                path,
                family,
                if italic { it } else { Some(Style::Regular) },
                None,
            )
        };
        let db = NameDatabase {
            entries: vec![
                face("Algol-Slanted", "Algol", 400, true),
                face("Algol", "Algol", 400, false),
                face("X-Slanted", "X", 400, true),
                face("X-Italic", "X", 400, true),
                face("caps-oblique", "Caps", 400, true),
                face("caps-regular", "Caps", 400, false),
                face("cmu-italic", "Classical", 500, true),
                face("lm-italic", "Latin Modern", 400, true),
                face("lm-slanted", "Latin Modern Slanted", 400, false),
            ],
        };
        let find = |n, style| path(db.lookup(n, style, 0)).map(Path::to_path_buf);
        assert_eq!(style_of("Slanted"), it);
        assert_eq!(style_of("BoldSlanted"), Some(Style::BoldItalic));
        let italic = |n| find(n, Style::Italic);
        assert_eq!(italic("Algol"), Some("Algol-Slanted".into()));
        assert_eq!(italic("X"), Some("X-Italic".into()));
        // Not the oblique, which is not bold.
        let bi = find("Caps", Style::BoldItalic);
        assert_eq!(bi, Some("caps-regular".into()));
        // The only font of its family stands for all styles.
        for style in [Style::Regular, Style::Bold, Style::BoldItalic] {
            assert_eq!(find("Classical", style), Some("cmu-italic".into()));
        }
        // A family's name, not the slanted style of `Latin Modern`.
        assert_eq!(italic("Latin Modern Slanted"), Some("lm-slanted".into()));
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
    fn regular_font_of_a_shared_full_name() {
        let mut oblique = entry("FiraMono-Oblique", "Fira Mono", Some(Style::Italic), None);
        let mut regular = entry("FiraMono-Regular", "Fira Mono", Some(Style::Regular), None);
        oblique.fullname = normalize("Fira Mono");
        regular.fullname = normalize("Fira Mono");
        let db = NameDatabase {
            entries: vec![oblique, regular],
        };
        assert_eq!(
            path(db.lookup("Fira Mono", Style::Regular, 0)),
            Some(Path::new("FiraMono-Regular"))
        );
        assert_eq!(
            path(db.lookup("Fira Mono", Style::Italic, 0)),
            Some(Path::new("FiraMono-Oblique"))
        );
    }

    #[test]
    fn regular_member_nearest_to_the_regular_weight() {
        let mut book = entry("FiraSans-Book", "Fira Sans", Some(Style::Regular), None);
        book.weight = 350;
        let mut regular = entry("FiraSans-Regular", "Fira Sans", Some(Style::Regular), None);
        regular.weight = 400;
        let db = NameDatabase {
            entries: vec![book, regular],
        };
        assert_eq!(
            path(db.lookup("Fira Sans", Style::Regular, 0)),
            Some(Path::new("FiraSans-Regular"))
        );
        assert_eq!(
            path(db.lookup("Fira Sans Book", Style::Regular, 0)),
            Some(Path::new("FiraSans-Book"))
        );
        // Of equal weights, the first: New Computer Modern's Book and
        // Regular are both 400, and luaotfload takes Book (#88).
        let mut book = entry(
            "NewCM10-Book",
            "NewComputerModern",
            Some(Style::Regular),
            None,
        );
        book.weight = 400;
        let mut regular = entry(
            "NewCM10-Regular",
            "NewComputerModern",
            Some(Style::Regular),
            None,
        );
        regular.weight = 400;
        let db = NameDatabase {
            entries: vec![book, regular],
        };
        assert_eq!(
            path(db.lookup("NewComputerModern", Style::Regular, 0)),
            Some(Path::new("NewCM10-Book"))
        );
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
            path(db.lookup("EB Garamond", Style::Regular, 8 * 65536)),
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
            path(db.lookup("Latin Modern Roman", Style::Regular, 8 * 65536)),
            Some(Path::new("lm8"))
        );
    }

    #[test]
    fn cache_round_trip() {
        let e = entry(
            "a.otf",
            "Fam",
            Some(Style::BoldItalic),
            Some([100, 95, 110]),
        );
        let f = entry("b.ttf", "Other", None, None);
        // The members of a collection.
        let mut g0 = entry("d.ttc", "Noto Serif CJK JP", Some(Style::Regular), None);
        let mut g1 = g0.clone();
        g1.index = 1;
        g1.families = vec![normalize("Noto Serif CJK KR")];
        g0.path = PathBuf::from("d.ttc");
        g1.path = PathBuf::from("d.ttc");
        let dir = std::env::temp_dir().join(format!("retex-names-{}", std::process::id()));
        let path = dir.join("n.idx");
        write_cache(
            &path,
            &[
                (PathBuf::from("a.otf"), (10, 20), vec![e.clone()]),
                (PathBuf::from("b.ttf"), (30, 40), vec![f.clone()]),
                (PathBuf::from("c.ttf"), (50, 60), Vec::new()),
                (
                    PathBuf::from("d.ttc"),
                    (70, 80),
                    vec![g0.clone(), g1.clone()],
                ),
            ],
        );
        let map = read_cache(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(map[Path::new("a.otf")], ((10, 20), vec![e]));
        assert_eq!(map[Path::new("b.ttf")], ((30, 40), vec![f]));
        assert_eq!(map[Path::new("c.ttf")], ((50, 60), Vec::new()));
        assert_eq!(map[Path::new("d.ttc")], ((70, 80), vec![g0, g1]));
        let _ = std::fs::remove_dir_all(dir);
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
