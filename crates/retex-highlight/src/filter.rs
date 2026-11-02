//! The options that change the code before lexing, and the tokens after.
//!
//! As observed with latexminted: the range options cut the code at the
//! first occurrence of their string (the `…line` ones, documented with
//! minted 3.8, at the start or end of its line); `gobble` removes characters from
//! the start of each line, then `autogobble` the indentation all lines
//! share; `stripnl` strips newlines and `stripall` whitespace at both
//! ends. Then `extrakeywords*` make plain names (`Name`, not its subtypes)
//! keywords, `keywordcase` changes the case of keywords, tokens of the
//! same type merge (`tokenmerge`, not with `escapeinside`), and
//! `codetagify` makes its words of comments and docstrings special.

use std::borrow::Cow;

use crate::lexers::Lex;
use crate::token::{self, Tok};
use crate::{Case, Error, Options, Token};

/// The code `opts` select and change, before lexing.
pub fn prepare(code: &str, opts: &Options) -> Result<String, Error> {
    // As Pygments' lexers do (observed): no byte order mark, and `\r\n`
    // and `\r` alone are newlines.
    let code = code.strip_prefix('\u{feff}').unwrap_or(code);
    let mut code = code.replace("\r\n", "\n").replace('\r', "\n");
    let r = &opts.range;
    let missing = |key: &str| Error::Range(key.to_owned());
    if !r.start.is_empty() {
        let i = code
            .find(&r.start)
            .ok_or_else(|| missing("rangestartstring"))?;
        code.drain(..i);
    } else if !r.start_after.is_empty() {
        let i = code
            .find(&r.start_after)
            .ok_or_else(|| missing("rangestartafterstring"))?;
        code.drain(..i + r.start_after.len());
    } else if !r.start_line.is_empty() {
        let i = code
            .find(&r.start_line)
            .ok_or_else(|| missing("rangestartstringline"))?;
        code.drain(..line_start(&code, i));
    } else if !r.start_after_line.is_empty() {
        let i = code
            .find(&r.start_after_line)
            .ok_or_else(|| missing("rangestartafterstringline"))?;
        let next = code[i..].find('\n').map_or(code.len(), |n| i + n + 1);
        code.drain(..next);
    }
    if !r.stop.is_empty() {
        let i = code
            .find(&r.stop)
            .ok_or_else(|| missing("rangestopstring"))?;
        code.truncate(i + r.stop.len());
    } else if !r.stop_before.is_empty() {
        let i = code
            .find(&r.stop_before)
            .ok_or_else(|| missing("rangestopbeforestring"))?;
        code.truncate(i);
    } else if !r.stop_line.is_empty() {
        let i = code
            .find(&r.stop_line)
            .ok_or_else(|| missing("rangestopstringline"))?;
        let end = code[i..].find('\n').map_or(code.len(), |n| i + n);
        code.truncate(end);
    } else if !r.stop_before_line.is_empty() {
        let i = code
            .find(&r.stop_before_line)
            .ok_or_else(|| missing("rangestopbeforestringline"))?;
        code.truncate(line_start(&code, i).saturating_sub(1));
    }
    for n in [opts.gobble, opts.gobblefilter] {
        if n > 0 {
            code = map_lines(&code, |l| {
                let n = l.char_indices().nth(n).map_or(l.len(), |(i, _)| i);
                &l[n..]
            });
        }
    }
    if opts.autogobble {
        let indent = code
            .split('\n')
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
            .min()
            .unwrap_or(0);
        if indent > 0 {
            code = map_lines(&code, |l| {
                &l[indent.min(l.len() - l.trim_start_matches([' ', '\t']).len())..]
            });
        }
    }
    if opts.stripall {
        code = code.trim().to_owned();
    } else if opts.stripnl || opts.escapeinside.is_some() {
        // With `escapeinside`, Pygments' embedding lexer strips newlines
        // as its default `stripnl` does.
        code = code.trim_matches('\n').to_owned();
    }
    Ok(code)
}

/// The start of the line that byte `i` is on.
fn line_start(code: &str, i: usize) -> usize {
    code[..i].rfind('\n').map_or(0, |n| n + 1)
}

fn map_lines<'a>(code: &'a str, f: impl Fn(&'a str) -> &'a str) -> String {
    let mut out = String::with_capacity(code.len());
    for (i, l) in code.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(f(l));
    }
    out
}

/// The tokens of `code`, with the token options of `opts`.
pub fn lex<'a>(lex: Lex, code: &'a str, opts: &Options) -> Vec<Token<'a>> {
    let mut toks = Vec::new();
    lex(code, &mut toks);
    if let Some((left, right)) = opts.escapeinside {
        toks = embed(lex, code, toks, left, right);
    }
    for t in &mut toks {
        if t.kind == token::NAME
            && let Some((kind, _)) = opts
                .extrakeywords
                .iter()
                .find(|(_, words)| words.iter().any(|w| *w == t.text))
        {
            t.kind = kind;
        }
        if token::is_keyword(t.kind) && opts.keywordcase != Case::None {
            t.text = Cow::Owned(case(&t.text, opts.keywordcase));
        }
    }
    if opts.tokenmerge && opts.escapeinside.is_none() {
        toks = merge(toks);
    }
    if !opts.codetagify.is_empty() {
        toks = codetags(toks, &opts.codetagify);
    }
    toks
}

fn case(s: &str, c: Case) -> String {
    match c {
        Case::None => s.to_owned(),
        Case::Lower => s.to_lowercase(),
        Case::Upper => s.to_uppercase(),
        Case::Capitalize => {
            let mut ch = s.chars();
            match ch.next() {
                Some(f) => f
                    .to_uppercase()
                    .chain(ch.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        }
    }
}

/// Consecutive tokens of the same type as one.
fn merge(toks: Vec<Token<'_>>) -> Vec<Token<'_>> {
    let mut out: Vec<Token<'_>> = Vec::with_capacity(toks.len());
    for t in toks {
        if t.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.kind == t.kind => last.text.to_mut().push_str(&t.text),
            _ => out.push(t),
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words of `tags` in comments and docstrings as `Comment.Special`.
fn codetags<'a>(toks: Vec<Token<'a>>, tags: &[String]) -> Vec<Token<'a>> {
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        if !(token::is_comment(t.kind) || t.kind == token::STRING_DOC) {
            out.push(t);
            continue;
        }
        let text = &*t.text;
        let mut last = 0;
        let mut pieces = Vec::new();
        let mut i = 0;
        while i < text.len() {
            let before = text[..i].chars().next_back();
            if before.is_none_or(|c| !is_word(c))
                && let Some(tag) = tags.iter().find(|tag| {
                    text[i..].starts_with(tag.as_str())
                        && text[i + tag.len()..]
                            .chars()
                            .next()
                            .is_none_or(|c| !is_word(c))
                })
            {
                pieces.push((t.kind, last, i));
                pieces.push((token::COMMENT_SPECIAL, i, i + tag.len()));
                i += tag.len();
                last = i;
                continue;
            }
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
        if pieces.is_empty() {
            out.push(t);
            continue;
        }
        pieces.push((t.kind, last, text.len()));
        for (kind, a, b) in pieces {
            if a < b {
                out.push(Token {
                    kind,
                    text: Cow::Owned(text[a..b].to_owned()),
                });
            }
        }
    }
    out
}

/// `escapeinside`, as Pygments' documentation describes its
/// `LatexEmbeddedLexer`: strings and comments stay as the lexer gave
/// them; the text of the other tokens between them is scanned for the
/// escaped parts (`Escape` tokens), and the rest is lexed again. As
/// observed, that is the whole code without the escaped parts, lexed in
/// one go (so that a lexer's state goes on across an escape: `class
/// |A|: pass` makes `pass` the class name), with the escapes put back
/// where they were, splitting the tokens there. A left delimiter
/// without a right one after it is an error.
fn embed<'a>(
    lex: Lex,
    code: &'a str,
    toks: Vec<Token<'a>>,
    left: char,
    right: char,
) -> Vec<Token<'a>> {
    // The escaped parts, delimiters included (or a lone left delimiter).
    let mut escapes: Vec<(usize, usize, Tok)> = Vec::new();
    let scan = |escapes: &mut Vec<(usize, usize, Tok)>, mut i: usize, end: usize| {
        while let Some(l) = code[i..end].find(left) {
            let after = i + l + left.len_utf8();
            match code[after..end].find(right) {
                Some(r) => {
                    escapes.push((i + l, after + r + right.len_utf8(), token::ESCAPE));
                    i = after + r + right.len_utf8();
                }
                None => {
                    escapes.push((i + l, after, token::ERROR));
                    i = after;
                }
            }
        }
    };
    let mut pos = 0;
    let mut run = 0;
    for t in &toks {
        if token::is_string(t.kind) || token::is_comment(t.kind) {
            scan(&mut escapes, run, pos);
            run = pos + t.text.len();
        }
        pos += t.text.len();
    }
    scan(&mut escapes, run, code.len());
    if escapes.is_empty() {
        return toks;
    }
    // The code without them, and where they were in it.
    let mut stripped = String::with_capacity(code.len());
    let mut cuts = Vec::with_capacity(escapes.len());
    let mut last = 0;
    for &(a, b, kind) in &escapes {
        stripped.push_str(&code[last..a]);
        let text = if kind == token::ESCAPE {
            &code[a + left.len_utf8()..b - right.len_utf8()]
        } else {
            &code[a..b]
        };
        cuts.push((stripped.len(), kind, text));
        last = b;
    }
    stripped.push_str(&code[last..]);
    let mut again = Vec::new();
    lex(&stripped, &mut again);
    let mut out = Vec::with_capacity(again.len() + 2 * cuts.len());
    let mut cuts = cuts.into_iter().peekable();
    let mut pos = 0;
    for t in &again {
        let text = &*t.text;
        let mut start = 0;
        while let Some(&(at, kind, esc)) = cuts.peek() {
            if at >= pos + text.len() {
                break;
            }
            let k = at - pos;
            if k > start {
                out.push(Token {
                    kind: t.kind,
                    text: Cow::Owned(text[start..k].to_owned()),
                });
            }
            out.push(Token::new(kind, esc));
            start = k;
            cuts.next();
        }
        if start < text.len() {
            out.push(Token {
                kind: t.kind,
                text: Cow::Owned(text[start..].to_owned()),
            });
        }
        pos += text.len();
    }
    out.extend(cuts.map(|(_, kind, esc)| Token::new(kind, esc)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(f: impl FnOnce(&mut Options)) -> Options {
        let mut o = Options::default();
        f(&mut o);
        o
    }

    #[test]
    fn gobbling() {
        let o = opts(|o| {
            o.gobble = 3;
            o.autogobble = true;
        });
        assert_eq!(prepare("\n\n  x\n  y\n\n", &o).unwrap(), "\n\n\n\n\n");
        let o = opts(|o| o.autogobble = true);
        assert_eq!(prepare("    a\n\n      b\n", &o).unwrap(), "a\n\n  b\n");
        let o = opts(|o| o.stripall = true);
        assert_eq!(prepare("\n\n  x\n  y\n\n", &o).unwrap(), "x\n  y");
        let o = opts(|o| o.stripnl = true);
        assert_eq!(prepare("\n\n  x\n  y\n\n", &o).unwrap(), "  x\n  y");
    }

    #[test]
    fn ranges() {
        let code = "a\nb # START\nc\nd # END\ne\n";
        let o = opts(|o| o.range.start = "START".into());
        assert_eq!(prepare(code, &o).unwrap(), "START\nc\nd # END\ne\n");
        let o = opts(|o| o.range.stop_before = "END".into());
        assert_eq!(prepare(code, &o).unwrap(), "a\nb # START\nc\nd # ");
        let o = opts(|o| o.range.start = "NOPE".into());
        assert_eq!(
            prepare(code, &o),
            Err(Error::Range("rangestartstring".into()))
        );
    }

    #[test]
    fn line_ranges() {
        // As latexminted 0.7 selects (observed).
        let code = "a\nb # START\nc\nd # END\ne\n";
        let o = opts(|o| o.range.start_line = "START".into());
        assert_eq!(prepare(code, &o).unwrap(), "b # START\nc\nd # END\ne\n");
        let o = opts(|o| o.range.start_after_line = "START".into());
        assert_eq!(prepare(code, &o).unwrap(), "c\nd # END\ne\n");
        let o = opts(|o| o.range.stop_line = "END".into());
        assert_eq!(prepare(code, &o).unwrap(), "a\nb # START\nc\nd # END");
        let o = opts(|o| o.range.stop_before_line = "END".into());
        assert_eq!(prepare(code, &o).unwrap(), "a\nb # START\nc");
        let o = opts(|o| {
            o.range.start_after_line = "START".into();
            o.range.stop_before_line = "END".into();
        });
        assert_eq!(prepare(code, &o).unwrap(), "c");
        let o = opts(|o| o.range.stop_line = "NOPE".into());
        assert_eq!(
            prepare(code, &o),
            Err(Error::Range("rangestopstringline".into()))
        );
    }

    #[test]
    fn capitalize() {
        assert_eq!(case("dEF", Case::Capitalize), "Def");
    }
}
