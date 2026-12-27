//! The `.bbl` file, format 3.3: per section, per data list, the entries
//! with their names, lists, hashes, labels and fields, in biber's order.

use std::collections::HashMap;

use super::labels::{ListEntry, name_hash};
use super::names::{self, Name};
use super::{Biber, Entry, SectionData, Value, latex};

const HEADER: &str = "% $ biblatex auxiliary file $
% $ biblatex bbl format version VERSION $
% Do not modify the above lines!
%
% This is an auxiliary file used by the 'biblatex' package.
% This file may safely be deleted. It will be recreated by
% biber as required.
%
\\begingroup
\\makeatletter
\\@ifundefined{ver@biblatex.sty}
  {\\@latex@error
     {Missing 'biblatex' package}
     {The bibliography requires the 'biblatex' package.}
      \\aftergroup\\endinput}
  {}
\\endgroup

";

/// Writes the `.bbl` file.
pub(crate) fn write(b: &Biber, sections: &mut [SectionData]) -> String {
    let mut out = HEADER.replacen("VERSION", &b.bbl_version, 1);
    // The data sources' @preamble, one per line (observed in biber 2.22).
    if !b.preambles.is_empty() {
        out.push_str("\\preamble{%\n");
        for p in &b.preambles {
            out.push_str(p.trim());
            out.push_str("%\n");
        }
        out.push_str("}\n\n");
    }
    for data in sections.iter() {
        if data.cite_order.is_empty() {
            continue;
        }
        out.push_str(&format!("\n\\refsection{{{}}}\n", data.number));
        let mut lists: Vec<_> = b
            .bcf
            .datalists
            .iter()
            .filter(|dl| dl.section == data.number)
            .cloned()
            .collect();
        // The default data list (the global sorting template) is there
        // too; lists with other templates come first (biber's order).
        let default_tmpl = b
            .opt("sortingtemplatename")
            .map(|v| v.as_str().to_owned())
            .unwrap_or_else(|| "nty".into());
        lists.sort_by_key(|dl| dl.attrs.get("sortingtemplatename") == Some(&default_tmpl));
        // The last part is the name hash template's, which format 3.2
        // (biblatex 3.19) lacks.
        let default_name = if b.old_bbl() {
            format!("{default_tmpl}/global//global/global")
        } else {
            format!("{default_tmpl}/global//global/global/global")
        };
        if !lists.iter().any(|dl| dl.name == default_name) {
            let tmpl = default_tmpl.clone();
            let mut dl = super::bcf::DataList {
                section: data.number,
                name: default_name.clone(),
                ty: "entry".into(),
                ..Default::default()
            };
            dl.attrs.insert("sortingtemplatename".into(), tmpl);
            lists.push(dl);
        }
        for dl in &lists {
            let list = b.build_list(data, dl);
            out.push_str(&format!("  \\datalist[{}]{{{}}}\n", dl.ty, dl.name));
            let by_key: HashMap<&str, &ListEntry> = list
                .iter()
                .map(|le| (data.entries[le.idx].key.as_str(), le))
                .collect();
            // XDATA entries count for labels but are not written.
            for le in list.iter().filter(|le| data.entries[le.idx].ty != "xdata") {
                entry(b, data, le, &by_key, &dl.ty, &mut out);
            }
            out.push_str("  \\enddatalist\n");
        }
        // The other keys of entries (`ids`), by alias.
        let mut aliases: Vec<(&str, &str)> = data
            .entries
            .iter()
            .filter_map(|e| match e.field("ids") {
                Some(Value::Keys(ks)) => Some((e, ks)),
                _ => None,
            })
            .flat_map(|(e, ks)| ks.iter().map(move |k| (k.as_str(), e.key.as_str())))
            .collect();
        aliases.sort();
        for (alias, key) in aliases {
            out.push_str(&format!("  \\keyalias{{{alias}}}{{{key}}}\n"));
        }
        out.push_str("\\endrefsection\n");
    }
    out.push_str("\\endinput\n\n");
    out
}

/// A value as written: LaTeX for safe characters if asked.
fn enc(b: &Biber, s: &str) -> String {
    let ascii = b
        .bcf
        .biber
        .get("output_encoding")
        .is_some_and(|v| v.as_str() == "ascii");
    if b.options.output_safechars || ascii {
        latex::encode(s, ascii)
    } else {
        s.to_owned()
    }
}

/// An element of a name part as written: a fully braced element keeps
/// its spaces.
fn part_text(b: &Biber, elements: &[String]) -> String {
    enc(b, &names::join_part(elements))
}

fn name_block(b: &Biber, e: &Entry, n: &Name, un: Option<u8>, out: &mut String) {
    let mut opts: Vec<String> = Vec::new();
    if let Some(u) = un {
        opts.push(format!("un={u}"));
        opts.push(format!(
            "uniquepart={}",
            if u == 0 { "base" } else { "given" }
        ));
    }
    opts.extend(n.options.iter().map(|(k, v)| format!("{k}={v}")));
    opts.push(format!("hash={}", name_hash(b, n)));
    // The parts that are not the base get their own uniqueness value.
    let useprefix = n
        .options
        .iter()
        .find(|(k, _)| k == "useprefix")
        .map_or_else(
            || b.entry_flag(e, "useprefix"),
            |(_, v)| v == "true" || v == "1",
        );
    out.push_str(&format!("        {{{{{}}}{{%\n", opts.join(",")));
    let mut lines = Vec::new();
    // In the data model's order (biber writes suffix before given when
    // the model has prefix, family, suffix, given).
    let order = b.bcf.datamodel.nameparts();
    let mut parts: Vec<(&String, &Vec<String>)> = n.parts.iter().collect();
    parts.sort_by_key(|(p, _)| order.iter().position(|o| o == p).unwrap_or(order.len()));
    for (part, elements) in parts {
        lines.push(format!("{part}={{{}}}", part_text(b, elements)));
        let init = match n.explicit_initials.get(part) {
            Some(i) => format!("{i}\\bibinitperiod"),
            None => names::initials(elements),
        };
        lines.push(format!("{part}i={{{}}}", enc(b, &init)));
        if let Some(u) = un {
            let base = part == "family" || (part == "prefix" && useprefix);
            if !base {
                let v = if part == "given" { u } else { 0 };
                lines.push(format!("{part}un={v}"));
            }
        }
    }
    let n_lines = lines.len();
    for (i, l) in lines.iter().enumerate() {
        out.push_str("           ");
        out.push_str(l);
        if i + 1 < n_lines {
            out.push_str(",\n");
        } else {
            out.push_str("}}%\n");
        }
    }
}

fn entry(
    b: &Biber,
    data: &SectionData,
    le: &ListEntry,
    by_key: &HashMap<&str, &ListEntry>,
    dl_ty: &str,
    out: &mut String,
) {
    let e: &Entry = &data.entries[le.idx];
    let dm = &b.bcf.datamodel;
    // Sorted by name (observed: `options = {pseudoauthor=true,
    // oldbookauthor=true}` is written oldbookauthor=true,pseudoauthor=true).
    let mut opts: Vec<String> = e.options.iter().map(|(k, v)| format!("{k}={v}")).collect();
    opts.sort();
    out.push_str(&format!(
        "    \\entry{{{}}}{{{}}}{{{}}}{}\n",
        e.key,
        e.ty,
        opts.join(","),
        // `\entry` has a fourth argument from format 3.3 on.
        if b.old_bbl() { "" } else { "{}" }
    ));
    let l = &le.labels;
    let output_field = |f: &str| -> bool {
        f != "clonesourcekey" && dm.fields.get(f).is_some_and(|d| !d.skip_output)
    };
    if e.ty == "set" {
        if let Some(Value::Keys(m)) = e.field("entryset") {
            out.push_str(&format!("      \\set{{{}}}\n", m.join(",")));
        }
        if let Some(a) = &l.labelalpha {
            out.push_str(&format!("      \\field{{labelalpha}}{{{}}}\n", enc(b, a)));
        }
        out.push_str(&format!("      \\field{{sortinit}}{{{}}}\n", l.sortinit));
        out.push_str(&format!(
            "      \\field{{sortinithash}}{{{}}}\n",
            l.sortinithash
        ));
        if let Some(p) = &l.labelprefix {
            out.push_str(&format!("      \\field{{labelprefix}}{{{p}}}\n"));
        }
        if let Some(n) = l.extraalpha {
            out.push_str(&format!("      \\field{{extraalpha}}{{{n}}}\n"));
        }
        for (f, v) in &e.fields {
            if let Value::Literal(s) = v
                && output_field(f)
            {
                out.push_str(&format!("      \\field{{{f}}}{{{}}}\n", enc(b, s)));
            }
        }
        out.push_str("    \\endentry\n");
        return;
    }
    for s in &e.in_sets {
        out.push_str(&format!("      \\inset{{{s}}}\n"));
    }
    // `more` flags.
    for (f, v) in &e.fields {
        if let Value::Names(nl) = v
            && nl.others
            && output_field(f)
        {
            out.push_str(&format!("      \\true{{more{f}}}\n"));
        }
    }
    if let Some(ln) = &l.labelname
        && e.names(ln).is_some_and(|nl| nl.others)
    {
        out.push_str("      \\true{morelabelname}\n");
    }
    for (f, v) in &e.fields {
        if let Value::List(_, true) = v
            && output_field(f)
        {
            out.push_str(&format!("      \\true{{more{f}}}\n"));
        }
    }
    // Names.
    for (f, v) in &e.fields {
        if let Value::Names(nl) = v
            && output_field(f)
        {
            let is_label = l.labelname.as_deref() == Some(f.as_str());
            let opts = match l.ul {
                Some(u) if is_label => format!("ul={u}"),
                _ => String::new(),
            };
            out.push_str(&format!(
                "      \\name{{{f}}}{{{}}}{{{opts}}}{{%\n",
                nl.names.len()
            ));
            // A list inherited from the parent's label name list carries
            // its uniqueness values.
            let shared = e.inherited.get(f).and_then(|(pk, pf)| {
                let p = by_key.get(pk.as_str())?;
                (p.labels.labelname.as_deref() == Some(pf.as_str()))
                    .then_some(p.labels.un.as_ref())
                    .flatten()
            });
            for (k, n) in nl.names.iter().enumerate() {
                let un = if is_label {
                    l.un.as_ref().and_then(|u| u.get(k).copied())
                } else {
                    shared.and_then(|u| u.get(k).copied())
                };
                name_block(b, e, n, un, out);
            }
            out.push_str("      }\n");
        }
    }
    // Lists.
    for (f, v) in &e.fields {
        if let Value::List(items, _) = v
            && output_field(f)
        {
            out.push_str(&format!("      \\list{{{f}}}{{{}}}{{%\n", items.len()));
            for it in items {
                out.push_str(&format!("        {{{}}}%\n", enc(b, it)));
            }
            out.push_str("      }\n");
        }
    }
    for (k, v) in &l.hashes {
        let field = k
            .strip_suffix("bibnamehash")
            .or_else(|| k.strip_suffix("fullhashraw"))
            .or_else(|| k.strip_suffix("fullhash"))
            .or_else(|| k.strip_suffix("namehash"))
            .unwrap_or("");
        if !field.is_empty() && !output_field(field) {
            continue;
        }
        out.push_str(&format!("      \\strng{{{k}}}{{{v}}}\n"));
    }
    if let Some(n) = l.extraname {
        out.push_str(&format!("      \\field{{extraname}}{{{n}}}\n"));
    }
    if let Some(a) = &l.labelalpha {
        out.push_str(&format!("      \\field{{labelalpha}}{{{}}}\n", enc(b, a)));
    }
    // An entry list writes an empty sortinit, a filtered list does not.
    if !l.sortinit.is_empty() || dl_ty == "entry" {
        out.push_str(&format!(
            "      \\field{{sortinit}}{{{}}}\n",
            enc(b, &l.sortinit)
        ));
        out.push_str(&format!(
            "      \\field{{sortinithash}}{{{}}}\n",
            l.sortinithash
        ));
    }
    if let Some(n) = l.extradate {
        out.push_str(&format!("      \\field{{extradate}}{{{n}}}\n"));
    }
    if l.labelyear.is_some() && !b.entry_flag(e, "skiplab") {
        out.push_str("      \\field{extradatescope}{labelyear}\n");
    }
    if let Some(d) = &l.labeldate {
        out.push_str(&format!("      \\field{{labeldatesource}}{{{d}}}\n"));
    }
    if let Some(n) = l.extratitle {
        out.push_str(&format!("      \\field{{extratitle}}{{{n}}}\n"));
    }
    if let Some(n) = l.extratitleyear {
        out.push_str(&format!("      \\field{{extratitleyear}}{{{n}}}\n"));
    }
    if let Some(p) = &l.labelprefix {
        out.push_str(&format!("      \\field{{labelprefix}}{{{p}}}\n"));
    }
    if let Some(n) = l.extraalpha {
        out.push_str(&format!("      \\field{{extraalpha}}{{{n}}}\n"));
    }
    if e.source_flags.iter().any(|f| f == "crossrefsource") {
        out.push_str("      \\true{crossrefsource}\n");
    }
    for f in &l.flags {
        out.push_str(&format!("      \\true{{{f}}}\n"));
    }
    if let Some(n) = &l.labelname {
        out.push_str(&format!("      \\field{{labelnamesource}}{{{n}}}\n"));
    }
    if e.source_flags.iter().any(|f| f == "xrefsource") {
        out.push_str("      \\true{xrefsource}\n");
    }
    if let Some(t) = &l.labeltitle {
        out.push_str(&format!("      \\field{{labeltitlesource}}{{{t}}}\n"));
    }
    if let Some(c) = e.literal("clonesourcekey") {
        out.push_str(&format!("      \\field{{clonesourcekey}}{{{c}}}\n"));
    }
    // Plain fields, in alphabetical order.
    for (f, v) in &e.fields {
        if !output_field(f) {
            continue;
        }
        match v {
            Value::Literal(s) => {
                out.push_str(&format!("      \\field{{{f}}}{{{}}}\n", enc(b, s)));
            }
            Value::Keys(k) if f == "crossref" || f == "xref" => {
                out.push_str(&format!("      \\strng{{{f}}}{{{}}}\n", k.join(",")));
            }

            _ => {}
        }
    }
    // Date flags.
    for (prefix, m) in &e.dates {
        let p = prefix.as_str();
        if let Some(u) = &m.unspecified {
            out.push_str(&format!("      \\field{{{p}dateunspecified}}{{{u}}}\n"));
        }
        if m.circa {
            out.push_str(&format!("      \\true{{{p}datecirca}}\n"));
        }
        if m.uncertain {
            out.push_str(&format!("      \\true{{{p}dateuncertain}}\n"));
        }
        if m.unknown {
            out.push_str(&format!("      \\true{{{p}dateunknown}}\n"));
        }
        if m.end_circa {
            out.push_str(&format!("      \\true{{{p}enddatecirca}}\n"));
        }
        if m.end_uncertain {
            out.push_str(&format!("      \\true{{{p}enddateuncertain}}\n"));
        }
        if let Some(era) = m.end_era {
            out.push_str(&format!("      \\field{{{p}enddateera}}{{{era}}}\n"));
        }
        if m.end_unknown {
            out.push_str(&format!("      \\true{{{p}enddateunknown}}\n"));
        }
        if let Some(era) = m.era {
            out.push_str(&format!("      \\field{{{p}dateera}}{{{era}}}\n"));
        }
    }
    if let Some(Value::Keys(k)) = e.field("related") {
        out.push_str(&format!("      \\field{{related}}{{{}}}\n", k.join(",")));
    }
    if e.nocite {
        out.push_str("      \\true{nocite}\n");
    }
    // Ranges.
    for (f, v) in &e.fields {
        if let Value::Range(items, malformed) = v
            && output_field(f)
        {
            let text: Vec<String> = items
                .iter()
                .map(|(s, end)| match end {
                    Some(en) if en.is_empty() => format!("{s}\\bibrangedash"),
                    Some(en) => format!("{s}\\bibrangedash {en}"),
                    None => s.clone(),
                })
                .collect();
            out.push_str(&format!(
                "      \\field{{{f}}}{{{}}}\n",
                enc(b, &text.join("\\bibrangessep "))
            ));
            let len = if *malformed {
                "-1".to_owned()
            } else {
                range_len(items)
            };
            out.push_str(&format!("      \\range{{{f}}}{{{len}}}\n"));
        }
    }
    // Verbatim fields: `urlraw` before `url`.
    for (f, v) in &e.fields {
        if let Value::Verbatim(s) = v
            && output_field(f)
        {
            // A URI: raw, then escaped.
            let text = if dm.fields.get(f).is_some_and(|d| d.datatype == "uri") {
                out.push_str(&format!(
                    "      \\verb{{{f}raw}}\n      \\verb {s}\n      \\endverb\n"
                ));
                uri_escape(s)
            } else {
                s.clone()
            };
            out.push_str(&format!(
                "      \\verb{{{f}}}\n      \\verb {text}\n      \\endverb\n"
            ));
        }
    }
    for (f, v) in &e.fields {
        if let Value::Keywords(k) = v
            && output_field(f)
        {
            out.push_str(&format!("      \\keyw{{{}}}\n", k.join(",")));
        }
    }
    for w in &e.warnings {
        out.push_str(&format!("      \\warn{{\\item {w}}}\n"));
    }
    let mut anns = e.annotations.clone();
    anns.sort();
    for a in &anns {
        let scope = ["field", "item", "part"][usize::from(a.scope)];
        out.push_str(&format!(
            "      \\annotation{{{scope}}}{{{}}}{{{}}}{{{}}}{{{}}}{{{}}}{{{}}}\n",
            a.field,
            a.name,
            a.item,
            a.part,
            u8::from(a.literal),
            a.value
        ));
    }
    out.push_str("    \\endentry\n");
}

/// A URI with the characters it may not contain percent-encoded (white
/// space, `\"<>^`{|}[]`, non-ASCII as UTF-8).
fn uri_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii() && !ch.is_ascii_control() && !" \\\"<>^`{|}[]".contains(ch) {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for b in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// The number of pages of ranges (-1 if one cannot be counted): a
/// single page made of digits and Roman numeral letters counts 1, a
/// range of numbers or Roman numerals its length.
fn range_len(items: &[(String, Option<String>)]) -> String {
    let num = |s: &str| -> Option<i64> { s.parse::<i64>().ok().or_else(|| super::sort::roman(s)) };
    let mut total = 0;
    for (s, e) in items {
        match e {
            None => {
                if s.is_empty()
                    || !s
                        .chars()
                        .all(|c| c.is_ascii_digit() || "IVXLCDMivxlcdm".contains(c))
                {
                    return "-1".into();
                }
                total += 1;
            }
            Some(e) => match (num(s), num(e)) {
                (Some(a), Some(_)) => {
                    // An abbreviated end takes the start's first digits
                    // (`11-4` is 11 to 14).
                    let digits = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
                    let b = if digits(s) && digits(e) && e.len() < s.len() {
                        format!("{}{e}", &s[..s.len() - e.len()])
                            .parse()
                            .unwrap_or(0)
                    } else {
                        num(e).unwrap_or(0)
                    };
                    total += (b - a).abs() + 1;
                }
                _ => return "-1".into(),
            },
        }
    }
    total.to_string()
}
