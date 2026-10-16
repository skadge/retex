//! Serialization of a [`Language`] for the format file, and a zero-copy
//! [`LanguageView`] over serialized bytes.
//!
//! LuaTeX dumps only the *strings* of `\patterns` and `\hyphenation` and
//! re-reads them when the format is loaded. retex dumps the packed trie
//! itself, so loading costs nothing: a [`LanguageView`] hyphenates straight
//! from the (memory-mapped) bytes. The pattern list is stored too, so a
//! language can be extended after loading ([`LanguageView::to_language`]).
//!
//! Because LuaTeX re-reads the strings in one go, patterns added in several
//! calls behave after a format load as if they had been given in a single
//! call with their latest values, which is not always how they behaved
//! before the dump (see [`crate::trie`]). The automaton written by
//! [`Language::to_bytes`] is built that way, so the loaded language behaves
//! like LuaTeX's loaded format.
//!
//! ## Layout
//!
//! Little-endian `u32` words, then a UTF-8 blob with the exception texts.
//! Offsets are absolute, in words (bytes for the text blob).
//!
//! | word | content |
//! |---|---|
//! | 0 | magic `RXHY` |
//! | 1 | version |
//! | 2 | total length in bytes |
//! | 3–7 | settings: pre, post, pre-ex, post-ex hyphen chars, hyphenation min |
//! | 8–10 | hj codes: present flag, offset, count (sorted `(char, code)` pairs) |
//! | 11–13 | patterns: offset, count, words |
//! | 14–15 | trie: offset, words |
//! | 16–17 | exceptions: offset, count (7-word entries sorted by key) |
//! | 18–19 | text blob: byte offset, byte length |
//!
//! A pattern is `n`, `n` letters, then its `n + 1` values packed four per
//! word. An exception entry is key offset, key length, item-stream offset,
//! item-stream length, text byte offset, text byte length, definition rank.

use std::collections::HashMap;

use crate::Error;
use crate::exception::ExceptionRef;
use crate::hyphenate::{Outcome, hyphenate};
use crate::language::{ExceptionEntry, Language, PatternEntry, Settings};
use crate::trie::{PackedTrie, TrieRef, build_single};
use crate::words::{U32s, le};

const MAGIC: u32 = u32::from_le_bytes(*b"RXHY");
const VERSION: u32 = 1;
const HEADER_WORDS: usize = 20;
const EXC_WORDS: usize = 7;

impl Language {
    /// Serializes the language (see the [module docs](crate::serial)).
    pub fn to_bytes(&self) -> Vec<u8> {
        let rebuilt;
        let trie: &PackedTrie = if self.calls <= 1 {
            self.trie()
        } else {
            rebuilt = build_single(
                self.patterns
                    .iter()
                    .map(|p| (p.letters.as_slice(), p.values.as_slice())),
            );
            &rebuilt
        };

        let mut w: Vec<u32> = vec![0; HEADER_WORDS];
        w[0] = MAGIC;
        w[1] = VERSION;
        let s = &self.settings;
        w[3] = s.pre_hyphen_char as u32;
        w[4] = s.post_hyphen_char as u32;
        w[5] = s.pre_ex_hyphen_char as u32;
        w[6] = s.post_ex_hyphen_char as u32;
        w[7] = s.hyphenation_min as u32;

        let hj = self.hj_codes();
        w[8] = u32::from(self.has_hj_codes());
        w[9] = w.len() as u32;
        w[10] = hj.len() as u32;
        for (c, v) in hj {
            w.push(c);
            w.push(v);
        }

        let pat_off = w.len();
        for p in &self.patterns {
            w.push(p.letters.len() as u32);
            w.extend_from_slice(&p.letters);
            for chunk in p.values.chunks(4) {
                let mut b = [0u8; 4];
                b[..chunk.len()].copy_from_slice(chunk);
                w.push(u32::from_le_bytes(b));
            }
        }
        w[11] = pat_off as u32;
        w[12] = self.patterns.len() as u32;
        w[13] = (w.len() - pat_off) as u32;

        w[14] = w.len() as u32;
        w[15] = (trie.bytes.len() / 4) as u32;
        w.extend(
            trie.bytes
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        );

        // Exceptions: sorted by key; texts in definition order.
        let mut by_seq: Vec<(&Vec<u32>, &ExceptionEntry)> = self.exceptions.iter().collect();
        by_seq.sort_by_key(|(_, e)| e.seq);
        let rank: HashMap<&Vec<u32>, u32> = by_seq
            .iter()
            .enumerate()
            .map(|(i, (k, _))| (*k, i as u32))
            .collect();
        let mut sorted: Vec<(&Vec<u32>, &ExceptionEntry)> = by_seq.clone();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        let table_off = w.len();
        w[16] = table_off as u32;
        w[17] = sorted.len() as u32;
        w.resize(table_off + EXC_WORDS * sorted.len(), 0);
        let mut text = String::new();
        let mut text_spans = Vec::with_capacity(sorted.len());
        for (i, (key, e)) in sorted.iter().enumerate() {
            let key_off = w.len();
            w.extend_from_slice(key);
            let code_off = w.len();
            w.extend_from_slice(&e.code);
            let t_off = text.len();
            text.push_str(&e.text);
            text_spans.push((i, t_off, e.text.len()));
            let row = table_off + EXC_WORDS * i;
            w[row] = key_off as u32;
            w[row + 1] = key.len() as u32;
            w[row + 2] = code_off as u32;
            w[row + 3] = e.code.len() as u32;
            w[row + 6] = rank.get(key).copied().unwrap_or(0);
        }
        let text_off = w.len() * 4;
        for (i, t_off, t_len) in text_spans {
            let row = table_off + EXC_WORDS * i;
            w[row + 4] = (text_off + t_off) as u32;
            w[row + 5] = t_len as u32;
        }
        w[18] = text_off as u32;
        w[19] = text.len() as u32;
        w[2] = (text_off + text.len()) as u32;

        let mut bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    /// Deserializes a language written by [`to_bytes`](Self::to_bytes).
    pub fn from_bytes(bytes: &[u8]) -> Result<Language, Error> {
        Ok(LanguageView::new(bytes)?.to_language())
    }
}

/// A read-only language over serialized bytes (for instance a region of a
/// memory-mapped format file). Hyphenation reads the packed trie in place.
#[derive(Clone, Copy, Debug)]
pub struct LanguageView<'a> {
    bytes: &'a [u8],
    settings: Settings,
    has_hj: bool,
    hj_off: usize,
    hj_count: usize,
    pat_off: usize,
    pat_count: usize,
    pat_words: usize,
    trie: TrieRef<'a>,
    exc_off: usize,
    exc_count: usize,
    texts: &'a str,
    text_off: usize,
}

fn bad(msg: &'static str) -> Error {
    Error::Format(msg)
}

impl<'a> LanguageView<'a> {
    /// Checks the header and section bounds of `bytes` and returns a view.
    pub fn new(bytes: &'a [u8]) -> Result<LanguageView<'a>, Error> {
        let r = |i| le(bytes, i);
        if bytes.len() < HEADER_WORDS * 4 || r(0) != MAGIC {
            return Err(bad("not a retex hyphenation language"));
        }
        if r(1) != VERSION {
            return Err(bad("unsupported version"));
        }
        if r(2) as usize != bytes.len() {
            return Err(bad("length mismatch"));
        }
        let words = bytes.len() / 4;
        let within = |off: usize, len: usize| off.checked_add(len).is_some_and(|e| e <= words);
        let (hj_off, hj_count) = (r(9) as usize, r(10) as usize);
        let (pat_off, pat_count, pat_words) = (r(11) as usize, r(12) as usize, r(13) as usize);
        let (trie_off, trie_words) = (r(14) as usize, r(15) as usize);
        let (exc_off, exc_count) = (r(16) as usize, r(17) as usize);
        let (text_off, text_len) = (r(18) as usize, r(19) as usize);
        if !within(hj_off, hj_count.saturating_mul(2))
            || !within(pat_off, pat_words)
            || !within(trie_off, trie_words)
            || !within(exc_off, exc_count.saturating_mul(EXC_WORDS))
            || text_off.checked_add(text_len) != Some(bytes.len())
        {
            return Err(bad("section out of bounds"));
        }
        let trie_bytes = &bytes[trie_off * 4..(trie_off + trie_words) * 4];
        let trie = if trie_words == 0 {
            TrieRef::empty()
        } else {
            TrieRef::new(trie_bytes).ok_or(bad("corrupt trie"))?
        };
        let texts = std::str::from_utf8(&bytes[text_off..]).map_err(|_| bad("exception texts"))?;
        Ok(LanguageView {
            bytes,
            settings: Settings {
                pre_hyphen_char: r(3) as i32,
                post_hyphen_char: r(4) as i32,
                pre_ex_hyphen_char: r(5) as i32,
                post_ex_hyphen_char: r(6) as i32,
                hyphenation_min: r(7) as i32,
            },
            has_hj: r(8) != 0,
            hj_off,
            hj_count,
            pat_off,
            pat_count,
            pat_words,
            trie,
            exc_off,
            exc_count,
            texts,
            text_off,
        })
    }

    /// The language's settings.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Whether the language has its own hj codes.
    pub fn has_hj_codes(&self) -> bool {
        self.has_hj
    }

    /// The hj code of `c`, or 0.
    pub fn hj_code(&self, c: u32) -> u32 {
        let (mut lo, mut hi) = (0usize, self.hj_count);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let k = le(self.bytes, self.hj_off + 2 * mid);
            match k.cmp(&c) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return le(self.bytes, self.hj_off + 2 * mid + 1),
            }
        }
        0
    }

    /// The number of patterns.
    pub fn pattern_count(&self) -> usize {
        self.pat_count
    }

    /// The number of exceptions.
    pub fn exception_count(&self) -> usize {
        self.exc_count
    }

    fn words(&self, off: usize, len: usize) -> U32s<'a> {
        let s = off.saturating_mul(4).min(self.bytes.len());
        let e = off
            .saturating_add(len)
            .saturating_mul(4)
            .min(self.bytes.len());
        U32s::Le(&self.bytes[s..e.max(s)])
    }

    fn entry(&self, i: usize) -> ExceptionRef<'a> {
        let row = self.exc_off + EXC_WORDS * i;
        let r = |k| le(self.bytes, row + k) as usize;
        let t0 = r(4).saturating_sub(self.text_off);
        let text = self.texts.get(t0..t0.saturating_add(r(5))).unwrap_or("");
        ExceptionRef {
            key: self.words(r(0), r(1)),
            code: self.words(r(2), r(3)),
            text,
        }
    }

    /// The exception for an (hj-mapped) word, if any.
    pub fn exception(&self, word: &[u32]) -> Option<ExceptionRef<'a>> {
        let (mut lo, mut hi) = (0usize, self.exc_count);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let e = self.entry(mid);
            match e.key.iter().cmp(word.iter().copied()) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(e),
            }
        }
        None
    }

    /// See [`Language::hyphenate`].
    pub fn hyphenate(&self, word: &[u32], left_min: u32, right_min: u32) -> Vec<usize> {
        let mut out = Vec::new();
        self.hyphenate_into(word, left_min, right_min, &mut out);
        out
    }

    /// See [`Language::hyphenate_into`].
    pub fn hyphenate_into(
        &self,
        word: &[u32],
        left_min: u32,
        right_min: u32,
        out: &mut Vec<usize>,
    ) -> Outcome<'a> {
        hyphenate(
            self.trie,
            self.settings.hyphenation_min,
            |w| self.exception(w),
            word,
            None,
            left_min,
            right_min,
            out,
        )
    }

    /// See [`Language::hyphenate_with_lengths_into`].
    pub fn hyphenate_with_lengths_into(
        &self,
        word: &[u32],
        lengths: &[u8],
        left_min: u32,
        right_min: u32,
        out: &mut Vec<usize>,
    ) -> Outcome<'a> {
        hyphenate(
            self.trie,
            self.settings.hyphenation_min,
            |w| self.exception(w),
            word,
            Some(lengths),
            left_min,
            right_min,
            out,
        )
    }

    /// Decodes the whole language into an owned, modifiable [`Language`].
    pub fn to_language(&self) -> Language {
        let mut l = Language::new();
        l.settings = self.settings;
        if self.has_hj {
            l.hj_codes = Some(
                (0..self.hj_count)
                    .map(|i| {
                        (
                            le(self.bytes, self.hj_off + 2 * i),
                            le(self.bytes, self.hj_off + 2 * i + 1),
                        )
                    })
                    .collect(),
            );
        }
        let pats = self.words(self.pat_off, self.pat_words);
        let mut k = 0usize;
        for _ in 0..self.pat_count {
            if k >= pats.len() {
                break;
            }
            let n = pats.get(k) as usize;
            k += 1;
            if n > pats.len() - k {
                break;
            }
            let letters: Vec<u32> = pats.slice(k, n).iter().collect();
            k += n;
            let nw = (n + 1).div_ceil(4);
            let mut values: Vec<u8> = pats
                .slice(k, nw)
                .iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            values.resize(n + 1, 0);
            k += nw;
            if l.pattern_index.contains_key(&letters) {
                continue;
            }
            l.pattern_index.insert(letters.clone(), l.patterns.len());
            l.patterns.push(PatternEntry { letters, values });
        }
        let mut ranked: Vec<(u32, Vec<u32>, ExceptionEntry)> = (0..self.exc_count)
            .map(|i| {
                let e = self.entry(i);
                let rank = le(self.bytes, self.exc_off + EXC_WORDS * i + 6);
                (
                    rank,
                    e.key.iter().collect(),
                    ExceptionEntry {
                        code: e.code.iter().collect(),
                        text: e.text.to_owned(),
                        seq: 0,
                    },
                )
            })
            .collect();
        ranked.sort_by_key(|r| r.0);
        for (seq, (_, key, mut e)) in ranked.into_iter().enumerate() {
            e.seq = seq as u64;
            l.exceptions.insert(key, e);
        }
        l.next_seq = l.exceptions.len() as u64;
        // What LuaTeX has after loading a format: all patterns in one call.
        if !l.patterns.is_empty() {
            l.automaton.add_call(
                l.patterns
                    .iter()
                    .map(|p| (p.letters.as_slice(), p.values.as_slice())),
            );
            l.calls = 1;
        }
        let trie = self.bytes.get(self.trie_range()).unwrap_or(&[]);
        if !trie.is_empty() {
            let _ = l.trie.set(PackedTrie {
                bytes: trie.to_vec(),
            });
        }
        l
    }

    fn trie_range(&self) -> std::ops::Range<usize> {
        let off = le(self.bytes, 14) as usize * 4;
        let len = le(self.bytes, 15) as usize * 4;
        off..off.saturating_add(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u32> {
        s.chars().map(|c| c as u32).collect()
    }

    fn sample() -> Language {
        let mut l = Language::new();
        l.add_patterns(".ach4 a1b 1ba ä1ß 2b");
        l.add_patterns("a3b"); // ignored for hyphenation until reloaded
        l.add_exceptions("ta-ble ba{k-}{}{c}ken über-all").unwrap();
        l.set_hj_code('A' as u32, 'a' as u32);
        l.settings.hyphenation_min = 3;
        l
    }

    #[test]
    fn round_trip() {
        let l = sample();
        let bytes = l.to_bytes();
        let v = LanguageView::new(&bytes).unwrap();
        assert_eq!(v.settings(), l.settings);
        assert_eq!(v.hj_code('A' as u32), 'a' as u32);
        assert_eq!(v.hj_code('B' as u32), 0);
        assert_eq!(v.pattern_count(), 5);
        assert_eq!(v.exception_count(), 3);
        for word in ["table", "backen", "überall", "abab", "aäßa", "x"] {
            assert_eq!(
                v.hyphenate(&w(word), 1, 1),
                l.to_bytes_reloaded().hyphenate(&w(word), 1, 1),
                "{word}"
            );
            let e1 = v.exception(&w(word)).map(|e| e.text());
            let e2 = l.exception(&w(word)).map(|e| e.text());
            assert_eq!(e1, e2);
        }
        let back = v.to_language();
        assert_eq!(back.patterns_text(), l.patterns_text());
        assert_eq!(back.exceptions_text(), l.exceptions_text());
        assert_eq!(back.to_bytes(), bytes);
    }

    #[test]
    fn reload_uses_latest_duplicates() {
        let mut l = Language::new();
        l.add_patterns("2b");
        l.add_patterns("a1bc");
        l.add_patterns("a3bc");
        assert_eq!(l.hyphenate(&w("abc"), 1, 1), Vec::<usize>::new());
        let r = Language::from_bytes(&l.to_bytes()).unwrap();
        assert_eq!(r.hyphenate(&w("abc"), 1, 1), vec![1]);
    }

    #[test]
    fn corrupt_input_does_not_panic() {
        let bytes = sample().to_bytes();
        for cut in 0..bytes.len() {
            let _ = LanguageView::new(&bytes[..cut]);
        }
        // Flip every byte in turn; validation may accept the result, but
        // nothing may panic.
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 0x5a;
            if let Ok(v) = LanguageView::new(&b) {
                let _ = v.hyphenate(&w("table"), 1, 1);
                let _ = v.hyphenate(&w("backen"), 1, 1);
                let _ = v.to_language();
            }
        }
    }

    impl Language {
        fn to_bytes_reloaded(&self) -> Language {
            Language::from_bytes(&self.to_bytes()).unwrap()
        }
    }
}
