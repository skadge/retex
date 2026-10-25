//! The collation tables, decoded from the files of `data/` (written by
//! `cargo xtask bib collation-data`, see `data/README.md`).
//!
//! * `collation-ducet.bin`: `RXUC\x01`, then a table of (secondary,
//!   tertiary, variable) triples (varint secondary, byte tertiary, byte
//!   variable), most frequent first; runs of single code points (varint
//!   gap from the end of the previous run, varint `(len - 1) << 6 | step
//!   << 5 | elements`, then each element as a big-endian primary and a
//!   varint index in the triples; in a run of length > 1 with one element
//!   each code point adds `step` to the primary); contractions (count,
//!   then length byte, varint code points, element count byte,
//!   elements). Characters with a canonical decomposition are left out:
//!   the collator decomposes its input.
//! * `collation-nfd.bin`: `RXNF\x01`, runs of combining classes (varint
//!   gap, varint length, class byte), then full canonical decompositions
//!   (varint gap, length byte, varint code points). Hangul syllables are
//!   decomposed arithmetically.
//! * `collation-tailor.txt`: per locale `@name [upper]`, then lines `code
//!   points > elements` (elements as `*PPPP.SSSS.TTTT`).

use std::collections::HashMap;

/// A collation element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ce {
    pub p: u16,
    pub s: u16,
    pub t: u16,
    pub variable: bool,
}

static DUCET_BIN: &[u8] = include_bytes!("../../data/collation-ducet.bin");
static NFD_BIN: &[u8] = include_bytes!("../../data/collation-nfd.bin");
static TAILOR_TXT: &str = include_str!("../../data/collation-tailor.txt");

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let b = self.data[self.pos];
        self.pos += 1;
        b
    }

    fn varint(&mut self) -> u32 {
        let mut v = 0u32;
        let mut shift = 0;
        loop {
            let b = self.byte();
            v |= u32::from(b & 0x7f) << shift;
            if b < 0x80 {
                return v;
            }
            shift += 7;
        }
    }

    fn u16(&mut self) -> u16 {
        let hi = self.byte();
        let lo = self.byte();
        u16::from_be_bytes([hi, lo])
    }
}

/// The DUCET, without decomposable characters.
pub(crate) struct Ducet {
    pub singles: HashMap<u32, Vec<Ce>>,
    pub contractions: HashMap<Vec<u32>, Vec<Ce>>,
    /// The longest contraction.
    pub max_len: usize,
}

pub(crate) fn ducet() -> Ducet {
    let mut r = Reader {
        data: DUCET_BIN,
        pos: 5,
    };
    assert_eq!(&DUCET_BIN[..5], b"RXUC\x01", "bad collation table");
    let n = r.varint() as usize;
    let mut triples = Vec::with_capacity(n);
    for _ in 0..n {
        let s = r.varint() as u16;
        let t = u16::from(r.byte());
        let variable = r.byte() != 0;
        triples.push((s, t, variable));
    }
    let read_ces = |r: &mut Reader, n: usize| -> Vec<Ce> {
        (0..n)
            .map(|_| {
                let p = r.u16();
                let (s, t, variable) = triples[r.varint() as usize];
                Ce { p, s, t, variable }
            })
            .collect()
    };
    let mut singles = HashMap::new();
    let runs = r.varint();
    let mut next = 0u32;
    for _ in 0..runs {
        let start = next + r.varint();
        let head = r.varint();
        let len = (head >> 6) + 1;
        let step = (head >> 5) & 1;
        let n = (head & 31) as usize;
        let ces = read_ces(&mut r, n);
        for k in 0..len {
            let mut c = ces.clone();
            if len > 1 {
                c[0].p = c[0].p.wrapping_add((step * k) as u16);
            }
            singles.insert(start + k, c);
        }
        next = start + len;
    }
    let mut contractions = HashMap::new();
    let mut max_len = 1;
    let n = r.varint();
    for _ in 0..n {
        let len = r.byte() as usize;
        let cps: Vec<u32> = (0..len).map(|_| r.varint()).collect();
        let m = r.byte() as usize;
        let ces = read_ces(&mut r, m);
        max_len = max_len.max(len);
        contractions.insert(cps, ces);
    }
    Ducet {
        singles,
        contractions,
        max_len,
    }
}

/// Canonical decompositions and combining classes.
pub(crate) struct Nfd {
    pub ccc: HashMap<u32, u8>,
    pub decomp: HashMap<u32, Vec<u32>>,
}

pub(crate) fn nfd() -> Nfd {
    assert_eq!(&NFD_BIN[..5], b"RXNF\x01", "bad normalization table");
    let mut r = Reader {
        data: NFD_BIN,
        pos: 5,
    };
    let mut ccc = HashMap::new();
    let runs = r.varint();
    let mut next = 0;
    for _ in 0..runs {
        let start = next + r.varint();
        let len = r.varint();
        let class = r.byte();
        for k in 0..len {
            ccc.insert(start + k, class);
        }
        next = start + len;
    }
    let mut decomp = HashMap::new();
    let n = r.varint();
    let mut next = 0;
    for _ in 0..n {
        let cp = next + r.varint();
        let len = r.byte() as usize;
        let d: Vec<u32> = (0..len).map(|_| r.varint()).collect();
        decomp.insert(cp, d);
        next = cp + 1;
    }
    Nfd { ccc, decomp }
}

/// A locale's tailoring. (Whether upper case sorts first by default, in
/// the file, does not matter: biber always says.)
pub(crate) struct Tailoring {
    pub entries: HashMap<Vec<u32>, Vec<Ce>>,
}

/// The tailorings, by locale name (`da`, `sv`...).
pub(crate) fn tailorings() -> HashMap<String, Tailoring> {
    let mut out: HashMap<String, Tailoring> = HashMap::new();
    let mut cur: Option<String> = None;
    for line in TAILOR_TXT.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(head) = line.strip_prefix('@') {
            let name = head.split_whitespace().next().unwrap_or("").to_owned();
            out.insert(
                name.clone(),
                Tailoring {
                    entries: HashMap::new(),
                },
            );
            cur = Some(name);
            continue;
        }
        let (Some(name), Some((k, v))) = (&cur, line.split_once(" > ")) else {
            continue;
        };
        let cps: Vec<u32> = k
            .split_whitespace()
            .filter_map(|h| u32::from_str_radix(h, 16).ok())
            .collect();
        let ces: Vec<Ce> = v.split_whitespace().filter_map(parse_ce).collect();
        if let Some(t) = out.get_mut(name) {
            t.entries.insert(cps, ces);
        }
    }
    out
}

fn parse_ce(s: &str) -> Option<Ce> {
    let (variable, s) = match s.strip_prefix('*') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let mut w = s.split('.').map(|x| u16::from_str_radix(x, 16).ok());
    Some(Ce {
        p: w.next()??,
        s: w.next()??,
        t: w.next()??,
        variable,
    })
}
