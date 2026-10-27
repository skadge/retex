//! The document's index for the language server (`--symbols`,
//! `docs/design/lsp.md`): the commands and environments defined at the
//! end of a run, with their arguments and where they were defined, and
//! the labels and citations LaTeX knows (from the `.aux` file).

use crate::Engine;
use crate::describe::{Description, Kind, Place};

/// A command a document can use.
#[derive(Clone, Debug)]
pub struct Command {
    /// The name, without the backslash.
    pub name: String,
    /// `macro`, `primitive` or `other` (a register, a character, a
    /// font…).
    pub kind: &'static str,
    /// Its arguments, in the letters of `\NewDocumentCommand`: `m`
    /// mandatory, `o` optional, `s` a star; `None` if unknown (delimited
    /// parameters, commands that read their own arguments).
    pub arguments: Option<String>,
    /// The meaning, shortened.
    pub meaning: String,
    /// Where it was defined, if known.
    pub defined: Option<Place>,
}

/// An environment: `\begin{name}` and `\end{name}`.
#[derive(Clone, Debug)]
pub struct Environment {
    /// The name.
    pub name: String,
    /// The arguments after `\begin{name}`, as for commands.
    pub arguments: Option<String>,
    /// Where it was defined, if known.
    pub defined: Option<Place>,
}

/// A label, as the `.aux` file gave it (`\newlabel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// The key.
    pub name: String,
    /// What `\ref` prints.
    pub number: String,
    /// What `\pageref` prints.
    pub page: String,
    /// The title (with hyperref), else empty.
    pub title: String,
}

/// A citation, as the `.aux` file gave it (`\bibcite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// The key.
    pub key: String,
    /// What `\cite` prints for it.
    pub label: String,
}

/// The index.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    /// Commands, by name.
    pub commands: Vec<Command>,
    /// Environments, by name.
    pub environments: Vec<Environment>,
    /// Labels, by key.
    pub labels: Vec<Label>,
    /// Citations, by key.
    pub citations: Vec<Citation>,
}

/// The longest meaning kept, in characters.
const MEANING: usize = 120;

fn shorten(s: &str) -> String {
    if s.chars().count() <= MEANING {
        return s.to_owned();
    }
    let mut t: String = s.chars().take(MEANING).collect();
    t.push('…');
    t
}

/// `m` for each undelimited parameter of `params` (`#1#2`); `None` for
/// delimited ones.
fn undelimited(params: &str) -> Option<String> {
    let p = params.trim_end();
    let mut out = String::new();
    let mut chars = p.chars();
    while let Some(c) = chars.next() {
        if c != '#' || !chars.next().is_some_and(|d| d.is_ascii_digit()) {
            return None;
        }
        out.push('m');
    }
    Some(out)
}

/// The letters of a `\NewDocumentCommand` specification, without the
/// defaults and delimiters (`s o m O{x}` is `somo`).
fn spec_letters(spec: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in spec.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            c if depth == 0 && c.is_ascii_alphabetic() => out.push(match c {
                'O' | 'D' | 'd' => 'o',
                'R' | 'r' | 'v' | 'b' => 'm',
                'S' | 't' => 's',
                c => c,
            }),
            _ => {}
        }
    }
    out
}

/// The arguments of common commands that read their own (with
/// `\@ifnextchar` and the like), as LaTeX's documentation gives them.
const KNOWN: &[(&str, &str)] = &[
    ("cite", "om"),
    ("nocite", "m"),
    ("caption", "om"),
    ("footnote", "om"),
    ("item", "o"),
    ("includegraphics", "som"),
    ("usepackage", "om"),
    ("documentclass", "om"),
    ("newcommand", "smom"),
    ("renewcommand", "smom"),
    ("newenvironment", "smomm"),
    ("chapter", "som"),
    ("marginpar", "om"),
    ("parbox", "oom"),
    ("makebox", "oom"),
    ("framebox", "oom"),
    ("raisebox", "moom"),
    ("hspace", "sm"),
    ("vspace", "sm"),
];

/// Whether a macro's code reads its arguments itself.
fn reads_own(meaning: &str) -> bool {
    [
        "\\@ifnextchar",
        "\\kernel@ifnextchar",
        "\\@ifstar",
        "\\@testopt",
        "\\if@openright",
    ]
    .iter()
    .any(|p| meaning.starts_with(p))
}

/// A command's arguments, from its description.
fn arguments(d: &Description) -> Option<String> {
    if !matches!(d.kind, Kind::Macro { .. }) {
        return None;
    }
    if let Some((_, a)) = KNOWN.iter().find(|(n, _)| *n == d.name) {
        return Some((*a).to_owned());
    }
    if reads_own(&d.meaning) {
        return None;
    }
    if d.meaning.starts_with("\\@startsection ") {
        return Some("som".to_owned());
    }
    match &d.inner {
        None => undelimited(&d.parameters),
        Some(i) if i.how.starts_with("a robust command") => {
            if reads_own(&i.description.meaning) {
                return None;
            }
            arguments(&i.description)
        }
        Some(i) if i.how.starts_with("a command with an optional argument") => {
            let rest = i.description.parameters.strip_prefix("[#1]")?;
            Some(format!("o{}", undelimited(rest)?))
        }
        Some(i) if i.how.starts_with("a document command") => {
            let spec = i.how.split('`').nth(1)?;
            Some(spec_letters(spec))
        }
        Some(_) => None,
    }
}

/// The groups `{…}` of `s` at its top level.
fn groups(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '{' => {
                if depth > 0 {
                    cur.push(c);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.push(c);
                }
            }
            c if depth > 0 => cur.push(c),
            _ => {}
        }
    }
    out
}

impl Engine {
    /// The body of macro `cs` as `\show` prints it.
    fn body_text(&mut self, cs: crate::hash::CsId) -> Option<String> {
        let mac = self.eqtb.meaning(cs).mac.clone()?;
        let start = mac
            .tokens
            .iter()
            .position(|t| *t == crate::token::Token::END_MATCH)?
            + 1;
        let text = self.print_to_string(|e| {
            e.show_token_list(&mac.tokens, start, mac.tokens.len(), i64::MAX);
        });
        Some(String::from_utf8_lossy(&text).into_owned())
    }

    /// The index of the document as it stands: commands with names of
    /// letters only, environments, labels and citations.
    pub fn symbols(&mut self) -> Symbols {
        let defined = |e: &Engine, id| e.eqtb.meaning(id).cmd != crate::cmd::Cmd::UndefinedCs;
        let mut letters = Vec::new();
        let mut labels = Vec::new();
        let mut cites = Vec::new();
        for (name, id) in self.hash.iter_named() {
            if !defined(self, id) {
                continue;
            }
            if name.iter().all(u8::is_ascii_alphabetic) {
                letters.push(name.to_vec());
            } else if let Some(key) = name.strip_prefix(b"r@") {
                if !key.ends_with(b"@cref") {
                    labels.push((key.to_vec(), id));
                }
            } else if let Some(key) = name.strip_prefix(b"b@") {
                cites.push((key.to_vec(), id));
            }
        }
        letters.sort();
        let mut s = Symbols::default();
        for name in &letters {
            let d = self.describe_brief(name);
            let kind = match d.kind {
                Kind::Macro { .. } => "macro",
                Kind::Primitive => "primitive",
                _ => "other",
            };
            let meaning = match &d.inner {
                Some(i) => i.description.meaning.clone(),
                // A primitive's meaning is its name; another name for it
                // (`\maketitle`, made `\relax` once used) keeps it.
                None if kind == "primitive" && d.meaning == format!("\\{}", d.name) => {
                    String::new()
                }
                None => d.meaning.clone(),
            };
            s.commands.push(Command {
                name: d.name.clone(),
                kind,
                arguments: arguments(&d),
                meaning: shorten(&meaning),
                defined: d.defined.clone(),
            });
        }
        // `\name` and `\endname`: an environment.
        for c in &s.commands {
            let Some(env) = c.name.strip_prefix("end").filter(|e| !e.is_empty()) else {
                continue;
            };
            if let Ok(i) = s.commands.binary_search_by(|x| x.name.as_str().cmp(env)) {
                let e = &s.commands[i];
                s.environments.push(Environment {
                    name: e.name.clone(),
                    arguments: e.arguments.clone(),
                    defined: e.defined.clone(),
                });
            }
        }
        s.environments.sort_by(|a, b| a.name.cmp(&b.name));
        labels.sort();
        for (key, id) in labels {
            // `\newlabel{key}{{number}{page}…}`; other `\r@…` macros
            // (the kernel's `\r@t`) are not labels.
            let body = self.body_text(id).unwrap_or_default();
            if !body.starts_with('{') {
                continue;
            }
            let g = groups(&body);
            let at = |i: usize| g.get(i).cloned().unwrap_or_default();
            s.labels.push(Label {
                name: String::from_utf8_lossy(&key).into_owned(),
                number: at(0),
                page: at(1),
                title: at(2),
            });
        }
        cites.sort();
        for (key, id) in cites.into_iter().filter(|(k, _)| k != b"*") {
            // With hyperref, `\hyper@@link[cite]{}{cite.key}{label}`.
            let body = self.body_text(id).unwrap_or_default();
            let label = match groups(&body).pop() {
                Some(g) if body.starts_with("\\hyper@@link") => g,
                _ => body,
            };
            s.citations.push(Citation {
                key: String::from_utf8_lossy(&key).into_owned(),
                label,
            });
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(undelimited("#1#2").as_deref(), Some("mm"));
        assert_eq!(undelimited("").as_deref(), Some(""));
        assert_eq!(undelimited("#1.#2\\par "), None);
        assert_eq!(spec_letters("s o m O{d} m"), "somom");
        assert_eq!(spec_letters("t+ D<>{x} R(){y} v"), "somm");
        assert_eq!(
            groups("{1.2}{3}{Intro {x}}{sec.1}{}"),
            ["1.2", "3", "Intro {x}", "sec.1", ""]
        );
    }
}
