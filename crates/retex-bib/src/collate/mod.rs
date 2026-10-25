//! The Unicode Collation Algorithm (UTS #10), as biber uses it through
//! Perl's `Unicode::Collate::Locale`: the DUCET of Unicode 13.0.0 and the
//! CLDR tailorings of a few locales (see [`data`] and `data/README.md`).
//!
//! The input is decomposed canonically (NFD), mapped to collation
//! elements (tailored entries first, then the DUCET's contractions, by
//! longest match, then single characters, then the implicit weights of
//! unlisted characters), and the sort key is built level by level.

mod data;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

use data::{Ce, Ducet, Nfd, Tailoring};

/// How variable elements (spaces, punctuation, symbols) weigh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variable {
    /// Like letters (biber's default).
    NonIgnorable,
    /// Ignored at the first three levels, counted at the fourth.
    Shifted,
}

/// Options of a collator, with biber's defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The number of levels compared (1 to 4): base letters, accents,
    /// case, then the rest.
    pub level: u8,
    /// How variable elements weigh.
    pub variable: Variable,
    /// Upper case before lower case (biber's `sortupper`, on by
    /// default).
    pub upper_before_lower: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            level: 4,
            variable: Variable::NonIgnorable,
            upper_before_lower: true,
        }
    }
}

struct Tables {
    ducet: Ducet,
    nfd: Nfd,
    tailorings: HashMap<String, Tailoring>,
    /// Canonical compositions of pairs.
    compose: HashMap<(u32, u32), u32>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let nfd = data::nfd();
        let compose = compositions(&nfd);
        Tables {
            ducet: data::ducet(),
            nfd,
            tailorings: data::tailorings(),
            compose,
        }
    })
}

/// The pairs that compose canonically: each composite's decomposition
/// one level deep, but singletons, decompositions starting with a
/// combining character and the composition exclusions.
fn compositions(nfd: &Nfd) -> HashMap<(u32, u32), u32> {
    let excluded = |c: u32| {
        matches!(c,
            0x0958..=0x095F | 0x09DC | 0x09DD | 0x09DF | 0x0A33 | 0x0A36 | 0x0A59..=0x0A5B
            | 0x0A5E | 0x0B5C | 0x0B5D | 0x0F43 | 0x0F4D | 0x0F52 | 0x0F57 | 0x0F5C | 0x0F69
            | 0x0F76 | 0x0F78 | 0x0F93 | 0x0F9D | 0x0FA2 | 0x0FA7 | 0x0FAC | 0x0FB9 | 0xFB1D
            | 0xFB1F | 0xFB2A..=0xFB36 | 0xFB38..=0xFB3C | 0xFB3E | 0xFB40 | 0xFB41 | 0xFB43
            | 0xFB44 | 0xFB46..=0xFB4E | 0x2ADC | 0x1D15E..=0x1D164 | 0x1D1BB..=0x1D1C0
            | 0x0344 | 0x0F73 | 0x0F75 | 0x0F81)
    };
    let by_full: HashMap<&[u32], u32> = nfd
        .decomp
        .iter()
        .filter(|(c, d)| d.len() > 1 && !excluded(**c))
        .map(|(c, d)| (d.as_slice(), *c))
        .collect();
    let mut out = HashMap::new();
    for (&c, d) in &nfd.decomp {
        if d.len() < 2 || excluded(c) || nfd.ccc.contains_key(&d[0]) {
            continue;
        }
        let last = d[d.len() - 1];
        let first = if d.len() == 2 {
            Some(d[0])
        } else {
            by_full.get(&d[..d.len() - 1]).copied()
        };
        // Singleton decompositions (Å the angstrom sign to Å) share
        // the full decomposition of the character they stand for, which
        // has the lower code point.
        if let Some(f) = first {
            let slot = out.entry((f, last)).or_insert(c);
            *slot = (*slot).min(c);
        }
    }
    out
}

/// The canonical decomposition of `s` (NFD).
pub(crate) fn nfd(s: &str) -> String {
    let c = Collator {
        tailoring: None,
        options: Options::default(),
    };
    c.decompose(s)
        .into_iter()
        .filter_map(char::from_u32)
        .collect()
}

/// The canonical composition of `s` (NFC).
pub(crate) fn nfc(s: &str) -> String {
    let t = tables();
    let ccc = |c: u32| t.nfd.ccc.get(&c).copied().unwrap_or(0);
    let d: Vec<u32> = nfd(s).chars().map(|c| c as u32).collect();
    let mut out: Vec<u32> = Vec::with_capacity(d.len());
    let mut starter: Option<usize> = None;
    let mut last_class: i32 = -1;
    for &c in &d {
        let class = ccc(c);
        if let Some(si) = starter {
            let blocked = last_class != -1 && (last_class == 0 || last_class >= i32::from(class));
            let s = out[si];
            let composed = hangul_compose(s, c).or_else(|| t.compose.get(&(s, c)).copied());
            if !blocked && let Some(x) = composed {
                out[si] = x;
                continue;
            }
        }
        if class == 0 {
            starter = Some(out.len());
            last_class = -1;
        } else {
            last_class = i32::from(class);
        }
        out.push(c);
    }
    out.into_iter().filter_map(char::from_u32).collect()
}

fn hangul_compose(a: u32, b: u32) -> Option<u32> {
    if (0x1100..0x1113).contains(&a) && (0x1161..0x1176).contains(&b) {
        return Some(0xAC00 + ((a - 0x1100) * 21 + (b - 0x1161)) * 28);
    }
    if (0xAC00..0xAC00 + 11172).contains(&a)
        && (a - 0xAC00).is_multiple_of(28)
        && (0x11A8..0x11C3).contains(&b)
    {
        return Some(a + b - 0x11A7);
    }
    None
}

/// The tailoring of a locale as biber names them (`da_DK`, `sv-SE`,
/// babel's `danish`...), as `Unicode::Collate::Locale` resolves it:
/// `None` for the root collation.
pub fn tailoring_name(locale: &str) -> Option<&'static str> {
    let l = locale.to_ascii_lowercase().replace('-', "_");
    let lang = match l.as_str() {
        "danish" => "da",
        "swedish" => "sv",
        _ => l.split('_').next().unwrap_or(""),
    };
    match (lang, l.as_str()) {
        (_, "de__phonebook") => Some("de__phonebook"),
        ("da", _) => Some("da"),
        ("sv", _) => Some("sv"),
        _ => None,
    }
}

/// A collator for one locale and set of options.
pub struct Collator {
    tailoring: Option<&'static Tailoring>,
    options: Options,
}

/// A sort key: the weights of each level, separated by zeros.
pub type SortKey = Vec<u16>;

impl Collator {
    /// A collator for `locale` (the root collation if there is no
    /// tailoring for it).
    pub fn new(locale: &str, options: &Options) -> Collator {
        let t = tables();
        Collator {
            tailoring: tailoring_name(locale).and_then(|n| t.tailorings.get(n)),
            options: options.clone(),
        }
    }

    /// Canonical decomposition, Hangul included, then canonical
    /// reordering.
    fn decompose(&self, s: &str) -> Vec<u32> {
        let t = tables();
        let mut out = Vec::with_capacity(s.len());
        for c in s.chars() {
            let cp = c as u32;
            if (0xAC00..0xAC00 + 11172).contains(&cp) {
                let i = cp - 0xAC00;
                out.push(0x1100 + i / 588);
                out.push(0x1161 + (i % 588) / 28);
                if !i.is_multiple_of(28) {
                    out.push(0x11A7 + i % 28);
                }
            } else if let Some(d) = t.nfd.decomp.get(&cp) {
                out.extend_from_slice(d);
            } else {
                out.push(cp);
            }
        }
        let class = |c: &u32| t.nfd.ccc.get(c).copied().unwrap_or(0);
        let mut i = 0;
        while i < out.len() {
            if class(&out[i]) == 0 {
                i += 1;
                continue;
            }
            let start = i;
            while i < out.len() && class(&out[i]) != 0 {
                i += 1;
            }
            out[start..i].sort_by_key(class);
        }
        out
    }

    fn lookup(&self, cps: &[u32]) -> Option<&'static [Ce]> {
        let t = tables();
        if let Some(tl) = self.tailoring
            && let Some(ces) = tl.entries.get(cps)
        {
            return Some(ces);
        }
        if cps.len() == 1 {
            t.ducet.singles.get(&cps[0]).map(Vec::as_slice)
        } else {
            t.ducet.contractions.get(cps).map(Vec::as_slice)
        }
    }

    /// The collation elements of a decomposed string, each with its
    /// fourth-level weight under non-ignorable weighting (the code point
    /// for implicit weights, else 0).
    fn elements(&self, cps: &[u32]) -> Vec<(Ce, u16)> {
        let t = tables();
        let ccc = |c: u32| t.nfd.ccc.get(&c).copied().unwrap_or(0);
        let max_len = t.ducet.max_len.max(3);
        let mut cps = cps.to_vec();
        let mut out = Vec::new();
        let mut i = 0;
        while i < cps.len() {
            // The longest contiguous match.
            let mut len = (cps.len() - i).min(max_len);
            let mut found = None;
            while len >= 1 {
                if let Some(ces) = self.lookup(&cps[i..i + len]) {
                    found = Some(ces);
                    break;
                }
                len -= 1;
            }
            let Some(mut ces) = found else {
                let cp = cps[i];
                let (a, b) = implicit(cp);
                let l4 = cp as u16;
                out.push((
                    Ce {
                        p: a,
                        s: 0x20,
                        t: 0x2,
                        variable: false,
                    },
                    l4,
                ));
                out.push((
                    Ce {
                        p: b,
                        s: 0,
                        t: 0,
                        variable: false,
                    },
                    l4,
                ));
                i += 1;
                continue;
            };
            // Discontiguous matches: unblocked non-starters that extend
            // the match.
            let mut matched: Vec<u32> = cps[i..i + len].to_vec();
            let mut j = i + len;
            let mut last_class = 0u8;
            while j < cps.len() {
                let c = ccc(cps[j]);
                if c == 0 {
                    break;
                }
                if c > last_class {
                    let mut candidate = matched.clone();
                    candidate.push(cps[j]);
                    if let Some(more) = self.lookup(&candidate) {
                        ces = more;
                        matched = candidate;
                        cps.remove(j);
                        continue;
                    }
                }
                last_class = c;
                j += 1;
            }
            out.extend(ces.iter().map(|&c| (c, 0)));
            i += len;
        }
        out
    }

    /// The sort key of `s`.
    pub fn sort_key(&self, s: &str) -> SortKey {
        let levels = self.levels(s);
        let mut key = Vec::new();
        for (n, l) in levels.iter().enumerate() {
            if n > 0 {
                key.push(0);
            }
            key.extend_from_slice(l);
        }
        key
    }

    /// The weights of each level (up to the collator's level).
    fn levels(&self, s: &str) -> Vec<Vec<u16>> {
        let cps = self.decompose(s);
        let els = self.elements(&cps);
        let n = usize::from(self.options.level.clamp(1, 4));
        let mut levels = vec![Vec::new(); n];
        let mut after_variable = false;
        for (ce, l4) in els {
            let (w, w4) = match self.options.variable {
                Variable::NonIgnorable => ([ce.p, ce.s, ce.t], l4),
                Variable::Shifted => {
                    if ce.variable {
                        after_variable = true;
                        ([0, 0, 0], ce.p)
                    } else if ce.p == 0 && after_variable {
                        ([0, 0, 0], 0)
                    } else {
                        after_variable = false;
                        let w4 = if ce.p == 0 && ce.s == 0 && ce.t == 0 {
                            0
                        } else {
                            0xFFFF
                        };
                        ([ce.p, ce.s, ce.t], w4)
                    }
                }
            };
            let ws = [w[0], w[1], self.case(w[2]), w4];
            for (k, level) in levels.iter_mut().enumerate() {
                if ws[k] != 0 {
                    level.push(ws[k]);
                }
            }
        }
        levels
    }

    /// The tertiary weight, upper and lower case swapped for
    /// `upper_before_lower`.
    fn case(&self, t: u16) -> u16 {
        if !self.options.upper_before_lower {
            return t;
        }
        match t {
            0x2..=0x6 => t + 6,
            0x8..=0xC => t - 6,
            _ => t,
        }
    }

    /// Compares two strings.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        self.sort_key(a).cmp(&self.sort_key(b))
    }

    /// The key as `Unicode::Collate`'s `viewSortKey` writes it
    /// (`[1FA2 | | |]` at level 1, `[1FA2 | 0020 | 0002 | |]` at level 4).
    pub fn view_sort_key(&self, s: &str) -> String {
        let levels = self.levels(s);
        let slots = levels.len().max(3);
        let parts: Vec<String> = (0..slots)
            .map(|k| match levels.get(k).filter(|l| !l.is_empty()) {
                Some(l) => {
                    let ws: Vec<String> = l.iter().map(|w| format!("{w:04X}")).collect();
                    format!("{} |", ws.join(" "))
                }
                None => "|".to_owned(),
            })
            .collect();
        format!("[{}]", parts.join(" "))
    }
}

/// The implicit weights of a character the table does not list (UCA
/// 13.0: Han, Tangut, Nushu, Khitan, then the rest).
fn implicit(cp: u32) -> (u16, u16) {
    let core_han = (0x4E00..=0x9FFC).contains(&cp)
        || matches!(
            cp,
            0xFA0E
                | 0xFA0F
                | 0xFA11
                | 0xFA13
                | 0xFA14
                | 0xFA1F
                | 0xFA21
                | 0xFA23
                | 0xFA24
                | 0xFA27
                | 0xFA28
                | 0xFA29
        );
    let other_han = (0x3400..=0x4DBF).contains(&cp)
        || (0x20000..=0x2A6DD).contains(&cp)
        || (0x2A700..=0x2B734).contains(&cp)
        || (0x2B740..=0x2B81D).contains(&cp)
        || (0x2B820..=0x2CEA1).contains(&cp)
        || (0x2CEB0..=0x2EBE0).contains(&cp)
        || (0x30000..=0x3134A).contains(&cp);
    let (base, offset) = if core_han {
        (0xFB40, cp)
    } else if other_han {
        (0xFB80, cp)
    } else if (0x17000..=0x18AFF).contains(&cp) || (0x18D00..=0x18D8F).contains(&cp) {
        return (0xFB00, ((cp - 0x17000) | 0x8000) as u16);
    } else if (0x1B170..=0x1B2FF).contains(&cp) {
        return (0xFB01, ((cp - 0x1B170) | 0x8000) as u16);
    } else if (0x18B00..=0x18CFF).contains(&cp) {
        return (0xFB02, ((cp - 0x18B00) | 0x8000) as u16);
    } else {
        (0xFBC0, cp)
    };
    (
        (base + (offset >> 15)) as u16,
        ((offset & 0x7FFF) | 0x8000) as u16,
    )
}

#[cfg(test)]
mod tests;
