//! Styles: the `.style.minted` files, the LaTeX definitions of
//! Pygments' styles.
//!
//! `data/styles.txt` has the definition of each token type of each style
//! in short form (see `tools/minted/gen-data.py`, which writes it); the
//! macros around them are those Pygments' LaTeX formatter writes.

const STYLES: &str = include_str!("../data/styles.txt");

const HEAD: &str = r"\makeatletter
\def\PYG@reset{\let\PYG@it=\relax \let\PYG@bf=\relax%
    \let\PYG@ul=\relax \let\PYG@tc=\relax%
    \let\PYG@bc=\relax \let\PYG@ff=\relax}
\def\PYG@tok#1{\csname PYG@tok@#1\endcsname}
\def\PYG@toks#1+{\ifx\relax#1\empty\else%
    \PYG@tok{#1}\expandafter\PYG@toks\fi}
\def\PYG@do#1{\PYG@bc{\PYG@tc{\PYG@ul{%
    \PYG@it{\PYG@bf{\PYG@ff{#1}}}}}}}
\def\PYG#1#2{\PYG@reset\PYG@toks#1+\relax+\PYG@do{#2}}

";

const TAIL: &str = r#"
\def\PYGZbs{\char`\\}
\def\PYGZus{\char`\_}
\def\PYGZob{\char`\{}
\def\PYGZcb{\char`\}}
\def\PYGZca{\char`\^}
\def\PYGZam{\char`\&}
\def\PYGZlt{\char`\<}
\def\PYGZgt{\char`\>}
\def\PYGZsh{\char`\#}
\def\PYGZpc{\char`\%}
\def\PYGZdl{\char`\$}
\def\PYGZhy{\char`\-}
\def\PYGZsq{\char`\'}
\def\PYGZdq{\char`\"}
\def\PYGZti{\char`\~}
% for compatibility with earlier versions
\def\PYGZat{@}
\def\PYGZlb{[}
\def\PYGZrb{]}
\makeatother
"#;

/// The lines of style `name` in `data/styles.txt`.
fn lines(name: &str) -> Option<impl Iterator<Item = &'static str>> {
    let mut it = STYLES.lines();
    it.by_ref()
        .find(|l| l.strip_prefix("style ") == Some(name))?;
    Some(it.take_while(|l| !l.starts_with("style ")))
}

/// Whether Pygments has a style `name`.
pub fn has_style(name: &str) -> bool {
    lines(name).is_some()
}

/// The `\@namedef{PYG@tok@…}{…}` line of a token of `data/styles.txt`.
fn definition(out: &mut String, line: &str) {
    let mut parts = line.split(' ');
    let tok = parts.next().unwrap_or_default();
    out.push_str(r"\@namedef{PYG@tok@");
    out.push_str(tok);
    out.push_str("}{");
    for p in parts {
        match p {
            "b" => out.push_str(r"\let\PYG@bf=\textbf"),
            "i" => out.push_str(r"\let\PYG@it=\textit"),
            "u" => out.push_str(r"\let\PYG@ul=\underline"),
            _ => {
                if let Some(rgb) = p.strip_prefix("c=") {
                    out.push_str(r"\def\PYG@tc##1{\textcolor[rgb]{");
                    out.push_str(rgb);
                    out.push_str("}{##1}}");
                } else if let Some(rgb) = p.strip_prefix("bg=") {
                    out.push_str(r"\def\PYG@bc##1{{\setlength{\fboxsep}{0pt}\colorbox[rgb]{");
                    out.push_str(rgb);
                    out.push_str(r"}{\strut ##1}}}");
                } else if let Some((border, bg)) =
                    p.strip_prefix("bd=").and_then(|v| v.split_once(';'))
                {
                    out.push_str(
                        r"\def\PYG@bc##1{{\setlength{\fboxsep}{\string -\fboxrule}\fcolorbox[rgb]{",
                    );
                    out.push_str(border);
                    out.push_str("}{");
                    out.push_str(bg);
                    out.push_str(r"}{\strut ##1}}}");
                }
            }
        }
    }
    out.push_str("}\n");
}

/// The `.style.minted` text of style `name` with macro prefix `prefix`,
/// or `None` if Pygments has no such style.
pub fn style_defs(name: &str, prefix: &str) -> Option<String> {
    let mut out = String::from(HEAD);
    for line in lines(name)? {
        definition(&mut out, line);
    }
    out.push_str(TAIL);
    Some(if prefix == "PYG" {
        out
    } else {
        out.replace("PYG", prefix)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_style() {
        let s = style_defs("default", "PYG").unwrap();
        assert!(s.contains(
            "\\@namedef{PYG@tok@k}{\\let\\PYG@bf=\\textbf\\def\\PYG@tc##1{\\textcolor[rgb]{0.00,0.50,0.00}{##1}}}\n"
        ));
        assert!(s.contains(
            "\\@namedef{PYG@tok@err}{\\def\\PYG@bc##1{{\\setlength{\\fboxsep}{\\string -\\fboxrule}\\fcolorbox[rgb]{1.00,0.00,0.00}{1,1,1}{\\strut ##1}}}}\n"
        ));
        assert!(style_defs("nosuch", "PYG").is_none());
        assert!(style_defs("monokai", "X").unwrap().contains("\\def\\XZbs{"));
    }
}
