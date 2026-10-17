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
