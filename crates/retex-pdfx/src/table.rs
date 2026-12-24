//! A PDF as a table of objects that can be changed and written again.
//!
//! Every object of the file is read (those in object streams too); the
//! object streams and cross-reference streams themselves are left out,
//! since the file is written again with a classic cross-reference table
//! (which PDF/X-1a, on PDF 1.3, needs anyway).

use std::io::Write as _;

use retex_pdf_reader::{Dict, Object, PdfFile};

use crate::Error;

/// An object of the table.
#[derive(Clone, Debug)]
pub enum Entry {
    /// Anything but a stream.
    Plain(Object),
    /// A stream: its dictionary and its data, as stored (still encoded).
    Stream {
        /// The stream's dictionary.
        dict: Dict,
        /// The stream's data.
        data: Vec<u8>,
    },
}

impl Entry {
    /// The dictionary, if this is one or a stream.
    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Entry::Plain(Object::Dict(d)) => Some(d),
            Entry::Stream { dict, .. } => Some(dict),
            _ => None,
        }
    }

    /// The dictionary, if this is one or a stream.
    pub fn dict_mut(&mut self) -> Option<&mut Dict> {
        match self {
            Entry::Plain(Object::Dict(d)) => Some(d),
            Entry::Stream { dict, .. } => Some(dict),
            _ => None,
        }
    }
}

/// The objects of a PDF file, by number.
#[derive(Debug, Default)]
pub struct Table {
    /// Index = object number (0 is unused).
    pub objects: Vec<Option<Entry>>,
    /// The trailer's `/Root`.
    pub root: u32,
    /// The trailer's `/Info`.
    pub info: Option<u32>,
    /// The trailer's `/ID`.
    pub id: Option<Object>,
}

impl Table {
    /// Reads every object of `file`.
    pub fn read(file: &PdfFile) -> Result<Table, Error> {
        let trailer = file.trailer();
        let num = |k: &[u8]| match trailer.get(k) {
            Some(Object::Ref(n, _)) => Some(*n),
            _ => None,
        };
        let root = num(b"Root").ok_or(Error::Malformed("no document catalog"))?;
        let size = trailer
            .get(b"Size")
            .and_then(Object::as_i64)
            .unwrap_or(0)
            .clamp(0, 8_000_000) as u32;
        let mut objects = vec![None; size as usize];
        for n in 1..size {
            let Some(o) = file.get(n) else { continue };
            let entry = match &*o {
                Object::Stream(s) => {
                    let ty = s.dict.get(b"Type").and_then(Object::as_name);
                    if matches!(ty, Some(b"ObjStm" | b"XRef")) {
                        continue;
                    }
                    // The filters without references, as the passes read
                    // them.
                    let mut dict = s.dict.clone();
                    for (key, v) in file.stream_filters(s).0 {
                        set(&mut dict, &key, v);
                    }
                    Entry::Stream {
                        dict,
                        data: file.stream_data(s).to_vec(),
                    }
                }
                o => Entry::Plain(o.clone()),
            };
            objects[n as usize] = Some(entry);
        }
        Ok(Table {
            objects,
            root,
            info: num(b"Info"),
            id: trailer.get(b"ID").cloned(),
        })
    }

    /// The content streams of `page`, in order.
    pub(crate) fn content_refs(&self, page: &Dict) -> Vec<u32> {
        let refs = |a: &[Object]| {
            a.iter()
                .filter_map(|o| match o {
                    Object::Ref(n, _) => Some(*n),
                    _ => None,
                })
                .collect()
        };
        match page.get(b"Contents") {
            Some(Object::Ref(n, _)) => match self.get(*n) {
                Some(Entry::Plain(Object::Array(a))) => refs(a),
                _ => vec![*n],
            },
            Some(Object::Array(a)) => refs(a),
            _ => Vec::new(),
        }
    }

    /// Object `n`.
    pub fn get(&self, n: u32) -> Option<&Entry> {
        self.objects.get(n as usize)?.as_ref()
    }

    /// Object `n`, to change.
    pub fn get_mut(&mut self, n: u32) -> Option<&mut Entry> {
        self.objects.get_mut(n as usize)?.as_mut()
    }

    /// `o`, or the object it refers to.
    pub fn resolve<'a>(&'a self, o: &'a Object) -> Option<&'a Object> {
        match o {
            Object::Ref(n, _) => match self.get(*n)? {
                Entry::Plain(o) => Some(o),
                Entry::Stream { .. } => None,
            },
            o => Some(o),
        }
    }

    /// The dictionary `o` is or refers to (a stream's too).
    pub fn dict<'a>(&'a self, o: &'a Object) -> Option<&'a Dict> {
        match o {
            Object::Ref(n, _) => self.get(*n)?.dict(),
            Object::Dict(d) => Some(d),
            _ => None,
        }
    }

    /// Adds `entry` as a new object; returns its number.
    pub fn add(&mut self, entry: Entry) -> u32 {
        if self.objects.is_empty() {
            self.objects.push(None);
        }
        self.objects.push(Some(entry));
        (self.objects.len() - 1) as u32
    }

    /// Adds a stream of `data`, compressed, with the entries of `dict`.
    pub fn add_stream(&mut self, mut dict: Dict, data: &[u8]) -> u32 {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let _ = z.write_all(data);
        let data = z.finish().unwrap_or_default();
        set(&mut dict, b"Filter", name(b"FlateDecode"));
        self.add(Entry::Stream { dict, data })
    }

    /// Drops the objects that nothing refers to any more (from the
    /// catalog and the Info dictionary on).
    pub fn collect_garbage(&mut self) {
        fn mark(o: &Object, todo: &mut Vec<u32>) {
            match o {
                Object::Ref(n, _) => todo.push(*n),
                Object::Array(a) => a.iter().for_each(|v| mark(v, todo)),
                Object::Dict(d) => d.0.iter().for_each(|(_, v)| mark(v, todo)),
                _ => {}
            }
        }
        let mut live = vec![false; self.objects.len()];
        let mut todo = vec![self.root];
        todo.extend(self.info);
        while let Some(n) = todo.pop() {
            let Some(l) = live.get_mut(n as usize) else {
                continue;
            };
            if *l {
                continue;
            }
            *l = true;
            match self.get(n) {
                Some(Entry::Plain(o)) => mark(o, &mut todo),
                Some(Entry::Stream { dict, .. }) => {
                    dict.0.iter().for_each(|(_, v)| mark(v, &mut todo));
                }
                None => {}
            }
        }
        for (n, o) in self.objects.iter_mut().enumerate() {
            if !live[n] {
                *o = None;
            }
        }
    }

    /// The pages, in order: (object number, dictionary with what it
    /// inherits filled in: `MediaBox`, `CropBox`, `Resources`, `Rotate`).
    pub fn pages(&self) -> Vec<(u32, Dict)> {
        let mut out = Vec::new();
        let Some(root) = self.get(self.root).and_then(Entry::dict) else {
            return out;
        };
        if let Some(Object::Ref(n, _)) = root.get(b"Pages") {
            self.walk_pages(*n, &Dict::default(), &mut out, 0);
        }
        out
    }

    fn walk_pages(&self, n: u32, inherited: &Dict, out: &mut Vec<(u32, Dict)>, depth: usize) {
        let Some(d) = self.get(n).and_then(Entry::dict) else {
            return;
        };
        if depth > 64 {
            return;
        }
        let mut inh = inherited.clone();
        for k in [&b"MediaBox"[..], b"CropBox", b"Resources", b"Rotate"] {
            if let Some(v) = d.get(k) {
                set(&mut inh, k, v.clone());
            }
        }
        match d.get(b"Type").and_then(Object::as_name) {
            Some(b"Pages") => {
                if let Some(Object::Array(kids)) = d.get(b"Kids").and_then(|k| self.resolve(k)) {
                    for k in kids {
                        if let Object::Ref(m, _) = k {
                            self.walk_pages(*m, &inh, out, depth + 1);
                        }
                    }
                }
            }
            _ => {
                let mut page = d.clone();
                for (k, v) in &inh.0 {
                    if page.get(k).is_none() {
                        page.0.push((k.clone(), v.clone()));
                    }
                }
                out.push((n, page));
            }
        }
    }

    /// The file, written with a classic cross-reference table, header
    /// version `version` (major, minor).
    pub fn write(&self, version: (u32, u32)) -> Vec<u8> {
        let mut out = format!("%PDF-{}.{}\n", version.0, version.1).into_bytes();
        // A comment of bytes above 127: the file is binary.
        out.extend_from_slice(b"%\xe2\xe3\xcf\xd3\n");
        let mut offsets = vec![None; self.objects.len()];
        for (n, e) in self.objects.iter().enumerate() {
            let Some(e) = e else { continue };
            offsets[n] = Some(out.len());
            let _ = writeln!(out, "{n} 0 obj");
            match e {
                Entry::Plain(o) => serialize(o, &mut out),
                Entry::Stream { dict, data } => {
                    let mut d = dict.clone();
                    set(&mut d, b"Length", Object::Int(data.len() as i64));
                    serialize(&Object::Dict(d), &mut out);
                    out.extend_from_slice(b"\nstream\n");
                    out.extend_from_slice(data);
                    out.extend_from_slice(b"\nendstream");
                }
            }
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let _ = write!(
            out,
            "xref\n0 {}\n0000000000 65535 f \n",
            self.objects.len().max(1)
        );
        for off in offsets.iter().skip(1) {
            match off {
                Some(o) => {
                    let _ = writeln!(out, "{o:010} 00000 n ");
                }
                None => out.extend_from_slice(b"0000000000 65535 f \n"),
            }
        }
        let mut trailer = Dict::default();
        set(
            &mut trailer,
            b"Size",
            Object::Int(self.objects.len().max(1) as i64),
        );
        set(&mut trailer, b"Root", Object::Ref(self.root, 0));
        if let Some(i) = self.info {
            set(&mut trailer, b"Info", Object::Ref(i, 0));
        }
        if let Some(id) = &self.id {
            set(&mut trailer, b"ID", id.clone());
        }
        out.extend_from_slice(b"trailer\n");
        serialize(&Object::Dict(trailer), &mut out);
        let _ = write!(out, "\nstartxref\n{xref}\n%%EOF\n");
        out
    }
}

/// Sets `key` in `d` (replacing its value, or adding it at the end).
pub fn set(d: &mut Dict, key: &[u8], v: Object) {
    match d.0.iter_mut().find(|(k, _)| k == key) {
        Some((_, old)) => *old = v,
        None => d.0.push((key.to_vec(), v)),
    }
}

/// Removes `key` from `d`.
pub fn remove(d: &mut Dict, key: &[u8]) {
    d.0.retain(|(k, _)| k != key);
}

/// The name object `n`.
pub fn name(n: &[u8]) -> Object {
    Object::Name(n.to_vec())
}

/// A literal string object with text `s` (escaped).
pub fn text(s: &str) -> Object {
    let mut b = vec![b'('];
    if s.is_ascii() {
        for &c in s.as_bytes() {
            if matches!(c, b'(' | b')' | b'\\') {
                b.push(b'\\');
            }
            b.push(c);
        }
        b.push(b')');
    } else {
        b = b"<FEFF".to_vec();
        for u in s.encode_utf16() {
            b.extend_from_slice(format!("{u:04X}").as_bytes());
        }
        b.push(b'>');
    }
    Object::String(b)
}

/// Writes `o` in PDF syntax.
pub fn serialize(o: &Object, out: &mut Vec<u8>) {
    match o {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Object::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Object::Real(r) => write_real(*r, out),
        Object::Name(n) => {
            out.push(b'/');
            out.extend_from_slice(n);
        }
        Object::String(s) => out.extend_from_slice(s),
        Object::Array(a) => {
            out.push(b'[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                serialize(v, out);
            }
            out.push(b']');
        }
        Object::Dict(d) => {
            out.extend_from_slice(b"<<");
            for (k, v) in &d.0 {
                out.push(b'/');
                out.extend_from_slice(k);
                out.push(b' ');
                serialize(v, out);
                out.push(b' ');
            }
            out.extend_from_slice(b">>");
        }
        Object::Ref(n, g) => {
            let _ = write!(out, "{n} {g} R");
        }
        // Streams are indirect objects only: written by `Table::write`.
        Object::Stream(_) => out.extend_from_slice(b"null"),
    }
}

/// A real number: at most six decimals, no trailing zeros.
pub fn write_real(r: f64, out: &mut Vec<u8>) {
    let s = format!("{r:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    out.extend_from_slice(if s == "-0" { b"0" } else { s.as_bytes() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_written_as_read() {
        let mut out = Vec::new();
        let mut d = Dict::default();
        set(&mut d, b"Type", name(b"Page"));
        set(
            &mut d,
            b"Box",
            Object::Array(vec![Object::Int(0), Object::Real(1.5)]),
        );
        set(&mut d, b"P", Object::Ref(3, 0));
        set(&mut d, b"T", text("a (b)"));
        serialize(&Object::Dict(d), &mut out);
        assert_eq!(
            out,
            b"<</Type /Page /Box [0 1.5] /P 3 0 R /T (a \\(b\\)) >>"
        );
        assert_eq!(text("é"), Object::String(b"<FEFF00E9>".to_vec()));
    }

    /// The filters of a stream can be references (an included PDF's are
    /// kept as they are): the passes read them from the dictionary.
    #[test]
    fn indirect_filters_are_resolved() {
        let mut t = Table {
            objects: vec![None],
            ..Default::default()
        };
        t.root = t.add(Entry::Plain(Object::Dict(Dict::default())));
        let n = t.add_stream(Dict::default(), b"0 g");
        let filter = t.add(Entry::Plain(name(b"FlateDecode")));
        set(
            t.get_mut(n).unwrap().dict_mut().unwrap(),
            b"Filter",
            Object::Ref(filter, 0),
        );
        let file = PdfFile::parse(&t.write((1, 7))).unwrap();
        let read = Table::read(&file).unwrap();
        let Some(Entry::Stream { dict, data }) = read.get(n) else {
            panic!("no stream");
        };
        assert_eq!(dict.get(b"Filter"), Some(&name(b"FlateDecode")));
        let decoded = retex_pdf_reader::filter::decode(dict, data).unwrap();
        assert_eq!(decoded, b"0 g");
    }
}
