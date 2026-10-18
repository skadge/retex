//! A deterministic random generator and byte-level mutations.
//!
//! Every input is a function of the generator state it was made from, so a
//! crashing input can be regenerated from the state the worker recorded
//! before running it.

/// xorshift64* (fast, good enough for mutation choices).
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u64);

impl Rng {
    /// The next 64 random bits.
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number below `n` (`n` > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// True with probability 1/`n`.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    /// A string of `items`.
    pub fn word<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    /// An element of `items`.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Values that often trigger edge cases.
const INTERESTING: &[u32] = &[
    0,
    1,
    2,
    0x7F,
    0x80,
    0xFF,
    0x100,
    0x7FFF,
    0x8000,
    0xFFFF,
    0x1_0000,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
];

/// Applies 1 to 8 random mutations to `data`; `other` provides material for
/// splicing.
pub fn mutate(rng: &mut Rng, data: &mut Vec<u8>, other: &[u8]) {
    let n = 1 + rng.below(8);
    for _ in 0..n {
        if data.is_empty() {
            data.push(rng.next() as u8);
            continue;
        }
        let len = data.len();
        let at = rng.below(len);
        match rng.below(10) {
            0 => data[at] ^= 1 << rng.below(8),
            1 => data[at] = rng.next() as u8,
            2 => {
                // An interesting value, 1, 2 or 4 bytes, big or little endian.
                let v = *rng.pick(INTERESTING);
                let width = *rng.pick(&[1usize, 2, 4]);
                let be = rng.one_in(2);
                for i in 0..width {
                    if at + i < len {
                        let shift = if be { 8 * (width - 1 - i) } else { 8 * i };
                        data[at + i] = (v >> shift) as u8;
                    }
                }
            }
            3 => {
                let k = 1 + rng.below(16);
                for _ in 0..k {
                    data.insert(at, rng.next() as u8);
                }
            }
            4 => {
                let end = (at + 1 + rng.below(64)).min(len);
                data.drain(at..end);
            }
            5 => {
                // Duplicate a range.
                let end = (at + 1 + rng.below(256)).min(len);
                let chunk = data[at..end].to_vec();
                let to = rng.below(data.len());
                data.splice(to..to, chunk);
            }
            6 => data.truncate(at.max(1)),
            7 if !other.is_empty() => {
                // Splice in part of another input.
                let o = rng.below(other.len());
                let end = (o + 1 + rng.below(512)).min(other.len());
                let n = (end - o).min(len - at);
                data[at..at + n].copy_from_slice(&other[o..o + n]);
            }
            8 => {
                // Add or subtract a small number from a byte.
                let d = (rng.below(32) as u8).wrapping_sub(16);
                data[at] = data[at].wrapping_add(d);
            }
            _ => {
                // Copy a range over another place.
                let end = (at + 1 + rng.below(64)).min(len);
                let chunk = data[at..end].to_vec();
                let to = rng.below(len);
                let n = chunk.len().min(len - to);
                data[to..to + n].copy_from_slice(&chunk[..n]);
            }
        }
    }
}

/// Applies 1 to 4 in-place mutations to `data` (its length stays).
fn mutate_in_place(rng: &mut Rng, data: &mut [u8]) {
    if data.is_empty() {
        return;
    }
    let len = data.len();
    for _ in 0..1 + rng.below(4) {
        // Offsets and counts in OpenType tables are 16-bit aligned.
        let at = rng.below(len) & !usize::from(rng.one_in(2));
        match rng.below(5) {
            0 => data[at] ^= 1 << rng.below(8),
            1 => data[at] = rng.next() as u8,
            2 => {
                let v = *rng.pick(INTERESTING);
                let width = *rng.pick(&[1usize, 2, 2, 4]);
                for i in 0..width.min(len - at) {
                    data[at + i] = (v >> (8 * (width - 1 - i))) as u8;
                }
            }
            3 => {
                let d = (rng.below(32) as u8).wrapping_sub(16);
                data[at] = data[at].wrapping_add(d);
            }
            _ => {
                let end = (at + 1 + rng.below(64)).min(len);
                let chunk = data[at..end].to_vec();
                let to = rng.below(len);
                let n = chunk.len().min(len - to);
                data[to..to + n].copy_from_slice(&chunk[..n]);
            }
        }
    }
}

/// Tables whose contents are worth mutating more often.
const DEEP_TABLES: &[&[u8; 4]] = &[
    b"GSUB", b"GPOS", b"GDEF", b"cmap", b"CFF ", b"CFF2", b"glyf", b"loca", b"hmtx", b"MATH",
    b"kern", b"fvar", b"gvar", b"avar", b"HVAR", b"maxp", b"hhea", b"head", b"post", b"name",
    b"OS/2",
];

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn put32(d: &mut [u8], at: usize, v: u32) {
    if let Some(s) = d.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_be_bytes());
    }
}

/// Mutates an OpenType or TrueType font through its table directory:
/// corrupts a table's offset or length, swaps two tables, truncates one,
/// or mutates bytes inside one (most often a layout, outline, metrics or
/// math table), so that parsing gets past the directory. Falls back to
/// [`mutate`] if `data` has no table directory.
pub fn mutate_sfnt(rng: &mut Rng, data: &mut Vec<u8>, other: &[u8]) {
    let n = data
        .get(4..6)
        .map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])));
    let records: Vec<(usize, [u8; 4], usize, usize)> = (0..n)
        .filter_map(|i| {
            let r = 12 + 16 * i;
            let tag: [u8; 4] = data.get(r..r + 4)?.try_into().ok()?;
            let off = be32(data, r + 8)? as usize;
            let len = be32(data, r + 12)? as usize;
            Some((r, tag, off, len))
        })
        .collect();
    if records.is_empty() {
        mutate(rng, data, other);
        return;
    }
    // A table, often one of the interesting ones.
    let deep: Vec<_> = records
        .iter()
        .filter(|r| DEEP_TABLES.contains(&&r.1))
        .collect();
    let &(rec, _tag, off, len) = if !deep.is_empty() && !rng.one_in(4) {
        *rng.pick(&deep)
    } else {
        rng.pick(&records)
    };
    for _ in 0..1 + rng.below(2) {
        match rng.below(12) {
            0 => {
                // The offset: anywhere, past the end, or nearby.
                let v = match rng.below(4) {
                    0 => rng.below(data.len() + 1) as u32,
                    1 => *rng.pick(INTERESTING),
                    2 => (data.len() + rng.below(16)) as u32,
                    _ => (off as u32)
                        .wrapping_add(rng.below(64) as u32)
                        .wrapping_sub(32),
                };
                put32(data, rec + 8, v);
            }
            1 => {
                // The length.
                let v = match rng.below(4) {
                    0 => 0,
                    1 => *rng.pick(INTERESTING),
                    2 => rng.below(len + 1) as u32,
                    _ => (len as u32)
                        .wrapping_add(rng.below(64) as u32)
                        .wrapping_sub(32),
                };
                put32(data, rec + 12, v);
            }
            2 => {
                // Swap the offsets and lengths of two tables.
                let &(rec2, ..) = rng.pick(&records);
                for k in [8, 12] {
                    let (a, b) = (be32(data, rec + k), be32(data, rec2 + k));
                    if let (Some(a), Some(b)) = (a, b) {
                        put32(data, rec + k, b);
                        put32(data, rec2 + k, a);
                    }
                }
            }
            3 => {
                // Truncate the table: a shorter length, and maybe the file
                // ends inside it.
                let new = rng.below(len + 1);
                put32(data, rec + 12, new as u32);
                if rng.one_in(3) && off + new < data.len() {
                    data.truncate(off + new);
                }
            }
            4 => {
                // Another table's tag (two tables with the same tag).
                let &(_, tag2, ..) = rng.pick(&records);
                if let Some(s) = data.get_mut(rec..rec + 4) {
                    s.copy_from_slice(&tag2);
                }
            }
            5 => {
                // Splice the same table from another font.
                if let Some(o) = find_table(other, &_tag)
                    && let Some(src) = other.get(o.0..o.0 + o.1)
                {
                    let end = (off + src.len()).min(data.len());
                    if off < end {
                        data[off..end].copy_from_slice(&src[..end - off]);
                    }
                }
            }
            6 => {
                // The number of tables.
                let v = *rng.pick(&[0u16, 1, 0xFFFF, (n as u16).wrapping_add(1)]);
                if data.len() >= 6 {
                    data[4..6].copy_from_slice(&v.to_be_bytes());
                }
            }
            _ => {
                // Bytes inside the table.
                let end = off.saturating_add(len).min(data.len());
                if off < end {
                    mutate_in_place(rng, &mut data[off..end]);
                }
            }
        }
    }
}

/// The offset and length of table `tag` in font `data`.
fn find_table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = usize::from(u16::from_be_bytes(data.get(4..6)?.try_into().ok()?));
    (0..n).find_map(|i| {
        let r = 12 + 16 * i;
        (data.get(r..r + 4)? == tag)
            .then(|| Some((be32(data, r + 8)? as usize, be32(data, r + 12)? as usize)))?
    })
}
