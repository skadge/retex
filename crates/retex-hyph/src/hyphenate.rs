//! The hyphenation of one word, shared by [`Language`](crate::Language)
//! and [`LanguageView`](crate::LanguageView).
//!
//! The steps, in the order LuaTeX applies them (established by black-box
//! tests with `lang.hyphenate`):
//!
//! 1. If `\lefthyphenmin` or `\righthyphenmin` is 0, the word is not
//!    hyphenated at all. (TeX82 would treat 0 as 1, §1091 `norm_min`.)
//! 2. If the word has fewer than `left_min + right_min` characters (summing
//!    lengths, see below), it is not hyphenated, not even by an exception.
//! 3. If the language's `\hyphenationmin` is positive and the word is
//!    shorter than it, the word is not hyphenated. A word of exactly
//!    `\hyphenationmin` characters is hyphenated (the manual's wording
//!    suggests otherwise, the binary does this).
//! 4. If the word is an exception key, the exception decides, and the
//!    hyphen minima are **not** applied to its hyphenation points (unlike
//!    TeX82, §931/§902).
//! 5. Otherwise Liang's algorithm runs on `.word.`, and a break before
//!    character `p` is allowed when its value is odd, at least
//!    `left_min` characters precede it and at least `right_min` follow it.
//!
//! ## hj-code lengths
//!
//! An hj code between 1 and 31 does not map a character: the character is
//! matched as itself but *counts* as that many characters for the minima
//! and `\hyphenationmin`; 32 counts as zero (LuaTeX manual, *Characters,
//! glyphs and discretionaries*). Observed rules:
//!
//! * `\hyphenationmin` compares with the sum of the lengths.
//! * The left minimum is checked against the sum of the lengths before the
//!   break, *plus* the length of the character after the break minus one
//!   when that length exceeds one. This matches LuaTeX exactly for lengths
//!   0, 1 and 2 (exhaustive test over words of up to 6 letters and minima
//!   1–5). With lengths of 3 or more LuaTeX sometimes allows additional,
//!   earlier breaks, non-monotonically in `\lefthyphenmin`; that rule has
//!   not been reverse-engineered.
//! * When the word contains any character with an hj code between 1 and 31
//!   (even 1), the right minimum is not checked at all.
//! * With zero-length characters (hj code 32) and no explicit lengths,
//!   LuaTeX's right-hand check follows a rule that has not been
//!   reverse-engineered either. retex uses the sum of the lengths after the
//!   break, which agrees with LuaTeX for words without hj code 32.
//!
//! Lengths are a ConTeXt-oriented feature; LaTeX does not set such hj
//! codes.

use crate::exception::ExceptionRef;
use crate::trie::TrieRef;

/// How a word was (or was not) hyphenated.
#[derive(Clone, Copy, Debug)]
pub enum Outcome<'a> {
    /// The word was not considered: it is empty, a minimum is 0, it is
    /// shorter than the two minima together, or shorter than
    /// `\hyphenationmin`.
    Skipped,
    /// The positions come from the patterns.
    Patterns,
    /// The word is an exception; the positions are those of its breaks
    /// (see [`ExceptionRef::breaks`] for the discretionaries to insert).
    Exception(ExceptionRef<'a>),
}

/// The length class of a character, from its hj code: `0` for an ordinary
/// character (hj code above 32, or no special length), `1..=31` for an
/// explicit length, `32` for zero length.
#[inline]
fn weight(class: u8) -> u32 {
    match class {
        1..=31 => u32::from(class),
        32 => 0,
        _ => 1,
    }
}

const STACK: usize = 64;

#[allow(clippy::too_many_arguments)]
pub(crate) fn hyphenate<'a>(
    trie: TrieRef<'_>,
    hyphenation_min: i32,
    lookup: impl FnOnce(&[u32]) -> Option<ExceptionRef<'a>>,
    word: &[u32],
    lengths: Option<&[u8]>,
    left_min: u32,
    right_min: u32,
    out: &mut Vec<usize>,
) -> Outcome<'a> {
    let n = word.len();
    if n == 0 || left_min == 0 || right_min == 0 {
        return Outcome::Skipped;
    }
    let lengths = lengths.filter(|l| l.iter().any(|&c| (1..=32).contains(&c)));
    let total: u64 = match lengths {
        Some(l) => (0..n)
            .map(|i| u64::from(weight(l.get(i).copied().unwrap_or(0))))
            .sum(),
        None => n as u64,
    };
    if total < u64::from(left_min) + u64::from(right_min) {
        return Outcome::Skipped;
    }
    if hyphenation_min > 0 && total < hyphenation_min as u64 {
        return Outcome::Skipped;
    }
    if let Some(e) = lookup(word) {
        e.positions(out);
        return Outcome::Exception(e);
    }
    if n < 2 {
        return Outcome::Patterns;
    }

    // Symbols of ".word." and the inter-letter values.
    let mut syms_stack = [0u32; STACK];
    let mut h_stack = [0u8; STACK + 1];
    let mut syms_heap = Vec::new();
    let mut h_heap = Vec::new();
    let (syms, h): (&mut [u32], &mut [u8]) = if n + 2 <= STACK {
        (&mut syms_stack[..n + 2], &mut h_stack[..n + 3])
    } else {
        syms_heap.resize(n + 2, 0);
        h_heap.resize(n + 3, 0);
        (&mut syms_heap, &mut h_heap)
    };
    let dot = trie.symbol('.' as u32);
    syms[0] = dot;
    syms[n + 1] = dot;
    for (s, &c) in syms[1..=n].iter_mut().zip(word) {
        *s = trie.symbol(c);
    }
    trie.apply(syms, h);

    match lengths {
        None => {
            let lo = (left_min as usize).max(1);
            let hi = n.saturating_sub(right_min as usize);
            for p in lo..=hi.min(n - 1) {
                if h[p + 1] & 1 == 1 {
                    out.push(p);
                }
            }
        }
        Some(l) => {
            let w = |i: usize| weight(l.get(i).copied().unwrap_or(0));
            let check_right = !l.iter().take(n).any(|&c| (1..=31).contains(&c));
            let total: u64 = (0..n).map(|i| u64::from(w(i))).sum();
            let mut prefix = 0u64;
            for p in 1..n {
                prefix += u64::from(w(p - 1));
                if h[p + 1] & 1 == 0 {
                    continue;
                }
                let left = prefix + u64::from(w(p).saturating_sub(1));
                if left < u64::from(left_min) {
                    continue;
                }
                if check_right && total - prefix < u64::from(right_min) {
                    continue;
                }
                out.push(p);
            }
        }
    }
    Outcome::Patterns
}
