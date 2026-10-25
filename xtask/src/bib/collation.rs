//! `cargo xtask bib collation-data`: the collation tables of
//! `retex_bib::collate`.
//!
//! The sources are the Unicode Collation Algorithm's default table (DUCET,
//! `allkeys.txt` of UCA 13.0.0, the version biber's Unicode::Collate
//! uses), the Unicode Character Database 13.0.0 (`UnicodeData.txt`, for
//! the canonical decompositions and combining classes) and the collation
//! tailorings of CLDR 31 (`common/collation/*.xml`). They are downloaded
//! with curl into the corpus cache (or read from `--from DIR`) and checked
//! against their SHA-256. Three files are written to
//! `crates/retex-bib/data/`, in the formats documented in
//! `crates/retex-bib/src/collate/data.rs`:
//!
//! * `collation-ducet.bin`: the DUCET without the characters that have a
//!   canonical decomposition (the collator decomposes its input first),
//!   consecutive code points with consecutive weights stored as runs;
//! * `collation-nfd.bin`: the canonical decompositions and combining
//!   classes;
//! * `collation-tailor.txt`: the collation elements of the tailored
//!   characters of each locale in [`LOCALES`].
//!
//! Tailorings are built from the CLDR rules with the weight allocation
//! that Perl's Unicode::Collate::Locale uses (observed as a black box:
//! inserted primaries fill the gap before a `[before 1]` reset, each `<<`
//! adds one to the secondary weights, a tailored character keeps the case
//! of its own tertiary weight), plus the few entries of [`EXTRA`] and
//! [`OVERRIDES`] where Unicode::Collate::Locale's tables differ from the
//! rules.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::corpus;
use crate::util::{self, Args, Result};

const USAGE: &str = "usage: cargo xtask bib collation-data [--from DIR]

Downloads (or reads from DIR) allkeys.txt (UCA 13.0.0), UnicodeData.txt
(13.0.0) and CLDR 31 collation files, and writes retex-bib's collation
tables to crates/retex-bib/data/.";

/// A source file: its name in the source directory, URL and SHA-256.
struct Source {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const CLDR: &str = "https://raw.githubusercontent.com/unicode-org/cldr/release-31/common/collation";

const SOURCES: &[Source] = &[
    Source {
        name: "allkeys.txt",
        url: "https://www.unicode.org/Public/UCA/13.0.0/allkeys.txt",
        sha256: "a3255d45b7af97f4dc14fb8364d7573b434425e5c58cacf00d16901ce081c78d",
    },
    Source {
        name: "UnicodeData.txt",
        url: "https://www.unicode.org/Public/13.0.0/ucd/UnicodeData.txt",
        sha256: "bdbffbbfc8ad4d3a6d01b5891510458f3d36f7170422af4ea2bed3211a73e8bb",
    },
    Source {
        name: "cldr-31-da.xml",
        url: "da.xml",
        sha256: "dacf96a67fb8503196a10284d70c8b826446483404f74fb31ab93aa3aa921bed",
    },
    Source {
        name: "cldr-31-de.xml",
        url: "de.xml",
        sha256: "81c4992984f284f771c449a761926bf15e90e1f133b47a1a695df8096cb7871e",
    },
    Source {
        name: "cldr-31-sv.xml",
        url: "sv.xml",
        sha256: "337f33cda747e4488fb01dc31400abbabb11b03f80540d83035a183763a1c427",
    },
];

/// A generated tailoring: its name (as Unicode::Collate::Locale names
/// it), the CLDR file and the collation type in it.
struct Locale {
    name: &'static str,
    file: &'static str,
    collation: &'static str,
}

/// The generated tailorings. Unicode::Collate::Locale's `sv` is CLDR's
/// `standard` collation (v and w equal at the primary level), not the
/// default `reformed` one.
const LOCALES: &[Locale] = &[
    Locale {
        name: "da",
        file: "cldr-31-da.xml",
        collation: "standard",
    },
    Locale {
        name: "de__phonebook",
        file: "cldr-31-de.xml",
        collation: "phonebook",
    },
    Locale {
        name: "sv",
        file: "cldr-31-sv.xml",
        collation: "standard",
    },
];

/// Characters that follow the tailoring of another one (with their own
/// tertiary weight) in Unicode::Collate::Locale, though no rule names
/// them: (character, the tailored character it follows).
const EXTRA: &[(char, char)] = &[
    ('\u{1D2D}', 'Æ'), // MODIFIER LETTER CAPITAL AE
    ('\u{1DD4}', 'æ'), // COMBINING LATIN SMALL LETTER AE
    ('\u{1DD9}', 'ð'), // COMBINING LATIN SMALL LETTER ETH
];

/// Collation elements of Unicode::Collate::Locale's tables that differ
/// from what the rules give: (locale, string, elements). In Danish, å and
/// the aa digraphs share one primary weight and are told apart by the
/// tertiary weights of two elements, `aA` included.
const OVERRIDES: &[(&str, &str, &str)] = &[
    ("da", "å", "22FD.0020.0002 0000.0000.0001"),
    ("da", "Å", "22FD.0020.0008 0000.0000.0001"),
    ("da", "aa", "22FD.0020.0002 0000.0000.0007"),
    ("da", "Aa", "22FD.0020.0007 0000.0000.0002"),
    ("da", "aA", "22FD.0020.0007 0000.0000.0008"),
    ("da", "AA", "22FD.0020.0008 0000.0000.0007"),
    // Unicode::Collate::Locale's Danish has ę after ä, as older CLDR
    // versions did.
    ("da", "ę", "22FB.0022.0002"),
    ("da", "Ę", "22FB.0022.0008"),
];

/// Runs the command.
pub fn run(mut args: Args) -> Result<bool> {
    let from = args.value(&["--from"])?.map(PathBuf::from);
    if args.flag("--help") || args.flag("-h") {
        println!("{USAGE}");
        return Ok(true);
    }
    let rest = args.positional()?;
    if !rest.is_empty() {
        return Err(format!("unexpected arguments {rest:?}\n\n{USAGE}"));
    }
    let dir = match from {
        Some(d) => d,
        None => {
            let d = corpus::cache_dir().join("collation-src");
            fetch(&d)?;
            d
        }
    };
    for s in SOURCES {
        let path = dir.join(s.name);
        let digest = sha256(&path)?;
        if digest != s.sha256 {
            return Err(format!(
                "{}: SHA-256 {digest}, expected {}",
                path.display(),
                s.sha256
            ));
        }
    }
    let read = |name: &str| {
        fs::read_to_string(dir.join(name)).map_err(|e| format!("{}: {e}", dir.join(name).display()))
    };
    let ucd = Ucd::parse(&read("UnicodeData.txt")?)?;
    let ducet = Ducet::parse(&read("allkeys.txt")?)?;
    let out = util::workspace_root().join("crates/retex-bib/data");
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;

    let nfd = encode_nfd(&ucd);
    let table = encode_ducet(&ducet, &ucd)?;
    let mut tailor = String::from(
        "# Collation tailorings of retex-bib (generated by `cargo xtask bib collation-data`\n\
         # from CLDR 31 and DUCET 13.0.0; see README.md). One section per locale:\n\
         # `@name` (`upper` if uppercase sorts first), then `code points > elements`.\n",
    );
    for loc in LOCALES {
        let xml = read(loc.file)?;
        let rules = cldr_rules(&xml, loc.collation)
            .ok_or_else(|| format!("{}: no collation {}", loc.file, loc.collation))?;
        let t = tailor_locale(loc.name, &rules, &ducet, &ucd)?;
        tailor.push_str(&t);
    }
    let files: [(&str, &[u8]); 3] = [
        ("collation-ducet.bin", &table),
        ("collation-nfd.bin", &nfd),
        ("collation-tailor.txt", tailor.as_bytes()),
    ];
    for (name, bytes) in files {
        let path = out.join(name);
        fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        println!(
            "wrote {} ({} bytes)",
            util::display_path(&path),
            bytes.len()
        );
    }
    Ok(true)
}

/// The SHA-256 of a file, by `sha256sum`.
fn sha256(path: &Path) -> Result<String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("cannot run sha256sum: {e}"))?;
    let digest = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if !out.status.success() || digest.len() != 64 {
        return Err(format!("sha256sum failed on {}", path.display()));
    }
    Ok(digest)
}

/// Downloads the missing sources into `dir`.
fn fetch(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for s in SOURCES {
        let dest = dir.join(s.name);
        if dest.is_file() && sha256(&dest)? == s.sha256 {
            continue;
        }
        let url = if s.url.starts_with("https://") {
            s.url.to_string()
        } else {
            format!("{CLDR}/{}", s.url)
        };
        println!("fetching {url}");
        let status = Command::new("curl")
            .args(["--silent", "--show-error", "--fail", "--location"])
            .args(["--retry", "3", "-o"])
            .arg(&dest)
            .arg(&url)
            .status()
            .map_err(|e| format!("cannot run curl: {e}"))?;
        if !status.success() {
            let _ = fs::remove_file(&dest);
            return Err(format!("download of {url} failed"));
        }
    }
    Ok(())
}

/// What the collation data needs from the Unicode Character Database.
struct Ucd {
    /// Canonical combining classes (nonzero only).
    ccc: BTreeMap<u32, u8>,
    /// Full canonical decompositions (Hangul syllables excluded).
    decomp: BTreeMap<u32, Vec<u32>>,
}

impl Ucd {
    fn parse(text: &str) -> Result<Ucd> {
        let mut ccc = BTreeMap::new();
        let mut single = BTreeMap::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split(';').collect();
            if f.len() < 6 {
                continue;
            }
            let cp = hex(f[0])?;
            let class: u8 = f[3].parse().map_err(|_| format!("bad class in {line}"))?;
            if class != 0 {
                ccc.insert(cp, class);
            }
            if !f[5].is_empty() && !f[5].starts_with('<') {
                let d = f[5].split(' ').map(hex).collect::<Result<Vec<u32>>>()?;
                single.insert(cp, d);
            }
        }
        fn expand(cp: u32, single: &BTreeMap<u32, Vec<u32>>, out: &mut Vec<u32>) {
            match single.get(&cp) {
                Some(d) => d.iter().for_each(|&c| expand(c, single, out)),
                None => out.push(cp),
            }
        }
        let decomp = single
            .keys()
            .map(|&cp| {
                let mut v = Vec::new();
                expand(cp, &single, &mut v);
                (cp, v)
            })
            .collect();
        Ok(Ucd { ccc, decomp })
    }

    /// The canonical decomposition of `s` (NFD, Hangul syllables
    /// included), as code points.
    fn nfd(&self, s: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for c in s.chars() {
            let cp = c as u32;
            if (0xAC00..0xAC00 + 11172).contains(&cp) {
                let i = cp - 0xAC00;
                out.push(0x1100 + i / 588);
                out.push(0x1161 + (i % 588) / 28);
                if !i.is_multiple_of(28) {
                    out.push(0x11A7 + i % 28);
                }
            } else if let Some(d) = self.decomp.get(&cp) {
                out.extend_from_slice(d);
            } else {
                out.push(cp);
            }
        }
        // Canonical ordering: a stable sort of each run of non-starters.
        let class = |c: &u32| self.ccc.get(c).copied().unwrap_or(0);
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
}

fn hex(s: &str) -> Result<u32> {
    u32::from_str_radix(s.trim(), 16).map_err(|_| format!("bad code point {s:?}"))
}

/// A collation element: primary, secondary, tertiary, variable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ce {
    p: u16,
    s: u16,
    t: u16,
    variable: bool,
}

impl Ce {
    fn text(&self) -> String {
        format!(
            "{}{:04X}.{:04X}.{:04X}",
            if self.variable { "*" } else { "" },
            self.p,
            self.s,
            self.t
        )
    }

    fn parse(s: &str) -> Result<Ce> {
        let (variable, s) = match s.strip_prefix('*') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let w: Vec<u16> = s
            .split('.')
            .map(|x| u16::from_str_radix(x, 16).map_err(|_| format!("bad weight {x:?}")))
            .collect::<Result<_>>()?;
        if w.len() != 3 {
            return Err(format!("bad collation element {s:?}"));
        }
        Ok(Ce {
            p: w[0],
            s: w[1],
            t: w[2],
            variable,
        })
    }
}

/// The DUCET: single code points and contractions.
struct Ducet {
    entries: BTreeMap<Vec<u32>, Vec<Ce>>,
}

impl Ducet {
    fn parse(text: &str) -> Result<Ducet> {
        let mut entries = BTreeMap::new();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('@') {
                continue;
            }
            let (k, v) = line
                .split_once(';')
                .ok_or_else(|| format!("bad allkeys line {line:?}"))?;
            let cps = k
                .split_whitespace()
                .map(hex)
                .collect::<Result<Vec<u32>>>()?;
            let mut ces = Vec::new();
            for part in v.split('[').skip(1) {
                let part = part.trim().trim_end_matches(']');
                let (variable, w) = match part.as_bytes().first() {
                    Some(b'*') => (true, &part[1..]),
                    Some(b'.') => (false, &part[1..]),
                    _ => return Err(format!("bad element in {line:?}")),
                };
                let mut ce = Ce::parse(w)?;
                ce.variable = variable;
                ces.push(ce);
            }
            entries.insert(cps, ces);
        }
        Ok(Ducet { entries })
    }

    /// The elements of a canonically decomposed string, by longest
    /// contiguous match (enough for the reset strings of tailorings).
    fn ces(&self, cps: &[u32]) -> Result<Vec<Ce>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < cps.len() {
            let mut n = (cps.len() - i).min(3);
            loop {
                if let Some(ces) = self.entries.get(&cps[i..i + n]) {
                    out.extend_from_slice(ces);
                    i += n;
                    break;
                }
                if n == 1 {
                    return Err(format!("no collation element for U+{:04X}", cps[i]));
                }
                n -= 1;
            }
        }
        Ok(out)
    }
}

fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// `collation-nfd.bin`.
fn encode_nfd(ucd: &Ucd) -> Vec<u8> {
    let mut out = b"RXNF\x01".to_vec();
    let mut runs: Vec<(u32, u32, u8)> = Vec::new();
    for (&cp, &c) in &ucd.ccc {
        match runs.last_mut() {
            Some((start, len, class)) if *start + *len == cp && *class == c => *len += 1,
            _ => runs.push((cp, 1, c)),
        }
    }
    varint(&mut out, runs.len() as u32);
    let mut next = 0;
    for (start, len, class) in runs {
        varint(&mut out, start - next);
        varint(&mut out, len);
        out.push(class);
        next = start + len;
    }
    varint(&mut out, ucd.decomp.len() as u32);
    let mut next = 0;
    for (&cp, d) in &ucd.decomp {
        varint(&mut out, cp - next);
        out.push(d.len() as u8);
        for &c in d {
            varint(&mut out, c);
        }
        next = cp + 1;
    }
    out
}

/// `collation-ducet.bin`.
fn encode_ducet(ducet: &Ducet, ucd: &Ucd) -> Result<Vec<u8>> {
    let decomposable = |cps: &[u32]| cps.iter().any(|c| ucd.decomp.contains_key(c));
    let kept: Vec<(&Vec<u32>, &Vec<Ce>)> = ducet
        .entries
        .iter()
        .filter(|(k, _)| !decomposable(k))
        .collect();
    // The (secondary, tertiary, variable) table, most frequent first.
    let mut freq: HashMap<(u16, u16, bool), usize> = HashMap::new();
    for (_, ces) in &kept {
        for ce in ces.iter() {
            *freq.entry((ce.s, ce.t, ce.variable)).or_default() += 1;
        }
    }
    let mut weights: Vec<(u16, u16, bool)> = freq.keys().copied().collect();
    weights.sort_by_key(|w| (std::cmp::Reverse(freq[w]), *w));
    let index: HashMap<(u16, u16, bool), u32> = weights
        .iter()
        .enumerate()
        .map(|(i, w)| (*w, i as u32))
        .collect();
    let put_ces = |out: &mut Vec<u8>, ces: &[Ce]| {
        for ce in ces {
            out.extend_from_slice(&ce.p.to_be_bytes());
            varint(out, index[&(ce.s, ce.t, ce.variable)]);
        }
    };

    let mut out = b"RXUC\x01".to_vec();
    varint(&mut out, weights.len() as u32);
    for &(s, t, variable) in &weights {
        varint(&mut out, u32::from(s));
        out.push(t as u8);
        out.push(u8::from(variable));
    }
    // Runs of single code points.
    let singles: Vec<(u32, &Vec<Ce>)> = kept
        .iter()
        .filter(|(k, _)| k.len() == 1)
        .map(|(k, v)| (k[0], *v))
        .collect();
    struct Run<'a> {
        start: u32,
        len: u32,
        step: u16,
        ces: &'a [Ce],
    }
    let mut runs: Vec<Run> = Vec::new();
    for &(cp, ces) in &singles {
        if ces.len() > 31 {
            return Err(format!("U+{cp:04X}: too many collation elements"));
        }
        if let Some(r) = runs.last_mut()
            && r.start + r.len == cp
            && ces.len() == 1
            && r.ces.len() == 1
        {
            let (a, b) = (r.ces[0], ces[0]);
            let same = a.s == b.s && a.t == b.t && a.variable == b.variable;
            let d = b.p.wrapping_sub(a.p);
            if same && r.len == 1 && d <= 1 && a.p != 0 {
                r.step = d;
                r.len = 2;
                continue;
            }
            if same && r.len > 1 && u32::from(d) == u32::from(r.step) * r.len && a.p != 0 {
                r.len += 1;
                continue;
            }
        }
        runs.push(Run {
            start: cp,
            len: 1,
            step: 0,
            ces,
        });
    }
    varint(&mut out, runs.len() as u32);
    let mut next = 0;
    for r in &runs {
        varint(&mut out, r.start - next);
        varint(
            &mut out,
            (r.len - 1) << 6 | u32::from(r.step) << 5 | r.ces.len() as u32,
        );
        put_ces(&mut out, r.ces);
        next = r.start + r.len;
    }
    // Contractions.
    let contractions: Vec<_> = kept.iter().filter(|(k, _)| k.len() > 1).collect();
    varint(&mut out, contractions.len() as u32);
    for (k, ces) in contractions {
        out.push(k.len() as u8);
        for &c in k.iter() {
            varint(&mut out, c);
        }
        out.push(ces.len() as u8);
        put_ces(&mut out, ces);
    }
    Ok(out)
}

/// The rules of the collation `kind` of a CLDR collation file (without
/// `alt` variants), comments removed.
fn cldr_rules(xml: &str, kind: &str) -> Option<String> {
    let open = format!("<collation type=\"{kind}\">");
    let start = xml.find(&open)? + open.len();
    let body = &xml[start..start + xml[start..].find("</collation>")?];
    let cr = body.find("<![CDATA[")? + 9;
    let text = &body[cr..cr + body[cr..].find("]]>")?];
    Some(
        text.lines()
            .map(|l| l.split('#').next().unwrap_or("").trim())
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// A token of the rule syntax.
#[derive(Debug, PartialEq)]
enum Tok {
    Reset { before: bool },
    Rel(u8),
    Text(String),
    Expand,
    Option(String),
}

fn tokenize(rules: &str) -> Result<Vec<Tok>> {
    let mut toks = Vec::new();
    let mut chars = rules.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '&' => {
                let mut before = false;
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&'[') {
                    let opt: String = chars.by_ref().take_while(|&c| c != ']').collect();
                    if opt != "[before 1" {
                        return Err(format!("unsupported reset option {opt}]"));
                    }
                    before = true;
                }
                toks.push(Tok::Reset { before });
            }
            '[' => {
                let opt: String = chars.by_ref().take_while(|&c| c != ']').collect();
                toks.push(Tok::Option(opt));
            }
            '<' => {
                let mut n = 1;
                while chars.peek() == Some(&'<') {
                    chars.next();
                    n += 1;
                }
                if n > 3 {
                    return Err("quaternary relations are not supported".into());
                }
                toks.push(Tok::Rel(n));
            }
            '=' => toks.push(Tok::Rel(4)),
            '/' => toks.push(Tok::Expand),
            '|' | '\'' | '\\' | '*' => return Err(format!("unsupported rule syntax {c:?}")),
            c => {
                let mut s = c.to_string();
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || "&<=/|[".contains(n) {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                toks.push(Tok::Text(s));
            }
        }
    }
    Ok(toks)
}

/// Tertiary weight of a tailored character: the case of its own first
/// element (the compatibility variants 0004 and 000A count as lowercase
/// and uppercase).
fn case_tertiary(ces: &[Ce]) -> u16 {
    match ces.first().map_or(2, |c| c.t) {
        0x4 => 0x2,
        0xA => 0x8,
        t => t,
    }
}

/// Builds the section of `collation-tailor.txt` of one locale.
fn tailor_locale(name: &str, rules: &str, ducet: &Ducet, ucd: &Ucd) -> Result<String> {
    let toks = tokenize(rules)?;
    let mut upper = false;
    let mut table: BTreeMap<Vec<u32>, Vec<Ce>> = BTreeMap::new();
    let lookup = |table: &BTreeMap<Vec<u32>, Vec<Ce>>, cps: &[u32]| -> Result<Vec<Ce>> {
        if let Some(ces) = table.get(cps) {
            return Ok(ces.clone());
        }
        ducet.ces(cps)
    };
    let used: HashSet<u16> = ducet
        .entries
        .values()
        .flat_map(|ces| ces.iter().map(|c| c.p))
        .collect();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Option(o) if o == "caseFirst upper" => {
                upper = true;
                i += 1;
                continue;
            }
            Tok::Reset { .. } => {}
            t => return Err(format!("{name}: unexpected {t:?}")),
        }
        let Tok::Reset { before } = toks[i] else {
            unreachable!()
        };
        let Some(Tok::Text(reset)) = toks.get(i + 1) else {
            return Err(format!("{name}: reset without text"));
        };
        i += 2;
        // The chain up to the next reset.
        let mut items: Vec<(u8, String, Option<String>)> = Vec::new();
        while let Some(Tok::Rel(level)) = toks.get(i) {
            let Some(Tok::Text(s)) = toks.get(i + 1) else {
                return Err(format!("{name}: relation without text"));
            };
            i += 2;
            let mut expansion = None;
            if toks.get(i) == Some(&Tok::Expand) {
                let Some(Tok::Text(e)) = toks.get(i + 1) else {
                    return Err(format!("{name}: expansion without text"));
                };
                expansion = Some(e.clone());
                i += 2;
            }
            items.push((*level, s.clone(), expansion));
        }
        let reset_ces = lookup(&table, &ucd.nfd(reset))?;
        let mut prev: Vec<Ce> = reset_ces.clone();
        let mut next_primary = 0;
        if before {
            let primaries = items.iter().filter(|(l, _, _)| *l == 1).count() as u16;
            let anchor = reset_ces.first().map_or(0, |c| c.p);
            next_primary = anchor - primaries;
            for p in next_primary..anchor {
                if used.contains(&p) {
                    return Err(format!("{name}: primary {p:04X} is not free"));
                }
            }
        }
        for (level, s, expansion) in items {
            let cps = ucd.nfd(&s);
            let own = ducet.ces(&cps).unwrap_or_default();
            let t = case_tertiary(&own);
            let mut ces: Vec<Ce> = match level {
                1 => {
                    if !before {
                        return Err(format!("{name}: primary relation after a plain reset"));
                    }
                    let p = next_primary;
                    next_primary += 1;
                    vec![Ce {
                        p,
                        s: 0x20,
                        t,
                        variable: false,
                    }]
                }
                2 => prev
                    .iter()
                    .map(|c| Ce {
                        s: c.s + 1,
                        t,
                        ..*c
                    })
                    .collect(),
                3 => prev.iter().map(|c| Ce { t, ..*c }).collect(),
                _ => prev.clone(),
            };
            let mut base = prev.clone();
            if let Some(e) = &expansion {
                let extra = ducet.ces(&ucd.nfd(e))?;
                ces.extend_from_slice(&extra);
                base.extend_from_slice(&extra);
            }
            if level == 3 && ces == base {
                for c in &mut ces {
                    c.t += 1;
                }
            }
            table.insert(cps, ces.clone());
            if expansion.is_some() {
                ces.truncate(ces.len() - ducet.ces(&ucd.nfd(expansion.as_deref().unwrap()))?.len());
            }
            prev = ces;
        }
    }
    for &(extra, base) in EXTRA {
        let key = ucd.nfd(&base.to_string());
        if let Some(ces) = table.get(&key).cloned() {
            let own = ducet.ces(&[extra as u32])?;
            let t = case_tertiary(&own);
            let ces = ces.iter().map(|c| Ce { t, ..*c }).collect();
            table.insert(vec![extra as u32], ces);
        }
    }
    for &(loc, s, ces) in OVERRIDES {
        if loc == name {
            let ces = ces.split(' ').map(Ce::parse).collect::<Result<Vec<_>>>()?;
            table.insert(ucd.nfd(s), ces);
        }
    }
    let mut out = format!("@{name}{}\n", if upper { " upper" } else { "" });
    for (cps, ces) in &table {
        let k: Vec<String> = cps.iter().map(|c| format!("{c:04X}")).collect();
        let v: Vec<String> = ces.iter().map(Ce::text).collect();
        out.push_str(&format!("{} > {}\n", k.join(" "), v.join(" ")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_tokenize() {
        let t = tokenize("&[before 1]ǀ<å<<<Å\n&t<<<þ/h").unwrap();
        assert_eq!(t[0], Tok::Reset { before: true });
        assert_eq!(t[1], Tok::Text("ǀ".into()));
        assert_eq!(t[2], Tok::Rel(1));
        assert_eq!(t[5], Tok::Text("Å".into()));
        assert_eq!(t[9], Tok::Text("þ".into()));
        assert_eq!(t[10], Tok::Expand);
    }

    #[test]
    fn case_of_compatibility_variants() {
        let ce = |t| Ce {
            p: 1,
            s: 0x20,
            t,
            variable: false,
        };
        assert_eq!(case_tertiary(&[ce(0x4)]), 0x2);
        assert_eq!(case_tertiary(&[ce(0xA)]), 0x8);
        assert_eq!(case_tertiary(&[ce(0x14)]), 0x14);
    }
}
