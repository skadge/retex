//! What biber computes for each entry of a data list: the label name,
//! title and date, the name hashes, `sortinit`, and the `extra` counters
//! that tell apart entries with the same labels.

use std::collections::HashMap;

use super::names::{self, NameList};
use super::sort::{self, PartWidths, SortVal};
use super::{Biber, Entry, SectionData, Value};
use crate::md5;

/// The labels of an entry in a data list.
#[derive(Debug, Clone, Default)]
pub(crate) struct Labels {
    pub labelname: Option<String>,
    pub labeltitle: Option<String>,
    /// The prefix of the label date's field (`""`, `event`...), or
    /// `nodate`.
    pub labeldate: Option<String>,
    pub labelyear: Option<String>,
    pub sortinit: String,
    pub sortinithash: String,
    pub extraname: Option<usize>,
    pub extradate: Option<usize>,
    /// `\strng` hashes, in output order.
    pub hashes: Vec<(String, String)>,
    pub namehash: String,
    pub labelalpha: Option<String>,
    pub extraalpha: Option<usize>,
    /// Uniquename of each name of the label name list (value and the
    /// part it needs), when enabled.
    pub un: Option<Vec<u8>>,
    /// Uniquelist: the names shown, when more than the truncation.
    pub ul: Option<usize>,
    pub labelprefix: Option<String>,
    pub extratitle: Option<usize>,
    pub extratitleyear: Option<usize>,
    /// `singletitle`, `uniquetitle`... set.
    pub flags: Vec<&'static str>,
}

/// A data list's entry: its index in the section, sorting object, labels.
pub(crate) struct ListEntry {
    pub idx: usize,
    pub sortobj: Vec<SortVal>,
    pub labels: Labels,
    /// Selected by the list's filters.
    pub shown: bool,
    /// Sort items computed for the list (`labelalpha`, `citeorder`...).
    pub extra: HashMap<String, String>,
}

/// Inherits fields from `parent` into `child` by the inheritance rules.
fn inherit(b: &Biber, parent: &Entry, child: &mut Entry) {
    let inh = &b.bcf.inheritance;
    let pair_matches =
        |(s, t): &(String, String)| (s == "*" || *s == parent.ty) && (t == "*" || *t == child.ty);
    let rules: Vec<&(String, Option<String>, Option<bool>, bool)> = inh
        .inherits
        .iter()
        .filter(|r| r.pairs.iter().any(pair_matches))
        .flat_map(|r| r.fields.iter())
        .collect();
    let mut inherit_all = inh.inherit_all;
    let mut override_target = inh.override_target;
    for (s, t, ia, ot) in &inh.type_defaults {
        if pair_matches(&(s.clone(), t.clone())) {
            if let Some(v) = ia {
                inherit_all = *v;
            }
            if let Some(v) = ot {
                override_target = *v;
            }
        }
    }
    for (f, v) in &parent.fields {
        let own: Vec<_> = rules.iter().filter(|r| r.0 == *f).collect();
        let note = |child: &mut Entry, target: &str| {
            if matches!(v, Value::Names(_)) {
                child
                    .inherited
                    .insert(target.to_owned(), (parent.key.clone(), f.clone()));
            }
        };
        if own.is_empty() {
            if inherit_all && (override_target || !child.fields.contains_key(f)) {
                child.fields.insert(f.clone(), v.clone());
                note(child, f);
            }
            continue;
        }
        for r in own {
            if r.3 {
                continue;
            }
            let target = r.1.clone().unwrap_or_else(|| f.clone());
            let ow = r.2.unwrap_or(override_target);
            if ow || !child.fields.contains_key(&target) {
                child.fields.insert(target.clone(), v.clone());
                note(child, &target);
            }
        }
    }
    for (p, m) in &parent.dates {
        child.dates.entry(p.clone()).or_insert_with(|| m.clone());
    }
}

fn keys_of(e: &Entry, f: &str) -> Vec<String> {
    match e.fields.get(f) {
        Some(Value::Keys(k)) => k.clone(),
        _ => Vec::new(),
    }
}

fn add_option(e: &mut Entry, k: &str, v: &str) {
    if !e.options.iter().any(|(x, _)| x == k) {
        e.options.push((k.to_owned(), v.to_owned()));
    }
}

/// Text for labels: braces and control words removed.
fn label_text(s: &str) -> String {
    crate::collate::nfc(&sort::sort_text(s))
}

/// A set entry as its labels and sorting see it: its own fields and
/// those of its first member.
fn set_view(data: &SectionData, e: &Entry) -> Entry {
    let mut v = e.clone();
    if let Some(first) = keys_of(e, "entryset").first()
        && let Some(&j) = data.index.get(first)
    {
        let m = &data.entries[j];
        for (f, val) in &m.fields {
            v.fields.entry(f.clone()).or_insert_with(|| val.clone());
        }
        for (p, d) in &m.dates {
            v.dates.entry(p.clone()).or_insert_with(|| d.clone());
        }
    }
    v
}

/// Sets, data inheritance (xdata), cross-references and their minimum
/// counts, xrefs, related entries.
pub(crate) fn resolve_relations(b: &mut Biber, data: &mut SectionData, all_cited: bool) {
    let mut included: Vec<String> = data
        .cite_order
        .iter()
        .filter(|k| data.index.contains_key(*k))
        .cloned()
        .collect();
    let is_in = |inc: &Vec<String>, k: &str| inc.iter().any(|x| x == k);
    // Granular XDATA references in name lists (`xdata=key-field-n`),
    // of the cited entries.
    let cited_idx: Vec<usize> = included.iter().map(|k| data.index[k]).collect();
    for i in cited_idx {
        let fields: Vec<String> = data.entries[i].fields.keys().cloned().collect();
        for f in fields {
            let Some(Value::Names(list)) = data.entries[i].fields.get(&f).cloned() else {
                continue;
            };
            if !list
                .names
                .iter()
                .any(|n| n.options.iter().any(|(k, _)| k == "xdata"))
            {
                continue;
            }
            let mut new = list.clone();
            for n in new.names.iter_mut() {
                let Some((_, r)) = n.options.iter().find(|(k, _)| k == "xdata").cloned() else {
                    continue;
                };
                // biber splits the reference at its first and last
                // hyphens.
                let resolved = r.split_once('-').and_then(|(key, rest)| {
                    let (field, idx) = rest.rsplit_once('-')?;
                    let idx: usize = idx.parse().ok()?;
                    let j = *data.index.get(key)?;
                    match data.entries[j].fields.get(field)? {
                        Value::Names(l) => l.names.get(idx.checked_sub(1)?).cloned(),
                        _ => None,
                    }
                });
                match resolved {
                    Some(r) => *n = r,
                    None => {
                        let e = &data.entries[i];
                        let msg = format!(
                            "{} entry '{}' has XDATA reference from field '{f}' that contains no source field (section {})",
                            e.ty, e.key, data.number
                        );
                        b.log.warn(&msg);
                        data.entries[i].warnings.push(msg);
                        *n = names::parse_name(&format!("xdata={r}"))
                            .ok()
                            .filter(|x| x.options.is_empty())
                            .unwrap_or_else(|| names::Name {
                                parts: [("family".to_owned(), vec![format!("xdata={r}")])]
                                    .into_iter()
                                    .collect(),
                                ..Default::default()
                            });
                    }
                }
            }
            data.entries[i].fields.insert(f, Value::Names(new));
        }
    }
    // XDATA.
    for i in 0..data.entries.len() {
        let xd = keys_of(&data.entries[i], "xdata");
        for k in xd {
            if let Some(&j) = data.index.get(&k) {
                let src = data.entries[j].clone();
                let e = &mut data.entries[i];
                for (f, v) in &src.fields {
                    e.fields.entry(f.clone()).or_insert_with(|| v.clone());
                }
                for (p, m) in &src.dates {
                    e.dates.entry(p.clone()).or_insert_with(|| m.clone());
                }
            }
        }
        data.entries[i].fields.remove("xdata");
    }
    // Sets.
    let mut k = 0;
    while k < included.len() {
        let key = included[k].clone();
        k += 1;
        let i = data.index[&key];
        if data.entries[i].ty != "set" {
            continue;
        }
        for m in keys_of(&data.entries[i], "entryset") {
            let Some(&j) = data.index.get(&m) else {
                continue;
            };
            let me = &mut data.entries[j];
            add_option(me, "skipbib", "true");
            add_option(me, "skipbiblist", "true");
            add_option(me, "skiplab", "true");
            if !me.in_sets.contains(&key) {
                me.in_sets.push(key.clone());
            }
            if !is_in(&included, &m) {
                included.push(m);
            }
        }
    }
    // Cross-references and xrefs.
    let min_cr: usize = b
        .opt("mincrossrefs")
        .or_else(|| b.bcf.biber.get("mincrossrefs"))
        .and_then(|v| v.as_str().parse().ok())
        .unwrap_or(2);
    let min_xr: usize = b
        .opt("minxrefs")
        .or_else(|| b.bcf.biber.get("minxrefs"))
        .and_then(|v| v.as_str().parse().ok())
        .unwrap_or(2);
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    let snapshot = included.clone();
    for key in &snapshot {
        let i = data.index[key];
        for f in ["crossref", "xref"] {
            let Some(parent) = keys_of(&data.entries[i], f).into_iter().next() else {
                continue;
            };
            match data.index.get(&parent).copied() {
                None => {
                    if f == "crossref" {
                        b.log.warn(&format!(
                            "I didn't find a database entry for crossref '{parent}' in entry '{key}' - ignoring (section {})",
                            data.number
                        ));
                    }
                    data.entries[i].fields.remove(f);
                }
                Some(j) => {
                    if f == "crossref" {
                        let p = data.entries[j].clone();
                        inherit(b, &p, &mut data.entries[i]);
                    }
                    *counts.entry((f.to_owned(), parent)).or_insert(0) += 1;
                }
            }
        }
    }
    for key in &snapshot {
        let i = data.index[key];
        for (f, min, flag) in [
            ("crossref", min_cr, "crossrefsource"),
            ("xref", min_xr, "xrefsource"),
        ] {
            let Some(parent) = keys_of(&data.entries[i], f).into_iter().next() else {
                continue;
            };
            let n = counts
                .get(&(f.to_owned(), parent.clone()))
                .copied()
                .unwrap_or(0);
            if is_in(&included, &parent) {
                continue;
            }
            if n >= min {
                included.push(parent.clone());
                let j = data.index[&parent];
                data.entries[j].source_flags.push(flag.to_owned());
            } else {
                data.entries[i].fields.remove(f);
            }
        }
    }
    // Related entries: clones. An entry's relations are resolved before
    // it is cloned, depth first, as biber numbers the clones.
    let mut done: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut w = 0;
    while w < included.len() {
        let i = data.index[&included[w]];
        w += 1;
        relate(data, i, all_cited, &mut included, &mut done);
    }
    data.cite_order = included;
}

/// Resolves the `related` field of entry `i`: its targets' relations
/// first, then their clones (keyed by the MD5 of the target's key).
fn relate(
    data: &mut SectionData,
    i: usize,
    all_cited: bool,
    included: &mut Vec<String>,
    done: &mut std::collections::HashSet<usize>,
) {
    if !done.insert(i) {
        return;
    }
    let rel = keys_of(&data.entries[i], "related");
    if rel.is_empty() {
        return;
    }
    let mut clones = Vec::new();
    for r in rel {
        let Some(&j) = data.index.get(&r) else {
            continue;
        };
        relate(data, j, all_cited, included, done);
        let ck = crate::md5::hex(r.as_bytes());
        if !data.index.contains_key(&ck) {
            let mut c = data.entries[j].clone();
            c.key = ck.clone();
            c.cited = false;
            // Clones count as cited by `\nocite{*}` only.
            c.nocite = all_cited;
            let own = std::mem::take(&mut c.options);
            add_option(&mut c, "skipbib", "true");
            add_option(&mut c, "skipbiblist", "true");
            add_option(&mut c, "skiplab", "true");
            for (k, v) in own {
                add_option(&mut c, &k, &v);
            }
            c.fields
                .insert("clonesourcekey".into(), Value::Literal(r.clone()));
            // A clone's relations are its source's, already resolved.
            done.insert(data.entries.len());
            data.index.insert(ck.clone(), data.entries.len());
            data.entries.push(c);
        }
        if !included.contains(&ck) {
            included.push(ck.clone());
        }
        clones.push(ck);
    }
    data.entries[i]
        .fields
        .insert("related".into(), Value::Keys(clones));
}

/// The hash string of a name: its parts by the name hash template.
fn name_hash_string(b: &Biber, n: &names::Name) -> String {
    // The parts of the template, in the data model's order (observed:
    // family, suffix, given for biblatex-fiwi's prefix, family, suffix,
    // given, ...).
    // biblatex 3.19 writes no template: every part counts then, as biber
    // 2.19 hashes them.
    let tmpl = b.bcf.namehash.get("global");
    let mut s = String::new();
    for part in b.bcf.datamodel.nameparts() {
        if tmpl.is_none_or(|t| t.iter().any(|p| p.name == part))
            && let Some(e) = n.parts.get(part)
        {
            s.push_str(&names::hash_text(e));
        }
    }
    s
}

/// The hash of a name list's first `visible` names, `+` marking names
/// left out (unless `nohashothers`).
fn list_hash(b: &Biber, l: &NameList, visible: usize, others: bool) -> String {
    let mut s: String = l
        .names
        .iter()
        .take(visible)
        .map(|n| name_hash_string(b, n))
        .collect();
    if others && (visible < l.names.len() || l.others) {
        s.push('+');
    }
    md5::hex(s.as_bytes())
}

/// The `fullhashraw` of a name list: every part of every name, in the
/// data model's order, whatever the hash template (observed: with
/// biblatex-fiwi's truefamily and truegiven, which the template leaves
/// out of `fullhash`).
fn raw_hash(b: &Biber, l: &NameList) -> String {
    let order = b.bcf.datamodel.nameparts();
    let mut s = String::new();
    for n in &l.names {
        for part in &order {
            if let Some(e) = n.parts.get(*part) {
                s.push_str(&names::hash_text(e));
            }
        }
    }
    if l.others {
        s.push('+');
    }
    md5::hex(s.as_bytes())
}

/// The hash of one name (`hash=` in the `.bbl` file).
pub(crate) fn name_hash(b: &Biber, n: &names::Name) -> String {
    md5::hex(name_hash_string(b, n).as_bytes())
}

impl Biber<'_> {
    /// Names shown under `max`/`min` options.
    pub(crate) fn visible(&self, e: &Entry, l: &NameList, kind: &str) -> usize {
        let max = self.entry_int(e, &format!("max{kind}names"));
        let min = self.entry_int(e, &format!("min{kind}names"));
        let n = l.names.len();
        if n > max { min.min(n) } else { n }
    }

    fn labelname(&self, e: &Entry) -> Option<String> {
        self.entry_opt_list(e, "labelnamespec")
            .into_iter()
            .map(|(f, _)| f)
            .find(|f| e.names(f).is_some() && self.use_field(e, f))
    }

    fn labeltitle(&self, e: &Entry) -> Option<String> {
        self.entry_opt_list(e, "labeltitlespec")
            .into_iter()
            .map(|(f, _)| f)
            .find(|f| e.field(f).is_some())
    }

    fn labeldate(&self, e: &Entry) -> Option<(String, Option<String>)> {
        for (f, ty) in self.entry_opt_list(e, "labeldatespec") {
            if ty == "string" {
                return Some((f, None));
            }
            if f == "year" {
                if let Some(y) = e.literal("year") {
                    return Some((String::new(), Some(y.to_owned())));
                }
                continue;
            }
            let prefix = f.strip_suffix("date").unwrap_or(&f).to_owned();
            if e.dates.contains_key(&prefix) {
                let y = e.literal(&format!("{prefix}year")).map(str::to_owned);
                return Some((prefix, y));
            }
        }
        None
    }

    /// The entries of a data list with their labels, sorted.
    pub(crate) fn build_list(
        &self,
        data: &SectionData,
        dl: &super::bcf::DataList,
    ) -> Vec<ListEntry> {
        let tmpl_name = dl
            .attrs
            .get("sortingtemplatename")
            .cloned()
            .unwrap_or_else(|| "nty".into());
        let tmpl = self
            .bcf
            .sorting
            .get(&tmpl_name)
            .cloned()
            .unwrap_or_default();
        let widths: PartWidths = sort::part_widths(&data.entries);
        let mut list: Vec<ListEntry> = Vec::new();
        for (pos, key) in data.cite_order.iter().enumerate() {
            let Some(&idx) = data.index.get(key) else {
                continue;
            };
            let view;
            let e = if data.entries[idx].ty == "set" {
                view = set_view(data, &data.entries[idx]);
                &view
            } else {
                &data.entries[idx]
            };
            // The labels are those of all entries; a list's filters
            // only select what it shows.
            let shown = dl
                .filters
                .iter()
                .all(|f| f.get("type") != Some("field") || e.field(&f.name).is_some());
            let mut labels = Labels {
                labelname: self.labelname(e),
                labeltitle: self.labeltitle(e),
                labelprefix: dl
                    .attrs
                    .get("labelprefix")
                    .filter(|p| !p.is_empty() && e.field("shorthand").is_none())
                    .cloned(),
                ..Default::default()
            };
            if self.entry_flag(e, "labeldateparts")
                && let Some((src, y)) = self.labeldate(e)
            {
                labels.labeldate = Some(src);
                labels.labelyear = y;
            }
            let mut extra: HashMap<String, String> = HashMap::new();
            let (order, intorder) = data
                .cite_orders
                .get(key)
                .copied()
                .unwrap_or((pos as i64 + 1, None));
            extra.insert("citeorder".into(), order.to_string());
            extra.insert("entrykey".into(), e.key.clone());
            extra.insert(
                "intciteorder".into(),
                intorder.map(|i| i.to_string()).unwrap_or_default(),
            );
            if self.entry_flag(e, "labelalpha") {
                labels.labelalpha = self.labelalpha(e, labels.labelname.as_deref(), false);
                if !self.entry_flag(e, "skiplab") {
                    let sortalpha = self
                        .labelalpha(e, labels.labelname.as_deref(), true)
                        .unwrap_or_default();
                    extra.insert("labelalpha".into(), sortalpha);
                } else {
                    labels.labelalpha = None;
                    extra.insert("labelalpha".into(), String::new());
                }
            }
            list.push(ListEntry {
                idx,
                sortobj: Vec::new(),
                labels,
                shown,
                extra,
            });
        }
        // Uniqueness first: uniquelist extends the names sorting uses.
        self.uniqueness(data, &mut list);
        for le in list.iter_mut() {
            let view;
            let e = if data.entries[le.idx].ty == "set" {
                view = set_view(data, &data.entries[le.idx]);
                &view
            } else {
                &data.entries[le.idx]
            };
            let ul = le.labels.labelname.clone().zip(le.labels.ul);
            le.sortobj = self.sort_object(e, &tmpl, &widths, &le.extra, ul);
        }
        if std::env::var_os("RETEX_BIB_DEBUG_SORT").is_some() {
            for le in &list {
                let v: Vec<String> = le.sortobj.iter().map(SortVal::text).collect();
                eprintln!("{} => {}", data.entries[le.idx].key, v.join(","));
            }
        }
        // Sort.
        if tmpl_name != "none" && !tmpl.elements.is_empty() {
            let coll = self.collator(&tmpl);
            let keys: Vec<Vec<Option<Vec<u16>>>> = list
                .iter()
                .map(|le| {
                    le.sortobj
                        .iter()
                        .map(|v| match v {
                            SortVal::Str(s) => Some(coll.sort_key(s)),
                            SortVal::Int(_) => None,
                        })
                        .collect()
                })
                .collect();
            let desc: Vec<bool> = tmpl
                .elements
                .iter()
                .map(|el| {
                    el.attrs
                        .get("sort_direction")
                        .is_some_and(|d| d == "descending")
                })
                .collect();
            let mut order: Vec<usize> = (0..list.len()).collect();
            order.sort_by(|&x, &y| {
                sort::compare(
                    &list[x].sortobj,
                    &list[y].sortobj,
                    &keys[x],
                    &keys[y],
                    &desc,
                )
            });
            let mut sorted = Vec::with_capacity(list.len());
            let mut taken: Vec<Option<ListEntry>> = list.into_iter().map(Some).collect();
            for i in order {
                sorted.push(taken[i].take().unwrap());
            }
            list = sorted;
        }
        // Entries the list does not show come after those it shows: they
        // count for the labels, but last.
        if list.iter().any(|le| !le.shown) {
            let (shown, hidden): (Vec<ListEntry>, Vec<ListEntry>) =
                list.into_iter().partition(|le| le.shown);
            list = shown;
            list.extend(hidden);
        }
        for le in list.iter_mut() {
            let e = &data.entries[le.idx];
            let mut labels = std::mem::take(&mut le.labels);
            self.hashes(e, &mut labels);
            le.labels = labels;
        }
        self.sortinits(data, &tmpl, &mut list);
        self.extras(data, &mut list);
        // `extraalpha`: identical labels, in sort order.
        let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, le) in list.iter().enumerate() {
            if let Some(a) = &le.labels.labelalpha {
                groups.entry(a.clone()).or_default().push(i);
            }
        }
        for g in groups.values().filter(|g| g.len() > 1) {
            for (n, &i) in g.iter().enumerate() {
                list[i].labels.extraalpha = Some(n + 1);
            }
        }
        list.retain(|le| le.shown);
        list
    }

    /// The alphabetic label by the label template (`sort`: with
    /// `sortalphaothers`).
    fn labelalpha(&self, e: &Entry, labelname: Option<&str>, sort: bool) -> Option<String> {
        let tmpl = self
            .bcf
            .labelalpha
            .get(&e.ty)
            .or_else(|| self.bcf.labelalpha.get("global"))?
            .clone();
        let mut out = String::new();
        for el in &tmpl {
            for part in el {
                let v = self.label_part(e, labelname, part, sort);
                if let Some(v) = v.filter(|v| !v.is_empty()) {
                    out.push_str(&v);
                    if part.flag("final") {
                        return Some(out);
                    }
                    break;
                }
            }
        }
        Some(out)
    }

    fn label_part(
        &self,
        e: &Entry,
        labelname: Option<&str>,
        part: &super::bcf::Part,
        sort: bool,
    ) -> Option<String> {
        let width: Option<usize> = part.get("substring_width").and_then(|w| w.parse().ok());
        let right = part.get("substring_side") == Some("right");
        let cut = |s: &str| -> String {
            let chars: Vec<char> = s.chars().collect();
            match width {
                Some(w) if w < chars.len() => {
                    if right {
                        chars[chars.len() - w..].iter().collect()
                    } else {
                        chars[..w].iter().collect()
                    }
                }
                _ => s.to_owned(),
            }
        };
        let name = if part.name == "labelname" {
            labelname?.to_owned()
        } else {
            part.name.clone()
        };
        if let Some(list) = e.names(&name) {
            let n = list.names.len();
            let max = self.entry_int(e, "maxalphanames");
            let min = self.entry_int(e, "minalphanames");
            let visible = if n > max { min.min(n) } else { n };
            if let Some(k) = part.get("ifnames") {
                let ok = match k.split_once('-') {
                    Some((a, b)) => {
                        let a: usize = a.parse().unwrap_or(0);
                        let b: usize = b.parse().unwrap_or(usize::MAX);
                        visible >= a && visible <= b
                    }
                    None => k.parse::<usize>().ok() == Some(visible),
                };
                if !ok {
                    return None;
                }
            }
            let useprefix = self.entry_flag(e, "useprefix");
            let ntmpl = self
                .bcf
                .labelalphaname
                .get("global")
                .cloned()
                .unwrap_or_default();
            let mut s = String::new();
            for nm in list.names.iter().take(visible) {
                for np in &ntmpl {
                    if np.get("use") == Some("1") && !useprefix {
                        continue;
                    }
                    let Some(els) = nm.parts.get(&np.name) else {
                        continue;
                    };
                    let text = label_text(&names::plain(els));
                    let w: Option<usize> = np
                        .get("substring_width")
                        .and_then(|w| w.parse().ok())
                        .or(width);
                    let t: String = if np.flag("substring_compound") {
                        text.split([' ', '-'])
                            .filter(|x| !x.is_empty())
                            .map(|x| x.chars().take(w.unwrap_or(1)).collect::<String>())
                            .collect()
                    } else {
                        match w {
                            Some(w) => text.chars().take(w).collect(),
                            None => text,
                        }
                    };
                    s.push_str(&t);
                }
            }
            if visible < n || list.others {
                let key = if sort {
                    "sortalphaothers"
                } else {
                    "alphaothers"
                };
                let others = self
                    .entry_opt(e, key)
                    .filter(|v| !v.is_empty())
                    .or_else(|| self.entry_opt(e, "alphaothers"))
                    .unwrap_or_else(|| "+".into());
                s.push_str(&others);
            }
            return Some(s);
        }
        let v = e.literal(&name)?;
        Some(cut(&label_text(v)))
    }

    /// `sortinit`: the first character of the first sort element after
    /// `presort`.
    fn sortinits(
        &self,
        _data: &SectionData,
        tmpl: &super::bcf::SortTemplate,
        list: &mut [ListEntry],
    ) {
        let c1 = self.collator_level(tmpl, 1);
        for le in list.iter_mut() {
            // The first element but `presort` that is neither empty
            // nor `0` (biber tests the value for truth).
            let text = le
                .sortobj
                .iter()
                .zip(tmpl.elements.iter())
                .filter(|(_, el)| !el.items.iter().any(|i| i.name == "presort"))
                .map(|(v, el)| (v.text(), el))
                .map(|(t, _)| t)
                .find(|t| !t.is_empty() && t != "0")
                .unwrap_or_default();
            let mut chars = text.chars();
            let mut init = String::new();
            if let Some(c) = chars.next() {
                init.push(c);
                for c in chars {
                    if ('\u{300}'..='\u{36F}').contains(&c) {
                        init.push(c);
                    } else {
                        break;
                    }
                }
            }
            let init = crate::collate::nfc(&init);
            le.labels.sortinithash = md5::hex(c1.view_sort_key(&init).as_bytes());
            le.labels.sortinit = init;
        }
    }

    fn hashes(&self, e: &Entry, labels: &mut Labels) {
        let mut out = Vec::new();
        let plus = !self.entry_flag(e, "nohashothers");
        if let Some(ln) = &labels.labelname
            && let Some(l) = e.names(ln)
        {
            let vis = self.visible(e, l, "cite").max(labels.ul.unwrap_or(0));
            let nh = list_hash(self, l, vis, plus);
            // A short name without its full form (a shortauthor that a
            // source map made) has no full hashes (observed).
            let full_field = if ln.starts_with("short") {
                self.entry_opt_list(e, "labelnamespec")
                    .into_iter()
                    .map(|(f, _)| f)
                    .find(|f| !f.starts_with("short") && e.names(f).is_some())
            } else {
                Some(ln.clone())
            };
            out.push(("namehash".to_owned(), nh.clone()));
            if let Some(fl) = full_field.as_deref().and_then(|f| e.names(f)) {
                let fh = list_hash(self, fl, fl.names.len(), true);
                out.push(("fullhash".to_owned(), fh));
                if !self.old_bbl() {
                    out.push(("fullhashraw".to_owned(), raw_hash(self, fl)));
                }
            }
            out.push((
                "bibnamehash".to_owned(),
                list_hash(
                    self,
                    l,
                    self.visible(e, l, "bib").max(labels.ul.unwrap_or(0)),
                    plus,
                ),
            ));
            labels.namehash = nh;
        }
        for (f, v) in &e.fields {
            if let Value::Names(l) = v {
                let ul = if labels.labelname.as_deref() == Some(f.as_str()) {
                    labels.ul.unwrap_or(0)
                } else {
                    0
                };
                out.push((
                    format!("{f}bibnamehash"),
                    list_hash(self, l, self.visible(e, l, "bib").max(ul), plus),
                ));
                out.push((
                    format!("{f}namehash"),
                    list_hash(self, l, self.visible(e, l, "cite").max(ul), plus),
                ));
                let fh = list_hash(self, l, l.names.len(), true);
                out.push((format!("{f}fullhash"), fh));
                if !self.old_bbl() {
                    out.push((format!("{f}fullhashraw"), raw_hash(self, l)));
                }
            }
        }
        labels.hashes = out;
    }

    /// The base of a name for uniqueness (prefix if used, family), and
    /// its given name in full and as initials.
    fn uniq_keys(&self, e: &Entry, n: &names::Name) -> (String, String, String) {
        let useprefix = n
            .options
            .iter()
            .find(|(k, _)| k == "useprefix")
            .map_or_else(
                || self.entry_flag(e, "useprefix"),
                |(_, v)| v == "true" || v == "1",
            );
        let tmpl = self
            .bcf
            .uniquename
            .get("global")
            .cloned()
            .unwrap_or_default();
        let mut base = String::new();
        let mut full = String::new();
        let mut init = String::new();
        for p in &tmpl {
            if p.get("use") == Some("1") && !useprefix {
                continue;
            }
            let Some(els) = n.parts.get(&p.name) else {
                continue;
            };
            if p.flag("base") {
                base.push_str(&names::plain(els));
                base.push('\u{0}');
            } else {
                // Braces count: `Pin{-}Yu` is not `Pin-Yu` to biber.
                full.push_str(&els.join(" "));
                full.push('\u{0}');
                init.push_str(&names::initials(els));
                init.push('\u{0}');
            }
        }
        (base, full, init)
    }

    /// `uniquename` and `uniquelist` over a data list.
    fn uniqueness(&self, data: &SectionData, list: &mut [ListEntry]) {
        // The label name lists considered.
        struct Item {
            li: usize,
            /// Its names count for others' uniqueness, but it gets none
            /// (skiplab).
            silent: bool,
            mode: String,
            vis: usize,
            keys: Vec<(String, String, String)>,
            truncated: bool,
            /// The list ends in `and others`: biber weighs all its names
            /// for uniquename.
            others: bool,
            year: String,
        }
        let mut items = Vec::new();
        for (li, le) in list.iter().enumerate() {
            let e = &data.entries[le.idx];
            if e.ty == "set" {
                continue;
            }
            let silent = self.entry_flag(e, "skiplab");
            let Some(l) = le.labels.labelname.as_ref().and_then(|f| e.names(f)) else {
                continue;
            };
            let mode = match self.entry_opt(e, "uniquename").as_deref() {
                Some("true") | Some("1") => "full".to_owned(),
                Some("false") | Some("0") | None => "false".to_owned(),
                Some(m) => m.to_owned(),
            };
            let vis = self.visible(e, l, "cite");
            items.push(Item {
                li,
                silent,
                mode,
                vis,
                keys: l.names.iter().map(|n| self.uniq_keys(e, n)).collect(),
                truncated: vis < l.names.len() || l.others,
                others: l.others,
                year: le.labels.labelyear.clone().unwrap_or_default(),
            });
        }
        // Uniquename, then uniquelist, then uniquename again over the
        // names uniquelist shows.
        for pass in 0..2 {
            // Uniquename.
            let considered =
                |it: &Item, k: usize| it.mode.starts_with("all") || it.others || k < it.vis;
            // base -> distinct fulls, (base, init) -> distinct fulls.
            let group_key = |it: &Item| -> Option<String> {
                if it.mode.starts_with("min") {
                    let mut k: String = it.keys.iter().take(it.vis).map(|x| x.0.clone()).collect();
                    if it.truncated {
                        k.push('+');
                    }
                    if it.mode.starts_with("minyear") {
                        k.push('\u{1}');
                        k.push_str(&it.year);
                    }
                    Some(k)
                } else {
                    None
                }
            };
            let mut fulls: HashMap<(Option<String>, String), std::collections::HashSet<String>> =
                HashMap::new();
            let mut inits: HashMap<
                (Option<String>, String, String),
                std::collections::HashSet<String>,
            > = HashMap::new();
            for it in &items {
                if it.mode == "false" {
                    continue;
                }
                let g = group_key(it);
                for (k, (base, full, init)) in it.keys.iter().enumerate() {
                    if !considered(it, k) {
                        continue;
                    }
                    fulls
                        .entry((g.clone(), base.clone()))
                        .or_default()
                        .insert(full.clone());
                    inits
                        .entry((g.clone(), base.clone(), init.clone()))
                        .or_default()
                        .insert(full.clone());
                }
            }
            for it in &items {
                if it.mode == "false" || it.silent {
                    continue;
                }
                let g = group_key(it);
                let full_mode = it.mode.ends_with("full");
                let un: Vec<u8> = it
                    .keys
                    .iter()
                    .enumerate()
                    .map(|(k, (base, full, init))| {
                        if !considered(it, k) || full.is_empty() {
                            return 0;
                        }
                        let n_full = fulls.get(&(g.clone(), base.clone())).map_or(0, |s| s.len());
                        if n_full <= 1 {
                            return 0;
                        }
                        let n_init = inits
                            .get(&(g.clone(), base.clone(), init.clone()))
                            .map_or(0, |s| s.len());
                        if n_init <= 1 {
                            1
                        } else if full_mode {
                            2
                        } else {
                            0
                        }
                    })
                    .collect();
                list[it.li].labels.un = Some(un);
            }
            if pass == 1 {
                break;
            }
            // Uniquelist.
            for it in items.iter().filter(|it| !it.silent) {
                let e = &data.entries[list[it.li].idx];
                let ulmode = self.entry_opt(e, "uniquelist").unwrap_or_default();
                if !matches!(ulmode.as_str(), "true" | "1" | "minyear") || !it.truncated {
                    continue;
                }
                let n = it.keys.len();
                // The first `k` names, and whether the list goes on: a
                // list is told apart from another when they differ in
                // either. Identical lists cannot be told apart and do not
                // count.
                let same = |o: &Item, k: usize| {
                    o.keys.len() >= k
                        && it.keys[..k]
                            .iter()
                            .zip(&o.keys[..k])
                            .all(|(a, b)| a.0 == b.0 && a.1 == b.1)
                };
                let others: Vec<&Item> = items
                    .iter()
                    .filter(|o| o.li != it.li)
                    .filter(|o| ulmode != "minyear" || o.year == it.year)
                    .filter(|o| !(o.keys.len() == n && same(o, n)))
                    .collect();
                // Only lists sharing the names shown get a value, and
                // not when they are all shown.
                if it.vis >= n || !others.iter().any(|o| same(o, it.vis)) {
                    continue;
                }
                let mut need = it.vis;
                while need < n
                    && others
                        .iter()
                        .any(|o| same(o, need) && (o.keys.len() > need) == (n > need))
                {
                    need += 1;
                }
                // All but one name shown, told apart from a list of just
                // those names only by going on: all are shown.
                if need + 1 == n && others.iter().any(|o| same(o, need)) {
                    need = n;
                }
                list[it.li].labels.ul = Some(need);
            }
            for it in items.iter_mut() {
                if let Some(u) = list[it.li].labels.ul {
                    it.vis = it.vis.max(u);
                }
            }
        }
    }

    /// The label name as citations show it, which `extraname` and
    /// `extradate` tell apart: each visible name's base parts (prefix and
    /// family), its initials or given name where uniquename adds them,
    /// and whether names are left out.
    fn extra_name_key(&self, e: &Entry, labels: &Labels) -> String {
        let Some(l) = labels.labelname.as_ref().and_then(|f| e.names(f)) else {
            return String::new();
        };
        let vis = self.visible(e, l, "cite").max(labels.ul.unwrap_or(0));
        let tmpl = self
            .bcf
            .uniquename
            .get("global")
            .cloned()
            .unwrap_or_default();
        let mut key = String::new();
        for (k, n) in l.names.iter().take(vis).enumerate() {
            let un = labels
                .un
                .as_ref()
                .and_then(|u| u.get(k).copied())
                .unwrap_or(0);
            for p in &tmpl {
                let Some(els) = n.parts.get(&p.name) else {
                    continue;
                };
                // As in hashes: `R` and `R.` are the same.
                if p.flag("base") || un == 2 {
                    key.push_str(&names::hash_text(els));
                } else if un == 1 {
                    key.push_str(&names::initials(els));
                }
                key.push('\u{0}');
            }
            key.push('\u{1}');
        }
        if (vis < l.names.len() || l.others) && !self.entry_flag(e, "nohashothers") {
            key.push('+');
        }
        key
    }

    /// `extraname` and `extradate`: numbers in sort order for entries
    /// with the same label name (and year), when there are several.
    fn extras(&self, data: &SectionData, list: &mut [ListEntry]) {
        let mut name_groups: HashMap<String, Vec<usize>> = HashMap::new();
        let mut date_groups: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, le) in list.iter().enumerate() {
            let e = &data.entries[le.idx];
            if self.entry_flag(e, "skiplab") {
                continue;
            }
            let nh = self.extra_name_key(e, &le.labels);
            if !nh.is_empty() {
                name_groups.entry(nh.clone()).or_default().push(i);
            }
            if let Some(y) = &le.labels.labelyear {
                let y = match le.labels.labeldate.as_deref() {
                    Some(p) if p != "nodate" => match e.literal(&format!("{p}endyear")) {
                        Some(ey) => format!("{y}-{ey}"),
                        None => y.clone(),
                    },
                    _ => y.clone(),
                };
                let ctx = if nh.is_empty() {
                    le.labels
                        .labeltitle
                        .as_ref()
                        .and_then(|t| e.literal(t))
                        .unwrap_or("")
                        .to_owned()
                } else {
                    nh
                };
                date_groups
                    .entry(format!("{ctx}\u{0}{y}"))
                    .or_default()
                    .push(i);
            }
        }
        for g in name_groups.values().filter(|g| g.len() > 1) {
            for (n, &i) in g.iter().enumerate() {
                list[i].labels.extraname = Some(n + 1);
            }
        }
        for g in date_groups.values().filter(|g| g.len() > 1) {
            for (n, &i) in g.iter().enumerate() {
                list[i].labels.extradate = Some(n + 1);
            }
        }
        self.works(data, list);
    }

    /// `extratitle`, `extratitleyear` and the work uniqueness tests
    /// (`singletitle`, `uniquetitle`, `uniquebaretitle`, `uniquework`,
    /// `uniqueprimaryauthor`).
    fn works(&self, data: &SectionData, list: &mut [ListEntry]) {
        let mut groups: HashMap<(u8, String), Vec<usize>> = HashMap::new();
        let mut primary: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        let mut primary_of: HashMap<usize, String> = HashMap::new();
        for (i, le) in list.iter().enumerate() {
            // Sets count with their first member's data; related clones do
            // not count.
            let view;
            let e = if data.entries[le.idx].ty == "set" {
                view = set_view(data, &data.entries[le.idx]);
                &view
            } else {
                &data.entries[le.idx]
            };
            let clone = e.literal("clonesourcekey").is_some();
            let name = self.extra_name_key(e, &le.labels);
            let title = le
                .labels
                .labeltitle
                .as_ref()
                .and_then(|t| e.literal(t))
                .map(str::to_owned);
            let mut add = |kind: u8, key: String| {
                if !clone {
                    groups.entry((kind, key)).or_default().push(i)
                }
            };
            if !name.is_empty() {
                add(0, name.clone());
            }
            if let Some(t) = &title {
                add(1, t.clone());
                if name.is_empty() {
                    add(2, t.clone());
                } else {
                    add(3, format!("{name}\u{2}{t}"));
                }
                if let Some(y) = &le.labels.labelyear {
                    add(4, format!("{t}\u{2}{y}"));
                }
            }
            if let Some(n) = le
                .labels
                .labelname
                .as_ref()
                .and_then(|f| e.names(f))
                .and_then(|l| l.names.first())
            {
                let (base, _, _) = self.uniq_keys(e, n);
                primary
                    .entry(base.clone())
                    .or_default()
                    .insert(name_hash(self, n));
                primary_of.insert(i, base);
            }
        }
        let size = |kind: u8, key: &str| groups.get(&(kind, key.to_owned())).map_or(0, Vec::len);
        for (i, le) in list.iter_mut().enumerate() {
            let e = &data.entries[le.idx];
            if e.ty == "set" {
                continue;
            }
            let name = self.extra_name_key(e, &le.labels);
            let title = le
                .labels
                .labeltitle
                .as_ref()
                .and_then(|t| e.literal(t))
                .map(str::to_owned);
            let clone = e.literal("clonesourcekey").is_some();
            let mut flags = Vec::new();
            if !clone
                && self.entry_flag(e, "singletitle")
                && !name.is_empty()
                && size(0, &name) == 1
            {
                flags.push("singletitle");
            }
            if let Some(t) = title.as_ref().filter(|_| !clone) {
                if self.entry_flag(e, "uniquetitle") && size(1, t) == 1 {
                    flags.push("uniquetitle");
                }
                if self.entry_flag(e, "uniquebaretitle") && name.is_empty() && size(2, t) == 1 {
                    flags.push("uniquebaretitle");
                }
                if self.entry_flag(e, "uniquework")
                    && !name.is_empty()
                    && size(3, &format!("{name}\u{2}{t}")) == 1
                {
                    flags.push("uniquework");
                }
            }
            if self.entry_flag(e, "uniqueprimaryauthor")
                && let Some(base) = primary_of.get(&i)
                && primary.get(base).is_some_and(|s| s.len() == 1)
            {
                flags.push("uniqueprimaryauthor");
            }
            le.labels.flags = flags;
        }
        // The extra counters, in sort order.
        for ((kind, _), g) in &groups {
            if g.len() < 2 || !matches!(kind, 3 | 4) {
                continue;
            }
            let g: Vec<usize> = g
                .iter()
                .copied()
                .filter(|&i| !self.entry_flag(&data.entries[list[i].idx], "skiplab"))
                .collect();
            if g.len() < 2 {
                continue;
            }
            for (n, &i) in g.iter().enumerate() {
                let e = &data.entries[list[i].idx];
                if *kind == 3 && self.entry_flag(e, "labeltitle") {
                    list[i].labels.extratitle = Some(n + 1);
                }
                if *kind == 4 && self.entry_flag(e, "labeltitleyear") {
                    list[i].labels.extratitleyear = Some(n + 1);
                }
            }
        }
    }
}
