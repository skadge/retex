//! Reading PDF files for inclusion: page count and page boxes for
//! `\saveimageresource`, and the objects of a page for the backend
//! (`retex_pdf::import`).
//!
//! # Laziness
//!
//! [`PdfFile::open`] reads the file into memory once and parses only the
//! cross-reference sections (ISO 32000-1:2008, §7.5.4–7.5.8), and even
//! those lazily: a classic table is located, not parsed, and an entry is
//! read when its object is first needed. Objects are parsed on demand and
//! cached; object streams (§7.5.7) are decompressed once, when one of their
//! objects is first needed. Page `n` is found by descending the page tree
//! with the `/Count` of each node, so other pages are never read. Stream
//! data is not touched until the backend copies it.
//!
//! # Behaviour (black-box against LuaTeX 1.22)
//!
//! * The page count is the root `/Pages` node's `/Count`; asking for a page
//!   beyond it, or below 1, is a fatal error ("required page '5' does not
//!   exist"). A page the tree does not hold is "unable to retrive
//!   dictionary for page '3'" (sic).
//! * `/MediaBox`, `/CropBox`, `/BleedBox`, `/TrimBox`, `/ArtBox` and
//!   `/Resources` are inherited from ancestor `Pages` nodes; `/Rotate` is
//!   **not** (only the page's own, direct value counts). A rotation that is
//!   not a multiple of 90 is ignored with the warning "/Rotate parameter in
//!   PDF file not multiple of 90 degrees".
//! * A missing crop box falls back to the media box; missing bleed, trim
//!   and art boxes fall back to the crop box. Boxes are not clipped to the
//!   media box, and a box array may hold its corners in any order: the
//!   size is that of the normalized rectangle, but the form's `/BBox` is
//!   written as found. A box given indirectly is resolved, but numbers
//!   inside it must be direct. A missing media box is `[0 0 0 0]`.
//! * The version is taken from the header only (`/Version` in the catalog
//!   is ignored); see [`version_message`].
//! * Damaged cross-reference data is not repaired: "reading image failed".
//! * Encrypted files are refused (LuaTeX decrypts those with an empty user
//!   password; not implemented yet).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub mod filter;
pub mod object;

use object::Lexer;
pub use object::{Dict, Object, Stream};

use crate::{Error, PageBox};

/// LuaTeX's message when the cross-reference data cannot be read.
const READ_FAILED: &str = "reading image failed";

/// A cross-reference entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Free,
    /// Byte offset of `n g obj`.
    Offset(usize),
    /// Index in an object stream.
    Compressed {
        stream: u32,
        index: u32,
    },
}

/// One subsection of a classic table: entries `first..first+count`, the
/// first one at byte `pos`, each `len` bytes long.
#[derive(Clone, Copy, Debug)]
struct TableSub {
    first: u32,
    count: u32,
    pos: usize,
    len: usize,
}

/// One cross-reference section.
#[derive(Debug)]
enum Section {
    Table(Vec<TableSub>),
    Stream {
        data: Vec<u8>,
        w: [usize; 3],
        /// (first, count, offset of the first entry in `data`)
        subs: Vec<(u32, u32, usize)>,
    },
}

impl Section {
    fn lookup(&self, file: &[u8], num: u32) -> Option<Entry> {
        match self {
            Section::Table(subs) => {
                let s = subs
                    .iter()
                    .find(|s| num >= s.first && num - s.first < s.count)?;
                let at = s.pos + (num - s.first) as usize * s.len;
                let e = file.get(at..at + 18)?;
                let off = digits(&e[0..10])?;
                match e[17] {
                    b'n' if off > 0 => Some(Entry::Offset(off as usize)),
                    b'n' | b'f' => Some(Entry::Free),
                    _ => None,
                }
            }
            Section::Stream { data, w, subs } => {
                let &(first, _, base) = subs.iter().find(|&&(f, c, _)| num >= f && num - f < c)?;
                let size = w[0] + w[1] + w[2];
                let at = base + (num - first) as usize * size;
                let e = data.get(at..at + size)?;
                let field = |from: usize, n: usize| {
                    e[from..from + n]
                        .iter()
                        .fold(0u64, |a, &b| a << 8 | u64::from(b))
                };
                let ty = if w[0] == 0 { 1 } else { field(0, w[0]) };
                let f2 = field(w[0], w[1]);
                let f3 = field(w[0] + w[1], w[2]);
                Some(match ty {
                    1 if f2 > 0 => Entry::Offset(f2 as usize),
                    2 => Entry::Compressed {
                        stream: u32::try_from(f2).ok()?,
                        index: u32::try_from(f3).ok()?,
                    },
                    _ => Entry::Free,
                })
            }
        }
    }
}

fn digits(t: &[u8]) -> Option<u64> {
    if t.is_empty() || !t.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(t.iter().fold(0, |a, &d| a * 10 + u64::from(d - b'0')))
}

/// A decompressed object stream: its data and the offsets of its objects.
#[derive(Debug)]
struct ObjStm {
    data: Vec<u8>,
    /// (object number, offset in `data`)
    objects: Vec<(u32, usize)>,
}

/// A page, with its inherited attributes resolved.
#[derive(Clone, Debug)]
pub struct Page {
    /// The page number (1-based).
    pub number: u32,
    /// The page object's number in the file.
    pub obj: u32,
    /// The page dictionary.
    pub dict: Dict,
    /// `/Resources`, possibly inherited (as found: a dictionary or a
    /// reference).
    pub resources: Option<Object>,
    /// The page boxes as found (media, crop, bleed, trim, art), possibly
    /// inherited, corners as written.
    boxes: [Option<[f64; 4]>; 5],
    /// `/Rotate`, normalized to 0, 90, 180 or 270.
    pub rotate: u32,
    /// Whether `/Rotate` was present but not a multiple of 90.
    pub bad_rotate: bool,
}

impl Page {
    /// Box `which` with LuaTeX's fallbacks, corners as written in the file
    /// (this is what LuaTeX writes as the form's `/BBox`).
    pub fn raw_box(&self, which: PageBox) -> [f64; 4] {
        let media = self.boxes[0].unwrap_or([0.0; 4]);
        let crop = self.boxes[1].unwrap_or(media);
        let i = match which {
            PageBox::Media => return media,
            PageBox::Crop => return crop,
            PageBox::Bleed => 2,
            PageBox::Trim => 3,
            PageBox::Art => 4,
        };
        self.boxes[i].unwrap_or(crop)
    }

    /// Box `which`, normalized so that `llx <= urx` and `lly <= ury`.
    pub fn bbox(&self, which: PageBox) -> [f64; 4] {
        let [a, b, c, d] = self.raw_box(which);
        [a.min(c), b.min(d), a.max(c), b.max(d)]
    }

    /// The `/Contents` entry as found.
    pub fn contents(&self) -> Option<&Object> {
        self.dict.get(b"Contents")
    }
}

/// The kids of a page tree node, each with the number of pages up to and
/// including it.
type KidTable = Vec<(Object, u32)>;

/// A parsed PDF file.
///
/// It owns the file's bytes and caches what it has parsed, so keep one
/// per file and reuse it for every page included from that file. It is
/// not `Sync` (the caches use `RefCell`).
#[derive(Debug)]
pub struct PdfFile {
    data: Vec<u8>,
    version: (u32, u32),
    /// Newest first.
    sections: Vec<Section>,
    trailer: Dict,
    pages_root: Option<Object>,
    pages: u32,
    objects: RefCell<HashMap<u32, Option<Rc<Object>>>>,
    objstms: RefCell<HashMap<u32, Option<Rc<ObjStm>>>>,
    page_cache: RefCell<HashMap<u32, Rc<Page>>>,
    /// Per page tree node: its kids with cumulative page counts.
    kid_tables: RefCell<HashMap<u32, Rc<KidTable>>>,
    /// For a file converted from SVG, what could not be converted.
    pub notes: Vec<String>,
}

/// Maximum depth of the page tree and of reference chains.
const MAX_TREE: usize = 64;

impl PdfFile {
    /// Parses `data` (copying it; see [`PdfFile::from_vec`]).
    pub fn parse(data: &[u8]) -> Result<PdfFile, Error> {
        PdfFile::from_vec(data.to_vec())
    }

    /// Reads the file at `path`; an SVG file is converted first.
    pub fn open(path: &std::path::Path) -> Result<PdfFile, Error> {
        let data = std::fs::read(path)
            .map_err(|e| Error::Malformed(format!("{}: {e}", path.display())))?;
        if crate::svg::is_svg(&data) {
            let c = crate::svg::to_pdf(&data, path.parent())?;
            let mut f = PdfFile::from_vec(c.pdf)?;
            f.notes = c.warnings;
            return Ok(f);
        }
        PdfFile::from_vec(data)
    }

    /// The parsed file at `path`, shared: a file is read and parsed once
    /// per thread as long as its size and modification time do not change.
    /// `\saveimageresource` of every page of a file, and the backend
    /// writing them, then cost one read and one cross-reference parse in
    /// all.
    pub fn open_cached(path: &std::path::Path) -> Result<Rc<PdfFile>, Error> {
        type Key = (u64, Option<std::time::SystemTime>);
        thread_local! {
            static CACHE: RefCell<HashMap<std::path::PathBuf, (Key, Rc<PdfFile>)>> =
                RefCell::new(HashMap::new());
        }
        let meta = std::fs::metadata(path)
            .map_err(|e| Error::Malformed(format!("{}: {e}", path.display())))?;
        let key = (meta.len(), meta.modified().ok());
        if let Some(f) = CACHE.with_borrow(|c| {
            c.get(path)
                .filter(|(k, _)| *k == key)
                .map(|(_, f)| f.clone())
        }) {
            return Ok(f);
        }
        let f = Rc::new(PdfFile::open(path)?);
        CACHE.with_borrow_mut(|c| c.insert(path.to_path_buf(), (key, f.clone())));
        Ok(f)
    }

    /// Parses `data`, taking ownership of it.
    pub fn from_vec(data: Vec<u8>) -> Result<PdfFile, Error> {
        let failed = || Error::Malformed(READ_FAILED.into());
        let head = &data[..data.len().min(1024)];
        let at = head
            .windows(5)
            .position(|w| w == b"%PDF-")
            .ok_or_else(failed)?;
        let version = parse_version(&head[at + 5..]);
        let mut file = PdfFile {
            data,
            version,
            sections: Vec::new(),
            trailer: Dict::default(),
            pages_root: None,
            pages: 0,
            objects: RefCell::new(HashMap::new()),
            objstms: RefCell::new(HashMap::new()),
            page_cache: RefCell::new(HashMap::new()),
            kid_tables: RefCell::new(HashMap::new()),
            notes: Vec::new(),
        };
        file.read_xref().ok_or_else(failed)?;
        // Lookups made while the sections were incomplete may have failed.
        file.objects.borrow_mut().clear();
        if file.trailer.get(b"Encrypt").is_some() {
            // LuaTeX opens files encrypted with an empty user password;
            // decryption (RC4, AES) is not implemented yet.
            return Err(Error::Malformed(
                "encrypted PDF files are not supported yet".into(),
            ));
        }
        let root = file
            .trailer
            .get(b"Root")
            .and_then(|r| file.resolve(r))
            .ok_or_else(failed)?;
        let pages = root.as_dict().and_then(|d| d.get(b"Pages")).cloned();
        let count = pages
            .as_ref()
            .and_then(|p| file.resolve(p))
            .and_then(|p| {
                p.as_dict()
                    .and_then(|d| d.get(b"Count"))
                    .and_then(Object::as_i64)
            })
            .unwrap_or(0);
        file.pages = count.clamp(0, i64::from(u32::MAX)) as u32;
        file.pages_root = pages;
        Ok(file)
    }

    /// The version in the file header, (major, minor).
    pub fn version(&self) -> (u32, u32) {
        self.version
    }

    /// The number of pages.
    pub fn page_count(&self) -> u32 {
        self.pages
    }

    /// The trailer dictionary (of the newest section).
    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }

    /// The file's bytes.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The data of stream `s`, as stored (still encoded).
    pub fn stream_data(&self, s: &Stream) -> &[u8] {
        self.data.get(s.start..s.start + s.len).unwrap_or(&[])
    }

    /// The decoded data of stream `s`. `/Filter` and `/DecodeParms` may be
    /// indirect.
    pub fn decode_stream(&self, s: &Stream) -> Result<Vec<u8>, filter::DecodeError> {
        filter::decode(&self.stream_filters(s), self.stream_data(s))
    }

    /// The `/Filter` and `/DecodeParms` of stream `s`, references
    /// replaced by what they refer to.
    pub fn stream_filters(&self, s: &Stream) -> Dict {
        let mut dict = Dict::default();
        for key in [&b"Filter"[..], b"DecodeParms", b"DP"] {
            if let Some(v) = s.dict.get(key) {
                let v = self.resolve(v).map_or(Object::Null, |o| (*o).clone());
                let v = match v {
                    Object::Array(a) => Object::Array(
                        a.iter()
                            .map(|o| self.resolve(o).map_or(Object::Null, |o| (*o).clone()))
                            .collect(),
                    ),
                    v => v,
                };
                dict.0.push((key.to_vec(), v));
            }
        }
        dict
    }

    /// The box `which` of page `page` (1-based), with LuaTeX's fallbacks,
    /// normalized, as `[llx, lly, urx, ury]` in PostScript points.
    pub fn page_box(&self, page: u32, which: PageBox) -> Option<[f64; 4]> {
        self.page(page).ok().map(|p| p.bbox(which))
    }

    /// Page `n` (1-based).
    pub fn page(&self, n: u32) -> Result<Rc<Page>, Error> {
        if n == 0 || n > self.pages {
            return Err(Error::Malformed(format!(
                "required page '{n}' does not exist"
            )));
        }
        if let Some(p) = self.page_cache.borrow().get(&n) {
            return Ok(p.clone());
        }
        let page = self.find_page(n).ok_or_else(|| {
            Error::Malformed(format!("unable to retrive dictionary for page '{n}'"))
        })?;
        let page = Rc::new(page);
        self.page_cache.borrow_mut().insert(n, page.clone());
        Ok(page)
    }

    fn find_page(&self, n: u32) -> Option<Page> {
        const INHERITED: [&[u8]; 6] = [
            b"MediaBox",
            b"CropBox",
            b"BleedBox",
            b"TrimBox",
            b"ArtBox",
            b"Resources",
        ];
        let mut inherited: [Option<Object>; 6] = Default::default();
        let mut node_ref = self.pages_root.clone()?;
        let mut left = n; // 1-based index within the current node
        for _ in 0..MAX_TREE {
            let obj_num = match node_ref {
                Object::Ref(r, _) => r,
                _ => 0,
            };
            let node = self.resolve(&node_ref)?;
            let dict = node.as_dict()?;
            for (slot, key) in inherited.iter_mut().zip(INHERITED) {
                if let Some(v) = dict.get(key) {
                    *slot = Some(v.clone());
                }
            }
            let Some(kids) = dict.get(b"Kids") else {
                // A leaf: the page itself.
                if left != 1 {
                    return None;
                }
                return Some(self.make_page(n, obj_num, dict.clone(), inherited));
            };
            let table = match self.kid_tables.borrow().get(&obj_num) {
                Some(t) if obj_num != 0 => Some(t.clone()),
                _ => None,
            };
            let table = match table {
                Some(t) => t,
                None => {
                    let t = Rc::new(self.kid_table(kids)?);
                    if obj_num != 0 {
                        self.kid_tables.borrow_mut().insert(obj_num, t.clone());
                    }
                    t
                }
            };
            // The first kid whose cumulative count reaches `left`.
            let i = table.partition_point(|(_, end)| *end < left);
            let (kid, _) = table.get(i)?;
            if i > 0 {
                left -= table[i - 1].1;
            }
            let next = Some(kid.clone());
            node_ref = next?;
        }
        None
    }

    /// The kids of a page tree node with the cumulative page counts.
    fn kid_table(&self, kids: &Object) -> Option<KidTable> {
        let kids = self.resolve(kids)?;
        let Object::Array(kids) = &*kids else {
            return None;
        };
        let mut total = 0u32;
        let mut table = Vec::with_capacity(kids.len());
        for kid in kids {
            let k = self.resolve(kid)?;
            let kd = k.as_dict()?;
            let count = if kd.get(b"Kids").is_some() {
                kd.get(b"Count")
                    .and_then(Object::as_i64)
                    .unwrap_or(0)
                    .clamp(0, i64::from(u32::MAX)) as u32
            } else {
                1
            };
            total = total.saturating_add(count);
            table.push((kid.clone(), total));
        }
        Some(table)
    }

    fn make_page(&self, number: u32, obj: u32, dict: Dict, inherited: [Option<Object>; 6]) -> Page {
        let [media, crop, bleed, trim, art, resources] = inherited;
        let rect = |o: Option<Object>| -> Option<[f64; 4]> {
            let o = self.resolve(&o?)?;
            let Object::Array(a) = &*o else { return None };
            if a.len() != 4 {
                return None;
            }
            let mut r = [0.0; 4];
            for (v, o) in r.iter_mut().zip(a) {
                *v = o.as_f64()?;
            }
            Some(r)
        };
        let (rotate, bad_rotate) = match dict.get(b"Rotate").and_then(Object::as_i64) {
            Some(r) if r % 90 == 0 => ((r.rem_euclid(360)) as u32, false),
            Some(_) => (0, true),
            None => (0, false),
        };
        Page {
            number,
            obj,
            boxes: [rect(media), rect(crop), rect(bleed), rect(trim), rect(art)],
            dict,
            resources,
            rotate,
            bad_rotate,
        }
    }

    /// Follows `o` if it is a reference (chains included); returns `None`
    /// for a missing object.
    pub fn resolve(&self, o: &Object) -> Option<Rc<Object>> {
        let mut cur = match o {
            Object::Ref(n, _) => *n,
            o => return Some(Rc::new(o.clone())),
        };
        for _ in 0..MAX_TREE {
            let obj = self.get(cur)?;
            match &*obj {
                Object::Ref(n, _) => cur = *n,
                _ => return Some(obj),
            }
        }
        None
    }

    /// Object number `num`, or `None` if it is missing or damaged.
    pub fn get(&self, num: u32) -> Option<Rc<Object>> {
        if let Some(o) = self.objects.borrow().get(&num) {
            return o.clone();
        }
        // Mark as in progress, against reference loops through /Length.
        self.objects.borrow_mut().insert(num, None);
        let o = self.load(num).map(Rc::new);
        self.objects.borrow_mut().insert(num, o.clone());
        o
    }

    fn entry(&self, num: u32) -> Option<Entry> {
        self.sections
            .iter()
            .filter_map(|s| s.lookup(&self.data, num))
            .find(|e| *e != Entry::Free)
    }

    fn load(&self, num: u32) -> Option<Object> {
        match self.entry(num)? {
            Entry::Free => None,
            Entry::Offset(off) => {
                let (n, o) = self.parse_indirect(off)?;
                (n == num).then_some(o)
            }
            Entry::Compressed { stream, index } => {
                let stm = self.objstm(stream)?;
                let &(n, off) = stm.objects.get(index as usize)?;
                if n != num {
                    return None;
                }
                Lexer::new(&stm.data, off).object().ok()
            }
        }
    }

    fn objstm(&self, num: u32) -> Option<Rc<ObjStm>> {
        if let Some(s) = self.objstms.borrow().get(&num) {
            return s.clone();
        }
        self.objstms.borrow_mut().insert(num, None);
        let s = self.load_objstm(num).map(Rc::new);
        self.objstms.borrow_mut().insert(num, s.clone());
        s
    }

    fn load_objstm(&self, num: u32) -> Option<ObjStm> {
        let o = self.get(num)?;
        let Object::Stream(s) = &*o else { return None };
        let int = |k: &[u8]| {
            s.dict
                .get(k)
                .and_then(|v| self.resolve(v))
                .and_then(|v| v.as_i64())
                .and_then(|v| usize::try_from(v).ok())
        };
        let (n, first) = (int(b"N")?, int(b"First")?);
        let data = self.decode_stream(s).ok()?;
        let mut lx = Lexer::new(&data, 0);
        let mut objects = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            let obj = lx.uint()?;
            let off = lx.uint()?;
            objects.push((u32::try_from(obj).ok()?, first.checked_add(off as usize)?));
        }
        Some(ObjStm { data, objects })
    }

    /// Parses `n g obj … endobj` at `off`: the object number and the object.
    fn parse_indirect(&self, off: usize) -> Option<(u32, Object)> {
        let mut lx = Lexer::new(&self.data, off);
        let n = u32::try_from(lx.uint()?).ok()?;
        lx.uint()?;
        if !lx.keyword(b"obj") {
            return None;
        }
        let o = lx.object().ok()?;
        let Object::Dict(dict) = o else {
            return Some((n, o));
        };
        if !lx.keyword(b"stream") {
            return Some((n, Object::Dict(dict)));
        }
        // The keyword is followed by CRLF or LF (§7.3.8.1); accept a lone
        // CR too.
        let mut start = lx.pos;
        match self.data.get(start..start + 2) {
            Some(b"\r\n") => start += 2,
            Some([b'\n' | b'\r', _]) => start += 1,
            _ => {}
        }
        let declared = dict
            .get(b"Length")
            .and_then(|l| match l {
                Object::Ref(r, _) => self.get(*r).and_then(|o| o.as_i64()),
                o => o.as_i64(),
            })
            .and_then(|l| usize::try_from(l).ok());
        let len = match declared {
            Some(l) if self.stream_end_ok(start, l) => l,
            _ => self.find_endstream(start)?,
        };
        Some((n, Object::Stream(Rc::new(Stream { dict, start, len }))))
    }

    /// Whether `endstream` follows `len` bytes of data at `start`.
    fn stream_end_ok(&self, start: usize, len: usize) -> bool {
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        let mut lx = Lexer::new(&self.data, end);
        end <= self.data.len() && lx.keyword(b"endstream")
    }

    /// The data length up to the next `endstream` (without the end of line
    /// before it).
    fn find_endstream(&self, start: usize) -> Option<usize> {
        let rest = self.data.get(start..)?;
        let mut len = rest.windows(9).position(|w| w == b"endstream")?;
        if rest[..len].ends_with(b"\r\n") {
            len -= 2;
        } else if rest[..len].ends_with(b"\n") || rest[..len].ends_with(b"\r") {
            len -= 1;
        }
        Some(len)
    }

    /// Reads every cross-reference section, following `/Prev` and
    /// `/XRefStm`.
    fn read_xref(&mut self) -> Option<()> {
        let tail_from = self.data.len().saturating_sub(2048);
        let tail = &self.data[tail_from..];
        let at = tail.windows(9).rposition(|w| w == b"startxref")?;
        let mut lx = Lexer::new(&self.data, tail_from + at + 9);
        let mut next = Some(usize::try_from(lx.uint()?).ok()?);
        let mut seen = Vec::new();
        let mut first = true;
        while let Some(off) = next.take() {
            if seen.contains(&off) || seen.len() > 4096 {
                break;
            }
            seen.push(off);
            let (section, trailer) = self.read_section(off)?;
            self.sections.push(section);
            if let Some(Object::Int(x)) = trailer.get(b"XRefStm")
                && let Ok(x) = usize::try_from(*x)
                && !seen.contains(&x)
            {
                seen.push(x);
                if let Some((s, _)) = self.read_section(x) {
                    self.sections.push(s);
                }
            }
            next = trailer
                .get(b"Prev")
                .and_then(Object::as_i64)
                .and_then(|p| usize::try_from(p).ok());
            if first {
                self.trailer = trailer;
                first = false;
            }
        }
        Some(())
    }

    fn read_section(&self, off: usize) -> Option<(Section, Dict)> {
        let mut lx = Lexer::new(&self.data, off);
        if lx.keyword(b"xref") {
            let mut subs = Vec::new();
            loop {
                let save = lx.pos;
                let (Some(first), Some(count)) = (lx.uint(), lx.uint()) else {
                    lx.pos = save;
                    break;
                };
                lx.skip_ws();
                let pos = lx.pos;
                let (first, count) = (u32::try_from(first).ok()?, u32::try_from(count).ok()?);
                // Entries are 20 bytes; tolerate a one-byte end of line.
                let len = match self.data.get(pos + 18..pos + 20) {
                    Some([a, b]) if is_eol_pair(*a, *b) => 20,
                    _ => 19,
                };
                let end = pos.checked_add(count as usize * len)?;
                if end > self.data.len() {
                    return None;
                }
                subs.push(TableSub {
                    first,
                    count,
                    pos,
                    len,
                });
                lx.pos = end;
            }
            if !lx.keyword(b"trailer") {
                return None;
            }
            let Object::Dict(trailer) = lx.object().ok()? else {
                return None;
            };
            return Some((Section::Table(subs), trailer));
        }
        // A cross-reference stream.
        let (_, o) = self.parse_indirect(off)?;
        let Object::Stream(s) = o else { return None };
        if s.dict.get(b"Type").and_then(Object::as_name) != Some(b"XRef") {
            return None;
        }
        let Some(Object::Array(w)) = s.dict.get(b"W") else {
            return None;
        };
        let mut ws = [0usize; 3];
        for (slot, v) in ws.iter_mut().zip(w) {
            *slot = usize::try_from(v.as_i64()?).ok().filter(|&n| n <= 8)?;
        }
        if w.len() != 3 {
            return None;
        }
        let size = s.dict.get(b"Size").and_then(Object::as_i64).unwrap_or(0);
        let index = match s.dict.get(b"Index") {
            Some(Object::Array(a)) => a.iter().filter_map(Object::as_i64).collect(),
            _ => vec![0, size],
        };
        let data = filter::decode(&s.dict, self.stream_data(&s)).ok()?;
        let entry = ws.iter().sum::<usize>();
        let mut subs = Vec::new();
        let mut base = 0usize;
        for pair in index.chunks_exact(2) {
            let first = u32::try_from(pair[0]).ok()?;
            let count = u32::try_from(pair[1]).ok()?;
            subs.push((first, count, base));
            base = base.checked_add(count as usize * entry)?;
        }
        Some((Section::Stream { data, w: ws, subs }, s.dict.clone()))
    }
}

fn is_eol_pair(a: u8, b: u8) -> bool {
    matches!((a, b), (b' ', b'\n') | (b' ', b'\r') | (b'\r', b'\n'))
}

/// Parses `M.m` after `%PDF-`.
fn parse_version(s: &[u8]) -> (u32, u32) {
    let num = |s: &[u8]| -> (u32, usize) {
        let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
        let v = s[..n].iter().fold(0u32, |a, &d| {
            a.saturating_mul(10).saturating_add(u32::from(d - b'0'))
        });
        (v, n)
    };
    let (major, n) = num(s);
    let minor = match s.get(n) {
        Some(b'.') => num(&s[n + 1..]).0,
        _ => 0,
    };
    (major, minor)
}

/// LuaTeX's message when the file's version `found` is newer than the
/// output's (`\pdfvariable majorversion`/`minorversion`). With
/// `\pdfvariable inclusionerrorlevel` > 0 it is a fatal error, otherwise a
/// warning (category `pdf inclusion`).
pub fn version_message(found: (u32, u32), allowed: (u32, u32)) -> Option<String> {
    (found > allowed).then(|| {
        format!(
            "PDF inclusion: found PDF version '{}.{}', but at most version '{}.{}' allowed",
            found.0, found.1, allowed.0, allowed.1
        )
    })
}

/// LuaTeX's warning for a `/Rotate` that is not a multiple of 90.
pub const BAD_ROTATE: &str = "/Rotate parameter in PDF file not multiple of 90 degrees";

#[cfg(test)]
mod tests;
