//! Hyphenation exceptions (`\hyphenation`, `lang.hyphenation`).
//!
//! The syntax is the one described in the LuaTeX manual (section *Loading
//! patterns and exceptions*), with details established by black-box tests
//! against `luatex` 1.22:
//!
//! * Entries are separated by white space.
//! * `-` is a hyphenation point (a discretionary `{-}{}{}` built from the
//!   language's pre/post hyphen characters). It adds nothing to the key.
//! * `=` stands for a literal hyphen character in the word: the key gets a
//!   `-` (U+002D) and no hyphenation point is added.
//! * `{pre}{post}{replace}` is an explicit discretionary. The characters of
//!   `replace` are part of the key (`ba{k-}{}{c}ken` is the key `backen`), the
//!   others are not. Exactly three groups are required, and groups do not
//!   nest; anything else is an `exception syntax error`.
//! * Right after the third group, `[d]` with a single digit `d` multiplies
//!   `\exceptionpenalty` for that discretionary. Anywhere else, and with
//!   more than one digit, brackets are ordinary characters.
//! * A `}` outside a group, digits and every other character are ordinary
//!   characters of the word.
//! * A syntax error drops that entry only: the entries before and after it
//!   are still added.
//! * Keys are mapped through the language's hj codes *when the exception is
//!   defined*: a character with an hj code above 32 is replaced by it, other
//!   characters are kept as they are. Changing hj codes later does not
//!   re-key existing exceptions.
//! * Defining an exception again (same key) replaces the earlier one.
//!
//! When an exception is applied (see [`ExceptionRef::breaks`]):
//!
//! * `\lefthyphenmin`/`\righthyphenmin` do **not** restrict its
//!   hyphenation points (unlike TeX82, §931/§902), but a minimum of 0 still
//!   disables hyphenation, and `\hyphenationmin` still applies.
//! * Hyphenation points at the very start or end of the word are dropped.
//! * A `-` directly after an explicit discretionary is dropped; two `-` in a
//!   row give two discretionaries at the same place.

use crate::pattern::is_separator;
use crate::words::U32s;

/// Code for a `-` hyphenation point in an exception's item stream.
pub(crate) const CODE_HYPHEN: u32 = 0xFFFF_FF01;
/// Code introducing an explicit discretionary in an item stream. It is
/// followed by the penalty multiplier ([`NO_PENALTY`] if none), the lengths
/// of the pre, post and replace texts, and the characters of the three texts.
pub(crate) const CODE_DISC: u32 = 0xFFFF_FF02;
/// "No penalty multiplier given".
pub(crate) const NO_PENALTY: u32 = u32::MAX;

/// A parsed exception entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedException {
    /// The unmapped key: the characters of the word, without hyphenation
    /// points.
    pub(crate) key: Vec<u32>,
    /// The item stream (characters, [`CODE_HYPHEN`], [`CODE_DISC`] blocks).
    pub(crate) code: Vec<u32>,
    /// The entry as written.
    pub(crate) text: String,
}

/// Parses one white-space-free entry. Returns `None` on a syntax error.
pub(crate) fn parse_entry(entry: &str) -> Option<ParsedException> {
    let chars: Vec<char> = entry.chars().collect();
    let mut key = Vec::with_capacity(chars.len());
    let mut code = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '-' => {
                code.push(CODE_HYPHEN);
                i += 1;
            }
            '=' => {
                key.push('-' as u32);
                code.push('-' as u32);
                i += 1;
            }
            '{' => {
                let mut groups: [Vec<u32>; 3] = Default::default();
                for group in groups.iter_mut() {
                    if chars.get(i) != Some(&'{') {
                        // Fewer than three groups.
                        return None;
                    }
                    i += 1;
                    loop {
                        match chars.get(i) {
                            None | Some('{') => return None,
                            Some('}') => {
                                i += 1;
                                break;
                            }
                            Some(&c) => {
                                group.push(c as u32);
                                i += 1;
                            }
                        }
                    }
                }
                // A fourth group would start another discretionary, which
                // then lacks its groups; the loop above reports that.
                let mut penalty = NO_PENALTY;
                if chars.get(i) == Some(&'[')
                    && let (Some(d), Some(']')) = (chars.get(i + 1), chars.get(i + 2))
                    && let Some(d) = d.to_digit(10)
                {
                    penalty = d;
                    i += 3;
                }
                let [pre, post, replace] = groups;
                key.extend_from_slice(&replace);
                code.push(CODE_DISC);
                code.push(penalty);
                code.push(pre.len() as u32);
                code.push(post.len() as u32);
                code.push(replace.len() as u32);
                code.extend_from_slice(&pre);
                code.extend_from_slice(&post);
                code.extend_from_slice(&replace);
            }
            c => {
                key.push(c as u32);
                code.push(c as u32);
                i += 1;
            }
        }
    }
    Some(ParsedException {
        key,
        code,
        text: entry.to_owned(),
    })
}

/// Splits `text` into entries and parses each one, in order. Erroneous
/// entries are reported as `Err(text)`.
pub(crate) fn parse_entries(text: &str) -> impl Iterator<Item = Result<ParsedException, &str>> {
    text.split(is_separator)
        .filter(|s| !s.is_empty())
        .map(|s| parse_entry(s).ok_or(s))
}

/// Maps a key character through an hj-code lookup, the way LuaTeX does for
/// exception keys: codes above 32 replace the character, others keep it.
pub(crate) fn map_key_char(c: u32, hj: u32) -> u32 {
    if hj > 32 { hj } else { c }
}

/// A sequence of characters inside an exception (the pre, post or replace
/// text of a discretionary).
#[derive(Clone, Copy, Debug)]
pub struct Chars<'a>(pub(crate) U32s<'a>);

impl<'a> Chars<'a> {
    /// The number of characters.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no characters.
    pub fn is_empty(&self) -> bool {
        self.0.len() == 0
    }

    /// The characters, as Unicode code points.
    pub fn iter(&self) -> impl Iterator<Item = u32> + 'a {
        self.0.iter()
    }

    /// The characters, collected into a vector.
    pub fn to_vec(&self) -> Vec<u32> {
        self.iter().collect()
    }
}

impl PartialEq for Chars<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

/// What to insert at a hyphenation point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BreakKind<'a> {
    /// An ordinary hyphenation point, built from the language's
    /// `\prehyphenchar` and `\posthyphenchar`.
    Hyphen,
    /// An explicit discretionary from an exception.
    Discretionary {
        /// Text before the break.
        pre: Chars<'a>,
        /// Text after the break.
        post: Chars<'a>,
        /// Text when there is no break. It replaces `replace.len()`
        /// characters of the word, starting at the break position.
        replace: Chars<'a>,
        /// The `[d]` multiplier of `\exceptionpenalty`, if given.
        penalty: Option<u8>,
    },
}

/// A hyphenation point in a word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Break<'a> {
    /// Index in the word of the first character after the break (for a
    /// discretionary, of the first character its replace text covers).
    pub position: usize,
    /// What to insert.
    pub kind: BreakKind<'a>,
}

/// A hyphenation exception found for a word.
#[derive(Clone, Copy, Debug)]
pub struct ExceptionRef<'a> {
    pub(crate) key: U32s<'a>,
    pub(crate) code: U32s<'a>,
    pub(crate) text: &'a str,
}

impl<'a> ExceptionRef<'a> {
    /// The entry as it was written, e.g. `ta-ble` or `ba{k-}{}{c}ken`.
    pub fn text(&self) -> &'a str {
        self.text
    }

    /// The (hj-mapped) key: the characters of the word it applies to.
    pub fn key(&self) -> Chars<'a> {
        Chars(self.key)
    }

    /// The hyphenation points LuaTeX inserts for this exception, in order.
    /// Positions refer to the word (equivalently, the key).
    pub fn breaks(&self) -> impl Iterator<Item = Break<'a>> + 'a {
        let code = self.code;
        let n = self.key.len();
        let mut i = 0usize;
        let mut pos = 0usize;
        let mut after_disc = false;
        std::iter::from_fn(move || {
            while i < code.len() {
                let c = code.get(i);
                match c {
                    CODE_HYPHEN => {
                        i += 1;
                        let was_after_disc = after_disc;
                        after_disc = false;
                        if !was_after_disc && pos > 0 && pos < n {
                            return Some(Break {
                                position: pos,
                                kind: BreakKind::Hyphen,
                            });
                        }
                    }
                    CODE_DISC => {
                        let penalty = code.get(i + 1);
                        let lp = code.get(i + 2) as usize;
                        let lq = code.get(i + 3) as usize;
                        let lr = code.get(i + 4) as usize;
                        let base = i + 5;
                        let pre = code.slice(base, lp);
                        let post = code.slice(base.saturating_add(lp), lq);
                        let replace = code.slice(base.saturating_add(lp).saturating_add(lq), lr);
                        i = base
                            .saturating_add(lp)
                            .saturating_add(lq)
                            .saturating_add(lr);
                        let at = pos;
                        pos = pos.saturating_add(lr);
                        after_disc = true;
                        if at > 0 && (at < n || lr > 0) {
                            return Some(Break {
                                position: at,
                                kind: BreakKind::Discretionary {
                                    pre: Chars(pre),
                                    post: Chars(post),
                                    replace: Chars(replace),
                                    penalty: if penalty == NO_PENALTY {
                                        None
                                    } else {
                                        Some(penalty.min(9) as u8)
                                    },
                                },
                            });
                        }
                    }
                    _ => {
                        i += 1;
                        pos += 1;
                        after_disc = false;
                    }
                }
            }
            None
        })
    }

    /// The positions of [`breaks`](Self::breaks).
    pub fn positions(&self, out: &mut Vec<usize>) {
        out.extend(self.breaks().map(|b| b.position));
    }
}

/// Computes the key of the first entry of `text` without hj mapping, like
/// `lang.clean(s)`. Returns `None` on a syntax error; an empty string gives
/// an empty key.
pub fn clean(text: &str) -> Option<String> {
    clean_with(text, &|_| 0)
}

/// Like [`clean`], mapping key characters through `hj` (see
/// `lang.clean(l, s)`).
pub fn clean_with(text: &str, hj: &dyn Fn(u32) -> u32) -> Option<String> {
    let Some(first) = text.split(is_separator).find(|s| !s.is_empty()) else {
        return Some(String::new());
    };
    let p = parse_entry(first)?;
    Some(
        p.key
            .iter()
            .map(|&c| char::from_u32(map_key_char(c, hj(c))).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> Option<String> {
        clean(s)
    }

    fn breaks(s: &str) -> Vec<(usize, String)> {
        let p = parse_entry(s).expect("valid entry");
        let r = ExceptionRef {
            key: U32s::Native(&p.key),
            code: U32s::Native(&p.code),
            text: "",
        };
        r.breaks()
            .map(|b| {
                let k = match b.kind {
                    BreakKind::Hyphen => "-".to_owned(),
                    BreakKind::Discretionary {
                        pre,
                        post,
                        replace,
                        penalty,
                    } => {
                        let t = |c: Chars<'_>| -> String {
                            c.iter().filter_map(char::from_u32).collect()
                        };
                        format!(
                            "{{{}}}{{{}}}{{{}}}{}",
                            t(pre),
                            t(post),
                            t(replace),
                            penalty.map(|p| format!("[{p}]")).unwrap_or_default()
                        )
                    }
                };
                (b.position, k)
            })
            .collect()
    }

    #[test]
    fn keys_match_lang_clean() {
        // Values observed with `lang.clean` in luatex 1.22.
        assert_eq!(key("ba{k-}{}{c}ken").as_deref(), Some("backen"));
        assert_eq!(key("mul=ti").as_deref(), Some("mul-ti"));
        assert_eq!(key("x{a-}{-b}{}[3]y").as_deref(), Some("xy"));
        assert_eq!(key("Ta-Ble").as_deref(), Some("TaBle"));
        assert_eq!(key("{x}{y}{z}").as_deref(), Some("z"));
        assert_eq!(key("ab-[3]cd").as_deref(), Some("ab[3]cd"));
        assert_eq!(key("a[3]b").as_deref(), Some("a[3]b"));
        assert_eq!(key("a{b}{c}{d}[x]e").as_deref(), Some("ad[x]e"));
        assert_eq!(key("a{b}{c}{d}[12]e").as_deref(), Some("ad[12]e"));
        assert_eq!(key("a-}b").as_deref(), Some("a}b"));
        assert_eq!(key("a{b-c}{d}{}e").as_deref(), Some("ae"));
        assert_eq!(key("a{}{}{}").as_deref(), Some("a"));
        assert_eq!(key("a--b").as_deref(), Some("ab"));
        assert_eq!(key("a b").as_deref(), Some("a"));
        assert_eq!(key("").as_deref(), Some(""));
        assert_eq!(key("a{b}{c}{d}[3").as_deref(), Some("ad[3"));
        assert_eq!(key("a==b").as_deref(), Some("a--b"));
        assert_eq!(key("a{b}{c}{d}[3]{e}{f}{g}h").as_deref(), Some("adgh"));
    }

    #[test]
    fn syntax_errors() {
        for bad in ["a{b}c", "a{b}{c}", "a{b}{c}{d}{e}", "a{{b}}{c}{d}e", "ab{c"] {
            assert_eq!(key(bad), None, "{bad}");
        }
    }

    #[test]
    fn mapped_clean() {
        let hj = |c: u32| if c == 'A' as u32 { 'a' as u32 } else { 0 };
        assert_eq!(clean_with("AB-c", &hj).as_deref(), Some("aBc"));
    }

    #[test]
    fn break_rules() {
        assert_eq!(breaks("ta-ble"), vec![(2, "-".to_owned())]);
        assert_eq!(breaks("-ab-"), vec![]);
        assert_eq!(
            breaks("a--b"),
            vec![(1, "-".to_owned()), (1, "-".to_owned())]
        );
        assert_eq!(breaks("ba{k-}{}{c}ken"), vec![(2, "{k-}{}{c}".to_owned())]);
        assert_eq!(breaks("a{}{}{}"), vec![]);
        assert_eq!(breaks("{}{}{}a"), vec![]);
        // A hyphen right after a discretionary is dropped...
        assert_eq!(breaks("a{b}{c}{d}-e"), vec![(1, "{b}{c}{d}".to_owned())]);
        // ...but not one before it.
        assert_eq!(
            breaks("a-{b}{c}{d}e"),
            vec![(1, "-".to_owned()), (1, "{b}{c}{d}".to_owned())]
        );
        assert_eq!(
            breaks("z{a-}{-b}{z}{a-}{-b}{z}[3]z"),
            vec![
                (1, "{a-}{-b}{z}".to_owned()),
                (2, "{a-}{-b}{z}[3]".to_owned())
            ]
        );
        assert_eq!(breaks("mul=ti"), vec![]);
    }
}
