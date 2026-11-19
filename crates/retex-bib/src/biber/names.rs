//! Names as biber parses them: the BibTeX format ("First von Last", "von
//! Last, First", "von Last, Jr, First") and the extended format
//! (`family=..., given=...`), then the delimiters between the elements of
//! a part, the initials and the hash strings.

use std::collections::BTreeMap;

/// A name: its parts by name (`family`, `given`, `prefix`, `suffix`),
/// each a list of elements, and per-name options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Name {
    pub parts: BTreeMap<String, Vec<String>>,
    /// Initials given explicitly (`given-i={Jo}`), per part.
    pub explicit_initials: BTreeMap<String, String>,
    /// Options of the name (`useprefix=true`), in order.
    pub options: Vec<(String, String)>,
}

/// A name list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NameList {
    pub names: Vec<Name>,
    /// The list ended with "and others".
    pub others: bool,
}

/// Splits `s` at the word "and" (any case) between white space, at brace
/// level 0.
pub(crate) fn split_and(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut level = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '{' => level += 1,
            '}' => level -= 1,
            ch if level == 0
                && ch.is_whitespace()
                && i + 4 < c.len()
                && c[i + 1].eq_ignore_ascii_case(&'a')
                && c[i + 2].eq_ignore_ascii_case(&'n')
                && c[i + 3].eq_ignore_ascii_case(&'d')
                && c[i + 4].is_whitespace() =>
            {
                out.push(c[start..i].iter().collect::<String>().trim().to_owned());
                i += 4;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(c[start..].iter().collect::<String>().trim().to_owned());
    out
}

/// Splits at a character at brace level 0.
fn split_top(s: &str, sep: char) -> Vec<String> {
    split_top_by(s, |c| c == sep)
}

/// Splits at the characters `sep` accepts at brace level 0.
fn split_top_by(s: &str, sep: impl Fn(char) -> bool) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut level = 0i32;
    for ch in s.chars() {
        match ch {
            '{' => level += 1,
            '}' => level -= 1,
            _ => {}
        }
        if sep(ch) && level == 0 {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(ch);
        }
    }
    out
}

/// Unicode's dashes (the `Dash` property), which split names into pieces
/// for initials.
fn is_dash(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{58a}' | '\u{5be}' | '\u{1400}' | '\u{1806}' | '\u{2010}'
            ..='\u{2015}'
                | '\u{2053}'
                | '\u{207b}'
                | '\u{208b}'
                | '\u{2212}'
                | '\u{2e17}'
                | '\u{2e1a}'
                | '\u{2e3a}'
                | '\u{2e3b}'
                | '\u{2e40}'
                | '\u{301c}'
                | '\u{3030}'
                | '\u{30a0}'
                | '\u{fe31}'
                | '\u{fe32}'
                | '\u{fe58}'
                | '\u{fe63}'
                | '\u{ff0d}'
    )
}

/// Words at white space at brace level 0.
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut level = 0i32;
    for ch in s.chars() {
        match ch {
            '{' => level += 1,
            '}' => level -= 1,
            _ => {}
        }
        if level == 0 && ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a word is lower case (a von word): by its first letter, a
/// braced group at its start counting as upper case unless it is a
/// special character.
fn is_von(w: &str) -> bool {
    let c: Vec<char> = w.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '{' {
            // `{\relax x}`: by the letters after the control sequence.
            if c.get(i + 1) == Some(&'\\') {
                let mut j = i + 2;
                while j < c.len() && c[j].is_alphabetic() {
                    j += 1;
                }
                while j < c.len() {
                    if c[j].is_alphabetic() {
                        return c[j].is_lowercase();
                    }
                    if c[j] == '}' {
                        break;
                    }
                    j += 1;
                }
                return false;
            }
            // A braced group: skipped.
            let mut level = 0;
            while i < c.len() {
                if c[i] == '{' {
                    level += 1;
                } else if c[i] == '}' {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        // By the first character: `'t` is not a von word.
        return ch.is_lowercase();
    }
    false
}

/// Why a name could not be parsed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NameError {
    TooManyCommas,
    ConsecutiveCommas,
}

/// The name parts of biblatex's default data model.
pub(crate) const DEFAULT_PARTS: &[&str] = &["family", "given", "prefix", "suffix"];

/// Parses one name.
pub(crate) fn parse_name(s: &str) -> Result<Name, NameError> {
    parse_name_with(s, DEFAULT_PARTS)
}

/// Parses one name, with the name parts of the data model (the
/// `nameparts` constant): in the extended format, the other keys are
/// options of the name (`useprefix=true`).
pub(crate) fn parse_name_with(s: &str, parts: &[&str]) -> Result<Name, NameError> {
    if is_extended(s) {
        return Ok(parse_extended(s, parts));
    }
    let commas = split_top(s, ',');
    if commas.len() > 1
        && commas[..commas.len() - 1]
            .iter()
            .any(|p| p.trim().is_empty())
    {
        return Err(NameError::ConsecutiveCommas);
    }
    let mut name = Name::default();
    let mut set = |part: &str, ws: Vec<String>| {
        if !ws.is_empty() {
            name.parts.insert(part.to_owned(), ws);
        }
    };
    match commas.len() {
        1 => {
            let w = words(s);
            let n = w.len();
            if n == 0 {
                return Ok(Name::default());
            }
            let mut von_start = None;
            for (k, word) in w.iter().enumerate().take(n - 1) {
                if is_von(word) {
                    von_start = Some(k);
                    break;
                }
            }
            match von_start {
                Some(vs) => {
                    // The prefix: the run of lower-case words (`de` of
                    // `Diaz de Ilarraza` is part of the family name).
                    let mut ve = vs + 1;
                    while ve + 1 < n && is_von(&w[ve]) {
                        ve += 1;
                    }
                    set("given", w[..vs].to_vec());
                    set("prefix", w[vs..ve].to_vec());
                    set("family", w[ve..].to_vec());
                }
                None => {
                    set("given", w[..n - 1].to_vec());
                    set("family", w[n - 1..].to_vec());
                }
            }
        }
        2 | 3 => {
            let first = words(&commas[0]);
            // biber's quirk: when every word before the comma and the
            // first one after it are lower case, the leading lower-case
            // words after the comma join the prefix and there is no
            // family name.
            let next = words(&commas[1]);
            if !first.is_empty()
                && first.iter().all(|w| is_von(w))
                && next.first().is_some_and(|w| is_von(w))
            {
                let mut prefix = first.clone();
                prefix.extend(next.iter().take_while(|w| is_von(w)).cloned());
                set("prefix", prefix);
                if commas.len() == 3 {
                    set("suffix", next);
                    set("given", words(&commas[2]));
                } else {
                    set("given", next);
                }
                return Ok(name);
            }
            let n = first.len();
            // The prefix: the lower-case words at the start (but the last
            // word).
            let mut ve = 0;
            while ve + 1 < n && is_von(&first[ve]) {
                ve += 1;
            }
            set("prefix", first[..ve].to_vec());
            set("family", first[ve..].to_vec());
            if commas.len() == 3 {
                set("suffix", words(&commas[1]));
                set("given", words(&commas[2]));
            } else {
                set("given", words(&commas[1]));
            }
        }
        _ => return Err(NameError::TooManyCommas),
    }
    Ok(name)
}

/// Whether a name is in the extended format (`family=...`).
fn is_extended(s: &str) -> bool {
    split_top(s, ',').iter().all(|p| {
        let p = p.trim();
        match p.split_once('=') {
            Some((k, _)) => {
                let k = k.trim();
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            }
            None => false,
        }
    })
}

/// Removes one level of braces around a whole value.
fn unbrace(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('{') && t.ends_with('}') {
        // Only if the braces match each other.
        let mut level = 0;
        for (i, ch) in t.char_indices() {
            match ch {
                '{' => level += 1,
                '}' => {
                    level -= 1;
                    if level == 0 && i != t.len() - 1 {
                        return t.to_owned();
                    }
                }
                _ => {}
            }
        }
        return t[1..t.len() - 1].to_owned();
    }
    t.to_owned()
}

fn parse_extended(s: &str, parts: &[&str]) -> Name {
    let mut name = Name::default();
    for p in split_top(s, ',') {
        let Some((k, v)) = p.split_once('=') else {
            continue;
        };
        let k = k.trim().to_lowercase();
        let v = unbrace(v);
        if let Some(part) = k.strip_suffix("-i") {
            name.explicit_initials.insert(part.to_owned(), v);
        } else if parts.contains(&k.as_str()) {
            name.parts.insert(k, vec![v]);
        } else {
            name.options.push((k, v));
        }
    }
    name
}

/// Parses a name list with the name parts of the data model; `Err` gives
/// the name that does not parse.
pub(crate) fn parse_list_with(s: &str, parts: &[&str]) -> Result<NameList, (String, NameError)> {
    let mut list = NameList::default();
    let items = split_and(s);
    let n = items.len();
    for (k, item) in items.into_iter().enumerate() {
        if k == n - 1 && k > 0 && item == "others" {
            list.others = true;
            continue;
        }
        if item.is_empty() {
            continue;
        }
        match parse_name_with(&item, parts) {
            Ok(name) => list.names.push(name),
            Err(e) => return Err((item, e)),
        }
    }
    Ok(list)
}

/// Whether an element is one braced group (`{Barnes and Noble}`).
pub(crate) fn fully_braced(e: &str) -> bool {
    if !(e.starts_with('{') && e.ends_with('}')) {
        return false;
    }
    let mut level = 0;
    for (i, ch) in e.char_indices() {
        match ch {
            '{' => level += 1,
            '}' => {
                level -= 1;
                if level == 0 && i != e.len() - 1 {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// Spaces in an element, as the backend writes them (but in a fully
/// braced element).
fn inner_spaces(e: &str) -> String {
    if fully_braced(e) {
        return e.to_owned();
    }
    let mut out = String::new();
    let mut level = 0;
    let mut prev = ' ';
    for ch in e.chars() {
        match ch {
            '{' => level += 1,
            '}' => level -= 1,
            _ => {}
        }
        if ch.is_whitespace() {
            out.push_str("\\bibnamedelimb ");
        } else if ch == '~' && level == 0 {
            // A tie joins the pieces of an element unbreakably.
            out.push_str(if prev == '.' {
                "\\bibnamedelimi "
            } else {
                "\\bibnamedelima "
            });
        } else {
            out.push(ch);
        }
        prev = ch;
    }
    out
}

/// Whether an element is an initial as written (`J.`, `Ab.`).
fn is_initial(e: &str) -> bool {
    e.ends_with('.')
}

/// The elements of a part joined with biber's delimiters: `a` after a
/// first element shorter than three characters and before the last, `b`
/// elsewhere, `i` after initials.
pub(crate) fn join_part(elements: &[String]) -> String {
    let mut out = String::new();
    let n = elements.len();
    for (k, e) in elements.iter().enumerate() {
        out.push_str(&inner_spaces(e));
        if k + 1 < n {
            let d = if is_initial(e) {
                "i"
            } else if (k == 0 && e.chars().count() < 3) || k + 2 == n {
                "a"
            } else {
                "b"
            };
            out.push_str("\\bibnamedelim");
            out.push_str(d);
            out.push(' ');
        }
    }
    out
}

/// The first letter of a piece of a name (braces and control sequences
/// skipped), with its combining marks.
fn first_letter(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' {
            i += 1;
            while i < c.len() && c[i].is_alphabetic() {
                i += 1;
            }
            continue;
        }
        if ch == '{' || ch == '}' || ch.is_whitespace() {
            i += 1;
            continue;
        }
        {
            let mut out = ch.to_string();
            let mut j = i + 1;
            while j < c.len() && is_mark(c[j]) {
                out.push(c[j]);
                j += 1;
            }
            return out;
        }
    }
    String::new()
}

fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36F}').contains(&c)
}

/// The initials of a part: each element's first letter (a hyphenated
/// element gives one per piece).
pub(crate) fn initials(elements: &[String]) -> String {
    let mut out = String::new();
    for (k, e) in elements.iter().enumerate() {
        if k > 0 {
            out.push_str("\\bibinitdelim ");
        }
        // biber's quirk: an element that starts with a hyphen gives an
        // empty initial, then the hyphen delimiter, and nothing more.
        if e.starts_with('-') {
            out.push_str("\\bibinithyphendelim \\bibinitperiod");
            continue;
        }
        // Tied pieces are elements of their own for initials.
        for (t, piece) in split_top(e, '~').iter().enumerate() {
            if t > 0 {
                out.push_str("\\bibinitperiod\\bibinitdelim ");
            }
            let pieces = split_top_by(piece, is_dash);
            let n = pieces.len();
            // An unresolved XDATA reference keeps all its pieces.
            let xdata = piece.starts_with("xdata=");
            // Lower-case words but the last are left out (`de` of
            // `Gómez-de-Mariscal`).
            let pieces: Vec<&String> = pieces
                .iter()
                .enumerate()
                .filter(|(j, p)| {
                    !p.is_empty()
                        && (*j + 1 == n
                            || xdata
                            || !p.chars().all(|c| c.is_lowercase() || is_mark(c)))
                })
                .map(|(_, p)| p)
                .collect();
            for (j, p) in pieces.iter().enumerate() {
                if j > 0 {
                    out.push_str("\\bibinithyphendelim ");
                }
                out.push_str(&first_letter(p));
            }
        }
        out.push_str("\\bibinitperiod");
    }
    out
}

/// The text of a part for hashes and sort keys: the elements joined,
/// without braces.
pub(crate) fn plain(elements: &[String]) -> String {
    elements
        .join(" ")
        .chars()
        .filter(|c| *c != '{' && *c != '}')
        .collect()
}

/// A part's text for hashes: no white space, braces or periods; a
/// control word `\foo` becomes `foo:`.
pub(crate) fn hash_text(elements: &[String]) -> String {
    // Decomposed: a control word stops before an accent
    // (`\elseá` is `elsea:` and the accent).
    // Braces go, but end a control word (`\xy{c}` is `xy:c`).
    let p = crate::collate::nfd(&elements.join(" "));
    let c: Vec<char> = p.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' && c.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic()) {
            i += 1;
            while i < c.len() && c[i].is_ascii_alphabetic() {
                out.push(c[i]);
                i += 1;
            }
            out.push(':');
            continue;
        }
        if !ch.is_whitespace() && !matches!(ch, '.' | '~' | '{' | '}') {
            out.push(ch);
        }
        i += 1;
    }
    crate::collate::nfc(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(n: &Name, p: &str) -> String {
        n.parts.get(p).map(|e| join_part(e)).unwrap_or_default()
    }

    #[test]
    fn bibtex_format() {
        let n = parse_name("Charles-Jean Étienne Gustave Nicolas de La Vallée Poussin").unwrap();
        assert_eq!(
            part(&n, "given"),
            "Charles-Jean\\bibnamedelimb Étienne\\bibnamedelimb Gustave\\bibnamedelima Nicolas"
        );
        assert_eq!(part(&n, "prefix"), "de");
        assert_eq!(
            part(&n, "family"),
            "La\\bibnamedelima Vallée\\bibnamedelima Poussin"
        );
        let n = parse_name("van der Ford, III, Henry").unwrap();
        assert_eq!(part(&n, "prefix"), "van\\bibnamedelima der");
        assert_eq!(part(&n, "suffix"), "III");
        assert_eq!(
            initials(&n.parts["prefix"]),
            "v\\bibinitperiod\\bibinitdelim d\\bibinitperiod"
        );
        let n = parse_name("émile zola").unwrap();
        assert_eq!(part(&n, "prefix"), "émile");
        assert!(!n.parts.contains_key("given"));
    }

    #[test]
    fn initials_of_hyphenated() {
        let n = parse_name("Jean-Paul Sartre").unwrap();
        assert_eq!(
            initials(&n.parts["given"]),
            "J\\bibinithyphendelim P\\bibinitperiod"
        );
    }
}
