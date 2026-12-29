//! `ls-R` filename databases and on-disk directory expansion.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One parsed `ls-R` database, in its serialized form.
///
/// The index is a single byte buffer (the same bytes as the on-disk cache):
/// a header, the directory names, the raw database text, and entries of
/// (name hash, name offset, name length, directory index) sorted by hash.
/// Lookups binary-search the entries in place, so loading a cached index
/// costs one file read and no per-entry work.
#[derive(Debug)]
pub struct LsR {
    buf: Vec<u8>,
    root: String,
    /// Offset (into `buf`) of each directory record.
    dir_offsets: Vec<u32>,
    data_at: usize,
    entries_at: usize,
    n_entries: usize,
}

/// Magic bytes of a serialized ls-R index.
const CACHE_MAGIC: &[u8; 8] = b"RTXLSR03";
const ENTRY: usize = 20;

/// FNV-1a over a file name.
fn name_hash(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn rd_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn rd_u64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

impl LsR {
    /// Parses the content of the `ls-R` file at the root of `root`. `size`
    /// and `mtime` identify the source for cache validation.
    pub fn parse(root: &str, bytes: &[u8], size: u64, mtime: (i64, u32)) -> LsR {
        let mut dirs: Vec<String> = Vec::new();
        let mut entries: Vec<(u64, u32, u32, u32)> = Vec::with_capacity(bytes.len() / 16);
        let mut current: Option<u32> = None;
        let mut pos = 0usize;
        while pos < bytes.len() {
            let end = memchr_nl(bytes, pos);
            let mut line = &bytes[pos..end];
            let start = pos;
            pos = end + 1;
            if let Some(l) = line.strip_suffix(b"\r") {
                line = l;
            }
            if line.is_empty() || line[0] == b'%' {
                continue;
            }
            if let Some(dir) = line.strip_suffix(b":") {
                let dir = String::from_utf8_lossy(dir);
                let rel = dir.strip_prefix("./").unwrap_or(&dir);
                let abs = if dir.starts_with('/') {
                    dir.trim_end_matches('/').to_owned()
                } else if rel == "." || rel.is_empty() {
                    root.to_owned()
                } else {
                    format!("{root}/{}", rel.trim_end_matches('/'))
                };
                // Hidden directories are skipped, as in kpathsea.
                let hidden = rel.split('/').any(|c| c.starts_with('.') && c != ".");
                current = if hidden {
                    None
                } else {
                    dirs.push(format!("{abs}/"));
                    Some((dirs.len() - 1) as u32)
                };
                continue;
            }
            if let Some(idx) = current {
                if line == b"." || line == b".." {
                    continue;
                }
                entries.push((name_hash(line), start as u32, line.len() as u32, idx));
            }
        }
        // ls-R lists subdirectories as entries of their parent too; they
        // are not files, so drop them (each also has its own section).
        let dir_set: std::collections::HashSet<&str> = dirs.iter().map(String::as_str).collect();
        entries.retain(|&(_, off, len, d)| {
            let name = String::from_utf8_lossy(&bytes[off as usize..(off + len) as usize]);
            !dir_set.contains(format!("{}{name}/", dirs[d as usize]).as_str())
        });
        // Stable sort keeps database order among equal hashes.
        entries.sort_by_key(|e| e.0);
        // Serialize.
        let mut out = Vec::with_capacity(bytes.len() + entries.len() * ENTRY + dirs.len() * 48);
        out.extend_from_slice(CACHE_MAGIC);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(mtime.0 as u64).to_le_bytes());
        out.extend_from_slice(&mtime.1.to_le_bytes());
        out.extend_from_slice(&(root.len() as u32).to_le_bytes());
        out.extend_from_slice(root.as_bytes());
        out.extend_from_slice(&(dirs.len() as u32).to_le_bytes());
        for d in &dirs {
            out.extend_from_slice(&(d.len() as u32).to_le_bytes());
            out.extend_from_slice(d.as_bytes());
        }
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in &entries {
            out.extend_from_slice(&e.0.to_le_bytes());
            out.extend_from_slice(&e.1.to_le_bytes());
            out.extend_from_slice(&e.2.to_le_bytes());
            out.extend_from_slice(&e.3.to_le_bytes());
        }
        LsR::from_buf(out, size, mtime).expect("freshly serialized index is valid")
    }

    /// The serialized index (written to the cache).
    pub fn bytes(&self) -> &[u8] {
        &self.buf
    }

    /// Uses a serialized index if it is valid and matches the source's size
    /// and modification time.
    pub fn from_buf(buf: Vec<u8>, size: u64, mtime: (i64, u32)) -> Option<LsR> {
        if buf.get(..8)? != CACHE_MAGIC {
            return None;
        }
        if rd_u64(&buf, 8)? != size
            || rd_u64(&buf, 16)? as i64 != mtime.0
            || rd_u32(&buf, 24)? != mtime.1
        {
            return None;
        }
        let mut at = 28;
        let rl = rd_u32(&buf, at)? as usize;
        let root = std::str::from_utf8(buf.get(at + 4..at + 4 + rl)?)
            .ok()?
            .to_owned();
        at += 4 + rl;
        let n_dirs = rd_u32(&buf, at)? as usize;
        at += 4;
        let mut dir_offsets = Vec::with_capacity(n_dirs);
        for _ in 0..n_dirs {
            dir_offsets.push(at as u32);
            let l = rd_u32(&buf, at)? as usize;
            at += 4 + l;
        }
        let dl = rd_u32(&buf, at)? as usize;
        let data_at = at + 4;
        at = data_at + dl;
        let n_entries = rd_u32(&buf, at)? as usize;
        let entries_at = at + 4;
        if buf.len() < entries_at + n_entries.checked_mul(ENTRY)? {
            return None;
        }
        let db = LsR {
            buf,
            root,
            dir_offsets,
            data_at,
            entries_at,
            n_entries,
        };
        Some(db)
    }

    /// Whether this database is responsible for path element `elt`.
    pub fn covers(&self, elt: &str) -> bool {
        elt.starts_with(&self.root)
            && matches!(elt.as_bytes().get(self.root.len()), None | Some(b'/'))
    }

    fn entry(&self, i: usize) -> (u64, usize, usize, usize) {
        let at = self.entries_at + i * ENTRY;
        let b = &self.buf;
        (
            rd_u64(b, at).unwrap_or(0),
            rd_u32(b, at + 8).unwrap_or(0) as usize,
            rd_u32(b, at + 12).unwrap_or(0) as usize,
            rd_u32(b, at + 16).unwrap_or(0) as usize,
        )
    }

    /// The name of directory `i` (absolute, with trailing slash).
    fn dir(&self, i: usize) -> &str {
        let Some(&at) = self.dir_offsets.get(i) else {
            return "";
        };
        let at = at as usize;
        let l = rd_u32(&self.buf, at).unwrap_or(0) as usize;
        std::str::from_utf8(self.buf.get(at + 4..at + 4 + l).unwrap_or(&[])).unwrap_or("")
    }

    /// The file names in the database.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        (0..self.n_entries).filter_map(|i| {
            let (_, off, len, _) = self.entry(i);
            let start = self.data_at + off;
            std::str::from_utf8(self.buf.get(start..start + len)?).ok()
        })
    }

    /// Finds `name` (which may contain directory components) in a directory
    /// matching the path element `elt`.
    pub fn lookup(&self, name: &str, elt: &str) -> Option<PathBuf> {
        self.each(name, elt, &mut |_| false)
    }

    /// All the files [`lookup`](Self::lookup) finds the first of.
    pub fn lookup_all(&self, name: &str, elt: &str) -> Vec<PathBuf> {
        let mut out = Vec::new();
        self.each(name, elt, &mut |p| {
            out.push(p.to_owned());
            true
        });
        out
    }

    /// Gives `more` the files called `name` in the directories matching
    /// `elt`, and returns the one after which it wants no more.
    fn each(&self, name: &str, elt: &str, more: &mut dyn FnMut(&Path) -> bool) -> Option<PathBuf> {
        let (subdir, base) = match name.rfind('/') {
            Some(i) => (&name[..=i], &name[i + 1..]),
            None => ("", name),
        };
        let h = name_hash(base.as_bytes());
        // Binary search for the first entry with this hash.
        let (mut lo, mut hi) = (0usize, self.n_entries);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.entry(mid).0 < h {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut i = lo;
        while i < self.n_entries {
            let (eh, off, len, d) = self.entry(i);
            if eh != h {
                break;
            }
            let start = self.data_at + off;
            if self.buf.get(start..start + len) == Some(base.as_bytes()) {
                let dir = self.dir(d);
                if dir
                    .strip_suffix(subdir)
                    .is_some_and(|parent| elt_matches(elt, parent))
                {
                    let found = PathBuf::from(format!("{dir}{base}"));
                    if !more(&found) {
                        return Some(found);
                    }
                }
            }
            i += 1;
        }
        None
    }
}

/// Position of the next newline at or after `pos` (or the end).
fn memchr_nl(data: &[u8], pos: usize) -> usize {
    data[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(data.len(), |i| pos + i)
}

/// Whether directory `dir` (absolute, with trailing slash) matches the
/// path element `elt`, where `//` stands for any sequence of directories.
pub fn elt_matches(elt: &str, dir: &str) -> bool {
    // The slashes before a Windows network path (`//server/share`) are
    // part of its name.
    let (elt, dir) = match (elt.strip_prefix("//"), dir.strip_prefix("//")) {
        (Some(e), Some(d)) => (e, d),
        _ => (elt, dir),
    };
    let elt = if elt.ends_with('/') {
        elt.to_owned()
    } else {
        format!("{elt}/")
    };
    match_parts(&elt, dir)
}

fn match_parts(pattern: &str, dir: &str) -> bool {
    match pattern.find("//") {
        None => pattern == dir,
        Some(i) => {
            // Literal prefix up to and including the first slash of `//`.
            let prefix = &pattern[..=i];
            let rest = &pattern[i + 2..];
            let Some(tail) = dir.strip_prefix(prefix) else {
                return false;
            };
            if rest.is_empty() {
                return true;
            }
            // Try every directory boundary in `tail` as the start of `rest`.
            let mut start = 0;
            loop {
                if match_parts(&format!("/{rest}"), &format!("/{}", &tail[start..])) {
                    return true;
                }
                match tail[start..].find('/') {
                    Some(j) => start += j + 1,
                    None => return false,
                }
            }
        }
    }
}

/// Cache of on-disk directory expansions for path elements not covered by a
/// database.
#[derive(Debug, Default)]
pub struct DirCache {
    expanded: HashMap<String, Expanded>,
}

/// A path element expanded on disk: its directories in search order, and the
/// file names met while walking them, so that a lookup that can never succeed
/// costs no `stat` at all.
#[derive(Debug, Default)]
pub struct Expanded {
    pub dirs: Vec<String>,
    pub names: HashSet<String>,
    /// The same names in lower case: a file system that ignores case finds
    /// `BAR.tex` for `Bar.TEX`, and the fast path must not miss it.
    pub names_lower: HashSet<String>,
}

impl Expanded {
    fn add_name(&mut self, name: &str) {
        self.names.insert(name.to_owned());
        self.names_lower.insert(name.to_lowercase());
    }
}

impl DirCache {
    /// A file named `name` was written during the run: the name indexes
    /// of the elements already walked take it, so that a later lookup of
    /// it is not answered from a list made before it existed (a name
    /// added to an element where the file is not only costs the stats of
    /// that lookup).
    pub fn note_name(&mut self, name: &str) {
        for e in self.expanded.values_mut() {
            if !e.names_lower.is_empty() {
                e.add_name(name);
            }
        }
    }

    /// The directories that path element `elt` stands for, in search order.
    pub fn expand(&mut self, elt: &str) -> &Expanded {
        if !self.expanded.contains_key(elt) {
            let mut out = Expanded::default();
            expand_elt(elt, &mut out);
            self.expanded.insert(elt.to_owned(), out);
        }
        &self.expanded[elt]
    }
}

/// A path element with its leading slashes reduced to one, as kpathsea
/// does: `//` stands for any sequence of directories only after a name.
/// `$SELFAUTOPARENT/user/texmf` is `//user/texmf` when the TeX programs are
/// in `/usr/bin`, and must not search the whole disk. On Windows, two
/// slashes begin a network path (`//server/share`) and are kept.
pub fn normalize(elt: &str) -> &str {
    let slashes = elt.len() - elt.trim_start_matches('/').len();
    if slashes < 2 || cfg!(windows) && slashes == 2 {
        elt
    } else {
        &elt[slashes - 1..]
    }
}

fn expand_elt(elt: &str, out: &mut Expanded) {
    let start = elt.len() - elt.trim_start_matches('/').len();
    match elt[start..].find("//").map(|i| start + i) {
        None => {
            if Path::new(elt).is_dir() {
                out.dirs.push(elt.to_owned());
            }
            // No name index for a single directory: a file written during the
            // run must still be found, and one directory costs one stat.
        }
        Some(i) => {
            let base = &elt[..i];
            let rest = &elt[i + 2..];
            let mut found = Expanded::default();
            collect_subdirs(Path::new(base), &mut found);
            if rest.is_empty() {
                out.names.extend(found.names);
                out.names_lower.extend(found.names_lower);
            }
            for dir in found.dirs {
                if rest.is_empty() {
                    out.dirs.push(dir);
                } else {
                    expand_elt(&format!("{dir}/{rest}"), out);
                }
            }
        }
    }
}

/// Collects `dir` and all its subdirectories, depth first, in name order.
/// A symbolic link to a directory counts as a subdirectory (kpathsea follows
/// such links, and a personal tree linked into TEXMFHOME is common), except
/// a link back to a directory on the current path, which would recurse
/// without end.
fn collect_subdirs(dir: &Path, out: &mut Expanded) {
    let mut ancestors = Vec::new();
    collect_subdirs_in(dir, &mut ancestors, out);
}

fn collect_subdirs_in(dir: &Path, ancestors: &mut Vec<PathBuf>, out: &mut Expanded) {
    if !dir.is_dir() {
        return;
    }
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if ancestors.contains(&real) {
        return;
    }
    out.dirs.push(dir.to_string_lossy().into_owned());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = Vec::new();
    for e in entries.filter_map(Result::ok) {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_symlink() => {
                if e.path().is_dir() {
                    children.push(e.path());
                } else if e.path().is_file() {
                    out.add_name(&e.file_name().to_string_lossy());
                }
            }
            Ok(t) if t.is_dir() => children.push(e.path()),
            Ok(_) => out.add_name(&e.file_name().to_string_lossy()),
            Err(_) => {}
        }
    }
    children.sort();
    ancestors.push(real);
    for child in children {
        collect_subdirs_in(&child, ancestors, out);
    }
    ancestors.pop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_matching() {
        assert!(elt_matches("/t/tex//", "/t/tex/latex/base/"));
        assert!(elt_matches("/t/tex//", "/t/tex/"));
        assert!(!elt_matches("/t/tex/", "/t/tex/latex/"));
        assert!(elt_matches("/t/tex/", "/t/tex/"));
        assert!(elt_matches("/t//base/", "/t/a/b/base/"));
        assert!(!elt_matches("/t//base/", "/t/a/b/based/"));
        assert!(!elt_matches("/t/tex//", "/t/texmf/"));
    }

    #[test]
    fn leading_slashes_do_not_search_the_disk() {
        assert_eq!(normalize("/t/tex//"), "/t/tex//");
        assert_eq!(normalize("t//"), "t//");
        assert_eq!(normalize("///t//"), "/t//");
        assert_eq!(normalize("/"), "/");
        if cfg!(windows) {
            assert_eq!(normalize("//server/share//"), "//server/share//");
        } else {
            assert_eq!(normalize("//t/tex//"), "/t/tex//");
            assert_eq!(normalize("//"), "/");
        }
        // Not the directories `retex-none/texmf` anywhere on the disk.
        assert!(
            DirCache::default()
                .expand("//retex-none/texmf//")
                .dirs
                .is_empty()
        );
        // A network path is matched literally up to its own `//`.
        assert!(elt_matches("//srv/tl/tex//", "//srv/tl/tex/latex/"));
        assert!(!elt_matches("//tl/tex//", "//srv/tl/tex/latex/"));
    }

    #[test]
    fn lsr_lookup() {
        let db = LsR::parse(
            "/r",
            b"% ls-R\n./:\ntex\n\n./tex/latex/base:\narticle.cls\n\n./tex/.git:\narticle.cls\n",
            0,
            (0, 0),
        );
        assert!(db.covers("/r/tex//"));
        assert!(!db.covers("/rx/tex//"));
        assert_eq!(
            db.lookup("article.cls", "/r/tex//"),
            Some(PathBuf::from("/r/tex/latex/base/article.cls"))
        );
        assert_eq!(
            db.lookup("base/article.cls", "/r/tex//"),
            Some(PathBuf::from("/r/tex/latex/base/article.cls"))
        );
        assert_eq!(db.lookup("article.cls", "/r/fonts//"), None);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directories_are_searched() {
        // Issue 12: a class kept elsewhere and linked into TEXMFHOME.
        let tmp = std::env::temp_dir().join(format!("retex-kpath-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let real = tmp.join("real/foo");
        let home = tmp.join("texmf/tex/latex");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(real.join("foo.cls"), "").unwrap();
        std::os::unix::fs::symlink(&real, home.join("foo")).unwrap();
        // A link back to an ancestor must not recurse without end.
        std::os::unix::fs::symlink(tmp.join("texmf"), real.join("loop")).unwrap();
        let base = tmp.join("texmf").to_string_lossy().into_owned();
        let mut cache = DirCache::default();
        let expanded = cache.expand(&format!("{base}//"));
        let dirs = expanded.dirs.clone();
        let foo = format!("{base}/tex/latex/foo");
        assert!(dirs.contains(&foo), "{dirs:?}");
        assert!(expanded.names.contains("foo.cls"), "{:?}", expanded.names);
        assert!(!dirs.iter().any(|d| d.ends_with("/loop/tex")), "{dirs:?}");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn file_names_are_indexed_for_recursive_elements() {
        let tmp = std::env::temp_dir().join(format!("retex-kpath-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let dir = tmp.join("a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("One.cls"), "").unwrap();
        std::fs::write(dir.join("two.sty"), "").unwrap();

        {
            let mut cache = DirCache::default();
            let expanded = cache.expand(&format!("{}//", tmp.display()));
            assert!(expanded.names.contains("One.cls"), "{:?}", expanded.names);
            assert!(expanded.names.contains("two.sty"), "{:?}", expanded.names);
            assert!(
                expanded.names_lower.contains("one.cls"),
                "{:?}",
                expanded.names_lower
            );
        }

        // A single directory is not indexed: a file written during the run
        // must still be found by the stat path.
        let mut cache = DirCache::default();
        let expanded = cache.expand(&dir.to_string_lossy());
        assert!(expanded.names.is_empty(), "{:?}", expanded.names);

        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn written_names_join_the_indexes() {
        let tmp = std::env::temp_dir().join(format!("retex-kpath-written-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("a")).unwrap();
        std::fs::write(tmp.join("a/old.tex"), "").unwrap();
        let elt = format!("{}//", tmp.display());
        let mut cache = DirCache::default();
        assert!(!cache.expand(&elt).names.contains("new.tex"));
        cache.note_name("new.tex");
        assert!(cache.expand(&elt).names.contains("new.tex"));
        assert!(cache.expand(&elt).names_lower.contains("new.tex"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn directories_are_not_files() {
        // tex/latex/xkeyval is a directory listed in tex/latex; looking up
        // "xkeyval" must not find it (kpsewhich finds xkeyval.tex instead).
        let db = LsR::parse(
            "/r",
            b"./tex/latex:\nxkeyval\n\n./tex/latex/xkeyval:\nxkeyval.sty\n\n\
              ./tex/generic/xkeyval:\nxkeyval.tex\n",
            0,
            (0, 0),
        );
        assert_eq!(db.lookup("xkeyval", "/r/tex//"), None);
        assert_eq!(
            db.lookup("xkeyval.tex", "/r/tex//"),
            Some(PathBuf::from("/r/tex/generic/xkeyval/xkeyval.tex"))
        );
    }
}
