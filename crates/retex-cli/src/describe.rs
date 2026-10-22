//! `retex explain NAME… [doc.tex]`: what control sequences are, where
//! they were defined, at the start of the document (see
//! [`retex_engine::describe`]).

use std::fmt::Write as _;

use retex_engine::describe::{Description, Kind, Place};

/// The longest meaning shown, in characters.
const MAX_MEANING: usize = 600;

/// The control sequence names and the document among the arguments of
/// `retex explain`: names start with a backslash, or are any argument but
/// a last one that names a file (as given, or with `.tex`).
pub fn split_args(rest: &[String]) -> (Vec<String>, Option<String>) {
    let is_file = |a: &str| {
        std::path::Path::new(a).is_file() || std::path::Path::new(&format!("{a}.tex")).is_file()
    };
    let (doc, names) = match rest.split_last() {
        Some((last, others)) if !others.is_empty() && !last.starts_with('\\') && is_file(last) => {
            (Some(last.clone()), others)
        }
        _ => (None, rest),
    };
    let names = names
        .iter()
        .map(|n| n.strip_prefix('\\').unwrap_or(n).to_owned())
        .collect();
    (names, doc)
}

/// Text styles, when colours are on.
struct Style {
    color: bool,
}

impl Style {
    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    }
}

/// A place, readably: `pgfmathparser.code.tex:30 (from tikz)`.
fn place(p: &Place) -> String {
    let file = std::path::Path::new(&p.file)
        .file_name()
        .map_or_else(|| p.file.clone(), |f| f.to_string_lossy().into_owned());
    match &p.package {
        Some(pkg) => {
            // `article (class)` for article.cls.
            let stem = pkg.split(' ').next().unwrap_or(pkg);
            if file.starts_with(&format!("{stem}.")) {
                format!("{file}:{}", p.line)
            } else {
                format!("{file}:{} (from {pkg})", p.line)
            }
        }
        None => format!("{file}:{}", p.line),
    }
}

/// A control sequence name, with a final space shown (`\textbf␣`).
fn cs_name(name: &str) -> String {
    match name.strip_suffix(' ') {
        Some(n) => format!("\\{n}␣"),
        None => format!("\\{name}"),
    }
}

/// What a description says, one item per line, indented by `indent`.
fn write_description(out: &mut String, d: &Description, s: &Style, kernel: &str, indent: &str) {
    let what = match d.kind {
        Kind::Undefined => "undefined".to_owned(),
        Kind::Macro {
            protected,
            long,
            outer,
        } => {
            let mut w: Vec<&str> = Vec::new();
            if protected {
                w.push("\\protected");
            }
            if long {
                w.push("\\long");
            }
            if outer {
                w.push("\\outer");
            }
            w.push("macro");
            format!("a {}", w.join(" "))
        }
        Kind::Primitive => match d.primitive {
            Some(p) if p == d.name => "a TeX primitive".to_owned(),
            Some(p) => format!("the TeX primitive \\{p}"),
            None => "a TeX primitive".to_owned(),
        },
        Kind::Other => d.meaning.clone(),
    };
    let label = |k: &str| s.paint("2", &format!("{k}:"));
    let _ = writeln!(out, "{indent}{} is {what}", s.paint("1", &cs_name(&d.name)));
    if d.kind == Kind::Undefined {
        if !d.similar.is_empty() {
            let _ = writeln!(
                out,
                "{indent}  {} {}?",
                label("did you mean"),
                d.similar.join(", ")
            );
        }
        return;
    }
    match (&d.defined, d.from_format) {
        (Some(p), _) => {
            let _ = writeln!(out, "{indent}  {} {}", label("defined at"), place(p));
        }
        (None, true) if d.kind != Kind::Primitive => {
            let _ = writeln!(
                out,
                "{indent}  {} the format ({kernel})",
                label("defined in")
            );
        }
        (None, _) => {}
    }
    if !d.earlier.is_empty() {
        let places: Vec<String> = d
            .earlier
            .iter()
            .map(|p| p.as_ref().map_or_else(|| "?".to_owned(), place))
            .collect();
        let times = if d.redefinitions > d.earlier.len() {
            format!("defined before ({} times) at", d.redefinitions)
        } else {
            "defined before at".to_owned()
        };
        let _ = writeln!(out, "{indent}  {} {}", label(&times), places.join(", "));
    }
    if !d.aliases.is_empty() {
        let names: Vec<String> = d.aliases.iter().map(|a| format!("\\{a}")).collect();
        let _ = writeln!(out, "{indent}  {} {}", label("same as"), names.join(" "));
    }
    if let Some(n) = d.native {
        let _ = writeln!(
            out,
            "{indent}  {} retex runs it natively (as {n})",
            label("native")
        );
    }
    if matches!(d.kind, Kind::Macro { .. }) {
        if !d.parameters.is_empty() {
            let _ = writeln!(out, "{indent}  {} {}", label("parameters"), d.parameters);
        }
        let n = d.meaning.chars().count();
        let body = if n > MAX_MEANING {
            let cut: String = d.meaning.chars().take(MAX_MEANING).collect();
            format!("{cut}… ({} more characters)", n - MAX_MEANING)
        } else {
            d.meaning.clone()
        };
        let _ = writeln!(out, "{indent}  {} {body}", label("expands to"));
    }
    if let Some(inner) = &d.inner {
        let _ = writeln!(out, "{indent}  it is {}", inner.how);
        write_description(out, &inner.description, s, kernel, &format!("{indent}    "));
    }
}

/// The descriptions, as text.
pub fn render(ds: &[Description], color: bool, kernel: &str) -> String {
    let s = Style { color };
    let mut out = String::new();
    for (i, d) in ds.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        write_description(&mut out, d, &s, kernel, "");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description(name: &str, kind: Kind) -> Description {
        Description {
            name: name.to_owned(),
            kind,
            parameters: String::new(),
            meaning: String::new(),
            primitive: None,
            defined: None,
            earlier: Vec::new(),
            redefinitions: 0,
            from_format: false,
            aliases: Vec::new(),
            native: None,
            similar: Vec::new(),
            inner: None,
        }
    }

    #[test]
    fn arguments() {
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // Cargo.toml is a file in the crate's directory, where tests run.
        assert_eq!(
            split_args(&v(&["\\section", "label", "Cargo.toml"])),
            (v(&["section", "label"]), Some("Cargo.toml".to_owned()))
        );
        assert_eq!(split_args(&v(&["Cargo.toml"])), (v(&["Cargo.toml"]), None));
        assert_eq!(
            split_args(&v(&["\\a", "no-such-file"])),
            (v(&["a", "no-such-file"]), None)
        );
    }

    #[test]
    fn rendering() {
        let mut m = description(
            "mycmd",
            Kind::Macro {
                protected: false,
                long: true,
                outer: false,
            },
        );
        m.parameters = "#1".to_owned();
        m.meaning = "\\textbf {#1}".to_owned();
        m.defined = Some(Place {
            file: "./doc.tex".to_owned(),
            line: 3,
            package: None,
        });
        m.earlier = vec![
            Some(Place {
                file: "/t/tikz.sty".to_owned(),
                line: 9,
                package: Some("tikz".to_owned()),
            }),
            Some(Place {
                file: "/t/pgfcore.code.tex".to_owned(),
                line: 4,
                package: Some("tikz".to_owned()),
            }),
        ];
        m.redefinitions = 3;
        m.aliases = vec!["other".to_owned()];
        let mut u = description("sectoin", Kind::Undefined);
        u.similar = vec!["\\section".to_owned()];
        let mut p = description("@@hbox", Kind::Primitive);
        p.primitive = Some("hbox");
        p.from_format = true;
        let r = render(&[m, u, p], false, "LaTeX kernel");
        assert_eq!(
            r,
            "\\mycmd is a \\long macro\n  \
             defined at: doc.tex:3\n  \
             defined before (3 times) at: tikz.sty:9, pgfcore.code.tex:4 (from tikz)\n  \
             same as: \\other\n  \
             parameters: #1\n  \
             expands to: \\textbf {#1}\n\
             \n\
             \\sectoin is undefined\n  \
             did you mean: \\section?\n\
             \n\
             \\@@hbox is the TeX primitive \\hbox\n"
        );
    }
}
