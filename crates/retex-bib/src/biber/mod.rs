//! biber: biblatex's `.bcf` control file and its data sources processed
//! into biblatex's `.bbl` file (format 3.3, as biber 2.21 writes it for
//! biblatex 3.21).
//!
//! The control file (`bcf`) gives the options, the data model, the
//! templates and the citations of each section. The data sources are
//! BibTeX files (`bib`); their fields are mapped by the source maps
//! (`sourcemap`), decoded from LaTeX (`latex`) and parsed by data
//! type: names (`names`), dates (`dates`), lists, ranges. Each data
//! list of a section is then sorted (`sort`), labelled (`labels`) and
//! written (`output`).

mod bcf;
pub(crate) mod bib;
mod dates;
mod labels;
pub(crate) mod latex;
pub(crate) mod names;
mod output;
mod sort;
mod sourcemap;

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{Diagnostic, Error, FileAccess, FileKind, Output, Severity, Status};
use bcf::Bcf;
use names::NameList;

/// Options of a run (the command-line options that change the output;
/// those of the document are in the control file).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Overrides the sorting locale of the control file (`--sortlocale`).
    pub sort_locale: Option<String>,
    /// Writes non-ASCII characters as LaTeX macros where there is one
    /// (`--output-safechars`).
    pub output_safechars: bool,
    /// The encoding of the data sources (`--input-encoding`), overriding
    /// the control file's.
    pub input_encoding: Option<String>,
}

/// Processes `<job>.bcf`.
pub fn run(job: &str, files: &dyn FileAccess, options: &Options) -> Result<Output, Error> {
    let name = format!("{job}.bcf");
    let Some((_, data)) = files.read(&name, FileKind::Bcf) else {
        return Err(Error::NotFound(name));
    };
    let text = String::from_utf8_lossy(&data);
    let bcf = bcf::parse(&text).map_err(|e| Error::Invalid(format!("{name}: {e}")))?;
    if let Some(what) = &bcf.unsupported {
        return Err(Error::Unsupported(what.clone()));
    }
    let bbl_version = bbl_version(files);
    let mut b = Biber {
        bcf,
        files,
        options,
        log: Log::default(),
        sources_read: HashSet::new(),
        preambles: Vec::new(),
        bbl_version,
    };
    Ok(b.run())
}

/// biber's log: its warnings and errors, as `[time] module> LEVEL -
/// message` lines.
#[derive(Default)]
pub(crate) struct Log {
    text: String,
    warnings: u32,
    errors: u32,
    /// Errors in reading the data sources, after which biber stops.
    fatal: u32,
    diagnostics: Vec<Diagnostic>,
    /// Errors about an entry the section does not cite are not reported:
    /// biber reports them once per section that cites the entry
    /// (observed with two refsections).
    muted: bool,
}

impl Log {
    fn line(&mut self, level: &str, msg: &str) {
        self.text.push_str(&format!("[0] biber> {level} - {msg}\n"));
    }

    pub(crate) fn info(&mut self, msg: &str) {
        self.line("INFO", msg);
    }

    pub(crate) fn warn(&mut self, msg: &str) {
        self.warnings += 1;
        self.line("WARN", msg);
        self.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            message: msg.to_owned(),
            file: None,
            line: None,
        });
    }

    /// An error in reading the data sources: biber stops.
    pub(crate) fn fatal(&mut self, msg: &str) {
        self.fatal += 1;
        self.error(msg);
    }

    pub(crate) fn error(&mut self, msg: &str) {
        if self.muted {
            return;
        }
        self.errors += 1;
        self.line("ERROR", msg);
        self.diagnostics.push(Diagnostic {
            severity: Severity::Error,
            message: msg.to_owned(),
            file: None,
            line: None,
        });
    }
}

/// A processed field value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Literal(String),
    Names(NameList),
    /// A literal list, and whether it ended with "and others".
    List(Vec<String>, bool),
    /// Ranges: start and end of each; a malformed field is kept as it
    /// is, its only item, with `true`.
    Range(Vec<(String, Option<String>)>, bool),
    Verbatim(String),
    Keywords(Vec<String>),
    /// Entry keys (`crossref`, `xref`, `entryset`, `related`).
    Keys(Vec<String>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Literal(s) | Value::Verbatim(s) => Some(s),
            _ => None,
        }
    }
}

/// The flags of a date (its prefix: `""`, `event`, `orig`, `url`...).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DateMeta {
    pub circa: bool,
    pub uncertain: bool,
    pub end_circa: bool,
    pub end_uncertain: bool,
    pub era: Option<&'static str>,
    pub end_era: Option<&'static str>,
    pub end_unknown: bool,
    pub unknown: bool,
    pub unspecified: Option<String>,
    /// The date has an end (a range).
    pub range: bool,
}

/// An entry of a section.
#[derive(Debug, Clone, Default)]
pub(crate) struct Entry {
    pub key: String,
    pub ty: String,
    pub datasource: String,
    pub fields: BTreeMap<String, Value>,
    pub dates: BTreeMap<String, DateMeta>,
    /// Options set in the entry (`options` field), in order.
    pub options: Vec<(String, String)>,
    /// Messages written into the entry (`\warn`).
    pub warnings: Vec<String>,
    /// Cited (explicitly or with `*`).
    pub cited: bool,
    /// Cited with `\nocite` (or `*`).
    pub nocite: bool,
    /// Sets it belongs to.
    pub in_sets: Vec<String>,
    /// `crossrefsource`, `xrefsource`: why it is in the list.
    pub source_flags: Vec<String>,
    /// Name lists inherited by cross-reference: the field, the parent's
    /// key and field (biber shares the parent's names, uniqueness
    /// information included).
    pub inherited: BTreeMap<String, (String, String)>,
    /// Data annotations (`title+an:name = {...}`): scope, field, name,
    /// item, part, literal, value.
    pub annotations: Vec<Annotation>,
}

/// A data annotation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Annotation {
    /// 0 field, 1 item, 2 part (the output order).
    pub scope: u8,
    pub field: String,
    pub name: String,
    pub item: String,
    pub part: String,
    pub literal: bool,
    pub value: String,
}

impl Annotation {
    /// The annotations of `field+an[:name] = {spec}`.
    fn parse(field: &str, name: &str, spec: &str) -> Vec<Annotation> {
        let mut out = Vec::new();
        for item in spec.split(';') {
            let Some((target, value)) = item.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let (literal, value) = match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                Some(v) => (true, v.to_owned()),
                None => (false, value.to_owned()),
            };
            let target = target.trim();
            let (scope, it, part) = if target.is_empty() {
                (0, String::new(), String::new())
            } else if let Some((i, p)) = target.split_once(':') {
                (2, i.to_owned(), p.to_owned())
            } else {
                (1, target.to_owned(), String::new())
            };
            out.push(Annotation {
                scope,
                field: field.to_owned(),
                name: name.to_owned(),
                item: it,
                part,
                literal,
                value,
            });
        }
        out
    }
}

impl Entry {
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.fields.get(name)
    }

    pub fn literal(&self, name: &str) -> Option<&str> {
        self.fields.get(name).and_then(Value::as_str)
    }

    pub fn names(&self, name: &str) -> Option<&NameList> {
        match self.fields.get(name) {
            Some(Value::Names(n)) => Some(n),
            _ => None,
        }
    }
}

/// The state of a run.
pub(crate) struct Biber<'a> {
    pub bcf: Bcf,
    files: &'a dyn FileAccess,
    pub options: &'a Options,
    pub log: Log,
    sources_read: HashSet<String>,
    /// The `@preamble`s of the data sources, in the order read.
    pub preambles: Vec<String>,
    /// The `.bbl` format version the document's biblatex reads.
    pub bbl_version: String,
}

/// The `.bbl` format version of the biblatex the document loads
/// (`\def\blx@bblversion{3.3}` in `biblatex.sty`, found as the document
/// finds it), 3.3 if it cannot be read. biber writes the format of its
/// own release, and biblatex refuses a file of another version ("wrong
/// format version"); retex's biber serves whichever biblatex is
/// installed.
fn bbl_version(files: &dyn FileAccess) -> String {
    const DEFAULT: &str = "3.3";
    let Some((_, data)) = files.read("biblatex.sty", FileKind::Other) else {
        return DEFAULT.to_owned();
    };
    let text = String::from_utf8_lossy(&data);
    text.split("\\def\\blx@bblversion{")
        .nth(1)
        .and_then(|r| r.split('}').next())
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .unwrap_or(DEFAULT)
        .to_owned()
}

/// A section's entries, in data source order.
pub(crate) struct SectionData {
    pub number: u32,
    pub entries: Vec<Entry>,
    pub index: HashMap<String, usize>,
    /// The citation order of cited keys.
    pub cite_order: Vec<String>,
    /// `citeorder` and `intciteorder` of cited keys (the latter only
    /// for keys cited by name).
    pub cite_orders: HashMap<String, (i64, Option<i64>)>,
    /// Cited keys of the data sources whose entries were skipped.
    pub not_created: Vec<String>,
}

impl<'a> Biber<'a> {
    /// Whether the document's biblatex reads a `.bbl` format older than
    /// 3.3 (biblatex 3.19 reads 3.2): without the full raw hashes, the
    /// name hash templates and the fourth argument of `\entry`.
    pub(crate) fn old_bbl(&self) -> bool {
        let mut v = self.bbl_version.split('.').map(|n| n.parse().unwrap_or(0));
        (v.next().unwrap_or(0), v.next().unwrap_or(0)) < (3u32, 3u32)
    }

    /// A global option of biblatex.
    pub fn opt(&self, name: &str) -> Option<&bcf::OptVal> {
        self.bcf.global.get(name)
    }

    /// An option for an entry: the entry's own, its type's, the global
    /// one.
    pub fn entry_opt(&self, e: &Entry, name: &str) -> Option<String> {
        if let Some((_, v)) = e.options.iter().rev().find(|(k, _)| k == name) {
            return Some(v.clone());
        }
        if let Some(v) = self.bcf.per_type.get(&e.ty).and_then(|o| o.get(name)) {
            return Some(v.as_str().to_owned());
        }
        self.opt(name).map(|v| v.as_str().to_owned())
    }

    /// A multivalued option for an entry.
    pub fn entry_opt_list(&self, e: &Entry, name: &str) -> Vec<(String, String)> {
        let pick = |v: &bcf::OptVal| match v {
            bcf::OptVal::Multi(v) => v.clone(),
            bcf::OptVal::Single(s) => vec![(s.clone(), String::new())],
        };
        if let Some(v) = self.bcf.per_type.get(&e.ty).and_then(|o| o.get(name)) {
            return pick(v);
        }
        self.opt(name).map(pick).unwrap_or_default()
    }

    pub fn entry_flag(&self, e: &Entry, name: &str) -> bool {
        matches!(self.entry_opt(e, name).as_deref(), Some("1" | "true"))
    }

    pub fn entry_int(&self, e: &Entry, name: &str) -> usize {
        self.entry_opt(e, name)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    fn run(&mut self) -> Output {
        let mut sections = Vec::new();
        let secs = self.bcf.sections.clone();
        for sec in &secs {
            if sec.citekeys.is_empty() {
                continue;
            }
            sections.push(self.read_section(sec));
        }
        // Cited entries that the data has but that were skipped (an error
        // in a name), after every section is read (observed).
        for data in &sections {
            for key in &data.not_created {
                self.log.warn(&format!(
                    "Entry with key '{key}' in section '{}' is cited and found but not created (likely due to sourcemap)",
                    data.number
                ));
            }
        }
        // After errors in the data, biber leaves an empty `.bbl` file.
        let bbl = if self.log.fatal > 0 {
            Some(Vec::new())
        } else {
            Some(output::write(self, &mut sections).into_bytes())
        };
        if self.log.warnings > 0 {
            let n = self.log.warnings;
            self.log.info(&format!("WARNINGS: {n}"));
        }
        if self.log.errors > 0 {
            let n = self.log.errors;
            self.log.info(&format!("ERRORS: {n}"));
        }
        let status = if self.log.errors > 0 {
            Status::Errors
        } else if self.log.warnings > 0 {
            Status::Warnings
        } else {
            Status::Spotless
        };
        Output {
            bbl,
            blg: std::mem::take(&mut self.log.text).into_bytes(),
            diagnostics: std::mem::take(&mut self.log.diagnostics),
            status,
        }
    }

    fn source_exists(&self, name: &str) -> bool {
        self.files.read(name, FileKind::Bib).is_some()
    }

    /// The text of a data source, decoded from its encoding.
    fn read_source(&mut self, name: &str) -> Option<String> {
        let (_, data) = self.files.read(name, FileKind::Bib)?;
        let enc = self
            .options
            .input_encoding
            .clone()
            .or_else(|| {
                self.bcf
                    .biber
                    .get("input_encoding")
                    .map(|v| v.as_str().to_owned())
            })
            .unwrap_or_else(|| "utf8".into())
            .to_lowercase();
        match enc.as_str() {
            "latin1" | "iso-8859-1" | "l1" => Some(data.iter().map(|&b| b as char).collect()),
            _ => match String::from_utf8(data) {
                Ok(s) => Some(s),
                Err(e) => {
                    // biber's message, as Perl words it.
                    let b = e.as_bytes()[e.utf8_error().valid_up_to()];
                    self.log.fatal(&format!(
                        "Data file '{name}' cannot be read in encoding '{enc}': Can't decode ill-formed UTF-8 octet sequence <{b:02X}> at /usr/share/perl5/File/Slurper.pm line 59."
                    ));
                    None
                }
            },
        }
    }

    fn read_section(&mut self, sec: &bcf::Section) -> SectionData {
        let mut data = SectionData {
            number: sec.number,
            entries: Vec::new(),
            index: HashMap::new(),
            cite_order: Vec::new(),
            cite_orders: HashMap::new(),
            not_created: Vec::new(),
        };
        let all = sec.citekeys.iter().any(|c| c.key == "*");
        let star = sec.citekeys.iter().find(|c| c.key == "*").map(|c| c.order);
        let mut star_n = 0;
        let mut cited: HashMap<String, bool> = HashMap::new();
        for c in &sec.citekeys {
            if c.key == "*" {
                continue;
            }
            if !cited.contains_key(&c.key) {
                data.cite_order.push(c.key.clone());
                data.cite_orders
                    .insert(c.key.clone(), (c.order, Some(c.intorder)));
            }
            let e = cited.entry(c.key.clone()).or_insert(true);
            *e = *e && c.nocite;
        }
        let mut macros = bib::month_macros();
        let mut seen: HashSet<String> = HashSet::new();
        for ds in &sec.datasources {
            if !self.source_exists(ds) {
                self.log.fatal(&format!("Cannot find '{ds}'!"));
                continue;
            }
            let Some(text) = self.read_source(ds) else {
                continue;
            };
            let parsed = bib::parse(&text, &mut macros);
            let temp = format!("/tmp/biber_tmp/{}_0.utf8", crate::md5::hex(ds.as_bytes()));
            // A data source read again (in another section) does not
            // report its syntax again.
            let first = self.sources_read.insert(ds.clone());
            for m in parsed.messages.iter().filter(|_| first) {
                let msg = format!("BibTeX subsystem: {temp}, line {}, {}", m.line, m.text);
                if m.error {
                    self.log.fatal(&msg);
                } else {
                    self.log.warn(&msg);
                }
            }
            if first {
                self.preambles.extend(parsed.preambles.iter().cloned());
            }
            for k in parsed.bad_entries.iter().filter(|_| first) {
                self.log
                    .warn(&format!("Entry {k} does not parse correctly"));
            }
            for raw in parsed.entries {
                if seen.contains(&raw.key) {
                    self.log.warn(&format!(
                        "Duplicate entry key: '{}' in file '{ds}', skipping ...",
                        raw.key
                    ));
                    continue;
                }
                seen.insert(raw.key.clone());
                let wanted = all || cited.contains_key(&raw.key);
                let key = raw.key.clone();
                self.log.muted = !wanted;
                let made = self.make_entry(raw, ds);
                self.log.muted = false;
                let Some(mut e) = made else {
                    if cited.contains_key(&key) {
                        data.not_created.push(key);
                    }
                    continue;
                };
                if all || cited.contains_key(&e.key) {
                    e.cited = true;
                    e.nocite = cited.get(&e.key).copied().unwrap_or(all);
                    if all && !cited.contains_key(&e.key) {
                        data.cite_order.push(e.key.clone());
                        if let Some(o) = star {
                            star_n += 1;
                            data.cite_orders.insert(e.key.clone(), (o + star_n, None));
                        }
                    }
                }
                data.index.insert(e.key.clone(), data.entries.len());
                data.entries.push(e);
            }
        }
        // Citation order for `*`: explicit citations first.
        if all {
            let explicit: HashSet<&String> = cited.keys().collect();
            let mut order: Vec<String> = data
                .cite_order
                .iter()
                .filter(|k| explicit.contains(k))
                .cloned()
                .collect();
            order.extend(
                data.entries
                    .iter()
                    .filter(|e| !explicit.contains(&e.key))
                    .map(|e| e.key.clone()),
            );
            data.cite_order = order;
        }
        // biber stops after errors in the data sources.
        if self.log.fatal > 0 {
            return data;
        }
        labels::resolve_relations(self, &mut data, all);
        // Entries added by relations come last in citation order.
        let mut next = data.cite_orders.values().map(|o| o.0).max().unwrap_or(0);
        for k in &data.cite_order {
            if !data.cite_orders.contains_key(k) {
                next += 1;
                data.cite_orders.insert(k.clone(), (next, None));
            }
        }
        data
    }

    /// An entry from a data source: source maps, decoding, fields by
    /// data type. `None` if it is skipped.
    fn make_entry(&mut self, raw: bib::RawEntry, ds: &str) -> Option<Entry> {
        let raw = sourcemap::apply(self, raw, ds)?;
        let mut e = Entry {
            key: raw.key.clone(),
            ty: raw.ty.clone(),
            datasource: ds.to_owned(),
            ..Default::default()
        };
        let dm = &self.bcf.datamodel;
        let nameparts = dm.nameparts();
        let mut dates: Vec<(String, String)> = Vec::new();
        let mut legacy: Vec<(String, String)> = Vec::new();
        for (name, value) in raw.fields {
            if let Some((field, ann)) = name.split_once("+an") {
                let aname = ann.strip_prefix(':').unwrap_or("default");
                let aname = if aname.is_empty() { "default" } else { aname };
                e.annotations
                    .extend(Annotation::parse(field, aname, &value));
                continue;
            }
            let Some(def) = dm.fields.get(&name).cloned() else {
                continue;
            };
            if value.is_empty() && !def.nullok {
                continue;
            }
            let decoded = || crate::collate::nfc(&latex::decode(&value));
            let v = match (def.datatype.as_str(), def.list) {
                ("name", true) => match names::parse_list_with(&decoded(), &nameparts) {
                    Ok(l) => Value::Names(l),
                    Err((bad, names::NameError::TooManyCommas)) => {
                        self.log.error(&format!(
                            "Name \"{bad}\" has too many commas, skipping entry '{}'",
                            e.key
                        ));
                        return None;
                    }
                    Err((bad, names::NameError::ConsecutiveCommas)) => {
                        self.log.error(&format!(
                            "Name \"{bad}\" is malformed (consecutive commas): skipping entry '{}'",
                            e.key
                        ));
                        return None;
                    }
                },
                (_, true) => {
                    let items = names::split_and(&decoded());
                    let others = items.len() > 1 && items.last().is_some_and(|s| s == "others");
                    let mut items: Vec<String> =
                        items.into_iter().map(|s| strip_outer_braces(&s)).collect();
                    if others {
                        items.pop();
                    }
                    Value::List(items, others)
                }
                ("verbatim" | "uri", _) => Value::Verbatim(value.clone()),
                ("range", _) => {
                    let text = decoded();
                    match parse_ranges(&text) {
                        (items, false) => Value::Range(items, false),
                        (items, true) => {
                            let msg = format!(
                                "Range field '{name}' in entry '{}' is malformed, falling back to literal",
                                e.key
                            );
                            self.log.warn(&msg);
                            e.warnings.push(msg);
                            Value::Range(items, true)
                        }
                    }
                }
                ("keyword", _) => Value::Keywords(
                    decoded()
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect(),
                ),
                ("entrykey", _) => Value::Keys(
                    value
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect(),
                ),
                ("option", _) => {
                    for o in value.split(',') {
                        let o = o.trim();
                        if o.is_empty() {
                            continue;
                        }
                        let (k, v) = match o.split_once('=') {
                            Some((k, v)) => (k.trim().to_owned(), v.trim().to_owned()),
                            None => (o.to_owned(), "true".to_owned()),
                        };
                        e.options.push((k, v));
                    }
                    continue;
                }
                ("date", _) => {
                    dates.push((name, value));
                    continue;
                }
                ("datepart", _) if name == "year" || name == "month" => {
                    legacy.push((name, decoded()));
                    continue;
                }
                _ => Value::Literal(decoded()),
            };
            e.fields.insert(name, v);
        }
        self.set_dates(&mut e, dates, legacy);
        if let Some(isbn) = e.literal("isbn")
            && !valid_isbn(isbn)
        {
            let msg = format!(
                "ISBN '{isbn}' in entry '{}' is invalid - run biber with '--validate_datamodel' for details.",
                e.key
            );
            self.log.warn(&msg);
        }
        Some(e)
    }

    /// Date fields to their parts, and the legacy `year` and `month`.
    fn set_dates(
        &mut self,
        e: &mut Entry,
        dates: Vec<(String, String)>,
        legacy: Vec<(String, String)>,
    ) {
        let mut has_date = false;
        for (name, value) in dates {
            let prefix = name.strip_suffix("date").unwrap_or("").to_owned();
            let Some(d) = dates::parse(&value) else {
                // An invalid date leaves the legacy fields their place.
                let msg = format!(
                    "{} entry '{}' ({}): Invalid format '{}' of date field '{}' - ignoring",
                    e.ty, e.key, e.datasource, value, name
                );
                self.log.warn(&msg);
                e.warnings.push(msg);
                continue;
            };
            if name == "date" {
                has_date = true;
            }
            let mut meta = DateMeta::default();
            let set = |e: &mut Entry, part: &str, v: String| {
                e.fields
                    .insert(format!("{prefix}{part}"), Value::Literal(v));
            };
            let era = |y: i64| if y > 0 { "ce" } else { "bce" };
            let year_text = |y: i64| {
                if y > 0 {
                    y.to_string()
                } else {
                    (-y).to_string()
                }
            };
            if d.open_start {
                set(e, "year", String::new());
            } else {
                let s = &d.start;
                if let Some(y) = s.year {
                    set(e, "year", year_text(y));
                    meta.era = Some(era(y));
                }
                if let Some(m) = s.month {
                    set(e, "month", m.to_string());
                }
                if let Some(dd) = s.day {
                    set(e, "day", dd.to_string());
                }
                if let Some(h) = s.hour {
                    set(e, "hour", h.to_string());
                }
                if let Some(m) = s.minute {
                    set(e, "minute", m.to_string());
                }
                if let Some(sec) = s.second {
                    set(e, "second", sec.to_string());
                }
                if let Some(tz) = &s.timezone {
                    set(e, "timezone", tz.clone());
                }
                if let Some(sea) = &s.season {
                    set(e, "yeardivision", sea.clone());
                }
                meta.circa = s.circa;
                meta.uncertain = s.uncertain;
            }
            if let Some(end) = &d.end {
                meta.range = true;
                match end.year {
                    Some(y) => {
                        set(e, "endyear", year_text(y));
                        meta.end_era = Some(era(y));
                    }
                    None => set(e, "endyear", String::new()),
                }
                if let Some(m) = end.month {
                    set(e, "endmonth", m.to_string());
                }
                if let Some(dd) = end.day {
                    set(e, "endday", dd.to_string());
                }
                if let Some(h) = end.hour {
                    set(e, "endhour", h.to_string());
                }
                if let Some(m) = end.minute {
                    set(e, "endminute", m.to_string());
                }
                if let Some(sec) = end.second {
                    set(e, "endsecond", sec.to_string());
                }
                if let Some(tz) = &end.timezone {
                    set(e, "endtimezone", tz.clone());
                }
                if let Some(sea) = &end.season {
                    set(e, "endyeardivision", sea.clone());
                }
                meta.end_circa = end.circa;
                meta.end_uncertain = end.uncertain;
            }
            meta.end_unknown = d.end_unknown;
            meta.unknown = d.start_unknown;
            meta.unspecified = d.unspecified.clone();
            e.dates.insert(prefix.clone(), meta);
        }
        if has_date {
            return;
        }
        for (name, value) in legacy {
            if name == "month" {
                let m = month_number(&value);
                if value.parse::<u32>().is_err() {
                    self.log.warn(&format!(
                        "legacy month field '{value}' in entry '{}' is not an integer - this will probably not sort properly.",
                        e.key
                    ));
                }
                e.fields
                    .insert("month".into(), Value::Literal(m.unwrap_or(value)));
            } else {
                if value.parse::<i64>().is_err() {
                    self.log.warn(&format!(
                        "legacy year field '{value}' in entry '{}' is not an integer - this will probably not sort properly.",
                        e.key
                    ));
                }
                e.fields.insert("year".into(), Value::Literal(value));
            }
        }
    }
}

/// Whether an ISBN is valid (ISBN-10 or ISBN-13 by their check digits;
/// 979-0 is not an ISBN prefix).
fn valid_isbn(s: &str) -> bool {
    let s = s.trim();
    let s = s.strip_prefix("ISBN").unwrap_or(s);
    let c: Vec<char> = s.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
    let digit = |ch: char| ch.to_digit(10);
    match c.len() {
        10 => {
            let mut sum = 0;
            for (i, &ch) in c.iter().enumerate() {
                let v = match (ch, i) {
                    ('X' | 'x', 9) => 10,
                    _ => match digit(ch) {
                        Some(d) => d,
                        None => return false,
                    },
                };
                sum += v * (10 - i as u32);
            }
            sum % 11 == 0
        }
        13 => {
            let Some(ds) = c.iter().map(|&ch| digit(ch)).collect::<Option<Vec<u32>>>() else {
                return false;
            };
            let prefix_ok = (ds[..3] == [9, 7, 8]) || (ds[..3] == [9, 7, 9] && ds[3] != 0);
            let sum: u32 = ds
                .iter()
                .enumerate()
                .map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 })
                .sum();
            prefix_ok && sum.is_multiple_of(10)
        }
        _ => false,
    }
}

/// A month name or abbreviation as its number.
fn month_number(s: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let l = s.trim().to_lowercase();
    if l.parse::<u32>().is_ok() {
        return Some(s.trim().to_owned());
    }
    MONTHS
        .iter()
        .position(|m| l.starts_with(m))
        .map(|i| (i + 1).to_string())
}

/// Page ranges: items separated by commas, each `start` or
/// `start-end` (any run of hyphens or dashes).
/// The items of a range field, and whether one is malformed (kept as it
/// is).
fn parse_ranges(s: &str) -> (Vec<(String, Option<String>)>, bool) {
    let mut out = Vec::new();
    let mut malformed = false;
    for item in s.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        // The last run of dashes splits the item (`doi:10.1038/x-1`).
        let is_dash = |c: char| matches!(c, '-' | '–' | '—');
        let chars: Vec<(usize, char)> = item.char_indices().collect();
        let run = (1..chars.len()).rev().find(|&k| is_dash(chars[k].1));
        let (start, end) = match run {
            Some(k) => {
                let mut a = k;
                while a > 1 && is_dash(chars[a - 1].1) {
                    a -= 1;
                }
                let start = item[..chars[a].0].trim();
                let after = chars.get(k + 1).map_or(item.len(), |c| c.0);
                (start, Some(item[after..].trim()))
            }
            None => (item, None),
        };
        // biber tests the values for truth: a start `0` is malformed, an
        // end `0` is none.
        if start == "0" {
            malformed = true;
            out.push((item.to_owned(), None));
            continue;
        }
        let end = end.map(|e| if e == "0" { "" } else { e }.to_owned());
        out.push((start.to_owned(), end));
    }
    (out, malformed)
}

/// A list item braced as a whole loses one level of braces.
fn strip_outer_braces(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 2 && b[0] == b'{' && b[b.len() - 1] == b'}' {
        let mut level = 0;
        for (i, &c) in b.iter().enumerate() {
            match c {
                b'{' => level += 1,
                b'}' => {
                    level -= 1;
                    if level == 0 && i + 1 < b.len() {
                        return s.to_owned();
                    }
                }
                _ => {}
            }
        }
        return s[1..s.len() - 1].to_owned();
    }
    s.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemFiles;

    #[test]
    fn bbl_version_of_the_installed_biblatex() {
        let mut files = MemFiles::new();
        assert_eq!(bbl_version(&files), "3.3");
        files.insert(
            "biblatex.sty",
            "\\def\\blx@bblversion{3.2}\n\\def\\blx@bcfversion{3.10}\n",
        );
        assert_eq!(bbl_version(&files), "3.2");
    }

    /// A control file as biblatex 3.19 writes it: format 3.10, without a
    /// name hash template.
    const BCF_319: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.10" bltxversion="3.19" xmlns:bcf="https://sourceforge.net/projects/biblatex">
  <bcf:options component="biblatex" type="global">
    <bcf:option type="singlevalued"><bcf:key>sortingtemplatename</bcf:key><bcf:value>nyt</bcf:value></bcf:option>
    <bcf:option type="singlevalued"><bcf:key>maxcitenames</bcf:key><bcf:value>3</bcf:value></bcf:option>
    <bcf:option type="singlevalued"><bcf:key>mincitenames</bcf:key><bcf:value>1</bcf:value></bcf:option>
    <bcf:option type="singlevalued"><bcf:key>maxbibnames</bcf:key><bcf:value>3</bcf:value></bcf:option>
    <bcf:option type="singlevalued"><bcf:key>minbibnames</bcf:key><bcf:value>1</bcf:value></bcf:option>
  </bcf:options>
  <bcf:datamodel>
    <bcf:constants>
      <bcf:constant type="list" name="nameparts">family,given,prefix,suffix</bcf:constant>
    </bcf:constants>
    <bcf:entrytypes><bcf:entrytype>book</bcf:entrytype></bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
    </bcf:fields>
    <bcf:entryfields><bcf:field>author</bcf:field><bcf:field>title</bcf:field></bcf:entryfields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">t.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1">knuth</bcf:citekey>
    <bcf:citekey order="2">lamport</bcf:citekey>
  </bcf:section>
  <bcf:datalist section="0" name="nyt/global//global/global" type="entry" sortingtemplatename="nyt" sortingnamekeytemplatename="global" labelprefix="" uniquenametemplatename="global" labelalphanametemplatename="global"></bcf:datalist>
</bcf:controlfile>
"#;

    fn bbl(biblatex: &str, bcf: &str) -> String {
        let mut files = MemFiles::new();
        files.insert("biblatex.sty", biblatex);
        files.insert("t.bcf", bcf);
        files.insert(
            "t.bib",
            "@book{knuth, author={Donald E. Knuth}, title={A}}\n\
             @book{lamport, author={Leslie Lamport}, title={B}}\n",
        );
        let out = run("t", &files, &Options::default()).unwrap();
        String::from_utf8(out.bbl.unwrap()).unwrap()
    }

    /// Without a name hash template (biblatex 3.19) all the parts of a
    /// name count. The hashes are those of biber 2.19: with one hash for
    /// everyone, `\parencite{knuth,lamport}` gave one author's name for both.
    #[test]
    fn biblatex_3_19() {
        let out = bbl("\\def\\blx@bblversion{3.2}\n", BCF_319);
        assert!(out.contains("bbl format version 3.2 $"), "{out}");
        for h in [
            "\\strng{authorfullhash}{ec08e6f01da5f3814f28a70c89c64656}",
            "\\strng{authorfullhash}{5d77435450d10a850a5b58577b9a456b}",
        ] {
            assert!(out.contains(h), "{h} not in:\n{out}");
        }
        // Format 3.2: `\entry` has three arguments, there are no raw
        // hashes, and the document's data list is the default one.
        assert!(out.contains("\\entry{knuth}{book}{}\n"), "{out}");
        assert!(!out.contains("fullhashraw"), "{out}");
        assert_eq!(out.matches("\\datalist[").count(), 1, "{out}");
        // Format 3.3 has all three.
        let new = bbl("\\def\\blx@bblversion{3.3}\n", BCF_319);
        assert!(new.contains("\\entry{knuth}{book}{}{}\n"), "{new}");
        assert!(new.contains("authorfullhashraw"), "{new}");
    }
}
