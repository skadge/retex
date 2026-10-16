//! Bounds-checked access to sequences of `u32`, either native or stored as
//! little-endian bytes (as in a memory-mapped format file).
//!
//! Every read is checked, and an out-of-range read yields 0, so that a
//! corrupted buffer produces wrong answers rather than a panic.

/// Reads the little-endian `u32` at word index `i` of `bytes`, or 0.
#[inline]
pub(crate) fn le(bytes: &[u8], i: usize) -> u32 {
    match bytes
        .get(i.wrapping_mul(4)..)
        .and_then(<[u8]>::first_chunk::<4>)
    {
        Some(b) => u32::from_le_bytes(*b),
        None => 0,
    }
}

/// A sequence of `u32` values.
#[derive(Clone, Copy, Debug)]
pub(crate) enum U32s<'a> {
    /// Values in native memory.
    Native(&'a [u32]),
    /// Values stored as little-endian bytes (4 bytes per value).
    Le(&'a [u8]),
}

impl<'a> U32s<'a> {
    /// The number of values.
    pub(crate) fn len(&self) -> usize {
        match self {
            U32s::Native(s) => s.len(),
            U32s::Le(b) => b.len() / 4,
        }
    }

    /// The value at `i`, or 0 if out of range.
    #[inline]
    pub(crate) fn get(&self, i: usize) -> u32 {
        match self {
            U32s::Native(s) => s.get(i).copied().unwrap_or(0),
            U32s::Le(b) => le(b, i),
        }
    }

    /// The sub-sequence `start..start + len`, clamped to the available range.
    pub(crate) fn slice(&self, start: usize, len: usize) -> U32s<'a> {
        let n = self.len();
        let s = start.min(n);
        let e = start.saturating_add(len).min(n);
        match self {
            U32s::Native(v) => U32s::Native(&v[s..e]),
            U32s::Le(b) => U32s::Le(&b[s * 4..e * 4]),
        }
    }

    /// Iterates over the values.
    pub(crate) fn iter(self) -> impl Iterator<Item = u32> + 'a {
        (0..self.len()).map(move |i| self.get(i))
    }
}

/// A fast, non-cryptographic hasher for the exception table (keys are
/// short code-point strings; the multiply-rotate scheme is the one
/// popularized by Firefox and rustc).
#[derive(Default, Clone, Copy)]
pub(crate) struct FxHasher(u64);

impl FxHasher {
    #[inline]
    fn add(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl std::hash::Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes([
                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7],
            ]));
        }
        for &b in chunks.remainder() {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

/// A `HashMap` using [`FxHasher`].
pub(crate) type FxHashMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<FxHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_reads_and_clamps() {
        let b = [1, 0, 0, 0, 2, 0, 0, 0, 9];
        assert_eq!(le(&b, 0), 1);
        assert_eq!(le(&b, 1), 2);
        assert_eq!(le(&b, 2), 0);
        assert_eq!(le(&b, usize::MAX), 0);
        let s = U32s::Le(&b[..8]);
        assert_eq!(s.len(), 2);
        assert_eq!(s.slice(1, 5).iter().collect::<Vec<_>>(), vec![2]);
        assert_eq!(s.slice(7, 5).len(), 0);
    }
}
