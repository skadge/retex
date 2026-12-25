//! Bounds-checked big-endian reading of binary font data.
//!
//! Every accessor returns [`Error::Truncated`] instead of panicking when the
//! data is too short, so malformed fonts produce errors.

use crate::Error;

thread_local! {
    /// The work left for parsing the current table, if limited (see
    /// [`with_budget`]).
    static BUDGET: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with a work budget of `units`. Tables whose offsets point to
/// shared subtables (as font compilers make them) can make the parser
/// visit the same data many times: a malformed table can do that billions
/// of times. Each counted loop of the parser [`charge`]s its count, and
/// the parse fails when the budget is exhausted.
pub(crate) fn with_budget<R>(units: usize, f: impl FnOnce() -> R) -> R {
    let prev = BUDGET.with(|b| b.replace(Some(units)));
    let r = f();
    BUDGET.with(|b| b.set(prev));
    r
}

/// Charges a loop over `n` items (and the visit itself) to the budget.
pub(crate) fn charge(n: impl TryInto<usize>) -> Result<(), Error> {
    let n = n.try_into().unwrap_or(usize::MAX);
    BUDGET.with(|b| match b.get() {
        None => Ok(()),
        Some(left) => match left.checked_sub(n.saturating_add(1)) {
            Some(rest) => {
                b.set(Some(rest));
                Ok(())
            }
            None => Err(Error::Malformed("table too complex (shared subtables)")),
        },
    })
}

/// A cursor over a byte slice that reads big-endian integers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Creates a reader positioned at the start of `data`.
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    /// Creates a reader positioned at `offset` within `data`.
    pub(crate) fn at(data: &'a [u8], offset: usize) -> Result<Self, Error> {
        if offset > data.len() {
            return Err(Error::Truncated);
        }
        Ok(Reader { data, pos: offset })
    }

    /// The current position.
    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    /// Moves to an absolute position.
    pub(crate) fn seek(&mut self, pos: usize) -> Result<(), Error> {
        if pos > self.data.len() {
            return Err(Error::Truncated);
        }
        self.pos = pos;
        Ok(())
    }

    /// Skips `n` bytes.
    pub(crate) fn skip(&mut self, n: usize) -> Result<(), Error> {
        self.seek(self.pos.checked_add(n).ok_or_else(truncated)?)
    }

    /// Reads `n` bytes.
    pub(crate) fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).ok_or_else(truncated)?;
        let s = self.data.get(self.pos..end).ok_or_else(truncated)?;
        self.pos = end;
        Ok(s)
    }

    /// Reads one byte.
    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        let b = *self.data.get(self.pos).ok_or_else(truncated)?;
        self.pos += 1;
        Ok(b)
    }

    /// Reads a big-endian `u16`.
    pub(crate) fn u16(&mut self) -> Result<u16, Error> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// Reads a big-endian `i16`.
    pub(crate) fn i16(&mut self) -> Result<i16, Error> {
        Ok(self.u16()? as i16)
    }

    /// Reads a big-endian 24-bit unsigned integer.
    pub(crate) fn u24(&mut self) -> Result<u32, Error> {
        let b = self.bytes(3)?;
        Ok(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    /// Reads a big-endian `u32`.
    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads a big-endian `i32`.
    pub(crate) fn i32(&mut self) -> Result<i32, Error> {
        Ok(self.u32()? as i32)
    }

    /// Reads an unsigned integer of `size` bytes (1–4), as used by CFF
    /// offsets.
    pub(crate) fn offset(&mut self, size: u8) -> Result<u32, Error> {
        match size {
            1 => Ok(u32::from(self.u8()?)),
            2 => Ok(u32::from(self.u16()?)),
            3 => self.u24(),
            4 => self.u32(),
            _ => Err(Error::Malformed("invalid offset size")),
        }
    }
}

/// The error of a read past the end. Made only when needed: an [`Error`]
/// made for every read and dropped again takes longer than the read.
#[cold]
pub(crate) fn truncated() -> Error {
    Error::Truncated
}

/// Returns `data[offset..]`, or an error when `offset` is out of range.
pub(crate) fn slice_from(data: &[u8], offset: usize) -> Result<&[u8], Error> {
    data.get(offset..).ok_or_else(truncated)
}
