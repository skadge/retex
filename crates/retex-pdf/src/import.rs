//! Including a page of a PDF file as a form XObject
//! (`\saveimageresource` of a PDF file).
//!
//! # Output layout (black-box against LuaTeX 1.22)
//!
//! The form dictionary is
//! `<< /Type /XObject /Subtype /Form /FormType 1 /PTEX.PageNumber n
//! /PTEX.InfoDict << … >> /BBox [ … ] /Group … /LastModified …
//! /Metadata … /PieceInfo … /SeparationInfo … /Resources << … >>` followed
//! by the stream entries:
//!
//! * `/PTEX.PageNumber` and `/PTEX.InfoDict` (a direct copy of the file's
//!   Info dictionary) are left out with bits 4 and 8 of
//!   `\pdfvariable suppressoptionalinfo`.
//! * `/BBox` is the selected page box, corners as written in the file.
//!   `/Rotate` is not expressed in the form: the placement matrix rotates
//!   the form ([`form_matrix`]).
//! * The page keys `/Group` … `/SeparationInfo` are copied when the page
//!   itself has them, in that fixed order. `/Resources` (inherited or not,
//!   always as a direct dictionary) comes last and is left out if the page
//!   has none, with the warning "Page /Resources missing".
//! * The `attr {…}` text of `\saveimageresource` follows on its own line:
//!   `/Resources << … >>\n<attr>\n /Length …`.
//! * A page with a single content stream keeps that stream's data and
//!   filters: `/Length L /Filter /FlateDecode >>`. A page whose
//!   `/Contents` is an array (even of one stream) gets the decoded streams
//!   joined by single spaces, compressed like any stream of the document;
//!   so does a page without contents (empty data). Compressing them is
//!   the costly part of including such pages (figures from many tools),
//!   so [`PdfImport::with_cache`] keeps the compressed data between runs.
//!
//! Every object reachable from what is copied is copied too, breadth
//! first: an object gets its output number when the first reference to it
//! is written, and objects are written in that order after the form. A
//! reference to a missing object keeps its number (it is never written)
//! with the warning "ignoring missing object N, case 1". Objects shared by
//! several pages of the same file are written once ([`PdfImport`] keeps
//! the mapping).
//!
//! Objects are rewritten in LuaTeX's style (`[ 1 2 ]`, `<< /A 1 >>`);
//! names and strings are copied verbatim; integers are written as 32-bit
//! values; reals are rounded to 9 decimals with trailing zeros removed.
//! Streams are copied with their data untouched, except that with
//! `\pdfvariable compresslevel` 0 a stream whose `/Filter` is the single
//! name `/FlateDecode` is decoded (predictor included) and written
//! uncompressed, as LuaTeX does.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;

use retex_pdf_reader::PageBox;
use retex_pdf_reader::{Dict, Object, PdfFile, Stream};

use crate::Error;
use crate::object::ObjRef;
use crate::writer::PdfWriter;

/// Page keys copied into the form, in LuaTeX's order.
const PAGE_KEYS: [&[u8]; 5] = [
    b"Group",
    b"LastModified",
    b"Metadata",
    b"PieceInfo",
    b"SeparationInfo",
];

/// How to write an included page.
#[derive(Clone, Copy, Debug)]
pub struct ImportOptions<'a> {
    /// The page box that becomes the form's `/BBox`.
    pub page_box: PageBox,
    /// Extra dictionary entries (`\saveimageresource attr {…}`).
    pub attr: &'a [u8],
    /// Write `/PTEX.PageNumber` (`suppressoptionalinfo` bit 4 clear).
    pub page_number: bool,
    /// Write `/PTEX.InfoDict` (`suppressoptionalinfo` bit 8 clear).
    pub info_dict: bool,
}

impl Default for ImportOptions<'_> {
    fn default() -> Self {
        ImportOptions {
            page_box: PageBox::Crop,
            attr: b"",
            page_number: true,
            info_dict: true,
        }
    }
}

/// The objects of one source file that were copied into the output.
///
/// Keep one per included file for the whole document, so that fonts,
/// images and other resources shared by several included pages are
/// written once.
#[derive(Debug, Default)]
pub struct PdfImport {
    map: HashMap<u32, ObjRef>,
    queue: VecDeque<(u32, ObjRef)>,
    cache: Option<PathBuf>,
}

impl PdfImport {
    /// Adds the objects copied so far and those waiting to `h`.
    pub fn fingerprint(&self, h: &mut impl std::hash::Hasher) {
        let mut m: Vec<_> = self.map.iter().collect();
        m.sort();
        for (k, r) in m {
            h.write_u32(*k);
            h.write_u32(r.0);
        }
        for (k, r) in &self.queue {
            h.write_u32(*k);
            h.write_u32(r.0);
        }
    }

    /// No objects copied yet.
    pub fn new() -> Self {
        PdfImport::default()
    }

    /// No objects copied yet; joined page contents are compressed once and
    /// kept in directory `dir` (keyed by their content and the compression
    /// level), for the next passes and builds.
    pub fn with_cache(dir: PathBuf) -> Self {
        PdfImport {
            cache: Some(dir),
            ..PdfImport::default()
        }
    }

    /// Writes page `page` of `file` as form XObject `form` (allocated by
    /// the caller), followed by every object it needs that was not copied
    /// before. Returns LuaTeX's warnings (category `pdf inclusion`).
    pub fn write_page<W: Write>(
        &mut self,
        w: &mut PdfWriter<W>,
        file: &PdfFile,
        page: u32,
        opts: &ImportOptions<'_>,
        form: ObjRef,
    ) -> Result<Vec<String>, Error> {
        let p = file.page(page).map_err(|e| Error::Import(e.to_string()))?;
        let mut d = b"/Type /XObject /Subtype /Form /FormType 1".to_vec();
        if opts.page_number {
            d.extend_from_slice(format!(" /PTEX.PageNumber {page}").as_bytes());
        }
        if opts.info_dict
            && let Some(info) = file.trailer().get(b"Info").and_then(|i| file.resolve(i))
            && let Object::Dict(_) = &*info
        {
            d.extend_from_slice(b" /PTEX.InfoDict ");
            self.serialize(w, &info, &mut d);
        }
        d.extend_from_slice(b" /BBox [");
        for v in p.raw_box(opts.page_box) {
            d.push(b' ');
            write_real(&mut d, v);
        }
        d.extend_from_slice(b" ]");
        for key in PAGE_KEYS {
            if let Some(v) = p.dict.get(key) {
                d.push(b' ');
                write_key(&mut d, key);
                d.push(b' ');
                self.serialize(w, v, &mut d);
            }
        }
        let mut warnings = Vec::new();
        if let Some(res) = p.resources.as_ref().and_then(|r| file.resolve(r)) {
            d.extend_from_slice(b" /Resources ");
            self.serialize(w, &res, &mut d);
        } else {
            warnings.push("Page /Resources missing".to_owned());
        }
        if !opts.attr.is_empty() {
            d.push(b'\n');
            d.extend_from_slice(opts.attr);
            d.push(b'\n');
        }
        let contents = p.contents().and_then(|c| file.resolve(c));
        let uncompressed = w.options().compress_level == 0;
        match contents.as_deref() {
            Some(Object::Stream(s)) => {
                if uncompressed && let Some(data) = flate_only(file, s) {
                    w.write_stream(form, &d, &data, true)?;
                } else {
                    let mut tail = Vec::new();
                    for (k, v) in &s.dict.0 {
                        if k != b"Length" {
                            tail.push(b' ');
                            write_key(&mut tail, k);
                            tail.push(b' ');
                            self.serialize(w, v, &mut tail);
                        }
                    }
                    w.write_stream_raw(form, &d, &tail, file.stream_data(s))?;
                }
            }
            Some(Object::Array(parts)) => {
                let mut data = Vec::new();
                for (i, part) in parts.iter().enumerate() {
                    if let Some(o) = file.resolve(part)
                        && let Object::Stream(s) = &*o
                    {
                        let decoded = file
                            .decode_stream(s)
                            .map_err(|e| Error::Import(format!("{e:?}")))?;
                        if i > 0 {
                            data.push(b' ');
                        }
                        data.extend_from_slice(&decoded);
                    }
                }
                match self.compressed(w, &data)? {
                    Some(c) => w.write_stream_compressed(form, &d, &c)?,
                    None => w.write_stream(form, &d, &data, true)?,
                }
            }
            _ => w.write_stream(form, &d, b"", true)?,
        }
        warnings.extend(self.flush(w, file)?);
        Ok(warnings)
    }

    /// `data` compressed for `w`: from the cache directory if it was
    /// compressed before, else compressed and stored there. `None` if
    /// streams are not compressed.
    fn compressed<W: Write>(
        &self,
        w: &PdfWriter<W>,
        data: &[u8],
    ) -> Result<Option<Vec<u8>>, Error> {
        let Some(dir) = &self.cache else {
            return w.compress(data);
        };
        if w.compress_level() == 0 {
            return Ok(None);
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in data {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        let key = format!("{h:016x}-{:x}-{}.flate", data.len(), w.compress_level());
        let path = dir.join(&key);
        if let Ok(c) = std::fs::read(&path) {
            return Ok(Some(c));
        }
        let c = w.compress(data)?;
        if let Some(c) = &c {
            // Written under a temporary name and renamed, so that
            // concurrent runs never read a partial file. WebAssembly has
            // no process ids, nor other processes.
            let pid = if cfg!(target_family = "wasm") {
                0
            } else {
                std::process::id()
            };
            let tmp = dir.join(format!("{key}.{pid}"));
            if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, c).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        Ok(c)
    }

    /// The output number of source object `n`, queueing it for copying the
    /// first time.
    fn map_ref<W: Write>(&mut self, w: &mut PdfWriter<W>, n: u32) -> ObjRef {
        *self.map.entry(n).or_insert_with(|| {
            let r = w.alloc();
            self.queue.push_back((n, r));
            r
        })
    }

    /// Writes the queued objects (and those they reference).
    fn flush<W: Write>(
        &mut self,
        w: &mut PdfWriter<W>,
        file: &PdfFile,
    ) -> Result<Vec<String>, Error> {
        let mut warnings = Vec::new();
        let uncompressed = w.options().compress_level == 0;
        while let Some((n, r)) = self.queue.pop_front() {
            let Some(o) = file.get(n) else {
                warnings.push(format!("ignoring missing object {n}, case 1"));
                continue;
            };
            match &*o {
                Object::Stream(s) => {
                    let decoded = if uncompressed {
                        flate_only(file, s)
                    } else {
                        None
                    };
                    let mut entries = Vec::new();
                    for (k, v) in &s.dict.0 {
                        let skip = k == b"Length"
                            || (decoded.is_some() && (k == b"Filter" || k == b"DecodeParms"));
                        if !skip {
                            if !entries.is_empty() {
                                entries.push(b' ');
                            }
                            write_key(&mut entries, k);
                            entries.push(b' ');
                            self.serialize(w, v, &mut entries);
                        }
                    }
                    match decoded {
                        Some(data) => w.write_stream(r, &entries, &data, true)?,
                        None => w.write_stream_raw(r, &entries, b"", file.stream_data(s))?,
                    }
                }
                o => {
                    let mut body = Vec::new();
                    self.serialize(w, o, &mut body);
                    w.write_object(r, &body)?;
                }
            }
        }
        Ok(warnings)
    }

    /// Serializes `o` in LuaTeX's layout, mapping references.
    fn serialize<W: Write>(&mut self, w: &mut PdfWriter<W>, o: &Object, out: &mut Vec<u8>) {
        match o {
            Object::Null | Object::Stream(_) => out.extend_from_slice(b"null"),
            Object::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
            Object::Int(i) => out.extend_from_slice((*i as i32).to_string().as_bytes()),
            Object::Real(r) => write_real(out, *r),
            Object::Name(n) => write_key(out, n),
            Object::String(s) => out.extend_from_slice(s),
            Object::Array(items) => {
                out.push(b'[');
                for it in items {
                    out.push(b' ');
                    self.serialize(w, it, out);
                }
                out.extend_from_slice(b" ]");
            }
            Object::Dict(Dict(entries)) => {
                out.extend_from_slice(b"<<");
                for (k, v) in entries {
                    out.push(b' ');
                    write_key(out, k);
                    out.push(b' ');
                    self.serialize(w, v, out);
                }
                out.extend_from_slice(b" >>");
            }
            Object::Ref(n, _) => {
                let r = self.map_ref(w, *n);
                out.extend_from_slice(r.to_string().as_bytes());
            }
        }
    }
}

/// The decoded data of `s` if its filter is exactly `/FlateDecode` (the
/// streams LuaTeX writes uncompressed at `compresslevel` 0).
fn flate_only(file: &PdfFile, s: &Stream) -> Option<Vec<u8>> {
    match s.dict.get(b"Filter") {
        Some(Object::Name(n)) if n == b"FlateDecode" => file.decode_stream(s).ok(),
        _ => None,
    }
}

fn write_key(out: &mut Vec<u8>, name: &[u8]) {
    out.push(b'/');
    out.extend_from_slice(name);
}

/// Writes a real the way LuaTeX copies it: rounded to 9 decimals, without
/// trailing zeros.
pub fn write_real(out: &mut Vec<u8>, v: f64) {
    let s = format!("{v:.9}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    out.extend_from_slice(if s == "-0" { b"0" } else { s.as_bytes() });
}

/// The `cm` matrix that draws a form with box `bbox` (normalized, in bp)
/// and page rotation `rotate` into a box `width` × `height` bp whose
/// lower-left corner is the origin, as LuaTeX computes it. Translate by the
/// box position to place it. The box's corner and size are in whole scaled
/// points before they are scaled (observed: where the translation of a
/// scaled box far from the page's origin rounds up or down).
pub fn form_matrix(bbox: [f64; 4], rotate: u32, width: f64, height: f64) -> [f64; 6] {
    const SP_PER_BP: f64 = crate::num::BP_DEN as f64 / 7200.0;
    let whole = |v: f64| (v * SP_PER_BP).round() / SP_PER_BP;
    let (llx, lly) = (whole(bbox[0]), whole(bbox[1]));
    let (w, h) = (whole(bbox[2] - bbox[0]), whole(bbox[3] - bbox[1]));
    let (urx, ury) = (llx + w, lly + h);
    let q = |a: f64, b: f64| if b == 0.0 { 0.0 } else { a / b };
    match rotate {
        90 => {
            let (b, c) = (-q(height, w), q(width, h));
            [0.0, b, c, 0.0, -lly * c, urx * q(height, w)]
        }
        180 => {
            let (a, d) = (q(width, w), q(height, h));
            [-a, 0.0, 0.0, -d, urx * a, ury * d]
        }
        270 => {
            let (b, c) = (q(height, w), -q(width, h));
            [0.0, b, c, 0.0, ury * q(width, h), -llx * b]
        }
        _ => {
            let (a, d) = (q(width, w), q(height, h));
            [a, 0.0, 0.0, d, -llx * a, -lly * d]
        }
    }
}

#[cfg(test)]
mod tests;
