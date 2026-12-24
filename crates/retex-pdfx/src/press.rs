//! What a press has no use for, taken out: annotations (links, comments,
//! form fields), actions, JavaScript, transfer functions, and for
//! PDF/X-1a optional content (layers). PDF/X forbids them in the print
//! area, and a LaTeX document gets most of them from hyperref without
//! asking.
//!
//! What would print stays: an annotation that is set to print and has an
//! appearance (a form field, a stamp) is drawn into the page's content,
//! as a viewer would print it; layers hidden by default are left out of
//! the content, the others kept. Outline entries keep their destinations
//! (a `GoTo` action becomes a `Dest`).

use std::collections::{BTreeMap, BTreeSet};

use retex_pdf_reader::{Dict, Object};

use crate::Variant;
use crate::content::{self, Token};
use crate::table::{Entry, Table, name, remove, set};

/// Annotation flags (ISO 32000-1, §12.5.3).
const HIDDEN: i64 = 1 << 1;
const PRINT: i64 = 1 << 2;

/// Takes out what a press cannot have. Returns notes saying what went.
pub fn clean(t: &mut Table, variant: Variant) -> Vec<String> {
    let mut gone = Counts::default();
    catalog(t, &mut gone);
    outlines(t);
    let hidden = if variant == Variant::X1a {
        hidden_layers(t)
    } else {
        BTreeSet::new()
    };
    for (n, page) in t.pages() {
        annotations(t, n, &page, &hidden, &mut gone);
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            remove(d, b"AA");
        }
    }
    transfer_functions(t, &mut gone);
    match variant {
        Variant::X1a => remove_layers(t, &hidden, &mut gone),
        Variant::X4 => name_layer_configs(t),
    }
    gone.notes()
}

/// What was taken out, for the notes.
#[derive(Default)]
struct Counts {
    links: usize,
    comments: usize,
    drawn: usize,
    forms: bool,
    javascript: bool,
    actions: bool,
    transfer: bool,
    layers: bool,
}

impl Counts {
    fn notes(&self) -> Vec<String> {
        let plural = |n: usize, s: &str| format!("{n} {s}{}", if n == 1 { "" } else { "s" });
        let mut what = Vec::new();
        if self.links > 0 {
            what.push(plural(self.links, "link"));
        }
        if self.comments > 0 {
            what.push(plural(self.comments, "annotation"));
        }
        if self.forms {
            what.push("the form".to_owned());
        }
        if self.javascript {
            what.push("JavaScript".to_owned());
        }
        if self.actions {
            what.push("actions".to_owned());
        }
        if self.transfer {
            what.push("transfer functions".to_owned());
        }
        let mut notes = Vec::new();
        if !what.is_empty() {
            let mut s = format!("{} removed (not allowed on press)", join(&what));
            if self.drawn > 0 {
                s += &format!(
                    "; {} drawn into the page as printed",
                    plural(self.drawn, "field or annotation")
                );
            }
            notes.push(s);
        }
        if self.layers {
            notes.push(
                "layers merged: what is hidden by default left out, the rest kept as content"
                    .into(),
            );
        }
        notes
    }
}

/// `a, b and c`.
fn join(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The catalog's interactive entries: the form, the actions on opening,
/// JavaScript.
fn catalog(t: &mut Table, gone: &mut Counts) {
    let root = t.root;
    let names = t
        .get(root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"Names"))
        .cloned();
    let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) else {
        return;
    };
    if d.get(b"AcroForm").is_some() {
        remove(d, b"AcroForm");
        gone.forms = true;
    }
    if d.get(b"AA").is_some() {
        remove(d, b"AA");
        gone.actions = true;
    }
    // An open action that is a destination may stay; one that is an
    // action goes (a `GoTo` one becomes its destination).
    if let Some(Object::Dict(a)) = d.get(b"OpenAction").cloned() {
        match a.get(b"S").and_then(Object::as_name) {
            Some(b"GoTo") if a.get(b"D").is_some() => {
                set(
                    d,
                    b"OpenAction",
                    a.get(b"D").cloned().unwrap_or(Object::Null),
                );
            }
            _ => {
                remove(d, b"OpenAction");
                gone.actions = true;
            }
        }
    }
    // The name tree of JavaScript.
    let mut drop_js = |n: &mut Dict| {
        if n.get(b"JavaScript").is_some() {
            remove(n, b"JavaScript");
            gone.javascript = true;
        }
    };
    match names {
        Some(Object::Dict(_)) => {
            if let Some(Object::Dict(n)) =
                d.0.iter_mut().find(|(k, _)| k == b"Names").map(|(_, v)| v)
            {
                drop_js(n);
            }
        }
        Some(Object::Ref(m, _)) => {
            if let Some(n) = t.get_mut(m).and_then(Entry::dict_mut) {
                drop_js(n);
            }
        }
        _ => {}
    }
    // An OpenAction that referred to an action object.
    let root_open = t
        .get(root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"OpenAction"))
        .cloned();
    if let Some(Object::Ref(m, _)) = root_open
        && t.get(m).and_then(Entry::dict).is_some()
    {
        let dest = t
            .get(m)
            .and_then(Entry::dict)
            .filter(|a| a.get(b"S").and_then(Object::as_name) == Some(b"GoTo"))
            .and_then(|a| a.get(b"D"))
            .cloned();
        if let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) {
            match dest {
                Some(dest) => set(d, b"OpenAction", dest),
                None => {
                    remove(d, b"OpenAction");
                    gone.actions = true;
                }
            }
        }
    }
}

/// Outline entries: a `GoTo` action becomes a destination; other actions
/// go.
fn outlines(t: &mut Table) {
    let Some(Object::Ref(first, _)) = t
        .get(t.root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"Outlines"))
        .and_then(|o| t.dict(o))
        .and_then(|o| o.get(b"First"))
        .cloned()
    else {
        return;
    };
    let mut todo = vec![first];
    let mut seen = BTreeSet::new();
    while let Some(n) = todo.pop() {
        if !seen.insert(n) {
            continue;
        }
        let Some(d) = t.get(n).and_then(Entry::dict) else {
            continue;
        };
        for k in [&b"First"[..], b"Next"] {
            if let Some(Object::Ref(m, _)) = d.get(k) {
                todo.push(*m);
            }
        }
        let action = d.get(b"A").and_then(|a| t.dict(a)).cloned();
        let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) else {
            continue;
        };
        if let Some(a) = action {
            remove(d, b"A");
            if a.get(b"S").and_then(Object::as_name) == Some(b"GoTo")
                && let Some(dest) = a.get(b"D")
            {
                set(d, b"Dest", dest.clone());
            }
        }
    }
}

/// The page's annotations taken out; those that print drawn into its
/// content first.
fn annotations(t: &mut Table, n: u32, page: &Dict, hidden: &BTreeSet<u32>, gone: &mut Counts) {
    let annots: Vec<Object> = match page.get(b"Annots").and_then(|a| t.resolve(a)) {
        Some(Object::Array(a)) => a.clone(),
        _ => return,
    };
    let mut keep = Vec::new();
    let mut draw = Vec::new();
    for a in annots {
        let Some(d) = t.dict(&a) else { continue };
        let subtype = d.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
        match subtype {
            // Printers' own marks may stay.
            b"TrapNet" | b"PrinterMark" => {
                keep.push(a);
                continue;
            }
            b"Link" => gone.links += 1,
            b"Widget" => gone.forms = true,
            b"Popup" => {}
            _ => gone.comments += 1,
        }
        let flags = d.get(b"F").and_then(Object::as_i64).unwrap_or(0);
        let in_hidden_layer = matches!(d.get(b"OC"), Some(Object::Ref(m, _)) if hidden.contains(m));
        if flags & PRINT != 0
            && flags & HIDDEN == 0
            && !in_hidden_layer
            && subtype != b"Link"
            && subtype != b"Popup"
            && let Some(form) = appearance(t, d)
            && let Some(rect) = d.get(b"Rect").and_then(|r| t.resolve(r)).and_then(rect)
        {
            draw.push((form, rect));
        }
    }
    gone.drawn += draw.len();
    if !draw.is_empty() {
        draw_forms(t, n, page, &draw);
    }
    if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
        if keep.is_empty() {
            remove(d, b"Annots");
        } else {
            set(d, b"Annots", Object::Array(keep));
        }
    }
}

/// The normal appearance of annotation `d`: its form XObject (the state
/// it is in, for a check box).
fn appearance(t: &Table, d: &Dict) -> Option<u32> {
    let ap = d.get(b"AP").and_then(|a| t.dict(a))?;
    let n = ap.get(b"N")?;
    let r = match n {
        Object::Ref(m, _) if matches!(t.get(*m), Some(Entry::Stream { .. })) => *m,
        other => {
            let states = t.dict(other)?;
            let state = d.get(b"AS").and_then(Object::as_name)?;
            match states.get(state)? {
                Object::Ref(m, _) => *m,
                _ => return None,
            }
        }
    };
    matches!(t.get(r), Some(Entry::Stream { .. })).then_some(r)
}

/// A rectangle's numbers, ordered: `[llx lly urx ury]`.
pub fn rect(o: &Object) -> Option<[f64; 4]> {
    let Object::Array(a) = o else { return None };
    let v: Vec<f64> = a.iter().map(Object::as_f64).collect::<Option<_>>()?;
    let [a, b, c, d] = v[..] else { return None };
    Some([a.min(c), b.min(d), a.max(c), b.max(d)])
}

/// Draws the forms `draw` (each into its annotation rectangle) over the
/// content of page `n` (ISO 32000-1, §12.5.5).
fn draw_forms(t: &mut Table, n: u32, page: &Dict, draw: &[(u32, [f64; 4])]) {
    let mut ops = String::from("Q\n");
    let mut names = Vec::new();
    for (i, &(form, r)) in draw.iter().enumerate() {
        let (bbox, m) = {
            let d = t.get(form).and_then(Entry::dict);
            let bbox = d
                .and_then(|d| d.get(b"BBox"))
                .and_then(|b| t.resolve(b))
                .and_then(rect)
                .unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let m = d
                .and_then(|d| d.get(b"Matrix"))
                .and_then(|m| t.resolve(m))
                .and_then(|m| match m {
                    Object::Array(a) => a.iter().map(Object::as_f64).collect::<Option<Vec<_>>>(),
                    _ => None,
                })
                .filter(|m| m.len() == 6)
                .unwrap_or(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            (bbox, m)
        };
        // The box of the form's BBox under its Matrix, mapped onto the
        // annotation's rectangle.
        let pts = [
            (bbox[0], bbox[1]),
            (bbox[2], bbox[1]),
            (bbox[0], bbox[3]),
            (bbox[2], bbox[3]),
        ]
        .map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
        let (x0, x1) = pts
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (y0, y1) = pts
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        if x1 - x0 <= 0.0 || y1 - y0 <= 0.0 {
            continue;
        }
        let sx = (r[2] - r[0]) / (x1 - x0);
        let sy = (r[3] - r[1]) / (y1 - y0);
        let key = format!("RetexAnnot{i}");
        ops += &format!(
            "q {sx:.6} 0 0 {sy:.6} {:.4} {:.4} cm /{key} Do Q\n",
            r[0] - sx * x0,
            r[1] - sy * y0
        );
        if let Some(d) = t.get_mut(form).and_then(Entry::dict_mut) {
            set(d, b"Type", name(b"XObject"));
            set(d, b"Subtype", name(b"Form"));
            remove(d, b"OC");
        }
        names.push((key.into_bytes(), form));
    }
    if names.is_empty() {
        return;
    }
    let before = t.add_stream(Dict::default(), b"q\n");
    let after = t.add_stream(Dict::default(), ops.as_bytes());
    let mut contents = vec![Object::Ref(before, 0)];
    match page.get(b"Contents") {
        Some(Object::Ref(c, _)) => match t.get(*c) {
            Some(Entry::Plain(Object::Array(a))) => contents.extend(a.iter().cloned()),
            _ => contents.push(Object::Ref(*c, 0)),
        },
        Some(Object::Array(a)) => contents.extend(a.iter().cloned()),
        _ => {}
    }
    contents.push(Object::Ref(after, 0));
    add_xobjects(t, n, page, &names);
    if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
        set(d, b"Contents", Object::Array(contents));
    }
}

/// Adds XObjects `names` to the resources of page `n`. The page gets a
/// resource dictionary of its own, so that shared ones stay as they are.
fn add_xobjects(t: &mut Table, n: u32, page: &Dict, names: &[(Vec<u8>, u32)]) {
    let mut res = page
        .get(b"Resources")
        .and_then(|r| t.dict(r))
        .cloned()
        .unwrap_or_default();
    let mut xo = res
        .get(b"XObject")
        .and_then(|x| t.dict(x))
        .cloned()
        .unwrap_or_default();
    for (k, v) in names {
        set(&mut xo, k, Object::Ref(*v, 0));
    }
    set(&mut res, b"XObject", Object::Dict(xo));
    if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
        set(d, b"Resources", Object::Dict(res));
    }
}

/// Transfer functions in graphics states (`TR`, `TR2`): not allowed.
fn transfer_functions(t: &mut Table, gone: &mut Counts) {
    fn walk(o: &mut Object, gone: &mut Counts) {
        match o {
            Object::Dict(d) => dict(d, gone),
            Object::Array(a) => a.iter_mut().for_each(|v| walk(v, gone)),
            _ => {}
        }
    }
    fn dict(d: &mut Dict, gone: &mut Counts) {
        if d.get(b"Type").and_then(Object::as_name) == Some(b"ExtGState")
            || d.get(b"TR").is_some()
            || d.get(b"TR2").is_some()
        {
            for k in [&b"TR"[..], b"TR2"] {
                if d.get(k).is_some() {
                    remove(d, k);
                    gone.transfer = true;
                }
            }
        }
        for (_, v) in &mut d.0 {
            walk(v, gone);
        }
    }
    for e in t.objects.iter_mut().flatten() {
        match e {
            Entry::Plain(o) => walk(o, gone),
            Entry::Stream { dict: d, .. } => {
                // Not an image's or a font's dictionary: those have no
                // graphics states.
                if d.get(b"Subtype").and_then(Object::as_name) == Some(b"Form") {
                    for (_, v) in &mut d.0 {
                        walk(v, gone);
                    }
                }
            }
        }
    }
}

/// The optional content properties of the catalog.
fn oc_properties(t: &Table) -> Option<Dict> {
    t.get(t.root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"OCProperties"))
        .and_then(|o| t.dict(o))
        .cloned()
}

/// The optional content groups and membership dictionaries hidden in
/// the default configuration.
fn hidden_layers(t: &Table) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let Some(p) = oc_properties(t) else {
        return out;
    };
    let refs = |o: Option<&Object>| -> BTreeSet<u32> {
        match o.and_then(|o| t.resolve(o)) {
            Some(Object::Array(a)) => a
                .iter()
                .filter_map(|v| match v {
                    Object::Ref(n, _) => Some(*n),
                    _ => None,
                })
                .collect(),
            _ => BTreeSet::new(),
        }
    };
    let groups = refs(p.get(b"OCGs"));
    let d = p
        .get(b"D")
        .and_then(|d| t.dict(d))
        .cloned()
        .unwrap_or_default();
    let on = refs(d.get(b"ON"));
    let off = refs(d.get(b"OFF"));
    let base_off = d.get(b"BaseState").and_then(Object::as_name) == Some(b"OFF");
    let visible = |g: u32| {
        if base_off {
            on.contains(&g)
        } else {
            !off.contains(&g)
        }
    };
    for &g in &groups {
        if !visible(g) {
            out.insert(g);
        }
    }
    // Membership dictionaries (`OCMD`) that refer to the groups.
    for (n, e) in t.objects.iter().enumerate() {
        let Some(m) = e.as_ref().and_then(Entry::dict) else {
            continue;
        };
        if m.get(b"Type").and_then(Object::as_name) != Some(b"OCMD") {
            continue;
        }
        let members: Vec<u32> = match m.get(b"OCGs") {
            Some(Object::Ref(g, _)) if groups.contains(g) => vec![*g],
            o => refs(o).into_iter().collect(),
        };
        let shown: Vec<bool> = members.iter().map(|&g| visible(g)).collect();
        let vis = match m.get(b"P").and_then(Object::as_name).unwrap_or(b"AnyOn") {
            b"AllOn" => shown.iter().all(|&s| s),
            b"AnyOff" => shown.iter().any(|&s| !s),
            b"AllOff" => shown.iter().all(|&s| !s),
            _ => shown.is_empty() || shown.iter().any(|&s| s),
        };
        if !vis {
            out.insert(n as u32);
        }
    }
    out
}

/// Optional content merged into the content (PDF/X-1a has none): what
/// is in `hidden` left out, the marks of the rest made plain marked
/// content, the catalog's properties dropped.
fn remove_layers(t: &mut Table, hidden: &BTreeSet<u32>, gone: &mut Counts) {
    if oc_properties(t).is_none() {
        return;
    }
    gone.layers = true;
    for (n, res) in crate::cmyk::content_streams(t) {
        let props = properties(t, res.as_ref());
        let Some(Entry::Stream { dict, data }) = t.get(n) else {
            continue;
        };
        let Ok(decoded) = retex_pdf_reader::filter::decode(dict, data) else {
            continue;
        };
        let tokens = content::parse(&decoded);
        if !tokens
            .iter()
            .any(|tk| *tk == Token::Operand(Object::Name(b"OC".to_vec())))
        {
            continue;
        }
        let out = drop_hidden(tokens, &props, hidden);
        crate::cmyk::replace_stream(t, n, &content::write(&out));
    }
    // Forms in a hidden layer draw nothing; the others lose their layer.
    let mut empty = Vec::new();
    for (n, e) in t.objects.iter_mut().enumerate() {
        let Some(d) = e.as_mut().and_then(Entry::dict_mut) else {
            continue;
        };
        if let Some(Object::Ref(g, _)) = d.get(b"OC")
            && hidden.contains(g)
        {
            empty.push(n as u32);
        }
        remove(d, b"OC");
    }
    for n in empty {
        crate::cmyk::replace_stream(t, n, b"");
    }
    let root = t.root;
    if let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) {
        remove(d, b"OCProperties");
    }
}

/// The objects named in the `Properties` of resources `res`.
fn properties(t: &Table, res: Option<&Object>) -> BTreeMap<Vec<u8>, u32> {
    let mut out = BTreeMap::new();
    let Some(p) = res
        .and_then(|r| t.dict(r))
        .and_then(|r| r.get(b"Properties"))
        .and_then(|p| t.dict(p))
    else {
        return out;
    };
    for (k, v) in &p.0 {
        if let Object::Ref(n, _) = v {
            out.insert(k.clone(), *n);
        }
    }
    out
}

/// `tokens` without the sections marked as optional content that is
/// hidden; the other optional content marks become `/Layer BMC`.
fn drop_hidden(
    tokens: Vec<Token>,
    props: &BTreeMap<Vec<u8>, u32>,
    hidden: &BTreeSet<u32>,
) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut operands: Vec<Token> = Vec::new();
    // The depth of marked content, and the depth at which a hidden
    // section started.
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None;
    for tok in tokens {
        let Token::Op(op) = &tok else {
            operands.push(tok);
            continue;
        };
        match op.as_slice() {
            b"BDC" => {
                depth += 1;
                let is_oc =
                    matches!(operands.first(), Some(Token::Operand(Object::Name(n))) if n == b"OC");
                if is_oc && skip_from.is_none() {
                    let hide = match operands.get(1) {
                        Some(Token::Operand(Object::Name(p))) => {
                            props.get(p).is_some_and(|g| hidden.contains(g))
                        }
                        _ => false,
                    };
                    if hide {
                        skip_from = Some(depth);
                    } else {
                        operands.clear();
                        out.push(Token::Operand(Object::Name(b"Layer".to_vec())));
                        out.push(Token::Op(b"BMC".to_vec()));
                    }
                    operands.clear();
                    continue;
                }
            }
            b"BMC" => depth += 1,
            b"EMC" => {
                let d = depth;
                depth = depth.saturating_sub(1);
                if skip_from == Some(d) {
                    skip_from = None;
                    operands.clear();
                    continue;
                }
            }
            _ => {}
        }
        if skip_from.is_some() {
            operands.clear();
            continue;
        }
        out.append(&mut operands);
        out.push(tok);
    }
    if skip_from.is_none() {
        out.append(&mut operands);
    }
    out
}

/// Layers kept (PDF/X-4): each configuration named, without `AS`
/// (automatic states, for viewing, printing or export).
fn name_layer_configs(t: &mut Table) {
    let root = t.root;
    let Some(p) = t
        .get(root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"OCProperties"))
        .cloned()
    else {
        return;
    };
    let mut configs: Vec<(Option<u32>, &'static str)> = Vec::new();
    let fix = |d: &mut Dict, default: &str| {
        remove(d, b"AS");
        if d.get(b"Name").is_none() {
            set(d, b"Name", crate::table::text(default));
        }
    };
    // The properties dictionary, inline in the catalog or not.
    let mut props = match &p {
        Object::Ref(n, _) => t.get(*n).and_then(Entry::dict).cloned(),
        Object::Dict(d) => Some(d.clone()),
        _ => None,
    }
    .unwrap_or_default();
    let fix_in = |o: &mut Object, default: &'static str, configs: &mut Vec<_>| match o {
        Object::Dict(d) => fix(d, default),
        Object::Ref(n, _) => configs.push((Some(*n), default)),
        _ => {}
    };
    for (k, v) in &mut props.0 {
        if k == b"D" {
            fix_in(v, "Default", &mut configs);
        } else if k == b"Configs"
            && let Object::Array(a) = v
        {
            for c in a {
                fix_in(c, "Configuration", &mut configs);
            }
        }
    }
    for (n, default) in configs.into_iter().filter_map(|(n, d)| Some((n?, d))) {
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            fix(d, default);
        }
    }
    match p {
        Object::Ref(n, _) => {
            if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
                *d = props;
            }
        }
        _ => {
            if let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) {
                set(d, b"OCProperties", Object::Dict(props));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_optional_content_left_out() {
        let src = b"/OC /L1 BDC 1 0 0 rg 0 0 5 5 re f EMC /OC /L2 BDC /Span BMC 0 g EMC EMC 2 w";
        let props = BTreeMap::from([(b"L1".to_vec(), 7), (b"L2".to_vec(), 8)]);
        let out = drop_hidden(content::parse(src), &props, &BTreeSet::from([7]));
        let text = String::from_utf8(content::write(&out)).unwrap();
        assert_eq!(text, "/Layer BMC\n/Span BMC\n0 g\nEMC\nEMC\n2 w\n");
    }
}
