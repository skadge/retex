//! Sorting entries: makeindex's order of keys and page numbers, and the
//! sort algorithm itself.
//!
//! Keys compare level by level: the sort keys, then the actual texts (no
//! actual text first). A sort key is a *number* if it is all digits, a
//! *symbol* if it starts with a punctuation character or with a digit
//! (but is not a number), else a *string*. Symbols come first (those
//! starting with punctuation, then those starting with a digit), then
//! numbers, then strings; with `-g`, numbers come last. Numbers compare
//! by value, symbols byte by byte, strings byte by byte ignoring case and
//! then with upper case first (with `-g`, lower case first); with `-l`,
//! spaces in strings are ignored. Then the page numbers compare field by
//! field (type, then value), then the encapsulators.
//!
//! The order of entries that compare equal, and of entries the order is
//! not consistent for (numbers compare as 32-bit differences, which
//! overflow), depends on the sort algorithm: a quicksort with a median of
//! three for partitions of six entries or more, which leaves partitions
//! of less than four to a final insertion sort. It was identified from
//! the number of comparisons makeindex reports for inputs of every order
//! (all permutations of up to five keys, random ones up to 2000); that
//! count and the dots of the progress line (one at the first comparison
//! of every 1500) are reproduced too.

use std::cmp::Ordering;

use crate::page::Page;
use crate::scan::{Entry, Level, Range};

/// The options of the order.
#[derive(Debug, Clone, Copy, Default)]
pub struct Order {
    /// `-g`: German ordering.
    pub german: bool,
    /// `-l`: letter ordering (spaces ignored).
    pub letter: bool,
}

/// The class of a sort key, in the default order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    /// Starts with punctuation.
    Punct,
    /// Starts with a digit, not all digits.
    DigitSymbol,
    /// All digits, with its value as makeindex keeps it.
    Number(i32),
    /// Anything else (starts with a letter, a control character, a space,
    /// a byte above 127).
    String,
}

/// C's `ispunct` in the C locale.
fn is_punct(c: u8) -> bool {
    c.is_ascii_punctuation()
}

pub(crate) fn class(s: &[u8]) -> Class {
    let Some(&first) = s.first() else {
        return Class::String;
    };
    if first.is_ascii_alphabetic() {
        Class::String
    } else if first.is_ascii_digit() {
        if s.iter().all(u8::is_ascii_digit) {
            // As strtol reads it into a long (saturating), then kept in an
            // int. Observed: a value that is -1 as an int is not a number
            // (4294967295, or 2^63 - 1 and beyond).
            let mut v: i64 = 0;
            for &c in s {
                v = v
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(i64::from(c - b'0')))
                    .unwrap_or(i64::MAX);
            }
            if v as i32 == -1 {
                return Class::DigitSymbol;
            }
            Class::Number(v as i32)
        } else {
            Class::DigitSymbol
        }
    } else if is_punct(first) {
        Class::Punct
    } else {
        Class::String
    }
}

/// The rank of a class in the order.
fn rank(c: Class, order: Order) -> u8 {
    match (c, order.german) {
        (Class::Punct, _) => 0,
        (Class::DigitSymbol, _) => 1,
        (Class::Number(_), false) => 2,
        (Class::String, false) => 3,
        (Class::String, true) => 2,
        (Class::Number(_), true) => 3,
    }
}

fn sign(o: Ordering) -> i32 {
    match o {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// Compares two sort keys.
pub fn compare_keys(a: &[u8], b: &[u8], order: Order) -> i32 {
    let (ca, cb) = (class(a), class(b));
    let (ra, rb) = (rank(ca, order), rank(cb, order));
    if ra != rb {
        return if ra < rb { -1 } else { 1 };
    }
    match (ca, cb) {
        (Class::Number(x), Class::Number(y)) => x.wrapping_sub(y).signum(),
        (Class::String, _) => compare_strings(a, b, order),
        _ => sign(a.cmp(b)),
    }
}

/// Strings: ignoring case, then upper case first (lower case first in
/// German); spaces ignored in letter ordering.
fn compare_strings(a: &[u8], b: &[u8], order: Order) -> i32 {
    // Byte by byte, the end of a string as a 0 byte. Letter ordering
    // skips one space at each step on each side (observed: two spaces in
    // a row count as one).
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    let (mut i, mut j) = (0, 0);
    loop {
        if order.letter {
            if at(a, i) == b' ' {
                i += 1;
            }
            if at(b, j) == b' ' {
                j += 1;
            }
        }
        let (x, y) = (at(a, i).to_ascii_lowercase(), at(b, j).to_ascii_lowercase());
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            break;
        }
        i += 1;
        j += 1;
    }
    if order.german {
        let swap = |s: &[u8]| -> Vec<u8> {
            s.iter()
                .map(|&c| {
                    if c.is_ascii_lowercase() {
                        c.to_ascii_uppercase()
                    } else if c.is_ascii_uppercase() {
                        c.to_ascii_lowercase()
                    } else {
                        c
                    }
                })
                .collect()
        };
        return sign(swap(a).cmp(&swap(b)));
    }
    sign(a.cmp(b))
}

fn compare_level(a: &Level, b: &Level, order: Order) -> i32 {
    let r = compare_keys(&a.sort, &b.sort, order);
    if r != 0 {
        return r;
    }
    match (&a.actual, &b.actual) {
        (None, None) => 0,
        (None, Some(_)) => -1,
        (Some(_), None) => 1,
        (Some(x), Some(y)) => compare_keys(x, y, order),
    }
}

/// Compares the keys of two entries, level by level (a shorter key
/// first).
pub fn compare_key_levels(a: &[Level], b: &[Level], order: Order) -> i32 {
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => {
                let r = compare_level(x, y, order);
                if r != 0 {
                    return r;
                }
            }
            (None, _) => return -1,
            (_, None) => return 1,
        }
    }
    0
}

/// Compares two page numbers: field by field, on the scale of
/// [`crate::style::Style::page_offset`].
pub fn compare_pages(a: &Page, b: &Page) -> i32 {
    for (x, y) in a.fields.iter().zip(&b.fields) {
        let d = x.0.wrapping_sub(y.0);
        if d != 0 {
            return d.signum();
        }
    }
    sign(a.fields.len().cmp(&b.fields.len()))
}

/// Compares two entries.
pub fn compare_entries(a: &Entry, b: &Entry, order: Order) -> i32 {
    let r = compare_key_levels(&a.levels, &b.levels, order);
    if r != 0 {
        return r;
    }
    let r = compare_pages(&a.page, &b.page);
    if r != 0 {
        return r;
    }
    // Observed: entries of the same page stay in their input order when
    // one opens or closes a range.
    if a.range != Range::None || b.range != Range::None {
        return sign((a.file, a.line).cmp(&(b.file, b.line)));
    }
    match (&a.encap, &b.encap) {
        (None, None) => 0,
        (None, Some(_)) => -1,
        (Some(_), None) => 1,
        (Some(x), Some(y)) => sign(x.cmp(y)),
    }
}

/// Partitions smaller than this are left to the insertion sort.
const THRESH: usize = 4;
/// Partitions at least this large take the median of three as pivot.
const MTHRESH: usize = 6;

/// The sort, counting comparisons.
pub struct Sorter<'a, T> {
    items: &'a mut [T],
    cmp: &'a mut dyn FnMut(&T, &T) -> i32,
    /// Comparisons made.
    pub count: u64,
    /// Called at the first comparison and every 1500th after it (the
    /// progress dots).
    dot: &'a mut dyn FnMut(),
}

impl<'a, T> Sorter<'a, T> {
    /// Sorts `items` with `cmp`; `dot` prints a progress dot.
    pub fn sort(
        items: &'a mut [T],
        cmp: &'a mut dyn FnMut(&T, &T) -> i32,
        dot: &'a mut dyn FnMut(),
    ) -> u64 {
        let mut s = Sorter {
            items,
            cmp,
            count: 0,
            dot,
        };
        s.run();
        s.count
    }

    fn c(&mut self, i: usize, j: usize) -> i32 {
        self.count += 1;
        if self.count % 1500 == 1 {
            (self.dot)();
        }
        (self.cmp)(&self.items[i], &self.items[j])
    }

    fn run(&mut self) {
        let n = self.items.len();
        if n <= 1 {
            return;
        }
        let hi = if n >= THRESH {
            self.quick(0, n);
            THRESH
        } else {
            n
        };
        // The smallest of the first partition goes first: a sentinel for
        // the insertion sort.
        let mut j = 0;
        for i in 1..hi {
            if self.c(j, i) > 0 {
                j = i;
            }
        }
        if j != 0 {
            self.items.swap(0, j);
        }
        for m in 1..n {
            let mut t = m - 1;
            while self.c(t, m) > 0 {
                t -= 1;
            }
            t += 1;
            if t != m {
                self.items[t..=m].rotate_right(1);
            }
        }
    }

    /// Quicksort of `base..max`, leaving partitions smaller than THRESH.
    fn quick(&mut self, mut base: usize, mut max: usize) {
        let mut lo = max - base;
        loop {
            let mut mid = base + lo / 2;
            if lo >= MTHRESH {
                let mut j = if self.c(base, mid) > 0 { base } else { mid };
                if self.c(j, max - 1) > 0 {
                    j = if j == base { mid } else { base };
                    if self.c(j, max - 1) < 0 {
                        j = max - 1;
                    }
                }
                if j != mid {
                    self.items.swap(mid, j);
                }
            }
            let mut i = base;
            let mut j = max - 1;
            loop {
                while i < mid && self.c(i, mid) <= 0 {
                    i += 1;
                }
                let mut exchange = None;
                while j > mid {
                    if self.c(mid, j) <= 0 {
                        j -= 1;
                        continue;
                    }
                    let next = i + 1;
                    let other = if i == mid {
                        mid = j;
                        j
                    } else {
                        let o = j;
                        j -= 1;
                        o
                    };
                    exchange = Some((other, next));
                    break;
                }
                let (other, next) = match exchange {
                    Some(x) => x,
                    None => {
                        if i == mid {
                            break;
                        }
                        let other = mid;
                        mid = i;
                        j -= 1;
                        (other, i)
                    }
                };
                self.items.swap(i, other);
                i = next;
            }
            let (left_end, right_start) = (mid, mid + 1);
            let left = left_end - base;
            let right = max - right_start;
            if left <= right {
                if left >= THRESH {
                    self.quick(base, left_end);
                }
                base = right_start;
                lo = right;
            } else {
                if right >= THRESH {
                    self.quick(right_start, max);
                }
                max = left_end;
                lo = left;
            }
            if lo < THRESH {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(keys: &[u32]) -> u64 {
        let mut v = keys.to_vec();
        let mut cmp = |a: &u32, b: &u32| sign(a.cmp(b));
        let mut dot = || {};
        let n = Sorter::sort(&mut v, &mut cmp, &mut dot);
        assert!(v.windows(2).all(|w| w[0] <= w[1]));
        n
    }

    #[test]
    fn comparisons_as_makeindex_counts_them() {
        // Counts reported by makeindex 2.17 for keys in these orders.
        assert_eq!(count(&[1]), 0);
        assert_eq!(count(&[1, 2]), 2);
        assert_eq!(count(&[1, 3, 2]), 5);
        assert_eq!(count(&[2, 1, 3]), 4);
        assert_eq!(count(&[3, 4, 1, 2]), 12);
        assert_eq!(count(&[2, 4, 1, 3]), 11);
        assert_eq!(count(&[7, 6, 5, 4, 3, 2, 1]), 18);
        assert_eq!(count(&(1..=10).collect::<Vec<_>>()), 30);
    }

    #[test]
    fn key_classes_order() {
        let o = Order::default();
        assert!(compare_keys(b"~", b"1a", o) < 0);
        assert!(compare_keys(b"1a", b"0", o) < 0);
        assert!(compare_keys(b"10", b"9", o) > 0);
        assert!(compare_keys(b"9", b" a", o) < 0);
        assert!(compare_keys(b"A", b"a", o) < 0);
        assert!(compare_keys(b"a b", b"a-b", o) < 0);
        assert!(compare_keys(b"a\\b", b"AA", o) < 0);
        let g = Order {
            german: true,
            letter: false,
        };
        assert!(compare_keys(b"a", b"A", g) < 0);
        assert!(compare_keys(b"zz", b"1", g) < 0);
    }
}
