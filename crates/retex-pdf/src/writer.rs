//! Low-level PDF file writer: object numbering, streams, object streams and
//! the cross-reference section, in LuaTeX's file layout.
//!
//! # Layout facts (observed in LuaTeX 1.22 output)
//!
//! * Header: `%PDF-1.7` followed by the comment line `%` + "LUATEXPDF"
//!   with the high bit of each byte set (`%\xCC\xD5\xC1\xD4\xC5\xD8\xD0\xC4\xC6`).
//! * A direct object is `N 0 obj\n<body>\nendobj\n`.
//! * A stream is `N 0 obj\n<< <entries> [/Filter /FlateDecode ]/Length L >>`,
//!   then `11 - digits(L)` spaces (LuaTeX writes the length into a reserved
//!   field), then `\nstream\n<data>\nendstream\nendobj\n`. The data is
//!   compressed when `compresslevel > 0`.
//! * With `objcompresslevel > 0`, non-stream objects go into object streams
//!   of at most 100 objects. The object stream's number is allocated when the
//!   first object is put into it, and the stream is written as soon as it
//!   holds 100 objects (or at the end of the file). Its data is a header
//!   line `num off num off …\n` (`/First` is its length) followed by the
//!   objects, each followed by a newline; with `compresslevel = 0`, each
//!   object is preceded by a comment line `% N 0 obj`.
//! * Without object streams the file ends with a classic `xref` table and
//!   `trailer`; with them, with a cross-reference stream (`/W [ 1 n 1 ]`,
//!   `n` the number of bytes of the largest offset, object 0 as
//!   `00 0000 FF`) that is itself listed in the table.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::Error;
use crate::object::{ObjRef, write_hex};

/// Maximum number of objects in one object stream (LuaTeX's value).
pub const OBJSTM_MAX: usize = 100;

/// File-level options of the writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriterOptions {
    /// `\pdfvariable compresslevel` (0–9): zlib level for streams, 0 for no
    /// compression.
    pub compress_level: u32,
    /// `\pdfvariable objcompresslevel`: 0 writes a classic cross-reference
    /// table; any positive value puts non-stream objects into object streams
    /// and writes a cross-reference stream.
    pub obj_compress_level: u32,
    /// `\pdfvariable majorversion`.
    pub major_version: u32,
    /// `\pdfvariable minorversion`.
    pub minor_version: u32,
}

impl Default for WriterOptions {
    /// LuaLaTeX's defaults: compresslevel 9, objcompresslevel 2, PDF 1.7.
    fn default() -> Self {
        WriterOptions {
            compress_level: 9,
            obj_compress_level: 2,
            major_version: 1,
            minor_version: 7,
        }
    }
}

/// The trailer information written at the end of the file.
#[derive(Clone, Debug, Default)]
pub struct Trailer {
    /// The document catalog.
    pub root: Option<ObjRef>,
    /// The document information dictionary.
    pub info: Option<ObjRef>,
    /// The two parts of the file identifier `/ID`, if any.
    pub id: Option<([u8; 16], [u8; 16])>,
}

#[derive(Clone, Copy, Debug)]
enum XrefEntry {
    Free,
    InFile(u64),
    InStream { stream: u32, index: u32 },
}

/// An object stream being filled.
struct ObjStm {
    num: ObjRef,
    /// (object number, offset into `data`)
    entries: Vec<(u32, usize)>,
    data: Vec<u8>,
}

/// A writer that counts the bytes it has written.
struct Counting<W> {
    inner: W,
    pos: u64,
}

impl<W: Write> Counting<W> {
    fn write_all(&mut self, b: &[u8]) -> Result<(), Error> {
        self.inner.write_all(b)?;
        self.pos += b.len() as u64;
        Ok(())
    }
}

/// The low-level PDF writer.
///
/// Objects are numbered from 1 in allocation order ([`PdfWriter::alloc`]);
/// they may be written in any order. The writer streams its output: nothing
/// but the cross-reference data is kept in memory once written.
pub struct PdfWriter<W: Write> {
    out: Counting<W>,
    opts: WriterOptions,
    xref: Vec<XrefEntry>,
    objstm: Option<ObjStm>,
    /// Streams being compressed on worker threads, written by
    /// [`flush_deferred`](Self::flush_deferred) in the order they were
    /// started.
    deferred: Vec<Deferred>,
}

/// A stream whose compression runs on a worker thread.
struct Deferred {
    r: ObjRef,
    entries: Vec<u8>,
    result: std::thread::JoinHandle<Result<Vec<u8>, Error>>,
}

impl<W: Write> PdfWriter<W> {
    /// Creates a writer and writes the file header.
    pub fn new(out: W, opts: WriterOptions) -> Result<Self, Error> {
        let mut w = PdfWriter {
            out: Counting { inner: out, pos: 0 },
            opts,
            xref: vec![XrefEntry::Free],
            objstm: None,
            deferred: Vec::new(),
        };
        let header = format!("%PDF-{}.{}\n", opts.major_version, opts.minor_version);
        w.out.write_all(header.as_bytes())?;
        let mut comment = vec![b'%'];
        comment.extend(b"LUATEXPDF".iter().map(|b| b | 0x80));
        comment.push(b'\n');
        w.out.write_all(&comment)?;
        Ok(w)
    }

    /// The writer's options.
    pub fn options(&self) -> WriterOptions {
        self.opts
    }

    /// Allocates the next object number.
    pub fn alloc(&mut self) -> ObjRef {
        self.xref.push(XrefEntry::Free);
        ObjRef((self.xref.len() - 1) as u32)
    }

    /// The number of objects allocated so far, including object 0.
    pub fn size(&self) -> u32 {
        self.xref.len() as u32
    }

    fn check_ref(&self, r: ObjRef) -> Result<(), Error> {
        match self.xref.get(r.0 as usize) {
            Some(XrefEntry::Free) if r.0 != 0 => Ok(()),
            _ => Err(Error::BadObject(r.0)),
        }
    }

    /// Writes a non-stream object. It goes into an object stream when
    /// `objcompresslevel > 0`.
    pub fn write_object(&mut self, r: ObjRef, body: &[u8]) -> Result<(), Error> {
        if self.opts.obj_compress_level == 0 {
            return self.write_object_direct(r, body);
        }
        self.check_ref(r)?;
        if self.objstm.is_none() {
            let num = self.alloc();
            self.objstm = Some(ObjStm {
                num,
                entries: Vec::new(),
                data: Vec::new(),
            });
        }
        let uncompressed = self.opts.compress_level == 0;
        let Some(stm) = self.objstm.as_mut() else {
            unreachable!("object stream was just created")
        };
        let index = stm.entries.len() as u32;
        // Objects are separated by newlines; the newline after the last
        // object is only written when the stream is flushed at the end.
        if index > 0 {
            stm.data.push(b'\n');
        }
        stm.entries.push((r.0, stm.data.len()));
        if uncompressed {
            stm.data
                .extend_from_slice(format!("% {} 0 obj\n", r.0).as_bytes());
        }
        stm.data.extend_from_slice(body);
        self.xref[r.0 as usize] = XrefEntry::InStream {
            stream: stm.num.0,
            index,
        };
        if stm.entries.len() >= OBJSTM_MAX {
            self.write_objstm(false)?;
        }
        Ok(())
    }

    /// Writes a non-stream object directly into the file, never into an
    /// object stream (LuaTeX does this for the Info dictionary).
    pub fn write_object_direct(&mut self, r: ObjRef, body: &[u8]) -> Result<(), Error> {
        self.check_ref(r)?;
        self.xref[r.0 as usize] = XrefEntry::InFile(self.out.pos);
        self.out.write_all(format!("{} 0 obj\n", r.0).as_bytes())?;
        self.out.write_all(body)?;
        self.out.write_all(b"\nendobj\n")?;
        Ok(())
    }

    /// Writes a stream object. `entries` are the dictionary entries other
    /// than `/Filter` and `/Length` (for example `/Subtype /CIDFontType0C`),
    /// already serialized, possibly empty. The data is Flate-compressed if
    /// `compressible` and `compresslevel > 0`.
    pub fn write_stream(
        &mut self,
        r: ObjRef,
        entries: &[u8],
        data: &[u8],
        compressible: bool,
    ) -> Result<(), Error> {
        self.check_ref(r)?;
        let level = self.opts.compress_level;
        let compressed;
        let (filter, payload): (bool, &[u8]) = if compressible && level > 0 {
            compressed = deflate(data, level)?;
            (true, &compressed)
        } else {
            (false, data)
        };
        self.write_stream_payload(r, entries, payload, filter)
    }

    /// Like [`write_stream`](Self::write_stream) for compressible data, but
    /// the compression runs on a worker thread while the caller goes on;
    /// the object is written at the next [`flush_deferred`](Self::flush_deferred)
    /// (at the latest by [`finish`](Self::finish)), so the output does not
    /// depend on timing.
    pub fn write_stream_deferred(
        &mut self,
        r: ObjRef,
        entries: &[u8],
        data: Vec<u8>,
    ) -> Result<(), Error> {
        self.check_ref(r)?;
        let level = self.opts.compress_level;
        if level == 0 {
            return self.write_stream(r, entries, &data, true);
        }
        let result = std::thread::spawn(move || deflate(&data, level));
        self.deferred.push(Deferred {
            r,
            entries: entries.to_vec(),
            result,
        });
        Ok(())
    }

    /// Writes the deferred streams, waiting for their compression.
    pub fn flush_deferred(&mut self) -> Result<(), Error> {
        for d in std::mem::take(&mut self.deferred) {
            let payload = d
                .result
                .join()
                .map_err(|_| Error::Io(std::io::Error::other("compression thread panicked")))??;
            self.write_stream_payload(d.r, &d.entries, &payload, true)?;
        }
        Ok(())
    }

    fn write_stream_payload(
        &mut self,
        r: ObjRef,
        entries: &[u8],
        payload: &[u8],
        filter: bool,
    ) -> Result<(), Error> {
        self.xref[r.0 as usize] = XrefEntry::InFile(self.out.pos);
        let mut head = format!("{} 0 obj\n<< ", r.0).into_bytes();
        head.extend_from_slice(entries);
        if !entries.is_empty() {
            head.push(b' ');
        }
        if filter {
            head.extend_from_slice(b"/Filter /FlateDecode ");
        }
        let len = payload.len().to_string();
        head.extend_from_slice(format!("/Length {len} >>").as_bytes());
        head.extend(std::iter::repeat_n(b' ', 11usize.saturating_sub(len.len())));
        head.extend_from_slice(b"\nstream\n");
        self.out.write_all(&head)?;
        self.out.write_all(payload)?;
        self.out.write_all(b"\nendstream\nendobj\n")?;
        Ok(())
    }

    /// Writes a stream object whose data is copied as is (already encoded,
    /// for example from an included PDF file): `<< head /Length L tail >>`,
    /// without the reserved space after the dictionary that
    /// [`PdfWriter::write_stream`] leaves. `head` and `tail` are serialized
    /// dictionary entries, possibly empty; `tail` starts with a space.
    pub fn write_stream_raw(
        &mut self,
        r: ObjRef,
        head: &[u8],
        tail: &[u8],
        data: &[u8],
    ) -> Result<(), Error> {
        self.check_ref(r)?;
        self.xref[r.0 as usize] = XrefEntry::InFile(self.out.pos);
        let mut h = format!("{} 0 obj\n<< ", r.0).into_bytes();
        h.extend_from_slice(head);
        if !head.is_empty() {
            h.push(b' ');
        }
        h.extend_from_slice(format!("/Length {}", data.len()).as_bytes());
        h.extend_from_slice(tail);
        h.extend_from_slice(b" >>\nstream\n");
        self.out.write_all(&h)?;
        self.out.write_all(data)?;
        self.out.write_all(b"\nendstream\nendobj\n")?;
        Ok(())
    }

    /// Writes the current object stream, if it holds any object.
    pub fn flush_objstm(&mut self) -> Result<(), Error> {
        self.write_objstm(true)
    }

    /// Writes the current object stream. LuaTeX ends the data with a newline
    /// when it flushes the stream at the end of the document, but not when
    /// the stream is written because it is full.
    fn write_objstm(&mut self, final_newline: bool) -> Result<(), Error> {
        let Some(mut stm) = self.objstm.take() else {
            return Ok(());
        };
        if stm.entries.is_empty() {
            self.objstm = Some(stm);
            return Ok(());
        }
        if final_newline {
            stm.data.push(b'\n');
        }
        // The header has ten pairs per line.
        let mut header = Vec::new();
        for (i, (num, off)) in stm.entries.iter().enumerate() {
            header.extend_from_slice(format!("{num} {off}").as_bytes());
            let last = i + 1 == stm.entries.len();
            header.push(if last || (i + 1) % 10 == 0 {
                b'\n'
            } else {
                b' '
            });
        }
        let first = header.len();
        header.extend_from_slice(&stm.data);
        let entries = format!("/Type /ObjStm /N {} /First {first}", stm.entries.len());
        self.write_stream(stm.num, entries.as_bytes(), &header, true)
    }

    /// Finishes the file: flushes the pending object stream, writes the
    /// cross-reference section and the trailer, and returns the output.
    pub fn finish(mut self, trailer: &Trailer) -> Result<W, Error> {
        self.flush_deferred()?;
        self.flush_objstm()?;
        let mut tdict = Vec::new();
        if let Some(root) = trailer.root {
            tdict.extend_from_slice(format!(" /Root {root}").as_bytes());
        }
        if let Some(info) = trailer.info {
            tdict.extend_from_slice(format!(" /Info {info}").as_bytes());
        }
        if let Some((a, b)) = &trailer.id {
            tdict.extend_from_slice(b" /ID [ <");
            write_hex(&mut tdict, a);
            tdict.extend_from_slice(b"> <");
            write_hex(&mut tdict, b);
            tdict.extend_from_slice(b"> ]");
        }
        let startxref;
        if self.opts.obj_compress_level == 0 {
            startxref = self.out.pos;
            let size = self.xref.len();
            let mut x = format!("xref\n0 {size}\n").into_bytes();
            for (i, e) in self.xref.iter().enumerate() {
                let line = match e {
                    XrefEntry::InFile(off) => format!("{off:010} 00000 n \n"),
                    _ if i == 0 => "0000000000 65535 f \n".to_string(),
                    _ => "0000000000 00000 f \n".to_string(),
                };
                x.extend_from_slice(line.as_bytes());
            }
            x.extend_from_slice(format!("trailer\n<< /Size {size}").as_bytes());
            x.extend_from_slice(&tdict);
            x.extend_from_slice(b" >>\n");
            self.out.write_all(&x)?;
        } else {
            let xr = self.alloc();
            startxref = self.out.pos;
            self.xref[xr.0 as usize] = XrefEntry::InFile(startxref);
            let size = self.xref.len();
            let max = self
                .xref
                .iter()
                .map(|e| match *e {
                    XrefEntry::InFile(o) => o,
                    XrefEntry::InStream { stream, .. } => stream as u64,
                    XrefEntry::Free => 0,
                })
                .max()
                .unwrap_or(0);
            let w2 = bytes_needed(max);
            let mut data = Vec::with_capacity(size * (w2 + 2));
            for (i, e) in self.xref.iter().enumerate() {
                let (t, f2, f3) = match *e {
                    XrefEntry::InFile(o) => (1u8, o, 0u8),
                    XrefEntry::InStream { stream, index } => (2, stream as u64, index as u8),
                    XrefEntry::Free if i == 0 => (0, 0, 0xff),
                    XrefEntry::Free => (0, 0, 0),
                };
                data.push(t);
                data.extend_from_slice(&f2.to_be_bytes()[8 - w2..]);
                data.push(f3);
            }
            let mut entries =
                format!("/Type /XRef /Index [ 0 {size} ] /Size {size} /W [ 1 {w2} 1 ]")
                    .into_bytes();
            entries.extend_from_slice(&tdict);
            // The xref stream's own offset is already recorded.
            self.xref[xr.0 as usize] = XrefEntry::Free;
            self.write_stream(xr, &entries, &data, true)?;
        }
        self.out
            .write_all(format!("startxref\n{startxref}\n%%EOF\n").as_bytes())?;
        self.out.inner.flush()?;
        Ok(self.out.inner)
    }
}

/// Number of bytes needed to store `v` (at least 1).
fn bytes_needed(v: u64) -> usize {
    let mut n = 1;
    while n < 8 && v >> (8 * n) != 0 {
        n += 1;
    }
    n
}

/// zlib-compresses `data` at `level` (1–9).
pub(crate) fn deflate(data: &[u8], level: u32) -> Result<Vec<u8>, Error> {
    let mut e = ZlibEncoder::new(
        Vec::with_capacity(data.len() / 2 + 16),
        Compression::new(level.min(9)),
    );
    e.write_all(data)?;
    Ok(e.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &[u8]) -> String {
        String::from_utf8_lossy(v).into_owned()
    }

    #[test]
    fn uncompressed_layout() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        };
        let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
        let a = w.alloc();
        let b = w.alloc();
        w.write_stream(b, b"", b"BT\nET\n", true).unwrap();
        w.write_object(a, b"<< /Type /Catalog >>").unwrap();
        let out = w
            .finish(&Trailer {
                root: Some(a),
                info: None,
                id: None,
            })
            .unwrap();
        let s = text(&out);
        assert!(s.starts_with("%PDF-1.7\n%\u{FFFD}"));
        assert!(
            s.contains("2 0 obj\n<< /Length 6 >>          \nstream\nBT\nET\n\nendstream\nendobj\n"),
            "{s}"
        );
        assert!(s.contains("1 0 obj\n<< /Type /Catalog >>\nendobj\n"));
        assert!(s.contains("xref\n0 3\n0000000000 65535 f \n"));
        assert!(s.contains("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n"));
        assert!(s.ends_with("%%EOF\n"));
    }

    #[test]
    fn object_stream_layout() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 2,
            ..Default::default()
        };
        let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
        let a = w.alloc();
        let b = w.alloc();
        w.write_object(a, b"<< /A 1 >>").unwrap();
        w.write_object(b, b"[ 1 ]").unwrap();
        let out = w
            .finish(&Trailer {
                root: Some(a),
                info: None,
                id: None,
            })
            .unwrap();
        let s = text(&out);
        // The object stream gets number 3, allocated when `a` was written.
        assert!(
            s.contains("3 0 obj\n<< /Type /ObjStm /N 2 /First 9 /Length 46 >>"),
            "{s}"
        );
        assert!(
            s.contains("stream\n1 0 2 21\n% 1 0 obj\n<< /A 1 >>\n% 2 0 obj\n[ 1 ]\n\nendstream")
        );
        assert!(s.contains(
            "<< /Type /XRef /Index [ 0 5 ] /Size 5 /W [ 1 1 1 ] /Root 1 0 R /Length 15 >>"
        ));
    }

    #[test]
    fn objstm_flushes_at_100() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 2,
            ..Default::default()
        };
        let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
        let refs: Vec<_> = (0..101).map(|_| w.alloc()).collect();
        for r in &refs {
            w.write_object(*r, b"null").unwrap();
        }
        let out = w.finish(&Trailer::default()).unwrap();
        let s = text(&out);
        assert!(s.contains("102 0 obj\n<< /Type /ObjStm /N 100 "));
        assert!(s.contains("103 0 obj\n<< /Type /ObjStm /N 1 "));
    }

    #[test]
    fn double_write_is_an_error() {
        let mut w = PdfWriter::new(Vec::new(), WriterOptions::default()).unwrap();
        let a = w.alloc();
        w.write_object_direct(a, b"null").unwrap();
        assert!(w.write_object_direct(a, b"null").is_err());
        assert!(w.write_object_direct(ObjRef(7), b"null").is_err());
    }

    #[test]
    fn byte_widths() {
        assert_eq!(bytes_needed(0), 1);
        assert_eq!(bytes_needed(255), 1);
        assert_eq!(bytes_needed(256), 2);
        assert_eq!(bytes_needed(65535), 2);
        assert_eq!(bytes_needed(65536), 3);
    }
}
