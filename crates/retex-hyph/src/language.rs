//! The [`Language`] type: patterns, exceptions, hj codes and per-language
//! settings.

use std::cell::OnceCell;
use std::collections::HashMap;

use crate::Error;
use crate::exception::{ExceptionRef, map_key_char, parse_entries};
use crate::hyphenate::{Outcome, hyphenate};
use crate::pattern::{Pattern, is_separator, parse_pattern, render_pattern};
use crate::trie::{Automaton, PackedTrie};
use crate::words::{FxHashMap, U32s};

/// The per-language parameters LuaTeX stores with a language (set from TeX
/// with `\prehyphenchar` etc., which act on the current `\language`, and
/// from Lua with `lang.prehyphenchar(l, n)` etc.).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `\prehyphenchar`: the character at the end of the line at an
    /// implicit hyphenation point. Initially `-` (45); 0 means none.
    pub pre_hyphen_char: i32,
    /// `\posthyphenchar`: the character at the start of the next line.
    /// Initially 0 (none).
    pub post_hyphen_char: i32,
    /// `\preexhyphenchar`: like `pre_hyphen_char`, for explicit hyphens.
    /// Initially 0.
    pub pre_ex_hyphen_char: i32,
    /// `\postexhyphenchar`: like `post_hyphen_char`, for explicit hyphens.
    /// Initially 0.
    pub post_ex_hyphen_char: i32,
    /// `\hyphenationmin`: words shorter than this are not hyphenated.
    /// LuaTeX reports -1 for a language where it was never set.
    pub hyphenation_min: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            pre_hyphen_char: '-' as i32,
            post_hyphen_char: 0,
            pre_ex_hyphen_char: 0,
            post_ex_hyphen_char: 0,
            hyphenation_min: -1,
        }
    }
}

/// An entry of the pattern table: the latest definition of a letter
/// string (what `lang.patterns(l)` shows and what a format dump keeps).
#[derive(Clone, Debug)]
pub(crate) struct PatternEntry {
    pub(crate) letters: Vec<u32>,
    pub(crate) values: Vec<u8>,
}

/// A stored exception.
#[derive(Clone, Debug)]
pub(crate) struct ExceptionEntry {
    pub(crate) code: Vec<u32>,
    pub(crate) text: String,
    pub(crate) seq: u64,
}

/// A hyphenation language: patterns, exceptions, hj codes and settings,
/// with LuaTeX semantics.
///
/// ## Patterns
///
/// [`add_patterns`](Self::add_patterns) can be called any number of times,
/// at any time (LuaTeX never freezes patterns). Patterns given in one call
/// behave exactly as in Liang's algorithm (a later duplicate in the same
/// call wins). Patterns given in later calls interact with earlier ones the
/// way LuaTeX's incremental automaton does, which is *not* always as if
/// all patterns had been given at once; for instance a pattern redefined in
/// a later call keeps its old values, although `lang.patterns(l)` reports
/// the new ones. The exact rules are in the [`trie`](crate::trie) module
/// docs. After a format dump and load LuaTeX re-reads all patterns in one
/// call; [`to_bytes`](Self::to_bytes) reproduces that.
///
/// ## Words
///
/// [`hyphenate`](Self::hyphenate) takes the word as hj-mapped code points:
/// the caller has already replaced every character by its hj code (or, for
/// a language without hj codes, by its `\lccode`, as LuaTeX does). See
/// [`hj_code`](Self::hj_code).
#[derive(Clone, Default)]
pub struct Language {
    pub(crate) patterns: Vec<PatternEntry>,
    pub(crate) pattern_index: HashMap<Vec<u32>, usize>,
    pub(crate) exceptions: FxHashMap<Vec<u32>, ExceptionEntry>,
    pub(crate) next_seq: u64,
    pub(crate) hj_codes: Option<HashMap<u32, u32>>,
    /// The language's settings.
    pub settings: Settings,
    pub(crate) automaton: Automaton,
    /// The number of non-empty pattern calls since the last clear.
    pub(crate) calls: u32,
    pub(crate) trie: OnceCell<PackedTrie>,
}

impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Language")
            .field("patterns", &self.patterns.len())
            .field("exceptions", &self.exceptions.len())
            .field("hj_codes", &self.hj_codes.as_ref().map(|m| m.len()))
            .field("settings", &self.settings)
            .finish()
    }
}

impl Language {
    /// A language without patterns, exceptions or hj codes.
    pub fn new() -> Language {
        Language::default()
    }

    // ----- patterns -----

    /// Adds patterns, like `\patterns{...}` or `lang.patterns(l, text)`.
    ///
    /// `text` is the string LuaTeX gets after expansion: patterns separated
    /// by white space. Letters are taken literally (no case or hj mapping).
    pub fn add_patterns(&mut self, text: &str) {
        let mut batch: Vec<Pattern> = Vec::new();
        let mut in_batch: HashMap<Vec<u32>, usize> = HashMap::new();
        for token in text.split(is_separator).filter(|t| !t.is_empty()) {
            let p = parse_pattern(token);
            match in_batch.get(&p.letters) {
                Some(&i) => batch[i] = p,
                None => {
                    in_batch.insert(p.letters.clone(), batch.len());
                    batch.push(p);
                }
            }
        }
        if batch.is_empty() {
            return;
        }
        for p in &batch {
            match self.pattern_index.get(&p.letters) {
                Some(&i) => self.patterns[i].values = p.values.clone(),
                None => {
                    self.pattern_index
                        .insert(p.letters.clone(), self.patterns.len());
                    self.patterns.push(PatternEntry {
                        letters: p.letters.clone(),
                        values: p.values.clone(),
                    });
                }
            }
        }
        self.automaton.add_call(
            self.patterns
                .iter()
                .map(|p| (p.letters.as_slice(), p.values.as_slice())),
        );
        self.calls += 1;
        self.trie = OnceCell::new();
    }

    /// Removes all patterns (`lang.clear_patterns`).
    pub fn clear_patterns(&mut self) {
        self.patterns.clear();
        self.pattern_index.clear();
        self.automaton = Automaton::default();
        self.calls = 0;
        self.trie = OnceCell::new();
    }

    /// The number of non-empty pattern calls since the language was created
    /// or its patterns were cleared (a language read from bytes counts as
    /// one call). With more than one, hyphenation may differ from a fresh
    /// load of the same patterns (see [`crate::trie`]).
    pub fn pattern_calls(&self) -> u32 {
        self.calls
    }

    /// The number of distinct patterns.
    pub fn pattern_count(&self) -> usize {
        self.patterns.len()
    }

    /// The patterns as `lang.patterns(l)` returns them: each pattern
    /// followed by a space. (LuaTeX lists them in hash order; retex uses
    /// definition order.)
    pub fn patterns_text(&self) -> String {
        let mut s = String::new();
        for p in &self.patterns {
            render_pattern(&p.letters, &p.values, &mut s);
            s.push(' ');
        }
        s
    }

    pub(crate) fn trie(&self) -> &PackedTrie {
        self.trie.get_or_init(|| self.automaton.pack())
    }

    // ----- exceptions -----

    /// Adds exceptions, like `lang.hyphenation(l, text)`, keying them with
    /// this language's hj codes (or unmapped, if it has none).
    ///
    /// Valid entries are added even when others are malformed; the
    /// malformed ones are reported in the error (LuaTeX reports each with
    /// `! exception syntax error.` and goes on).
    pub fn add_exceptions(&mut self, text: &str) -> Result<(), Error> {
        let codes = self.hj_codes.take();
        let r = self.add_exceptions_with(text, &|c| {
            codes.as_ref().and_then(|m| m.get(&c).copied()).unwrap_or(0)
        });
        self.hj_codes = codes;
        r
    }

    /// Adds exceptions, mapping key characters with `hj` (which returns 0
    /// for "no code"). The engine uses this for `\hyphenation` in a language
    /// without hj codes, passing the `\lccode` table.
    pub fn add_exceptions_with(
        &mut self,
        text: &str,
        hj: &dyn Fn(u32) -> u32,
    ) -> Result<(), Error> {
        let mut bad = Vec::new();
        for entry in parse_entries(text) {
            match entry {
                Ok(p) => {
                    let key: Vec<u32> = p.key.iter().map(|&c| map_key_char(c, hj(c))).collect();
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    self.exceptions.insert(
                        key,
                        ExceptionEntry {
                            code: p.code,
                            text: p.text,
                            seq,
                        },
                    );
                }
                Err(s) => bad.push(s.to_owned()),
            }
        }
        if bad.is_empty() {
            Ok(())
        } else {
            Err(Error::ExceptionSyntax(bad))
        }
    }

    /// Removes all exceptions (`lang.clear_hyphenation`).
    pub fn clear_exceptions(&mut self) {
        self.exceptions.clear();
    }

    /// The number of exceptions.
    pub fn exception_count(&self) -> usize {
        self.exceptions.len()
    }

    /// The exceptions as `lang.hyphenation(l)` returns them: each entry
    /// preceded by a space, in definition order.
    pub fn exceptions_text(&self) -> String {
        let mut v: Vec<&ExceptionEntry> = self.exceptions.values().collect();
        v.sort_by_key(|e| e.seq);
        let mut s = String::new();
        for e in v {
            s.push(' ');
            s.push_str(&e.text);
        }
        s
    }

    /// The exception for an (hj-mapped) word, if any.
    pub fn exception(&self, word: &[u32]) -> Option<ExceptionRef<'_>> {
        if self.exceptions.is_empty() {
            return None;
        }
        self.exceptions
            .get_key_value(word)
            .map(|(k, e)| ExceptionRef {
                key: U32s::Native(k),
                code: U32s::Native(&e.code),
                text: &e.text,
            })
    }

    // ----- hj codes -----

    /// The hj code of `c`, or 0 if it has none. A language starts without hj
    /// codes; LuaTeX then uses the `\lccode`s (see
    /// [`has_hj_codes`](Self::has_hj_codes)).
    pub fn hj_code(&self, c: u32) -> u32 {
        self.hj_codes
            .as_ref()
            .and_then(|m| m.get(&c).copied())
            .unwrap_or(0)
    }

    /// Whether the language has its own set of hj codes. It gets one when an
    /// hj code is set (`\hjcode`, `lang.sethjcode`), or when patterns are
    /// loaded with `\savinghyphcodes` > 0 (the engine then calls
    /// [`init_hj_codes`](Self::init_hj_codes) with the `\lccode`s).
    pub fn has_hj_codes(&self) -> bool {
        self.hj_codes.is_some()
    }

    /// Sets the hj code of `c` (0 removes it). The first call gives the
    /// language its own (otherwise empty) set, so the `\lccode`s stop being
    /// used for it.
    pub fn set_hj_code(&mut self, c: u32, code: u32) {
        let m = self.hj_codes.get_or_insert_with(HashMap::new);
        if code == 0 {
            m.remove(&c);
        } else {
            m.insert(c, code);
        }
    }

    /// Initializes the hj codes from `(character, code)` pairs if the
    /// language has none yet (what `\savinghyphcodes` does with the
    /// `\lccode`s). Does nothing if it already has a set.
    pub fn init_hj_codes(&mut self, codes: impl IntoIterator<Item = (u32, u32)>) {
        if self.hj_codes.is_none() {
            self.hj_codes = Some(codes.into_iter().filter(|&(_, v)| v != 0).collect());
        }
    }

    /// All hj codes, sorted by character.
    pub fn hj_codes(&self) -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = self
            .hj_codes
            .as_ref()
            .map(|m| m.iter().map(|(&a, &b)| (a, b)).collect())
            .unwrap_or_default();
        v.sort_unstable();
        v
    }

    // ----- hyphenation -----

    /// The hyphenation points of `word` (hj-mapped code points): each `p`
    /// in the result allows a break between `word[p - 1]` and `word[p]`.
    ///
    /// For an exception with explicit discretionaries, the positions are
    /// where they go; use [`hyphenate_into`](Self::hyphenate_into) to get
    /// the discretionaries too.
    pub fn hyphenate(&self, word: &[u32], left_min: u32, right_min: u32) -> Vec<usize> {
        let mut out = Vec::new();
        self.hyphenate_into(word, left_min, right_min, &mut out);
        out
    }

    /// Like [`hyphenate`](Self::hyphenate), appending to `out` and telling
    /// where the result comes from.
    pub fn hyphenate_into(
        &self,
        word: &[u32],
        left_min: u32,
        right_min: u32,
        out: &mut Vec<usize>,
    ) -> Outcome<'_> {
        hyphenate(
            self.trie().view(),
            self.settings.hyphenation_min,
            |w| self.exception(w),
            word,
            None,
            left_min,
            right_min,
            out,
        )
    }

    /// Like [`hyphenate_into`](Self::hyphenate_into) for words containing
    /// characters whose hj code is a length (1–31) or 32 (zero length).
    /// `lengths[i]` is 0 for an ordinary character and the hj code (1–32)
    /// otherwise; the character itself must then be in `word[i]`.
    pub fn hyphenate_with_lengths_into(
        &self,
        word: &[u32],
        lengths: &[u8],
        left_min: u32,
        right_min: u32,
        out: &mut Vec<usize>,
    ) -> Outcome<'_> {
        hyphenate(
            self.trie().view(),
            self.settings.hyphenation_min,
            |w| self.exception(w),
            word,
            Some(lengths),
            left_min,
            right_min,
            out,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u32> {
        s.chars().map(|c| c as u32).collect()
    }

    fn show(l: &Language, word: &str, lm: u32, rm: u32) -> String {
        let chars: Vec<char> = word.chars().collect();
        let pos = l.hyphenate(&w(word), lm, rm);
        let mut s = String::new();
        for (i, c) in chars.iter().enumerate() {
            if pos.contains(&i) {
                s.push('-');
            }
            s.push(*c);
        }
        s
    }

    #[test]
    fn basic_and_minima() {
        let mut l = Language::new();
        l.add_patterns("1a 1b 1c 1d 1e 1f 1g");
        assert_eq!(show(&l, "abcdefg", 1, 1), "a-b-c-d-e-f-g");
        assert_eq!(show(&l, "abcdefg", 2, 3), "ab-c-d-efg");
        assert_eq!(show(&l, "abcdefg", 0, 1), "abcdefg");
        assert_eq!(show(&l, "abcdefg", 1, 0), "abcdefg");
        assert_eq!(show(&l, "abcdefg", 4, 4), "abcdefg");
        assert_eq!(show(&l, "abcdefg", 4, 3), "abcd-efg");
        l.settings.hyphenation_min = 5;
        assert_eq!(show(&l, "abcd", 1, 1), "abcd");
        assert_eq!(show(&l, "abcde", 1, 1), "a-b-c-d-e");
    }

    #[test]
    fn duplicates_follow_luatex() {
        // Separate calls: the first definition stays effective.
        let mut l = Language::new();
        l.add_patterns("2b");
        l.add_patterns("a1bc");
        l.add_patterns("a3bc");
        assert_eq!(show(&l, "abc", 1, 1), "abc");
        assert_eq!(l.patterns_text(), "2b a3bc ");
        // Same call: the last one wins.
        let mut l = Language::new();
        l.add_patterns("2b a1bc a3bc");
        assert_eq!(show(&l, "abc", 1, 1), "a-bc");
    }

    #[test]
    fn exceptions_ignore_minima() {
        let mut l = Language::new();
        l.add_patterns("1a 1b 1c 1d 1e 1f 1g");
        l.add_exceptions("a-b-c-d-e-f-g abcd").unwrap();
        assert_eq!(show(&l, "abcdefg", 2, 3), "a-b-c-d-e-f-g");
        assert_eq!(show(&l, "abcdefg", 0, 3), "abcdefg");
        assert_eq!(show(&l, "abcd", 1, 1), "abcd");
        assert_eq!(l.exceptions_text(), " a-b-c-d-e-f-g abcd");
    }

    #[test]
    fn exception_keys_use_hj_codes_at_definition() {
        let mut l = Language::new();
        l.set_hj_code('Q' as u32, 'q' as u32);
        l.add_exceptions("Qq-qq").unwrap();
        l.set_hj_code('Q' as u32, 'Q' as u32);
        assert_eq!(show(&l, "qqqq", 1, 1), "qq-qq");
        assert_eq!(show(&l, "QqQq", 1, 1), "QqQq");
    }

    #[test]
    fn bad_exceptions_are_skipped() {
        let mut l = Language::new();
        let e = l
            .add_exceptions("good-word bad{x}-word bo-gus")
            .unwrap_err();
        assert!(matches!(e, Error::ExceptionSyntax(ref v) if v == &["bad{x}-word".to_owned()]));
        assert_eq!(l.exception_count(), 2);
    }

    #[test]
    fn lengths() {
        // Values observed with lang.hyphenate (hj code of a = 2, h = 3).
        let mut l = Language::new();
        l.add_patterns("1a 1b 1c 1d 1e 1f 1g 1h");
        let run = |word: &str, lm: u32, rm: u32| {
            let lens: Vec<u8> = word
                .chars()
                .map(|c| match c {
                    'a' => 2,
                    'h' => 3,
                    _ => 0,
                })
                .collect();
            let mut out = Vec::new();
            l.hyphenate_with_lengths_into(&w(word), &lens, lm, rm, &mut out);
            out
        };
        assert_eq!(run("gabcdef", 2, 1), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(run("gabcdef", 3, 1), vec![2, 3, 4, 5, 6]);
        assert_eq!(run("aabcdef", 3, 1), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(run("aabcdef", 4, 1), vec![2, 3, 4, 5, 6]);
        assert_eq!(run("bcadefg", 3, 1), vec![2, 3, 4, 5, 6]);
        assert_eq!(run("bcadefg", 4, 1), vec![3, 4, 5, 6]);
        assert_eq!(run("hbcdefg", 4, 1), vec![2, 3, 4, 5, 6]);
        assert_eq!(run("bcdefga", 1, 5), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(run("bcdefg", 1, 3), vec![1, 2, 3]);
    }
}
