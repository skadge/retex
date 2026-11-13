//! Lookup tables over LuaTeX's primitives ([`crate::primitives_gen`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::cmd::Cmd;
use crate::primitives_gen::{Group, PRIMITIVES, Primitive};

/// pdfTeX's primitives that LuaTeX lacks, implemented in retex (its
/// identity, its utilities, its parameters and spacing codes), defined
/// only in the pdfTeX identity ([`pdftex_set`]).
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
        name: "pdflastobj",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_LAST_OBJ,
        group: Group::None,
    },
    Primitive {
        name: "pdflastannot",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_LAST_ANNOT,
        group: Group::None,
    },
    Primitive {
        name: "pdflastlink",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_LAST_LINK,
        group: Group::None,
    },
    Primitive {
        name: "pdfretval",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_RETVAL,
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
    Primitive {
        name: "pdfmatch",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_MATCH,
        group: Group::None,
    },
    Primitive {
        name: "pdflastmatch",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_LAST_MATCH,
        group: Group::None,
    },
    Primitive {
        name: "pdffiledump",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_FILEDUMP,
        group: Group::None,
    },
    Primitive {
        name: "pdfximagebbox",
        cmd: Cmd::Convert,
        chr: crate::the::conv::PDF_XIMAGEBBOX,
        group: Group::None,
    },
    Primitive {
        name: "pdfelapsedtime",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_ELAPSED_TIME,
        group: Group::None,
    },
    Primitive {
        name: "pdflastximagecolordepth",
        cmd: Cmd::LastItem,
        chr: crate::scan::last_item::PDF_LAST_XIMAGE_COLORDEPTH,
        group: Group::None,
    },
    Primitive {
        name: "pdfresettimer",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_RESET_TIMER,
        group: Group::None,
    },
    Primitive {
        name: "knbscode",
        cmd: Cmd::AssignFontInt,
        chr: crate::fonts::FONT_KNBS_CODE,
        group: Group::None,
    },
    Primitive {
        name: "stbscode",
        cmd: Cmd::AssignFontInt,
        chr: crate::fonts::FONT_STBS_CODE,
        group: Group::None,
    },
    Primitive {
        name: "shbscode",
        cmd: Cmd::AssignFontInt,
        chr: crate::fonts::FONT_SHBS_CODE,
        group: Group::None,
    },
    Primitive {
        name: "knbccode",
        cmd: Cmd::AssignFontInt,
        chr: crate::fonts::FONT_KNBC_CODE,
        group: Group::None,
    },
    Primitive {
        name: "knaccode",
        cmd: Cmd::AssignFontInt,
        chr: crate::fonts::FONT_KNAC_CODE,
        group: Group::None,
    },
    Primitive {
        name: "pdfinfoomitdate",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::INFO_OMIT_DATE,
        group: Group::None,
    },
    Primitive {
        name: "pdfsuppressptexinfo",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::SUPPRESS_PTEX_INFO,
        group: Group::None,
    },
    Primitive {
        name: "pdfsuppresswarningdupdest",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::SUPPRESS_WARNING_DUP_DEST,
        group: Group::None,
    },
    Primitive {
        name: "pdfsuppresswarningdupmap",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::SUPPRESS_WARNING_DUP_MAP,
        group: Group::None,
    },
    Primitive {
        name: "pdfsuppresswarningpagegroup",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::SUPPRESS_WARNING_PAGE_GROUP,
        group: Group::None,
    },
    Primitive {
        name: "pdfptexuseunderscore",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::PTEX_USE_UNDERSCORE,
        group: Group::None,
    },
    Primitive {
        name: "pdftracingfonts",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::TRACING_FONTS,
        group: Group::None,
    },
    Primitive {
        name: "tracingstacklevels",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::TRACING_STACK_LEVELS,
        group: Group::None,
    },
    Primitive {
        name: "pdfadjustinterwordglue",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::ADJUST_INTERWORD_GLUE,
        group: Group::None,
    },
    Primitive {
        name: "pdfprependkern",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::PREPEND_KERN,
        group: Group::None,
    },
    Primitive {
        name: "pdfappendkern",
        cmd: Cmd::AssignInt,
        chr: crate::backend::pdftex_par::APPEND_KERN,
        group: Group::None,
    },
    Primitive {
        name: "pdfeachlineheight",
        cmd: Cmd::AssignDimen,
        chr: crate::backend::pdftex_par::DIMEN_EACH_LINE_HEIGHT,
        group: Group::None,
    },
    Primitive {
        name: "pdfeachlinedepth",
        cmd: Cmd::AssignDimen,
        chr: crate::backend::pdftex_par::DIMEN_EACH_LINE_DEPTH,
        group: Group::None,
    },
    Primitive {
        name: "pdffirstlineheight",
        cmd: Cmd::AssignDimen,
        chr: crate::backend::pdftex_par::DIMEN_FIRST_LINE_HEIGHT,
        group: Group::None,
    },
    Primitive {
        name: "pdflastlinedepth",
        cmd: Cmd::AssignDimen,
        chr: crate::backend::pdftex_par::DIMEN_LAST_LINE_DEPTH,
        group: Group::None,
    },
    Primitive {
        name: "pdfignoreddimen",
        cmd: Cmd::AssignDimen,
        chr: crate::backend::pdftex_par::DIMEN_IGNORED_DIMEN,
        group: Group::None,
    },
    Primitive {
        name: "pdftrailerid",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_TRAILER_ID,
        group: Group::None,
    },
    Primitive {
        name: "pdfnobuiltintounicode",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_NOBUILTIN_TOUNICODE,
        group: Group::None,
    },
    Primitive {
        name: "pdffakespace",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_FAKE_SPACE,
        group: Group::None,
    },
    Primitive {
        name: "pdfinterwordspaceon",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_INTERWORD_SPACE_ON,
        group: Group::None,
    },
    Primitive {
        name: "pdfinterwordspaceoff",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_INTERWORD_SPACE_OFF,
        group: Group::None,
    },
    Primitive {
        name: "pdfrunninglinkon",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_RUNNING_LINK_ON,
        group: Group::None,
    },
    Primitive {
        name: "pdfrunninglinkoff",
        cmd: Cmd::Extension,
        chr: crate::misc::ext::PDF_RUNNING_LINK_OFF,
        group: Group::None,
    },
];

/// pdfTeX's names for commands LuaTeX has under another name, which
/// `luatex85.sty` does not map (`\ifpdfabsnum` is `\ifabsnum`). Unlike
/// [`PDFTEX_IDENTITY`], their codes keep LuaTeX's names outside the
/// pdfTeX identity.
pub const PDFTEX_SHARED: &[Primitive] = &[
    Primitive {
        name: "ifpdfabsnum",
        cmd: Cmd::IfTest,
        chr: crate::cond::if_codes::IF_ABS_NUM,
        group: Group::None,
    },
    Primitive {
        name: "ifpdfabsdim",
        cmd: Cmd::IfTest,
        chr: crate::cond::if_codes::IF_ABS_DIM,
        group: Group::None,
    },
    Primitive {
        name: "ifpdfprimitive",
        cmd: Cmd::IfTest,
        chr: crate::cond::if_codes::IF_PRIMITIVE,
        group: Group::None,
    },
    Primitive {
        name: "pdfmajorversion",
        cmd: Cmd::AssignInt,
        chr: crate::backend::MAJOR_VERSION,
        group: Group::None,
    },
    Primitive {
        name: "pdfomitcharset",
        cmd: Cmd::AssignInt,
        chr: crate::backend::OMIT_CHARSET,
        group: Group::None,
    },
    Primitive {
        name: "pdfomitinfodict",
        cmd: Cmd::AssignInt,
        chr: crate::backend::OMIT_INFO_DICT,
        group: Group::None,
    },
];

/// The primitives of the pdfTeX identity, as (name, command, modifier):
/// pdfTeX's primitives that retex has under the same name, those whose
/// LuaTeX counterpart is one primitive (`\pdfpagewidth` is `\pagewidth`),
/// [`PDFTEX_IDENTITY`], [`PDFTEX_SHARED`], and those LuaTeX writes as one
/// of its primitives and a keyword ([`pdftex_aliases`]). e-TeX's TeX--XeT
/// (`\TeXXeTstate`, `\beginL` ...) is not there. From
/// `data/pdftex-primitives-retex.txt`.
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
    // TeX's primitives named by a symbol (`\-`, `\/`, `\ `), and
    // `\nullfont`, whose meaning is "select font nullfont": the list,
    // made of the names whose meaning is themselves, leaves them out.
    for name in ["-", "/", " ", "nullfont"] {
        if let Some(p) = lookup(name.as_bytes()) {
            out.push((name, p.cmd, p.chr));
        }
    }
    out.extend(
        PDFTEX_IDENTITY
            .iter()
            .chain(PDFTEX_SHARED)
            .map(|p| (p.name, p.cmd, p.chr)),
    );
    for (n, a) in pdftex_aliases().iter().enumerate() {
        out.push((a.name, a.cmd, ALIAS_BASE + n as u32));
    }
    out
}

/// The primitive of the pdfTeX identity with this name, as (command,
/// modifier): what `\pdfprimitive` and `\ifpdfprimitive` look up there.
pub fn pdftex_lookup(name: &[u8]) -> Option<(Cmd, u32)> {
    static T: OnceLock<HashMap<&'static [u8], (Cmd, u32)>> = OnceLock::new();
    T.get_or_init(|| {
        pdftex_set()
            .into_iter()
            .map(|(n, c, m)| (n.as_bytes(), (c, m)))
            .collect()
    })
    .get(name)
    .copied()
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

/// The modifiers of pdfTeX's primitives that LuaTeX writes as one of
/// its primitives and a keyword (`\pdfannot`, `\pdfextension annot`):
/// `ALIAS_BASE + n`, `n` the index in [`pdftex_aliases`]. The command is
/// LuaTeX's primitive's.
pub const ALIAS_BASE: u32 = 1000;

/// One such primitive: its name, LuaTeX's command and modifier, and the
/// keyword.
#[derive(Debug)]
pub struct Alias {
    /// pdfTeX's name (`pdfannot`).
    pub name: &'static str,
    /// LuaTeX's primitive's command and modifier (`\pdfextension`).
    pub cmd: Cmd,
    /// See [`Alias::cmd`].
    pub chr: u32,
    /// The keyword after it (`annot`).
    pub keyword: &'static str,
}

/// pdfTeX's primitives that LuaTeX writes as `\pdfextension`,
/// `\pdfvariable` or `\pdffeedback` with a keyword, as `luatex85.sty`
/// defines them (`data/pdftex-primitives-retex.txt`).
pub fn pdftex_aliases() -> &'static [Alias] {
    static A: OnceLock<Vec<Alias>> = OnceLock::new();
    A.get_or_init(|| {
        let mut out = Vec::new();
        for line in PDFTEX_PRIMITIVES.lines().filter(|l| !l.starts_with('#')) {
            let Some((name, class)) = line.split_once(' ') else {
                continue;
            };
            // `\numexpr\pdffeedback lastobj` (`\pdflastobj`) is not one: an
            // integer, in [`PDFTEX_IDENTITY`].
            let Some((prim, keyword)) = class
                .strip_prefix("luatex \\")
                .and_then(|t| t.split_once(' '))
            else {
                continue;
            };
            let keyword = keyword.trim();
            if keyword.is_empty() || keyword.contains(|c: char| !c.is_ascii_alphanumeric()) {
                continue;
            }
            let Some(p) = lookup(prim.as_bytes()) else {
                continue;
            };
            if matches!(p.cmd, Cmd::Extension | Cmd::Variable | Cmd::Feedback) {
                out.push(Alias {
                    name,
                    cmd: p.cmd,
                    chr: p.chr,
                    keyword,
                });
            }
        }
        out
    })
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
        // With pdfTeX 1.40.28's list of 535: all but e-TeX's TeX--XeT
        // (`\TeXXeTstate`, `\beginL`, `\endL`, `\beginR`, `\endR`), and
        // the four the list leaves out: the three named by a symbol and
        // `\nullfont`.
        let missing: Vec<&str> = PDFTEX_PRIMITIVES
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split(' ').next())
            .filter(|n| !set.iter().any(|p| p.0 == *n))
            .collect();
        assert_eq!(missing, ["TeXXeTstate", "beginL", "beginR", "endL", "endR"]);
        assert_eq!(set.len(), 530 + 4);
        let code = |n: &str| set.iter().find(|p| p.0 == n).map(|p| (p.1, p.2));
        assert_eq!(
            code("pdfpagewidth"),
            code("pdfpagewidth").and(lookup(b"pagewidth").map(|p| (p.cmd, p.chr)))
        );
        assert!(code("directlua").is_none() && code("luatexversion").is_none());
        assert!(code("pdftexversion").is_some());
        let (cmd, chr) = code("pdfpagewidth").unwrap();
        assert_eq!(pdftex_name_of(cmd, chr), Some("pdfpagewidth"));
        // LuaTeX's primitive and a keyword: pdfTeX's name for its code.
        let (acmd, achr) = code("pdfannot").unwrap();
        assert_eq!(acmd, Cmd::Extension);
        assert!(achr >= ALIAS_BASE);
        assert_eq!(pdftex_name_of(acmd, achr), Some("pdfannot"));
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
