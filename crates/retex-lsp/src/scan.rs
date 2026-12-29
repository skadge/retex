//! The places in a document's source that the language server answers
//! about: `\label`, the references and citations to them, the sectioning
//! commands and the files a document reads. The text is read line by
//! line, outside comments and verbatim environments; arguments are taken
//! from the same line.

/// What a place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `\label{name}`.
    Label,
    /// `\ref{name}` and its kin (`\eqref`, `\cref`, …).
    Ref,
    /// A key of `\cite{…}` and its kin.
    Cite,
    /// A sectioning command, `name` its title.
    Section,
    /// A file read: `\input`, `\include`, `\includegraphics`, ….
    Input,
    /// A bibliography: `\bibliography{name}` (each name), or
    /// `\addbibresource{name}`.
    Bibliography,
}

impl Kind {
    /// The kind's name in the records.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Label => "label",
            Kind::Ref => "ref",
            Kind::Cite => "cite",
            Kind::Section => "section",
            Kind::Input => "input",
            Kind::Bibliography => "bibliography",
        }
    }

    /// The kind with that name.
    pub fn from_name(s: &str) -> Option<Kind> {
        [
            Kind::Label,
            Kind::Ref,
            Kind::Cite,
            Kind::Section,
            Kind::Input,
            Kind::Bibliography,
        ]
        .into_iter()
        .find(|k| k.name() == s)
    }
}

/// A place in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// What it is.
    pub kind: Kind,
    /// The key, title or file name.
    pub name: String,
    /// The line, from 0.
    pub line: u32,
    /// The characters of `name` in the line, from 0, the end excluded.
    pub start: usize,
    /// See `start`.
    pub end: usize,
    /// For sections: 0 for `\part` to 6 for `\subparagraph`.
    pub level: u8,
    /// The command (`section`, `cite`, `includegraphics`).
    pub command: String,
}

const SECTIONS: &[&str] = &[
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
];

const REFS: &[&str] = &[
    "ref",
    "eqref",
    "pageref",
    "autoref",
    "Autoref",
    "nameref",
    "cref",
    "Cref",
    "cpageref",
    "Cpageref",
    "vref",
    "Vref",
    "labelcref",
    "crefrange",
    "Crefrange",
];

const INPUTS: &[&str] = &[
    "input",
    "include",
    "subfile",
    "includegraphics",
    "includesvg",
    "includepdf",
    "lstinputlisting",
    "inputminted",
];

const VERBATIM: &[&str] = &[
    "verbatim",
    "verbatim*",
    "Verbatim",
    "lstlisting",
    "minted",
    "comment",
    "filecontents",
    "filecontents*",
];

fn kind_of(command: &str) -> Option<(Kind, u8)> {
    if command == "label" {
        return Some((Kind::Label, 0));
    }
    if let Some(i) = SECTIONS.iter().position(|s| *s == command) {
        return Some((Kind::Section, i as u8));
    }
    if REFS.contains(&command) {
        return Some((Kind::Ref, 0));
    }
    if INPUTS.contains(&command) {
        return Some((Kind::Input, 0));
    }
    if command == "bibliography" || command == "addbibresource" {
        return Some((Kind::Bibliography, 0));
    }
    let lower = command.to_ascii_lowercase();
    if lower.contains("cite") && !lower.starts_with("cites") && !lower.ends_with("style") {
        return Some((Kind::Cite, 0));
    }
    None
}

/// The code of a line: what precedes its comment (`\\%` starts one, `\%`
/// does not).
pub fn code_of(line: &str) -> &str {
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => _ = chars.next(),
            '%' => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The `\begin{name}` or `\end{name}` that `s` starts with: whether it
/// is a `\begin`, the name, and the length of the command in bytes. TeX
/// skips the spaces before the argument (`\begin {name}`).
pub fn environment(s: &str) -> Option<(bool, &str, usize)> {
    let (begin, rest) = match s.strip_prefix("\\begin") {
        Some(r) => (true, r),
        None => (false, s.strip_prefix("\\end")?),
    };
    let (name, after) = rest.trim_start().strip_prefix('{')?.split_once('}')?;
    Some((begin, name, s.len() - after.len()))
}

/// Where the first `\begin{name}` of `text` starts, in bytes.
pub fn find_begin(text: &str, name: &str) -> Option<usize> {
    text.match_indices("\\begin")
        .map(|(i, _)| i)
        .find(|&i| environment(&text[i..]).is_some_and(|(_, n, _)| n == name))
}

/// Whether `text` has an `\end{name}`.
pub fn has_end(text: &str, name: &str) -> bool {
    text.match_indices("\\end")
        .any(|(i, _)| environment(&text[i..]).is_some_and(|(_, n, _)| n == name))
}

/// Where the code of a line ends (an unescaped `%`).
pub(crate) fn code_end(chars: &[char]) -> usize {
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '%' => return i,
            _ => i += 1,
        }
    }
    chars.len()
}

/// The end of the group opened at `open` (`{` or `[`), on the line.
fn group_end(chars: &[char], open: usize, end: usize) -> Option<usize> {
    let (o, c) = (chars[open], if chars[open] == '[' { ']' } else { '}' });
    let mut depth = 0;
    let mut i = open;
    while i < end {
        match chars[i] {
            '\\' => i += 1,
            x if x == o => depth += 1,
            x if x == c => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The places of a file's text.
pub fn places(text: &str) -> Vec<Place> {
    let mut out = Vec::new();
    let mut verbatim: Option<String> = None;
    for (n, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let end = code_end(&chars);
        if let Some(env) = &verbatim {
            if has_end(line, env) {
                verbatim = None;
            }
            continue;
        }
        let mut i = 0;
        while i < end {
            if chars[i] != '\\' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let mut j = start;
            while j < end && chars[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j == start {
                i += 2;
                continue;
            }
            let command: String = chars[start..j].iter().collect();
            i = j;
            let open = (j..end).find(|&k| !chars[k].is_whitespace());
            if command == "begin"
                && let Some(open) = open
                && chars[open] == '{'
                && let Some(close) = group_end(&chars, open, end)
            {
                let env: String = chars[open + 1..close].iter().collect();
                if VERBATIM.contains(&env.as_str()) {
                    verbatim = Some(env);
                    break;
                }
                continue;
            }
            let Some((kind, level)) = kind_of(&command) else {
                continue;
            };
            // A star, optional arguments, then the argument.
            let mut k = j;
            let skip_spaces = |k: &mut usize| {
                while *k < end && chars[*k] == ' ' {
                    *k += 1;
                }
            };
            skip_spaces(&mut k);
            if k < end && chars[k] == '*' {
                k += 1;
            }
            loop {
                skip_spaces(&mut k);
                if k < end && chars[k] == '[' {
                    match group_end(&chars, k, end) {
                        Some(c) => k = c + 1,
                        None => break,
                    }
                } else {
                    break;
                }
            }
            // `\input file` without braces.
            let (a, b) = if k < end && chars[k] == '{' {
                match group_end(&chars, k, end) {
                    Some(c) => (k + 1, c),
                    None => (k + 1, end),
                }
            } else if kind == Kind::Input && command == "input" && k > j {
                let mut e = k;
                while e < end && !chars[e].is_whitespace() && chars[e] != '\\' {
                    e += 1;
                }
                (k, e)
            } else {
                continue;
            };
            i = b;
            // Lists of keys: one place each.
            let list = matches!(kind, Kind::Cite | Kind::Bibliography)
                || (kind == Kind::Ref && command.starts_with(['c', 'C']));
            let pieces: Vec<(usize, usize)> = if list {
                let mut v = Vec::new();
                let mut s = a;
                for (e, c) in chars.iter().enumerate().take(b).skip(a) {
                    if *c == ',' {
                        v.push((s, e));
                        s = e + 1;
                    }
                }
                v.push((s, b));
                v
            } else {
                vec![(a, b)]
            };
            for (mut s, mut e) in pieces {
                while s < e && chars[s].is_whitespace() {
                    s += 1;
                }
                while e > s && chars[e - 1].is_whitespace() {
                    e -= 1;
                }
                if s == e {
                    continue;
                }
                out.push(Place {
                    kind,
                    name: chars[s..e].iter().collect(),
                    line: n as u32,
                    start: s,
                    end: e,
                    level,
                    command: command.clone(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_before_the_name_of_an_environment() {
        assert_eq!(environment("\\begin{a}x"), Some((true, "a", 9)));
        assert_eq!(environment("\\end \t{a*}"), Some((false, "a*", 10)));
        assert_eq!(environment("\\beginning{a}"), None);
        assert_eq!(environment("\\endgroup {a}"), None);
        assert_eq!(find_begin("\\begin{a}\\begin {b}", "b"), Some(9));
        assert!(has_end("x\\end {b}", "b") && !has_end("\\end{a}", "b"));
        let p = places("\\begin {verbatim}\n\\label{no}\n\\end {verbatim}\n\\label{yes}\n");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "yes");
    }

    #[test]
    fn places_in_a_document() {
        let text = "\\section*{Intro}\\label{sec:intro} % \\label{no}\n\
                    See \\cref{a, b} and \\cite[p.~3]{knuth84,lamport}.\n\
                    \\begin{verbatim}\n\\label{verb}\n\\end{verbatim}\n\
                    \\input chapter \\includegraphics[width=2cm]{fig/a.png}\n\
                    \\bibliography{refs,more}\n";
        let p = places(text);
        let short: Vec<(&str, &str, u32, usize, usize)> = p
            .iter()
            .map(|p| (p.kind.name(), p.name.as_str(), p.line, p.start, p.end))
            .collect();
        assert_eq!(
            short,
            [
                ("section", "Intro", 0, 10, 15),
                ("label", "sec:intro", 0, 23, 32),
                ("ref", "a", 1, 10, 11),
                ("ref", "b", 1, 13, 14),
                ("cite", "knuth84", 1, 32, 39),
                ("cite", "lamport", 1, 40, 47),
                ("input", "chapter", 5, 7, 14),
                ("input", "fig/a.png", 5, 43, 52),
                ("bibliography", "refs", 6, 14, 18),
                ("bibliography", "more", 6, 19, 23),
            ]
        );
        assert_eq!(p[0].level, 2);
        assert_eq!(p[5].command, "cite");
    }
}
