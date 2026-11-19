//! Source maps (`\DeclareSourcemap`): the steps that change entry types
//! and fields as entries are read, the user's maps first, then the
//! style's, then the driver's.

use super::Biber;
use super::bcf::{Map, MapStep};
use super::bib::RawEntry;

/// Applies the maps of the control file to an entry; `None` if a map
/// drops it.
pub(crate) fn apply(b: &mut Biber, mut e: RawEntry, ds: &str) -> Option<RawEntry> {
    let levels = ["user", "style", "driver"];
    for level in levels {
        let maps: Vec<(bool, Map)> = b
            .bcf
            .sourcemaps
            .iter()
            .filter(|m| m.level == level && (m.datatype == "bibtex" || m.datatype.is_empty()))
            .flat_map(|m| m.maps.iter().map(move |x| (m.overwrite, x.clone())))
            .collect();
        for (overwrite, map) in maps {
            let ow = overwrite || map.attrs.get("map_overwrite").is_some_and(|v| v == "1");
            if !map.per_type.is_empty()
                && !map.per_type.iter().any(|t| t.eq_ignore_ascii_case(&e.ty))
            {
                continue;
            }
            if map
                .per_nottype
                .iter()
                .any(|t| t.eq_ignore_ascii_case(&e.ty))
            {
                continue;
            }
            if !map.per_datasource.is_empty() && !map.per_datasource.iter().any(|d| d == ds) {
                continue;
            }
            if !run_map(&map, &mut e, ow) {
                return None;
            }
        }
    }
    Some(e)
}

fn get<'e>(e: &'e RawEntry, f: &str) -> Option<&'e str> {
    e.fields
        .iter()
        .find(|(k, _)| k == f)
        .map(|(_, v)| v.as_str())
}

fn set(e: &mut RawEntry, f: &str, v: String) {
    match e.fields.iter_mut().find(|(k, _)| k == f) {
        Some(slot) => slot.1 = v,
        None => e.fields.push((f.to_owned(), v)),
    }
}

fn remove(e: &mut RawEntry, f: &str) {
    e.fields.retain(|(k, _)| k != f);
}

/// `value` with `$1` to `$9` replaced by the groups of the map's last
/// `match` (biblatex-chicago: `fieldvalue=\regexp{{$1}}` after
/// `match=\regexp{(.*)}`).
fn with_groups(value: &str, groups: &[Option<String>]) -> String {
    let c: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '$'
            && let Some(g) = c.get(i + 1).and_then(|d| d.to_digit(10))
            && !groups.is_empty()
        {
            if let Some(Some(t)) = groups.get(g as usize) {
                out.push_str(t);
            }
            i += 2;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// Runs a map's steps; false if the entry is to be dropped.
fn run_map(map: &Map, e: &mut RawEntry, overwrite: bool) -> bool {
    let mut last_value: Option<String> = None;
    let mut groups: Vec<Option<String>> = Vec::new();
    for step in &map.steps {
        if !run_step(step, e, overwrite, &mut last_value, &mut groups) {
            if step.flag("map_final") {
                return true;
            }
            continue;
        }
        if step.flag("map_entry_null") {
            return false;
        }
    }
    true
}

/// One step; false if its source did not match.
fn run_step(
    step: &MapStep,
    e: &mut RawEntry,
    overwrite: bool,
    last: &mut Option<String>,
    groups: &mut Vec<Option<String>>,
) -> bool {
    let lc = |s: &str| s.to_lowercase();
    if let Some(src) = step.get("map_type_source") {
        if !src.eq_ignore_ascii_case(&e.ty) {
            return false;
        }
        if let Some(t) = step.get("map_type_target") {
            e.ty = lc(t);
        }
        return true;
    }
    if let Some(src) = step.get("map_field_source") {
        let src = lc(src);
        let Some(value) = get(e, &src).map(str::to_owned) else {
            return false;
        };
        if let Some(re) = step.get("map_match") {
            let Some(m) = super::sort::regex_match(re, &value) else {
                return false;
            };
            *groups = super::sort::regex_captures(re, &value).unwrap_or_default();
            if let Some(repl) = step.get("map_replace") {
                let new = super::sort::regex_replace(re, &value, repl);
                set(e, &src, new);
            }
            *last = Some(m);
        } else if let Some(re) = step.get("map_notmatch")
            && super::sort::regex_match(re, &value).is_some()
        {
            return false;
        }
        *last = Some(get(e, &src).unwrap_or("").to_owned());
        if let Some(t) = step.get("map_field_target") {
            let t = lc(t);
            if get(e, &t).is_some() && !overwrite {
                return true;
            }
            let v = get(e, &src).unwrap_or("").to_owned();
            remove(e, &src);
            set(e, &t, v);
        }
        if step.get("map_field_set").is_none() {
            return true;
        }
    }
    if let Some(f) = step.get("map_field_set") {
        let f = lc(f);
        if step.flag("map_null") {
            remove(e, &f);
            return true;
        }
        if get(e, &f).is_some() && !overwrite && !step.flag("map_append") {
            return true;
        }
        let value = if step.flag("map_origfieldval") {
            last.clone().unwrap_or_default()
        } else {
            with_groups(step.get("map_field_value").unwrap_or(""), groups)
        };
        if step.flag("map_append") {
            let old = get(e, &f).unwrap_or("").to_owned();
            let sep = if old.is_empty() { "" } else { "," };
            set(e, &f, format!("{old}{sep}{value}"));
        } else {
            set(e, &f, value);
        }
        return true;
    }
    true
}
