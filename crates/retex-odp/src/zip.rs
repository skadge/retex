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

/// The files of an archive written by [`Zip`] (local headers in order,
/// stored or deflated), or `None` if it is not one.
pub fn unzip(data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    use std::io::Read as _;
    let u16_at = |i: usize| Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
    let mut out = Vec::new();
    let mut i = 0;
    while u32_at(i)? == 0x0403_4b50 {
        let method = u16_at(i + 8)?;
        let compressed = u32_at(i + 18)? as usize;
        let name_len = usize::from(u16_at(i + 26)?);
        let extra = usize::from(u16_at(i + 28)?);
        let name = String::from_utf8(data.get(i + 30..i + 30 + name_len)?.to_vec()).ok()?;
        let start = i + 30 + name_len + extra;
        let body = data.get(start..start + compressed)?;
        let content = match method {
            0 => body.to_vec(),
            8 => {
                let mut v = Vec::new();
                flate2::read::DeflateDecoder::new(body)
                    .read_to_end(&mut v)
                    .ok()?;
                v
            }
            _ => return None,
        };
        out.push((name, content));
        i = start + compressed;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut z = Zip::default();
        z.add("mimetype", b"application/x-test", false);
        let big = "content ".repeat(100);
        z.add("dir/a.xml", big.as_bytes(), true);
        let data = z.finish();
        // The first entry stored, its name right after the header (what
        // identifies an OpenDocument package).
        assert_eq!(&data[30..38], b"mimetype");
        assert_eq!(&data[38..56], b"application/x-test");
        let files = unzip(&data).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].0, "dir/a.xml");
        assert_eq!(files[1].1, big.as_bytes());
        // Deflated, and the end of central directory record at the end.
        assert!(data.len() < big.len());
        assert_eq!(&data[data.len() - 22..data.len() - 18], &[0x50, 0x4b, 5, 6]);
    }
}
