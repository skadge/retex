//! The LaTeX of the tokens, as Pygments' LaTeX formatter writes it for
//! minted.
//!
//! Observed: `\begin{MintedVerbatim}[commandchars=\\\{\}]`, then each
//! token as `\PYG{type}{text}` (plain `Text` as its text alone), its
//! lines apart (a token on two lines is two macros), and the
//! environment's end on a line of its own. Fifteen characters are written
//! as macros (`\PYGZbs{}` for `\`), everywhere. `mathescape`,
//! `texcomments` and `escapeinside` make `$`, `^` and `_` math characters
//! (the `codes` key) and leave LaTeX unescaped: in comments, the parts
//! between `$` signs (`mathescape`), all but the comment's first
//! characters (`texcomments`: the run of its first character, `#` or
//! `//`), or the parts between the escape characters; the escaped parts
//! of the code are `Escape` tokens, written as they are.

use crate::token::{self, Tok};
use crate::{Options, Token};

/// The macro of a special character (`\` is `Zbs`): `\PYGZbs{}`.
fn special(c: char) -> Option<&'static str> {
    Some(match c {
        '\\' => "Zbs",
        '{' => "Zob",
        '}' => "Zcb",
        '_' => "Zus",
        '^' => "Zca",
        '&' => "Zam",
        '<' => "Zlt",
        '>' => "Zgt",
        '#' => "Zsh",
        '%' => "Zpc",
        '$' => "Zdl",
        '-' => "Zhy",
        '\'' => "Zsq",
        '"' => "Zdq",
        '~' => "Zti",
        _ => return None,
    })
}

fn escape(out: &mut String, s: &str, prefix: &str) {
    for c in s.chars() {
        match special(c) {
            Some(z) => {
                out.push('\\');
                out.push_str(prefix);
                out.push_str(z);
                out.push_str("{}");
            }
            None => out.push(c),
        }
    }
}

/// The text of a token, escaped as its type and the options say.
fn text(out: &mut String, kind: Tok, s: &str, opts: &Options) {
    let prefix = &opts.commandprefix;
    if kind == token::ESCAPE {
        out.push_str(s);
    } else if token::is_comment(kind) && opts.texcomments {
        let first = s.chars().next();
        let n = s.len() - s.trim_start_matches(|c| Some(c) == first).len();
        escape(out, &s[..n], prefix);
        out.push_str(&s[n..]);
    } else if token::is_comment(kind) && opts.mathescape {
        for (i, part) in s.split('$').enumerate() {
            if i > 0 {
                out.push('$');
            }
            if i % 2 == 0 {
                escape(out, part, prefix);
            } else {
                out.push_str(part);
            }
        }
    } else if token::is_comment(kind)
        && let Some((left, right)) = opts.escapeinside
    {
        let mut rest = s;
        while let Some(i) = rest.find(left) {
            let after = &rest[i + left.len_utf8()..];
            let Some(j) = after.find(right) else { break };
            escape(out, &rest[..i], prefix);
            out.push_str(&after[..j]);
            rest = &after[j + right.len_utf8()..];
        }
        escape(out, rest, prefix);
    } else {
        escape(out, s, prefix);
    }
}

/// The `.highlight.minted` text of `toks`.
pub fn latex(toks: &[Token<'_>], opts: &Options) -> String {
    let prefix = &opts.commandprefix;
    let mut out = String::new();
    out.push_str("\\begin{");
    out.push_str(&opts.literalenvname);
    out.push_str("}[commandchars=\\\\\\{\\}");
    // Observed with pygmentize: the numbers, then the catcodes, then the
    // options given.
    if opts.linenos {
        out.push_str(&format!(",numbers=left,firstnumber={}", opts.linenostart));
        if opts.linenostep != 0 {
            out.push_str(&format!(",stepnumber={}", opts.linenostep));
        }
    }
    if opts.mathescape || opts.texcomments || opts.escapeinside.is_some() {
        out.push_str(",codes={\\catcode`\\$=3\\catcode`\\^=7\\catcode`\\_=8\\relax}");
    }
    if !opts.verboptions.is_empty() {
        out.push(',');
        out.push_str(&opts.verboptions);
    }
    out.push_str("]\n");
    for t in toks {
        for (i, line) in t.text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            if line.is_empty() {
                continue;
            }
            if t.kind == token::TEXT {
                text(&mut out, t.kind, line, opts);
            } else {
                out.push('\\');
                out.push_str(prefix);
                out.push('{');
                out.push_str(t.kind);
                out.push_str("}{");
                text(&mut out, t.kind, line, opts);
                out.push('}');
            }
        }
    }
    out.push_str("\\end{");
    out.push_str(&opts.literalenvname);
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use crate::{Options, highlight};

    /// Pygments' LaTeX formatter's options that minted 2.0 passes
    /// (observed with `pygmentize -f latex -P linenos -P verboptions=…`).
    #[test]
    fn numbers_and_environment_options() {
        let mut opts = Options {
            lexer: "text".to_owned(),
            literalenvname: "Verbatim".to_owned(),
            ..Options::default()
        };
        for (k, v) in [
            ("linenos", "true"),
            ("mathescape", "true"),
            ("verboptions", ",frame=none"),
        ] {
            opts.set(k, v).unwrap();
        }
        assert_eq!(
            highlight("x", &opts).unwrap(),
            "\\begin{Verbatim}[commandchars=\\\\\\{\\},numbers=left,firstnumber=1,stepnumber=1,codes={\\catcode`\\$=3\\catcode`\\^=7\\catcode`\\_=8\\relax},,frame=none]\nx\n\\end{Verbatim}\n"
        );
        opts.set("linenostep", "0").unwrap();
        opts.set("linenostart", "5").unwrap();
        assert!(highlight("x", &opts).unwrap().starts_with(
            "\\begin{Verbatim}[commandchars=\\\\\\{\\},numbers=left,firstnumber=5,codes="
        ));
    }
}
