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
//! * Object numbers that were allocated but never written are free entries,
//!   chained as the PDF specification describes: entry 0 points to the
//!   first free object, each free object to the next, the last one to 0.
//!   In a table, object 0 has generation 65535 and the others 0; in a
//!   cross-reference stream all free entries have generation 255.
//! * After an object was written with `uncompressed`
//!   ([`PdfWriter::disable_object_streams`]), no further object goes into
//!   an object stream.
//!
//! # Object numbers
//!
//! Numbers come from an [`ObjCounter`] that the writer may share with the
//! TeX engine, so that numbers handed out to TeX and Lua code
//! (`\pdffeedback lastobj`, `pdf.reserveobj`, page references) are the
//! numbers in the file, in allocation order.

use std::cell::Cell;
use std::io::Write;
use std::rc::Rc;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::Error;
use crate::object::{ObjRef, write_hex};

/// The highest PDF object number allocated so far, shared between the
/// writer and whoever else hands out object numbers.
pub type ObjCounter = Rc<Cell<u32>>;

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
    /// Extra entries (`\pdfextension trailer`), written after `/Info`.
    pub extra: Vec<u8>,
    /// A verbatim `/ID` value (`\pdfvariable trailerid`) replacing `id`.
    pub raw_id: Option<Vec<u8>>,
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
    counter: ObjCounter,
    objstm_disabled: bool,
    stats: ObjStmStats,
    /// Streams being compressed on worker threads, written by
    /// [`flush_deferred`](Self::flush_deferred) in the order they were
    /// started.
    deferred: Vec<Deferred>,
}

/// A stream whose compression runs on a worker thread.
struct Deferred {
    r: ObjRef,
    entries: Vec<u8>,
    result: Deflating,
}

/// A deferred stream's compression: running, or finished
/// ([`PdfWriter::settle_deferred`]).
pub(crate) enum Deflating {
    Running(std::thread::JoinHandle<Result<Vec<u8>, Error>>),
    Done(Result<Vec<u8>, Error>),
}

impl Deflating {
    pub(crate) fn wait(self) -> Result<Vec<u8>, Error> {
        match self {
            Deflating::Running(h) => h
                .join()
                .map_err(|_| Error::Io(std::io::Error::other("compression thread panicked")))?,
            Deflating::Done(r) => r,
        }
    }
}

/// Objects written into object streams and the number of object streams,
/// shared so that they can be read after the writer is gone (LuaTeX's
/// "compressed objects within … object stream" statistics).
pub type ObjStmStats = Rc<Cell<(u32, u32)>>;

impl<W: Write> PdfWriter<W> {
    /// The output the file is written to.
    pub fn output_mut(&mut self) -> &mut W {
        &mut self.out.inner
    }

    /// Creates a writer and writes the file header.
    pub fn new(out: W, opts: WriterOptions) -> Result<Self, Error> {
        Self::with_counter(out, opts, ObjCounter::default())
    }

    /// Creates a writer that takes its object numbers from `counter`
    /// (possibly shared, and possibly already advanced).
    pub fn with_counter(out: W, opts: WriterOptions, counter: ObjCounter) -> Result<Self, Error> {
        let mut w = PdfWriter {
            out: Counting { inner: out, pos: 0 },
            opts,
            xref: vec![XrefEntry::Free],
            objstm: None,
            counter,
            objstm_disabled: false,
            stats: ObjStmStats::default(),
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
        let n = self.counter.get() + 1;
        self.counter.set(n);
        ObjRef(n)
    }

    /// The object counter.
    pub fn counter(&self) -> &ObjCounter {
        &self.counter
    }

    /// The number of objects allocated so far, including object 0.
    pub fn size(&self) -> u32 {
        self.counter.get() + 1
    }

    /// Whether object `r` has been written.
    pub fn is_written(&self, r: ObjRef) -> bool {
        !matches!(self.xref.get(r.0 as usize), None | Some(XrefEntry::Free))
    }

    /// The object-stream statistics (objects, streams), complete once the
    /// file is finished.
    pub fn objstm_stats(&self) -> ObjStmStats {
        self.stats.clone()
    }

    /// Stops putting objects into object streams (LuaTeX does so for good
    /// once an `uncompressed` object has been written).
    pub fn disable_object_streams(&mut self) {
        self.objstm_disabled = true;
    }

    /// Allocates the object stream the next object will go into, if
    /// object streams are used and none is open. LuaTeX does this when it
    /// begins writing an object, before the object's own references are
    /// resolved.
    pub fn start_object_stream(&mut self) {
        if self.uses_object_streams() && self.objstm.is_none() {
            let num = self.alloc();
            self.objstm = Some(ObjStm {
                num,
                entries: Vec::new(),
                data: Vec::new(),
            });
        }
    }

    /// Whether objects go into object streams.
    pub fn uses_object_streams(&self) -> bool {
        self.opts.obj_compress_level > 0 && !self.objstm_disabled
    }

    /// Checks that `r` is allocated and not written, and makes room for
    /// its cross-reference entry.
    fn check_ref(&mut self, r: ObjRef) -> Result<(), Error> {
        if r.0 == 0 || r.0 > self.counter.get() {
            return Err(Error::BadObject(r.0));
        }
        let i = r.0 as usize;
        if self.xref.len() <= i {
            self.xref.resize(i + 1, XrefEntry::Free);
        }
        match self.xref[i] {
            XrefEntry::Free => Ok(()),
            _ => Err(Error::BadObject(r.0)),
        }
    }

    /// Writes a non-stream object. It goes into an object stream when
    /// `objcompresslevel > 0` (and object streams were not disabled).
    pub fn write_object(&mut self, r: ObjRef, body: &[u8]) -> Result<(), Error> {
        if !self.uses_object_streams() {
            return self.write_object_direct(r, body);
        }
        self.check_ref(r)?;
        self.start_object_stream();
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

    /// The compression level of streams (0: not compressed).
    pub fn compress_level(&self) -> u32 {
        self.opts.compress_level
    }

    /// `data` compressed as [`write_stream`](Self::write_stream) would
    /// compress it, or `None` if streams are not compressed.
    pub fn compress(&self, data: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        match self.opts.compress_level {
            0 => Ok(None),
            level => deflate(data, level).map(Some),
        }
    }

    /// Writes a stream whose data [`compress`](Self::compress) produced.
    pub fn write_stream_compressed(
        &mut self,
        r: ObjRef,
        entries: &[u8],
        compressed: &[u8],
    ) -> Result<(), Error> {
        self.check_ref(r)?;
        self.write_stream_payload(r, entries, compressed, true)
    }

    /// Starts to compress `data` in a thread of its own (for a
    /// `compress_level` above 0).
    pub(crate) fn start_compressing(&self, data: Vec<u8>) -> Deflating {
        let level = self.opts.compress_level;
        // WebAssembly has no threads (WASI, and the browser without
        // workers): compressed here.
        if cfg!(target_family = "wasm") {
            Deflating::Done(deflate(&data, level))
        } else {
            Deflating::Running(std::thread::spawn(move || deflate(&data, level)))
        }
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
        if self.opts.compress_level == 0 {
            return self.write_stream(r, entries, &data, true);
        }
        let result = self.start_compressing(data);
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
            let payload = d.result.wait()?;
            self.write_stream_payload(d.r, &d.entries, &payload, true)?;
        }
        Ok(())
    }

    /// Adds what decides the writer's further output to `h`: the objects
    /// allocated and written (not where), the object stream being filled
    /// and the streams waiting to be written. Waits for their compression.
    pub fn fingerprint(&mut self, h: &mut impl std::hash::Hasher) {
        self.settle_deferred();
        h.write_u32(self.counter.get());
        h.write_u8(u8::from(self.objstm_disabled));
        h.write_usize(self.xref.len());
        for e in &self.xref {
            match e {
                XrefEntry::Free => h.write_u8(0),
                XrefEntry::InFile(_) => h.write_u8(1),
                XrefEntry::InStream { stream, index } => {
                    h.write_u8(2);
                    h.write_u32(*stream);
                    h.write_u32(*index);
                }
            }
        }
        if let Some(o) = &self.objstm {
            h.write_u32(o.num.0);
            for (n, off) in &o.entries {
                h.write_u32(*n);
                h.write_usize(*off);
            }
            h.write(&o.data);
        }
        for d in &self.deferred {
            h.write_u32(d.r.0);
            h.write(&d.entries);
            match &d.result {
                Deflating::Done(Ok(b)) => h.write(b),
                _ => h.write_u8(0xff),
            }
        }
    }

    /// The number of bytes written so far.
    pub fn pos(&self) -> u64 {
        self.out.pos
    }

    /// Where each object is: `(0, 0, 0)` not written, `(1, offset, 0)` in
    /// the file, `(2, stream, index)` in an object stream.
    pub fn xref_state(&self) -> Vec<(u8, u64, u32)> {
        self.xref
            .iter()
            .map(|e| match e {
                XrefEntry::Free => (0, 0, 0),
                XrefEntry::InFile(o) => (1, *o, 0),
                XrefEntry::InStream { stream, index } => (2, (*stream).into(), *index),
            })
            .collect()
    }

    /// Continues in `out`, which holds what another run of the same
    /// document wrote up to a point, `prefix_len` bytes with objects at
    /// `prefix` ([`xref_state`](Self::xref_state)), followed by what this
    /// writer wrote from `cut` on, the two runs being in the same state at
    /// that point: objects written from `cut` on move by the difference,
    /// the others are where the other run wrote them. The object stream
    /// being filled is still to be written, so its objects are this
    /// writer's. `out` has `len` bytes.
    pub fn splice(
        &mut self,
        out: W,
        prefix_len: u64,
        prefix: &[(u8, u64, u32)],
        cut: u64,
        len: u64,
    ) {
        let in_tail = |e: &XrefEntry| matches!(e, XrefEntry::InFile(o) if *o >= cut);
        let old = std::mem::take(&mut self.xref);
        self.xref = old
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let tail = match e {
                    XrefEntry::InFile(_) => in_tail(e),
                    // A stream not written yet has no place in the file.
                    XrefEntry::InStream { stream, .. } => match old.get(*stream as usize) {
                        Some(s @ XrefEntry::InFile(_)) => in_tail(s),
                        _ => true,
                    },
                    XrefEntry::Free => false,
                };
                match (tail, e) {
                    (true, XrefEntry::InFile(o)) => XrefEntry::InFile(o - cut + prefix_len),
                    (true, e) => *e,
                    (false, _) => match prefix.get(i) {
                        Some((1, o, _)) => XrefEntry::InFile(*o),
                        Some((2, s, k)) => XrefEntry::InStream {
                            stream: *s as u32,
                            index: *k,
                        },
                        _ => XrefEntry::Free,
                    },
                }
            })
            .collect();
        self.out = Counting {
            inner: out,
            pos: len,
        };
    }

    /// Waits for the compression of the deferred streams without writing
    /// them, so that no worker thread runs (before a fork) and the output
    /// is the same as without waiting.
    pub fn settle_deferred(&mut self) {
        for d in &mut self.deferred {
            let c = std::mem::replace(&mut d.result, Deflating::Done(Ok(Vec::new())));
            d.result = Deflating::Done(c.wait());
        }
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
        let (objs, streams) = self.stats.get();
        self.stats
            .set((objs + stm.entries.len() as u32, streams + 1));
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
        let n = self.counter.get() as usize;
        if self.xref.len() <= n {
            self.xref.resize(n + 1, XrefEntry::Free);
        }
        let mut tdict = Vec::new();
        if let Some(root) = trailer.root {
            tdict.extend_from_slice(format!(" /Root {root}").as_bytes());
        }
        if let Some(info) = trailer.info {
            tdict.extend_from_slice(format!(" /Info {info}").as_bytes());
        }
        if !trailer.extra.is_empty() {
            tdict.push(b' ');
            tdict.extend_from_slice(&trailer.extra);
        }
        if let Some(raw) = &trailer.raw_id {
            tdict.extend_from_slice(b" /ID ");
            tdict.extend_from_slice(raw);
        } else if let Some((a, b)) = &trailer.id {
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
            let next = next_free(&self.xref);
            let mut x = format!("xref\n0 {size}\n").into_bytes();
            for (i, e) in self.xref.iter().enumerate() {
                let line = match e {
                    XrefEntry::InFile(off) => format!("{off:010} 00000 n \n"),
                    _ if i == 0 => format!("{:010} 65535 f \n", next[i]),
                    _ => format!("{:010} 00000 f \n", next[i]),
                };
                x.extend_from_slice(line.as_bytes());
            }
            x.extend_from_slice(format!("trailer\n<< /Size {size}").as_bytes());
            x.extend_from_slice(&tdict);
            x.extend_from_slice(b" >>\n");
            self.out.write_all(&x)?;
        } else {
            let xr = self.alloc();
            self.xref.resize(xr.0 as usize + 1, XrefEntry::Free);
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
            let next = next_free(&self.xref);
            let max = max.max(next.iter().copied().max().unwrap_or(0));
            let w2 = bytes_needed(max);
            let mut data = Vec::with_capacity(size * (w2 + 2));
            for (i, e) in self.xref.iter().enumerate() {
                let (t, f2, f3) = match *e {
                    XrefEntry::InFile(o) => (1u8, o, 0u8),
                    XrefEntry::InStream { stream, index } => (2, stream as u64, index as u8),
                    XrefEntry::Free => (0, next[i], 0xff),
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

/// The free-list link of every entry: for object 0 and each free object,
/// the number of the next free object (0 at the end of the chain).
fn next_free(xref: &[XrefEntry]) -> Vec<u64> {
    let mut next = vec![0u64; xref.len()];
    let mut last = 0usize;
    for (i, e) in xref.iter().enumerate().skip(1) {
        if matches!(e, XrefEntry::Free) {
            next[last] = i as u64;
            last = i;
        }
    }
    next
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
                ..Default::default()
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

    /// Splicing: objects written from the cut on move by the difference in
    /// length; the others are where the other run wrote them.
    #[test]
    fn splice_moves_the_objects_after_the_cut() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        };
        let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
        let a = w.alloc();
        let b = w.alloc();
        w.write_object(a, b"[ 1 ]").unwrap();
        let cut = w.pos();
        w.write_object(b, b"[ 2 ]").unwrap();
        let at = w.xref_state();
        assert_eq!(at[2], (1, cut, 0));
        // The other run wrote `a` elsewhere, in a 100-byte prefix.
        let prefix = vec![(0, 0, 0), (1, 40, 0), (0, 0, 0)];
        w.splice(Vec::new(), 100, &prefix, cut, 100 + 30);
        assert_eq!(w.xref_state(), vec![(0, 0, 0), (1, 40, 0), (1, 100, 0)]);
        assert_eq!(w.pos(), 130);
    }

    /// Splicing while an object stream is being filled: the objects put
    /// in it after the cut are kept (they were lost, and a spliced PDF
    /// had pages without an object).
    #[test]
    fn splice_keeps_the_objects_of_the_open_object_stream() {
        let mut w = PdfWriter::new(Vec::new(), WriterOptions::default()).unwrap();
        let a = w.alloc();
        let b = w.alloc();
        w.write_object(a, b"[ 1 ]").unwrap();
        let cut = w.pos();
        // The other run is in the same state at the cut, 7 bytes further.
        let prefix = w.xref_state();
        w.write_object(b, b"[ 2 ]").unwrap();
        let c = w.alloc();
        w.write_stream(c, b"", b"x", false).unwrap();
        let before = w.xref_state();
        let len = w.pos() + 7;
        w.splice(Vec::new(), cut + 7, &prefix, cut, len);
        let after = w.xref_state();
        assert_eq!(after[a.0 as usize], before[a.0 as usize]);
        assert_eq!(after[b.0 as usize], before[b.0 as usize]);
        assert_eq!(after[b.0 as usize].0, 2);
        assert_eq!(after[c.0 as usize], (1, cut + 7, 0));
    }

    /// Waiting for deferred compression changes nothing in the file.
    #[test]
    fn settled_streams_are_written_in_order() {
        let write = |settle: bool| {
            let opts = WriterOptions {
                compress_level: 6,
                obj_compress_level: 0,
                ..Default::default()
            };
            let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
            let a = w.alloc();
            let b = w.alloc();
            let c = w.alloc();
            w.write_stream_deferred(b, b"", b"BT\nET\n".repeat(50))
                .unwrap();
            if settle {
                w.settle_deferred();
            }
            w.write_object(c, b"[ 1 ]").unwrap();
            w.write_stream_deferred(a, b"", b"q Q\n".repeat(50))
                .unwrap();
            if settle {
                w.settle_deferred();
            }
            w.finish(&Trailer {
                root: Some(c),
                info: None,
                id: None,
                ..Default::default()
            })
            .unwrap()
        };
        assert_eq!(text(&write(true)), text(&write(false)));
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
                ..Default::default()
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
    fn free_entries_are_chained() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        };
        // Observed in LuaTeX: `0000000004 65535 f` for object 0 when object
        // 4 is the only one never written.
        let counter = ObjCounter::default();
        let mut w = PdfWriter::with_counter(Vec::new(), opts, counter.clone()).unwrap();
        let refs: Vec<_> = (0..5).map(|_| w.alloc()).collect();
        // Numbers allocated elsewhere share the counter.
        counter.set(counter.get() + 1);
        for (i, r) in refs.iter().enumerate() {
            if i != 1 && i != 3 {
                w.write_object(*r, b"null").unwrap();
            }
        }
        let out = text(&w.finish(&Trailer::default()).unwrap());
        assert!(out.contains(
            "xref\n0 7\n0000000002 65535 f \n0000000020 00000 n \n0000000004 00000 f \n"
        ));
        assert!(out.contains("0000000006 00000 f \n"));
        assert!(out.contains(" 00000 n \n0000000000 00000 f \ntrailer"));
    }

    #[test]
    fn free_entries_in_xref_streams() {
        let opts = WriterOptions {
            compress_level: 0,
            obj_compress_level: 2,
            ..Default::default()
        };
        let mut w = PdfWriter::new(Vec::new(), opts).unwrap();
        let a = w.alloc();
        let _unused = w.alloc();
        w.disable_object_streams();
        w.write_object(a, b"null").unwrap();
        let out = w.finish(&Trailer::default()).unwrap();
        let s = text(&out);
        assert!(s.contains("1 0 obj\nnull\nendobj\n"), "{s}");
        let start = out.windows(8).position(|w| w == b"\nstream\n").unwrap() + 8;
        // object 0 -> 2, object 1 in the file, object 2 -> 0 (generation
        // 255), object 3 the xref stream
        assert_eq!(
            &out[start..start + 12],
            &[0, 2, 255, 1, 20, 0, 0, 0, 255, 1, 40, 0]
        );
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
