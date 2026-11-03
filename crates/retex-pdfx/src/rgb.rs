//! RGB colour tagged with an ICC profile, for PDF/X-4: device RGB alone
//! is not allowed when the output intent is CMYK.
//!
//! Every resource dictionary (pages, forms, patterns, Type 3 fonts, the
//! groups of soft masks) gets `/DefaultRGB`, which makes `DeviceRGB` in
//! its content mean the profile's RGB; transparency groups blended in
//! `DeviceRGB` are blended in the profile's RGB. Nothing is converted.

use std::collections::BTreeSet;

use retex_image::pdf::{Dict, Object};

use crate::table::{Entry, Table, set};

/// Tags device RGB with the ICC profile `profile` (sRGB). Returns the
/// number of resource dictionaries changed.
pub fn tag(t: &mut Table, profile: &[u8]) -> usize {
    let mut pd = Dict::default();
    set(&mut pd, b"N", Object::Int(3));
    set(&mut pd, b"Alternate", crate::table::name(b"DeviceRGB"));
    let stream = t.add_stream(pd, profile);
    let cs = t.add(Entry::Plain(Object::Array(vec![
        crate::table::name(b"ICCBased"),
        Object::Ref(stream, 0),
    ])));
    let mut refs = Refs::default();
    let mut changed = 0;
    for n in 0..t.objects.len() {
        let Some(mut e) = t.objects[n].take() else {
            continue;
        };
        match &mut e {
            Entry::Plain(o) => walk(o, cs, &mut refs, &mut changed),
            Entry::Stream { dict, .. } => walk_dict(dict, cs, &mut refs, &mut changed),
        }
        t.objects[n] = Some(e);
    }
    // Resource dictionaries that are objects of their own, then colour
    // space dictionaries that are.
    for n in std::mem::take(&mut refs.resources) {
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            default_rgb(d, cs, &mut refs);
            changed += 1;
        }
    }
    for n in std::mem::take(&mut refs.color_spaces) {
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            set(d, b"DefaultRGB", Object::Ref(cs, 0));
        }
    }
    changed
}

/// Objects found by reference, changed once the walk is over.
#[derive(Default)]
struct Refs {
    resources: BTreeSet<u32>,
    color_spaces: BTreeSet<u32>,
}

fn walk(o: &mut Object, cs: u32, refs: &mut Refs, changed: &mut usize) {
    match o {
        Object::Dict(d) => walk_dict(d, cs, refs, changed),
        Object::Array(a) => {
            for v in a {
                walk(v, cs, refs, changed);
            }
        }
        _ => {}
    }
}

fn walk_dict(d: &mut Dict, cs: u32, refs: &mut Refs, changed: &mut usize) {
    // A transparency group blended in device RGB.
    if d.get(b"S").and_then(Object::as_name) == Some(b"Transparency")
        && d.get(b"CS").and_then(Object::as_name) == Some(b"DeviceRGB")
    {
        set(d, b"CS", Object::Ref(cs, 0));
    }
    for (k, v) in &mut d.0 {
        if k == b"Resources" {
            match v {
                Object::Dict(r) => {
                    default_rgb(r, cs, refs);
                    *changed += 1;
                }
                Object::Ref(n, _) => {
                    refs.resources.insert(*n);
                }
                _ => {}
            }
        }
        walk(v, cs, refs, changed);
    }
}

/// `/DefaultRGB` in the colour spaces of resource dictionary `r`.
fn default_rgb(r: &mut Dict, cs: u32, refs: &mut Refs) {
    match r.0.iter_mut().find(|(k, _)| k == b"ColorSpace") {
        Some((_, Object::Dict(c))) => set(c, b"DefaultRGB", Object::Ref(cs, 0)),
        Some((_, Object::Ref(n, _))) => {
            refs.color_spaces.insert(*n);
        }
        Some((_, v)) => {
            let mut c = Dict::default();
            set(&mut c, b"DefaultRGB", Object::Ref(cs, 0));
            *v = Object::Dict(c);
        }
        None => {
            let mut c = Dict::default();
            set(&mut c, b"DefaultRGB", Object::Ref(cs, 0));
            set(r, b"ColorSpace", Object::Dict(c));
        }
    }
}
