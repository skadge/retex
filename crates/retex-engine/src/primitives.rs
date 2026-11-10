//! Lookup tables over LuaTeX's primitives ([`crate::primitives_gen`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::cmd::Cmd;
use crate::primitives_gen::{Group, PRIMITIVES, Primitive};

/// pdfTeX's primitives that LuaTeX lacks, implemented in retex: its
/// identity and its expandable utilities, defined only in the pdfTeX
/// identity ([`pdftex_set`]).
pub const PDFTEX_IDENTITY: &[Primitive] = &[
    Primitive {
        name: "pdftexversion",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDFTEX_VERSION,
        group: Group::None,
    },
    Primitive {
        name: "pdftexrevision",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDFTEX_REVISION,
        group: Group::None,
    },
    Primitive {
        name: "pdftexbanner",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDFTEX_BANNER,
        group: Group::None,
    },
    Primitive {
        name: "pdfshellescape",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_SHELL_ESCAPE,
        group: Group::None,
    },
    Primitive {
        name: "pdfstrcmp",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_STRCMP,
        group: Group::None,
    },
    Primitive {
        name: "pdfescapestring",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_ESCAPE_STRING,
        group: Group::None,
    },
    Primitive {
        name: "pdfescapename",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_ESCAPE_NAME,
        group: Group::None,
    },
    Primitive {
        name: "pdfescapehex",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_ESCAPE_HEX,
        group: Group::None,
    },
    Primitive {
        name: "pdfunescapehex",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_UNESCAPE_HEX,
        group: Group::None,
    },
    Primitive {
        name: "pdfmdfivesum",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_MDFIVESUM,
        group: Group::None,
    },
    Primitive {
        name: "pdffilesize",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_FILESIZE,
        group: Group::None,
    },
    Primitive {
        name: "pdffilemoddate",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_FILEMODDATE,
        group: Group::None,
    },
    Primitive {
        name: "pdfcreationdate",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_CREATIONDATE,
        group: Group::None,
    },
];

/// The primitives of the pdfTeX identity, as (name, command, modifier):
/// pdfTeX's primitives that retex has under the same name, those whose
/// LuaTeX counterpart is one primitive (`\pdfpagewidth` is `\pagewidth`),
/// and [`PDFTEX_IDENTITY`]. The others (`\pdfannot`, which LuaTeX writes
/// `\pdfextension annot`, and pdfTeX's own such as `\pdfstrcmp`) are not
/// there yet. From `data/pdftex-primitives-retex.txt`.
pub fn pdftex_set() -> Vec<(&'static str, Cmd, u32)> {
    let mut out = Vec::new();
    for line in PDFTEX_PRIMITIVES.lines().filter(|l| !l.starts_with('#')) {
        let Some((name, class)) = line.split_once(' ') else {
            continue;
        };
        let target = match class {
            "same" => name,
            c => match c.strip_prefix("luatex \\") {
                Some(t) if !t.contains(' ') => t,
                _ => continue,
            },
        };
        if let Some(p) = lookup(target.as_bytes())
            && p.cmd != Cmd::UndefinedCs
        {
            out.push((name, p.cmd, p.chr));
        }
    }
    out.extend(PDFTEX_IDENTITY.iter().map(|p| (p.name, p.cmd, p.chr)));
    out
}

/// The printed name of the primitive with this command and modifier in
/// the pdfTeX identity: pdfTeX's name (`\pdfpagewidth` for LuaTeX's
/// `\pagewidth`).
pub fn pdftex_name_of(cmd: Cmd, chr: u32) -> Option<&'static str> {
    static T: OnceLock<HashMap<(Cmd, u32), &'static str>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m: HashMap<(Cmd, u32), &'static str> = HashMap::new();
        for (name, cmd, chr) in pdftex_set() {
            // As for LuaTeX's names: the longer of two names wins.
            m.entry((cmd, chr))
                .and_modify(|n| {
                    if name.len() > n.len() {
                        *n = name;
                    }
                })
                .or_insert(name);
        }
        m
    })
    .get(&(cmd, chr))
    .copied()
    .or_else(|| name_of(cmd, chr))
}

struct Tables {
    by_name: HashMap<&'static [u8], &'static Primitive>,
    by_code: HashMap<(Cmd, u32), &'static str>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut by_name = HashMap::with_capacity(PRIMITIVES.len());
        let mut by_code = HashMap::with_capacity(PRIMITIVES.len());
        for p in PRIMITIVES {
            by_name.insert(p.name.as_bytes(), p);
            if p.cmd == Cmd::UndefinedCs {
                continue;
            }
            // When several names share a code, LuaTeX prints the one defined
            // last; `\-` and `\explicitdiscretionary` is the only such pair and
            // the longer name wins.
            by_code
                .entry((p.cmd, p.chr))
                .and_modify(|n: &mut &'static str| {
                    if p.name.len() > n.len() {
                        *n = p.name;
                    }
                })
                .or_insert(p.name);
        }
        for p in PDFTEX_IDENTITY {
            by_code.insert((p.cmd, p.chr), p.name);
        }
        Tables { by_name, by_code }
    })
}

/// The primitive with the given name, if any.
pub fn lookup(name: &[u8]) -> Option<&'static Primitive> {
    tables().by_name.get(name).copied()
}

/// The printed name of the primitive with this command and modifier.
pub fn name_of(cmd: Cmd, chr: u32) -> Option<&'static str> {
    tables().by_code.get(&(cmd, chr)).copied()
}

/// pdfTeX's primitives against retex's table
/// (`tools/dump-pdftex-primitives.py`): `name same`, `name luatex X` or
/// `name new`.
const PDFTEX_PRIMITIVES: &str = include_str!("../data/pdftex-primitives-retex.txt");

/// Whether `name` is a primitive of pdfTeX that retex lacks: `None` if it
/// is not one (or retex has a primitive of that name), `Some(Some(x))` with
/// LuaTeX's counterpart `x` (`\pdfextension annot`), `Some(None)` if
/// LuaTeX has none.
pub fn pdftex_only(name: &str) -> Option<Option<&'static str>> {
    PDFTEX_PRIMITIVES
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| {
            let (n, class) = l.split_once(' ')?;
            (n == name).then_some(class)
        })
        .and_then(|class| match class.strip_prefix("luatex ") {
            Some(x) => Some(Some(x)),
            None => (class == "new").then_some(None),
        })
}

/// The primitives of the given `tex.extraprimitives` group.
pub fn group(g: Group) -> impl Iterator<Item = &'static Primitive> {
    PRIMITIVES.iter().filter(move |p| p.group == g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pdftex_set() {
        let set = pdftex_set();
        // With pdfTeX 1.40.28's list: 392 names retex has, 26 whose
        // LuaTeX counterpart is one primitive, and the 3 of the identity.
        assert!(set.len() >= 400, "{}", set.len());
        let code = |n: &str| set.iter().find(|p| p.0 == n).map(|p| (p.1, p.2));
        assert_eq!(
            code("pdfpagewidth"),
            code("pdfpagewidth").and(lookup(b"pagewidth").map(|p| (p.cmd, p.chr)))
        );
        assert!(code("directlua").is_none() && code("luatexversion").is_none());
        assert!(code("pdftexversion").is_some());
        let (cmd, chr) = code("pdfpagewidth").unwrap();
        assert_eq!(pdftex_name_of(cmd, chr), Some("pdfpagewidth"));
        assert_eq!(name_of(cmd, chr), Some("pagewidth"));
    }

    #[test]
    fn pdftex_primitives() {
        assert_eq!(pdftex_only("pdfannot"), Some(Some("\\pdfextension annot")));
        assert_eq!(pdftex_only("pdfstrcmp"), Some(None));
        assert_eq!(pdftex_only("expanded"), None);
        assert_eq!(pdftex_only("textbf"), None);
    }

    #[test]
    fn lookups() {
        let p = lookup(b"relax").unwrap();
        assert_eq!(p.cmd, Cmd::Relax);
        assert_eq!(
            name_of(Cmd::Discretionary, 1),
            Some("explicitdiscretionary")
        );
        assert_eq!(name_of(Cmd::IfTest, 12), Some("ifx"));
        assert_eq!(group(Group::Core).count(), 1);
        assert_eq!(group(Group::Tex).count(), 340);
    }
}
