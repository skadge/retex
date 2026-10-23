//! A ZIP archive writer, enough for OpenDocument packages: entries stored
//! or deflated, in the order added, without timestamps (all dated
//! 1980-01-01, so that the same document gives the same bytes).

use std::io::Write as _;

use flate2::Crc;
use flate2::write::DeflateEncoder;

struct Entry {
    name: String,
    offset: u32,
    crc: u32,
    method: u16,
    compressed: u32,
    size: u32,
}

/// An archive being written.
#[derive(Default)]
pub struct Zip {
    buf: Vec<u8>,
    entries: Vec<Entry>,
}

/// DOS date 1980-01-01.
const DATE: u16 = (1 << 5) | 1;
/// Bit 11: the names are UTF-8.
const FLAGS: u16 = 1 << 11;

fn u16le(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn u32le(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

impl Zip {
    /// Adds the file `name`, deflated if `compress` (and smaller so).
    pub fn add(&mut self, name: &str, data: &[u8], compress: bool) {
        let mut crc = Crc::new();
        crc.update(data);
        let deflated = compress
            .then(|| {
                let mut e = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).ok()?;
                e.finish().ok()
            })
            .flatten()
            .filter(|d| d.len() < data.len());
        let (method, body) = match &deflated {
            Some(d) => (8, d.as_slice()),
            None => (0, data),
        };
        let e = Entry {
            name: name.to_owned(),
            offset: self.buf.len() as u32,
            crc: crc.sum(),
            method,
            compressed: body.len() as u32,
            size: data.len() as u32,
        };
        let b = &mut self.buf;
        u32le(b, 0x0403_4b50);
        u16le(b, 20);
        u16le(b, FLAGS);
        u16le(b, e.method);
        u16le(b, 0);
        u16le(b, DATE);
        u32le(b, e.crc);
        u32le(b, e.compressed);
        u32le(b, e.size);
        u16le(b, e.name.len() as u16);
        u16le(b, 0);
        b.extend_from_slice(e.name.as_bytes());
        b.extend_from_slice(body);
        self.entries.push(e);
    }

    /// The archive's bytes.
    pub fn finish(mut self) -> Vec<u8> {
        let start = self.buf.len() as u32;
        let b = &mut self.buf;
        for e in &self.entries {
            u32le(b, 0x0201_4b50);
            u16le(b, 20);
            u16le(b, 20);
            u16le(b, FLAGS);
            u16le(b, e.method);
            u16le(b, 0);
            u16le(b, DATE);
            u32le(b, e.crc);
            u32le(b, e.compressed);
            u32le(b, e.size);
            u16le(b, e.name.len() as u16);
            u16le(b, 0);
            u16le(b, 0);
            u16le(b, 0);
            u16le(b, 0);
            u32le(b, 0);
            u32le(b, e.offset);
            b.extend_from_slice(e.name.as_bytes());
        }
        let size = b.len() as u32 - start;
        u32le(b, 0x0605_4b50);
        u16le(b, 0);
        u16le(b, 0);
        u16le(b, self.entries.len() as u16);
        u16le(b, self.entries.len() as u16);
        u32le(b, size);
        u32le(b, start);
        u16le(b, 0);
        self.buf
    }
}
