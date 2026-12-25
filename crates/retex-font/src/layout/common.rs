//! Structures shared by `GSUB` and `GPOS` (OpenType spec, "OpenType Layout
//! Common Table Formats"): the script, feature and lookup lists, coverage
//! tables, class definitions and (chained) contextual rules.

use crate::Error;
use crate::reader::Reader;
use crate::sfnt::Tag;

/// A coverage table: the set of glyphs a subtable applies to, each with
/// a coverage index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Coverage {
    /// Format 1: a sorted glyph list; the index is the position.
    List(Vec<u16>),
    /// Format 2: `(start, end, start coverage index)` ranges, in order and
    /// apart.
    Ranges(Vec<(u16, u16, u16)>),
    /// Format 1, in a font that does not sort the list (as the
    /// specification asks).
    UnsortedList(Vec<u16>),
    /// Format 2, in a font whose ranges are out of order or overlap.
    UnsortedRanges(Vec<(u16, u16, u16)>),
}

impl Default for Coverage {
    fn default() -> Self {
        Coverage::List(Vec::new())
    }
}

impl Coverage {
    /// Parses a coverage table at `offset` of `data`.
    pub fn parse(data: &[u8], offset: usize) -> Result<Coverage, Error> {
        let mut r = Reader::at(data, offset)?;
        let format = r.u16()?;
        let n = r.u16()? as usize;
        match format {
            1 => {
                let mut v = Vec::with_capacity(n);
                crate::reader::charge(n)?;
                for _ in 0..n {
                    v.push(r.u16()?);
                }
                Ok(if v.is_sorted() {
                    Coverage::List(v)
                } else {
                    Coverage::UnsortedList(v)
                })
            }
            2 => {
                let mut v = Vec::with_capacity(n);
                crate::reader::charge(n)?;
                for _ in 0..n {
                    v.push((r.u16()?, r.u16()?, r.u16()?));
                }
                let sorted =
                    v.iter().all(|&(s, e, _)| s <= e) && v.windows(2).all(|w| w[0].1 < w[1].0);
                Ok(if sorted {
                    Coverage::Ranges(v)
                } else {
                    Coverage::UnsortedRanges(v)
                })
            }
            _ => Err(Error::Malformed("unknown coverage format")),
        }
    }

    /// The coverage index of glyph `g`, if covered.
    pub fn get(&self, g: u16) -> Option<u16> {
        match self {
            Coverage::List(v) => v.binary_search(&g).ok().map(|i| i as u16),
            Coverage::Ranges(v) => {
                let i = v.partition_point(|&(_, end, _)| end < g);
                match v.get(i) {
                    Some(&(s, _, idx)) if s <= g => Some(idx.wrapping_add(g - s)),
                    _ => None,
                }
            }
            Coverage::UnsortedList(v) => match v.binary_search(&g) {
                Ok(i) => Some(i as u16),
                Err(_) => v.iter().position(|&x| x == g).map(|i| i as u16),
            },
            Coverage::UnsortedRanges(v) => {
                let i = v.partition_point(|&(_, end, _)| end < g);
                match v.get(i) {
                    Some(&(s, e, idx)) if s <= g && g <= e => Some(idx.wrapping_add(g - s)),
                    _ => v
                        .iter()
                        .find(|&&(s, e, _)| s <= g && g <= e)
                        .map(|&(s, _, idx)| idx.wrapping_add(g - s)),
                }
            }
        }
    }

    /// All covered glyphs, in coverage-index order.
    pub fn glyphs(&self) -> Vec<u16> {
        match self {
            Coverage::List(v) | Coverage::UnsortedList(v) => v.clone(),
            Coverage::Ranges(v) | Coverage::UnsortedRanges(v) => {
                let mut out = Vec::new();
                for &(s, e, _) in v {
                    // A malformed table could list overlapping ranges
                    // many times; no font has more than 65536 glyphs.
                    if s <= e && out.len() <= 0x10000 {
                        out.extend(s..=e);
                    }
                }
                out
            }
        }
    }
}

/// A class definition table: maps glyphs to classes (default 0).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ClassDef {
    /// No table: every glyph is in class 0.
    #[default]
    Empty,
    /// Format 1: classes of consecutive glyphs from `start`.
    Array {
        /// The first glyph.
        start: u16,
        /// One class per glyph.
        classes: Vec<u16>,
    },
    /// Format 2: `(start, end, class)` ranges.
    Ranges(Vec<(u16, u16, u16)>),
}

impl ClassDef {
    /// The class definition at `base + off`; a null offset (0) is an
    /// empty definition (every glyph in class 0), as the OpenType
    /// specification allows for context subtables.
    pub fn parse_at(data: &[u8], base: usize, off: u16) -> Result<ClassDef, Error> {
        if off == 0 {
            Ok(ClassDef::Empty)
        } else {
            ClassDef::parse(data, base + off as usize)
        }
    }

    /// Parses a class definition table at `offset` of `data`; offset 0
    /// means no table.
    pub fn parse(data: &[u8], offset: usize) -> Result<ClassDef, Error> {
        if offset == 0 {
            return Ok(ClassDef::Empty);
        }
        let mut r = Reader::at(data, offset)?;
        match r.u16()? {
            1 => {
                let start = r.u16()?;
                let n = r.u16()? as usize;
                let mut classes = Vec::with_capacity(n);
                crate::reader::charge(n)?;
                for _ in 0..n {
                    classes.push(r.u16()?);
                }
                Ok(ClassDef::Array { start, classes })
            }
            2 => {
                let n = r.u16()? as usize;
                let mut v = Vec::with_capacity(n);
                crate::reader::charge(n)?;
                for _ in 0..n {
                    v.push((r.u16()?, r.u16()?, r.u16()?));
                }
                Ok(ClassDef::Ranges(v))
            }
            _ => Err(Error::Malformed("unknown class definition format")),
        }
    }

    /// The class of glyph `g`.
    pub fn get(&self, g: u16) -> u16 {
        match self {
            ClassDef::Empty => 0,
            ClassDef::Array { start, classes } => g
                .checked_sub(*start)
                .and_then(|i| classes.get(i as usize))
                .copied()
                .unwrap_or(0),
            ClassDef::Ranges(v) => {
                let i = v.partition_point(|&(_, end, _)| end < g);
                match v.get(i) {
                    Some(&(s, e, c)) if s <= g && g <= e => c,
                    _ => 0,
                }
            }
        }
    }
}

/// A language system: the features enabled for a script/language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LangSys {
    /// The required feature index, if any.
    pub required: Option<u16>,
    /// Indices into the feature list.
    pub features: Vec<u16>,
}

/// A script and its language systems.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    /// The script tag (`latn`, `DFLT`, …).
    pub tag: Tag,
    /// The default language system.
    pub default: Option<LangSys>,
    /// Language-specific systems.
    pub langs: Vec<(Tag, LangSys)>,
}

impl Default for Tag {
    fn default() -> Self {
        Tag(*b"    ")
    }
}

/// A feature: its tag and the lookups it uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feature {
    /// The feature tag (`liga`, `kern`, …).
    pub tag: Tag,
    /// Indices into the lookup list.
    pub lookups: Vec<u16>,
    /// For the `size` feature: design size and range in decipoints
    /// (`[design size, subfamily id, name id, range start, range end]`).
    pub size_params: Option<[u16; 5]>,
}

/// A lookup with its subtables of type `S`.
#[derive(Debug, Clone, PartialEq)]
pub struct Lookup<S> {
    /// The lookup type (after resolving extension lookups).
    pub kind: u16,
    /// The lookup flags.
    pub flag: u16,
    /// The mark filtering set, when flag bit 0x10 is set.
    pub mark_filtering_set: Option<u16>,
    /// The subtables.
    pub subtables: Vec<S>,
}

/// Lookup flag: right-to-left (cursive attachment only).
pub const RIGHT_TO_LEFT: u16 = 0x0001;
/// Lookup flag: skip base glyphs.
pub const IGNORE_BASE_GLYPHS: u16 = 0x0002;
/// Lookup flag: skip ligatures.
pub const IGNORE_LIGATURES: u16 = 0x0004;
/// Lookup flag: skip marks.
pub const IGNORE_MARKS: u16 = 0x0008;
/// Lookup flag: a mark filtering set is given.
pub const USE_MARK_FILTERING_SET: u16 = 0x0010;
/// Lookup flag: mark attachment class filter (high byte).
pub const MARK_ATTACHMENT_TYPE: u16 = 0xFF00;

/// A `GSUB` or `GPOS` table: script, feature and lookup lists.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutTable<S> {
    /// The script list.
    pub scripts: Vec<Script>,
    /// The feature list.
    pub features: Vec<Feature>,
    /// The lookup list.
    pub lookups: Vec<Lookup<S>>,
}

impl<S> Default for LayoutTable<S> {
    fn default() -> Self {
        LayoutTable {
            scripts: Vec::new(),
            features: Vec::new(),
            lookups: Vec::new(),
        }
    }
}

/// Parses a subtable of a given lookup type at an offset.
pub(crate) type SubtableParser<S> = fn(&[u8], usize, u16) -> Result<S, Error>;

impl<S> LayoutTable<S> {
    /// Parses the header and lists of a `GSUB`/`GPOS` table.
    /// `extension_type` is the lookup type of extension lookups (7 for
    /// GSUB, 9 for GPOS).
    pub(crate) fn parse(
        data: &[u8],
        extension_type: u16,
        parse_subtable: SubtableParser<S>,
    ) -> Result<LayoutTable<S>, Error> {
        let mut r = Reader::new(data);
        let _major = r.u16()?;
        let _minor = r.u16()?;
        let script_off = r.u16()? as usize;
        let feature_off = r.u16()? as usize;
        let lookup_off = r.u16()? as usize;
        // A null offset (0) means the list is absent (some Noto fonts have
        // no lookup list).
        let scripts = if script_off == 0 {
            Vec::new()
        } else {
            parse_scripts(data, script_off)?
        };
        let features = if feature_off == 0 {
            Vec::new()
        } else {
            parse_features(data, feature_off)?
        };
        let mut lookups = Vec::new();
        if lookup_off != 0 {
            let mut r = Reader::at(data, lookup_off)?;
            let n = r.u16()?;
            crate::reader::charge(n)?;
            for _ in 0..n {
                let off = lookup_off + r.u16()? as usize;
                lookups.push(parse_lookup(data, off, extension_type, parse_subtable)?);
            }
        }
        Ok(LayoutTable {
            scripts,
            features,
            lookups,
        })
    }

    /// The language system for `script` and `lang`. Falls back to the
    /// script's default language system, then to the `DFLT` script.
    pub fn lang_sys(&self, script: Tag, lang: Tag) -> Option<&LangSys> {
        let find = |t: Tag| self.scripts.iter().find(|s| s.tag == t);
        let s = find(script).or_else(|| find(Tag(*b"DFLT")))?;
        s.langs
            .iter()
            .find(|(t, _)| *t == lang)
            .map(|(_, l)| l)
            .or(s.default.as_ref())
    }

    /// The language systems of `script` and `lang`, compared as
    /// luaotfload compares tags: lowercase, without spaces, the script
    /// `DFLT` as `dflt` and the language `dflt` meaning the script's
    /// default language system. Several records with the same tag (some
    /// fonts have both `AZE ` and ` AZE`) all match.
    pub fn lang_systems(&self, script: &str, lang: &str) -> Vec<&LangSys> {
        let script = normalized_tag(script);
        let lang = normalized_tag(lang);
        let mut out = Vec::new();
        for s in &self.scripts {
            if normalized_tag(&s.tag.as_str()) != script {
                continue;
            }
            if lang == "dflt" {
                out.extend(&s.default);
            }
            out.extend(
                s.langs
                    .iter()
                    .filter(|(t, _)| normalized_tag(&t.as_str()) == lang)
                    .map(|(_, l)| l),
            );
        }
        out
    }

    /// Whether some language system of `script` (any language, when
    /// `lang` is `None`) enables a feature that has lookups: what
    /// luaotfload's tables of features by script and language list.
    pub fn has_lang_sys(&self, script: &str, lang: Option<&str>) -> bool {
        let used = |ls: &LangSys| {
            ls.required.iter().chain(&ls.features).any(|&fi| {
                self.features
                    .get(fi as usize)
                    .is_some_and(|f| f.lookups.iter().any(|&l| (l as usize) < self.lookups.len()))
            })
        };
        match lang {
            Some(lang) => self.lang_systems(script, lang).into_iter().any(used),
            None => {
                let script = normalized_tag(script);
                self.scripts
                    .iter()
                    .filter(|s| normalized_tag(&s.tag.as_str()) == script)
                    .any(|s| {
                        s.default
                            .iter()
                            .chain(s.langs.iter().map(|(_, l)| l))
                            .any(used)
                    })
            }
        }
    }
}

/// A script or language tag as luaotfload keys it: lowercase, without
/// spaces.
pub fn normalized_tag(tag: &str) -> String {
    tag.chars()
        .filter(|&c| c != ' ')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn parse_lang_sys(data: &[u8], offset: usize) -> Result<LangSys, Error> {
    let mut r = Reader::at(data, offset)?;
    let _order = r.u16()?;
    let req = r.u16()?;
    let n = r.u16()?;
    let mut features = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        features.push(r.u16()?);
    }
    Ok(LangSys {
        required: (req != 0xFFFF).then_some(req),
        features,
    })
}

fn tag(r: &mut Reader<'_>) -> Result<Tag, Error> {
    let b = r.bytes(4)?;
    Ok(Tag([b[0], b[1], b[2], b[3]]))
}

fn parse_scripts(data: &[u8], offset: usize) -> Result<Vec<Script>, Error> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut r = Reader::at(data, offset)?;
    let n = r.u16()?;
    let mut out = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        let t = tag(&mut r)?;
        let soff = offset + r.u16()? as usize;
        let mut s = Reader::at(data, soff)?;
        let def = s.u16()? as usize;
        let default = if def != 0 {
            Some(parse_lang_sys(data, soff + def)?)
        } else {
            None
        };
        let m = s.u16()?;
        let mut langs = Vec::with_capacity(m as usize);
        crate::reader::charge(m)?;
        for _ in 0..m {
            let lt = tag(&mut s)?;
            let loff = soff + s.u16()? as usize;
            langs.push((lt, parse_lang_sys(data, loff)?));
        }
        out.push(Script {
            tag: t,
            default,
            langs,
        });
    }
    Ok(out)
}

fn parse_features(data: &[u8], offset: usize) -> Result<Vec<Feature>, Error> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let mut r = Reader::at(data, offset)?;
    let n = r.u16()?;
    let mut out = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        let t = tag(&mut r)?;
        let foff = offset + r.u16()? as usize;
        let mut f = Reader::at(data, foff)?;
        let params = f.u16()? as usize;
        let m = f.u16()?;
        let mut lookups = Vec::with_capacity(m as usize);
        crate::reader::charge(m)?;
        for _ in 0..m {
            lookups.push(f.u16()?);
        }
        let size_params = if &t.0 == b"size" {
            // The offset is relative to the feature table; some old fonts
            // made it relative to the feature list. Accept the first
            // reading that gives a plausible design size.
            [foff + params, offset + params]
                .into_iter()
                .filter(|_| params != 0)
                .find_map(|o| {
                    let mut p = Reader::at(data, o).ok()?;
                    let v = [
                        p.u16().ok()?,
                        p.u16().ok()?,
                        p.u16().ok()?,
                        p.u16().ok()?,
                        p.u16().ok()?,
                    ];
                    (v[0] > 0 && v[0] < 10000 && v[3] <= v[4]).then_some(v)
                })
        } else {
            None
        };
        out.push(Feature {
            tag: t,
            lookups,
            size_params,
        });
    }
    Ok(out)
}

fn parse_lookup<S>(
    data: &[u8],
    offset: usize,
    extension_type: u16,
    parse_subtable: SubtableParser<S>,
) -> Result<Lookup<S>, Error> {
    let mut r = Reader::at(data, offset)?;
    let lookup_kind = r.u16()?;
    let mut kind = lookup_kind;
    let flag = r.u16()?;
    let n = r.u16()?;
    let mut offsets = Vec::with_capacity(n as usize);
    crate::reader::charge(n)?;
    for _ in 0..n {
        offsets.push(offset + r.u16()? as usize);
    }
    let mark_filtering_set = if flag & USE_MARK_FILTERING_SET != 0 {
        Some(r.u16()?)
    } else {
        None
    };
    let mut subtables = Vec::with_capacity(offsets.len());
    for off in offsets {
        let (k, off) = if lookup_kind == extension_type {
            let mut e = Reader::at(data, off)?;
            let _format = e.u16()?;
            let k = e.u16()?;
            let o = e.u32()? as usize;
            (k, off.checked_add(o).ok_or_else(crate::reader::truncated)?)
        } else {
            (kind, off)
        };
        if k == extension_type {
            return Err(Error::Malformed("nested extension lookup"));
        }
        kind = k;
        match parse_subtable(data, off, k) {
            Ok(s) => subtables.push(s),
            // A broken subtable is left out, the font still loads (as
            // LuaTeX does with chandas1-2.ttf, whose large pair
            // adjustment subtable has overflowed 16-bit offsets).
            Err(Error::Malformed(_) | Error::Truncated) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Lookup {
        kind,
        flag,
        mark_filtering_set,
        subtables,
    })
}

/// A nested lookup to apply at a position of a matched context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookupRecord {
    /// Index into the input sequence.
    pub sequence_index: u16,
    /// The lookup to apply.
    pub lookup_index: u16,
}

/// One rule of a format 1 or 2 (chained) context subtable. Sequences hold
/// glyph ids (format 1) or class values (format 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextRule {
    /// Backtrack sequence, nearest glyph first.
    pub backtrack: Vec<u16>,
    /// Input sequence after the first glyph.
    pub input: Vec<u16>,
    /// Lookahead sequence.
    pub lookahead: Vec<u16>,
    /// Lookups to apply.
    pub lookups: Vec<LookupRecord>,
}

/// A (chained) contextual subtable (GSUB 5/6, GPOS 7/8). Plain context
/// subtables are represented with empty backtrack and lookahead.
#[derive(Debug, Clone, PartialEq)]
pub enum Context {
    /// Format 1: rules on glyph sequences, chosen by the first glyph.
    Glyphs {
        /// Coverage of the first input glyph.
        coverage: Coverage,
        /// Rule sets, by coverage index.
        rule_sets: Vec<Vec<ContextRule>>,
    },
    /// Format 2: rules on class sequences, chosen by the first glyph's
    /// input class.
    Classes {
        /// Coverage of the first input glyph.
        coverage: Coverage,
        /// Backtrack class definitions.
        backtrack: ClassDef,
        /// Input class definitions.
        input: ClassDef,
        /// Lookahead class definitions.
        lookahead: ClassDef,
        /// Rule sets, by input class.
        rule_sets: Vec<Vec<ContextRule>>,
    },
    /// Format 3: one coverage per position.
    Coverages {
        /// Backtrack coverages, nearest first.
        backtrack: Vec<Coverage>,
        /// Input coverages.
        input: Vec<Coverage>,
        /// Lookahead coverages.
        lookahead: Vec<Coverage>,
        /// Lookups to apply.
        lookups: Vec<LookupRecord>,
    },
}

fn u16_array(r: &mut Reader<'_>, n: usize) -> Result<Vec<u16>, Error> {
    let mut v = Vec::with_capacity(n);
    crate::reader::charge(n)?;
    for _ in 0..n {
        v.push(r.u16()?);
    }
    Ok(v)
}

fn lookup_records(r: &mut Reader<'_>, n: usize) -> Result<Vec<LookupRecord>, Error> {
    let mut v = Vec::with_capacity(n);
    crate::reader::charge(n)?;
    for _ in 0..n {
        v.push(LookupRecord {
            sequence_index: r.u16()?,
            lookup_index: r.u16()?,
        });
    }
    Ok(v)
}

fn coverages(
    data: &[u8],
    base: usize,
    r: &mut Reader<'_>,
    n: usize,
) -> Result<Vec<Coverage>, Error> {
    let mut v = Vec::with_capacity(n);
    crate::reader::charge(n)?;
    for _ in 0..n {
        v.push(Coverage::parse(data, base + r.u16()? as usize)?);
    }
    Ok(v)
}

impl Context {
    /// Parses a plain context subtable (GSUB 5 / GPOS 7).
    pub fn parse_plain(data: &[u8], offset: usize) -> Result<Context, Error> {
        let mut r = Reader::at(data, offset)?;
        let format = r.u16()?;
        match format {
            1 | 2 => {
                let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
                let class_def = if format == 2 {
                    ClassDef::parse_at(data, offset, r.u16()?)?
                } else {
                    ClassDef::Empty
                };
                let nsets = r.u16()?;
                let mut rule_sets = Vec::with_capacity(nsets as usize);
                crate::reader::charge(nsets)?;
                for _ in 0..nsets {
                    let so = r.u16()? as usize;
                    let mut rules = Vec::new();
                    if so != 0 {
                        let so = offset + so;
                        let mut s = Reader::at(data, so)?;
                        let nr = s.u16()?;
                        crate::reader::charge(nr)?;
                        for _ in 0..nr {
                            let ro = so + s.u16()? as usize;
                            let mut rr = Reader::at(data, ro)?;
                            let glyphs = rr.u16()? as usize;
                            let nl = rr.u16()? as usize;
                            let input = u16_array(&mut rr, glyphs.saturating_sub(1))?;
                            let lookups = lookup_records(&mut rr, nl)?;
                            rules.push(ContextRule {
                                backtrack: Vec::new(),
                                input,
                                lookahead: Vec::new(),
                                lookups,
                            });
                        }
                    }
                    rule_sets.push(rules);
                }
                if format == 1 {
                    Ok(Context::Glyphs {
                        coverage,
                        rule_sets,
                    })
                } else {
                    Ok(Context::Classes {
                        coverage,
                        backtrack: ClassDef::Empty,
                        input: class_def.clone(),
                        lookahead: ClassDef::Empty,
                        rule_sets,
                    })
                }
            }
            3 => {
                let glyphs = r.u16()? as usize;
                let nl = r.u16()? as usize;
                let input = coverages(data, offset, &mut r, glyphs)?;
                let lookups = lookup_records(&mut r, nl)?;
                Ok(Context::Coverages {
                    backtrack: Vec::new(),
                    input,
                    lookahead: Vec::new(),
                    lookups,
                })
            }
            _ => Err(Error::Malformed("unknown context format")),
        }
    }

    /// Parses a chained context subtable (GSUB 6 / GPOS 8).
    pub fn parse_chained(data: &[u8], offset: usize) -> Result<Context, Error> {
        let mut r = Reader::at(data, offset)?;
        let format = r.u16()?;
        match format {
            1 | 2 => {
                let coverage = Coverage::parse(data, offset + r.u16()? as usize)?;
                let (bt, inp, la) = if format == 2 {
                    (
                        ClassDef::parse_at(data, offset, r.u16()?)?,
                        ClassDef::parse_at(data, offset, r.u16()?)?,
                        ClassDef::parse_at(data, offset, r.u16()?)?,
                    )
                } else {
                    (ClassDef::Empty, ClassDef::Empty, ClassDef::Empty)
                };
                let nsets = r.u16()?;
                let mut rule_sets = Vec::with_capacity(nsets as usize);
                crate::reader::charge(nsets)?;
                for _ in 0..nsets {
                    let so = r.u16()? as usize;
                    let mut rules = Vec::new();
                    if so != 0 {
                        let so = offset + so;
                        let mut s = Reader::at(data, so)?;
                        let nr = s.u16()?;
                        crate::reader::charge(nr)?;
                        for _ in 0..nr {
                            let ro = so + s.u16()? as usize;
                            let mut rr = Reader::at(data, ro)?;
                            let nb = rr.u16()? as usize;
                            let backtrack = u16_array(&mut rr, nb)?;
                            let ni = rr.u16()? as usize;
                            let input = u16_array(&mut rr, ni.saturating_sub(1))?;
                            let na = rr.u16()? as usize;
                            let lookahead = u16_array(&mut rr, na)?;
                            let nl = rr.u16()? as usize;
                            let lookups = lookup_records(&mut rr, nl)?;
                            rules.push(ContextRule {
                                backtrack,
                                input,
                                lookahead,
                                lookups,
                            });
                        }
                    }
                    rule_sets.push(rules);
                }
                if format == 1 {
                    Ok(Context::Glyphs {
                        coverage,
                        rule_sets,
                    })
                } else {
                    Ok(Context::Classes {
                        coverage,
                        backtrack: bt,
                        input: inp,
                        lookahead: la,
                        rule_sets,
                    })
                }
            }
            3 => {
                let nb = r.u16()? as usize;
                let backtrack = coverages(data, offset, &mut r, nb)?;
                let ni = r.u16()? as usize;
                let input = coverages(data, offset, &mut r, ni)?;
                let na = r.u16()? as usize;
                let lookahead = coverages(data, offset, &mut r, na)?;
                let nl = r.u16()? as usize;
                let lookups = lookup_records(&mut r, nl)?;
                Ok(Context::Coverages {
                    backtrack,
                    input,
                    lookahead,
                    lookups,
                })
            }
            _ => Err(Error::Malformed("unknown chained context format")),
        }
    }
}

/// The glyph definition table (`GDEF`): glyph classes and mark sets used
/// by lookup flags.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gdef {
    /// Glyph classes: 1 base, 2 ligature, 3 mark, 4 component.
    pub glyph_class: ClassDef,
    /// Mark attachment classes.
    pub mark_attach_class: ClassDef,
    /// Mark glyph sets.
    pub mark_sets: Vec<Coverage>,
}

impl Gdef {
    /// Parses a `GDEF` table.
    pub fn parse(data: &[u8]) -> Result<Gdef, Error> {
        crate::reader::with_budget(super::budget(data.len()), || Self::parse_unlimited(data))
    }

    fn parse_unlimited(data: &[u8]) -> Result<Gdef, Error> {
        let mut r = Reader::new(data);
        let _major = r.u16()?;
        let minor = r.u16()?;
        let gc = r.u16()? as usize;
        let _attach = r.u16()?;
        let _lig_caret = r.u16()?;
        let mac = r.u16()? as usize;
        let mut mark_sets = Vec::new();
        if minor >= 2 {
            let ms = r.u16()? as usize;
            if ms != 0 {
                let mut m = Reader::at(data, ms)?;
                let _format = m.u16()?;
                let n = m.u16()?;
                crate::reader::charge(n)?;
                for _ in 0..n {
                    let o = m.u32()? as usize;
                    mark_sets.push(Coverage::parse(data, ms + o)?);
                }
            }
        }
        Ok(Gdef {
            glyph_class: ClassDef::parse(data, gc)?,
            mark_attach_class: ClassDef::parse(data, mac)?,
            mark_sets,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sorted or not, a coverage table finds what a search from its start
    /// finds.
    #[test]
    fn coverage_of_sorted_and_unsorted_tables() {
        let table = |format: u16, n: usize, words: &[u16]| -> Coverage {
            let words = [&[format, n as u16], words].concat();
            let data: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
            Coverage::parse(&data, 0).unwrap()
        };
        for list in [&[2u16, 5, 9][..], &[9, 2, 5], &[]] {
            let c = table(1, list.len(), list);
            for g in 0..12 {
                let want = list.iter().position(|&x| x == g).map(|i| i as u16);
                assert_eq!(c.get(g), want, "{list:?} {g}");
            }
        }
        for ranges in [
            &[[2u16, 4, 0], [6, 6, 3], [8, 9, 4]][..],
            &[[8, 9, 0], [2, 4, 2]],
            &[[6, 3, 0], [2, 4, 5]],
        ] {
            let c = table(2, ranges.len(), &ranges.concat());
            for g in 0..12 {
                let want = ranges
                    .iter()
                    .find(|r| r[0] <= g && g <= r[1])
                    .map(|r| r[2] + g - r[0]);
                assert_eq!(c.get(g), want, "{ranges:?} {g}");
            }
        }
        assert!(matches!(table(1, 2, &[1, 2]), Coverage::List(_)));
        assert!(matches!(table(1, 2, &[2, 1]), Coverage::UnsortedList(_)));
        let overlap = table(2, 2, &[1, 5, 0, 5, 8, 5]);
        assert!(matches!(overlap, Coverage::UnsortedRanges(_)));
    }
}
