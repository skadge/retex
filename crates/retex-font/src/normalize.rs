//! Font-aware Unicode normalization of a run before shaping.
//!
//! luaotfload normalizes text to NFC before applying features, taking the
//! font's repertoire into account. Observed behaviour (see the mark tests
//! in `tests/gen/shaping.tex`):
//!
//! 1. A character missing from the font is replaced by its full canonical
//!    decomposition when every character of that decomposition is in the
//!    font (`ṍ` → `o`, U+0303, U+0301); otherwise it is kept.
//! 2. Runs of combining marks are put in canonical order (stable sort by
//!    combining class), so `ẋ` + U+0323 becomes `x`, U+0323, U+0307; but
//!    the shadda (class 33) comes before the vowels (27 to 32).
//! 3. Characters are composed canonically (the NFC composition algorithm),
//!    but only into characters the font has: `e` + U+0301 becomes `é`;
//!    `x` + U+0307 stays decomposed when the font has no `ẋ`.
//!
//! Hangul syllables are not composed or decomposed.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::unicode_tables::{COMBINING_CLASS, DECOMPOSITION};

/// The canonical combining class of `c`.
pub fn combining_class(c: u32) -> u8 {
    let i = COMBINING_CLASS.partition_point(|&(_, last, _)| last < c);
    match COMBINING_CLASS.get(i) {
        Some(&(first, last, class)) if first <= c && c <= last => class,
        _ => 0,
    }
}

/// The one-level canonical decomposition of `c`, if any.
fn decomposition(c: u32) -> Option<(u32, u32)> {
    DECOMPOSITION
        .binary_search_by_key(&c, |e| e.0)
        .ok()
        .map(|i| (DECOMPOSITION[i].1, DECOMPOSITION[i].2))
}

/// Appends the full canonical decomposition of `c` to `out`.
pub fn decompose_full(c: u32, out: &mut Vec<u32>) {
    match decomposition(c) {
        Some((a, b)) => {
            decompose_full(a, out);
            if b != 0 {
                decompose_full(b, out);
            }
        }
        None => out.push(c),
    }
}

fn compositions() -> &'static HashMap<(u32, u32), u32> {
    static MAP: OnceLock<HashMap<(u32, u32), u32>> = OnceLock::new();
    MAP.get_or_init(|| {
        DECOMPOSITION
            .iter()
            .filter(|e| e.3 && e.2 != 0)
            .map(|e| ((e.1, e.2), e.0))
            .collect()
    })
}

/// The primary composite of `a` and `b`, if any.
pub fn compose(a: u32, b: u32) -> Option<u32> {
    compositions().get(&(a, b)).copied()
}

/// Normalizes `text` for a font whose repertoire is given by `has`.
pub fn normalize(text: &[u32], has: impl Fn(u32) -> bool) -> Vec<u32> {
    // Fast path: plain text without marks or missing characters.
    if text.iter().all(|&c| c < 0x300 && has(c)) {
        return text.to_vec();
    }
    // 1. Decompose missing characters when the font has all the parts.
    let mut out = Vec::with_capacity(text.len() + 4);
    let mut tmp = Vec::new();
    for &c in text {
        if !has(c) {
            tmp.clear();
            decompose_full(c, &mut tmp);
            if tmp.len() > 1 && tmp.iter().all(|&d| has(d)) {
                out.extend_from_slice(&tmp);
                continue;
            }
        }
        out.push(c);
    }
    reorder_and_compose(out, has)
}

/// Puts combining marks in canonical order, except that (observed) the
/// shadda comes before the Arabic vowels.
pub(crate) fn sort_marks(marks: &mut [u32]) {
    marks.sort_by_key(|&c| match combining_class(c) {
        33 => 26,
        class => class,
    });
}

/// Steps 2 and 3 of [`normalize`]: canonical ordering of combining marks,
/// then canonical composition into characters `has` accepts.
fn reorder_and_compose(mut out: Vec<u32>, has: impl Fn(u32) -> bool) -> Vec<u32> {
    // 2. Canonical ordering of combining marks.
    let mut i = 0;
    while i < out.len() {
        if combining_class(out[i]) == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < out.len() && combining_class(out[i]) != 0 {
            i += 1;
        }
        sort_marks(&mut out[start..i]);
    }
    // 3. Canonical composition into characters the font has.
    let mut result: Vec<u32> = Vec::with_capacity(out.len());
    let mut starter: Option<usize> = None;
    let mut last_class: Option<u8> = None;
    for &c in &out {
        let class = combining_class(c);
        if let Some(s) = starter {
            // Not blocked: no character in between, or the last one in
            // between has a lower nonzero class.
            let blocked = matches!(last_class, Some(l) if l == 0 || l >= class);
            if !blocked
                && let Some(p) = compose(result[s], c)
                && has(p)
            {
                result[s] = p;
                continue;
            }
        }
        if class == 0 {
            starter = Some(result.len());
            last_class = None;
        } else {
            last_class = Some(class);
        }
        result.push(c);
    }
    result
}

/// The NFC form of the single character `c`.
pub fn nfc_char(c: u32) -> Vec<u32> {
    if decomposition(c).is_none() {
        return vec![c];
    }
    let mut d = Vec::new();
    decompose_full(c, &mut d);
    reorder_and_compose(d, |_| true)
}

/// Default ignorable code points (Unicode `Default_Ignorable_Code_Point`)
/// that luaotfload replaces by a space glyph cancelled by a kern: all but
/// the soft hyphen and the Hangul fillers (observed).
const IGNORED: [(u32, u32); 13] = [
    (0x34F, 0x34F),
    (0x61C, 0x61C),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFF0, 0xFFF8),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

/// Whether luaotfload's node mode hides `c` (see [`IGNORED`]).
pub fn is_hidden(c: u32) -> bool {
    c >= 0x34F && IGNORED.iter().any(|&(a, b)| a <= c && c <= b)
}

/// How luaotfload's node mode replaces the character `c` before shaping,
/// whatever the rest of the text (observed):
///
/// * a character NFC changes (U+2126 OHM SIGN, U+212B ANGSTROM SIGN,
///   U+0344, …) becomes its NFC form if the font has it, else its full
///   decomposition if the font has that;
/// * U+1E9E (capital sharp s) missing from the font becomes `SS`.
///
/// A character the font has stays when its NFC form is one character of
/// another width (`width` gives the widths): Harano Aji keeps its
/// full-width U+212B, not its proportional Å, but replaces U+2126 by
/// U+03A9, both full-width; DejaVu Sans replaces both.
///
/// Returns `None` when `c` stays.
pub fn replacement(
    c: u32,
    has: impl Fn(u32) -> bool,
    width: impl Fn(u32) -> Option<i32>,
) -> Option<Vec<u32>> {
    if c == 0x1E9E {
        return (!has(c) && has(0x53)).then(|| vec![0x53, 0x53]);
    }
    let n = nfc_char(c);
    if n == [c] {
        return None;
    }
    if n.len() == 1 && has(c) && width(c) != width(n[0]) {
        return None;
    }
    if n.iter().all(|&d| has(d)) {
        return Some(n);
    }
    let mut d = Vec::new();
    decompose_full(c, &mut d);
    (d != n && d.iter().all(|&x| has(x))).then_some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data() {
        assert_eq!(combining_class(0x301), 230);
        assert_eq!(combining_class(0x323), 220);
        assert_eq!(combining_class(0x327), 202);
        assert_eq!(combining_class(u32::from('a')), 0);
        assert_eq!(compose(u32::from('e'), 0x301), Some(0xE9));
        let mut v = Vec::new();
        decompose_full(0x1E4D, &mut v);
        assert_eq!(v, [u32::from('o'), 0x303, 0x301]);
    }

    #[test]
    fn font_aware() {
        let all = |_: u32| true;
        let e = u32::from('e');
        assert_eq!(normalize(&[e, 0x301], all), [0xE9]);
        // a + circumflex + dot below, in either order.
        let a = u32::from('a');
        assert_eq!(normalize(&[a, 0x302, 0x323], all), [0x1EAD]);
        assert_eq!(normalize(&[a, 0x323, 0x302], all), [0x1EAD]);
        // No x with dot above in the font: reorder, keep decomposed.
        let x = u32::from('x');
        let no_xdot = |c: u32| c != 0x1E8B;
        assert_eq!(normalize(&[0x1E8B, 0x323], no_xdot), [x, 0x323, 0x307]);
        // The shadda comes before the vowels.
        assert_eq!(
            normalize(&[0x628, 0x64E, 0x651], all),
            [0x628, 0x651, 0x64E]
        );
        // Missing combining cedilla: the precomposed letter stays.
        let no_cedilla = |c: u32| c != 0x327 && c != 0x229;
        assert_eq!(normalize(&[0x229, 0x304], no_cedilla), [0x229, 0x304]);
    }
}
