//! The notes that are not LaTeX's footnotes: end notes (endnotes, memoir's
//! page notes), and those of margins and paragraphs, which are footnotes
//! (TeXCraft #253).

use crate::docx_output::docx;
use crate::epub_output::epub;
use crate::flow_output::markdown;
use crate::html_output::fresh_dir;
use crate::odt_output::odt_content;
use crate::text;

const ENDNOTES: &str = r"\documentclass{article}
\usepackage{endnotes}
\begin{document}
One\footnote{Foot one.} two\endnote{End one.\label{e}} three\endnote{End \emph{two}.}
four\footnote{Foot two.\label{f}}, see \ref{e} and \ref{f}.
\theendnotes
After the list.
\end{document}
";

/// The class, the number and the text of each note of an ODT document.
fn odt_notes(content: &str) -> Vec<(String, String, String)> {
    let tagless = |s: &str| {
        let mut out = String::new();
        for part in s.split('<') {
            out.push_str(part.split_once('>').map_or("", |p| p.1));
        }
        out.trim().to_owned()
    };
    content
        .split("<text:note ")
        .skip(1)
        .map(|n| {
            let n = &n[..n.find("</text:note>").expect("the note's end")];
            let class = n.split("note-class=\"").nth(1).expect("a class");
            let (mark, body) = n.split_once("<text:note-body>").expect("a body");
            (
                class[..class.find('"').expect("its end")].to_owned(),
                tagless(&format!("<{mark}")),
                tagless(body),
            )
        })
        .collect()
}

fn note(class: &str, number: &str, text: &str) -> (String, String, String) {
    (class.to_owned(), number.to_owned(), text.to_owned())
}

#[test]
fn odt_endnotes() {
    let content = odt_content("endnotesodt", ENDNOTES);
    let expected = [
        note("footnote", "1", "Foot one."),
        note("endnote", "1", "End one."),
        note("endnote", "2", "End two."),
        note("footnote", "2", "Foot two."),
    ];
    assert_eq!(odt_notes(&content), expected, "{content}");
    // The printed list is gone, its heading too.
    assert!(!content.contains(">Notes<"), "{content}");
    assert!(content.contains("After the list."), "{content}");
    let reference = "<text:note-ref text:note-class=\"endnote\" \
                     text:reference-format=\"text\" text:ref-name=\"edn1\">1<";
    assert!(content.contains(reference), "{content}");
}

#[test]
fn docx_endnotes() {
    let files = docx("endnotesdocx", ENDNOTES, &[]);
    let document = text(&files, "word/document.xml");
    assert_eq!(document.matches("<w:footnoteReference ").count(), 2);
    assert_eq!(document.matches("<w:endnoteReference ").count(), 2);
    assert!(document.contains(" NOTEREF edn1 \\h "), "{document}");
    let notes = text(&files, "word/endnotes.xml");
    assert!(notes.contains("End one."), "{notes}");
    assert!(notes.contains("w:val=\"EndnoteText\""), "{notes}");
    assert!(!text(&files, "word/footnotes.xml").contains("End one."));
    let settings = text(&files, "word/settings.xml");
    assert!(settings.contains("<w:endnotePr><w:numFmt w:val=\"decimal\"/>"));
    let types = text(&files, "[Content_Types].xml");
    assert!(types.contains("/word/endnotes.xml"), "{types}");
}

/// One series of notes where the format has one kind, the references with
/// their numbers.
#[test]
fn markdown_endnotes() {
    let md = markdown("endnotesmd", ENDNOTES);
    let line = "One[^1] two[^2] three[^3] four[^4], see [2](#e) and [4](#f).";
    assert!(md.contains(line), "{md}");
    assert!(md.contains("[^3]: End *two*."), "{md}");
    assert!(!md.contains("# Notes"), "{md}");
}

/// The list of end notes in the text, over pages: a note that a page break
/// splits is whole, and the footnotes of these pages are there.
#[test]
fn long_endnotes_and_numbers_that_restart() {
    let tex = r"\documentclass{book}\usepackage{endnotes}
\begin{document}
\chapter{One}A\endnote{First.} b\footnote{Foot.}
\setcounter{endnote}{0}
\chapter{Two}C\endnote{\newcount\n\loop\advance\n1 Word \the\n\ of a long note. \ifnum\n<400\repeat}
d\footnote{Other foot.}
\theendnotes
\end{document}
";
    let content = odt_content("endnoteslong", tex);
    let notes = odt_notes(&content);
    assert_eq!(notes.len(), 4, "{notes:?}");
    assert_eq!(notes[0], note("endnote", "1", "First."));
    assert_eq!(notes[1], note("footnote", "1", "Foot."));
    assert_eq!((notes[2].0.as_str(), notes[2].1.as_str()), ("endnote", "1"));
    assert_eq!(notes[2].2.matches("of a long note.").count(), 400);
    assert_eq!(notes[3].2, "Other foot.");
}

/// memoir's footnotes, whose marks in the notes are its own, and its page
/// notes, one of which has a name and no mark.
#[test]
fn memoir_notes() {
    let tex = r"\documentclass{memoir}\makepagenote
\begin{document}
\chapter{One}A\footnote{Foot.} b\pagenote{First.} c\pagenote[name]{Named.}
\chapter{Two}D\pagenote{Second.}
\printpagenotes
\end{document}
";
    let content = odt_content("memoirnotes", tex);
    let expected = [
        note("footnote", "1", "Foot."),
        note("endnote", "1", "First."),
        note("endnote", "2", "[name] Named."),
        note("endnote", "3", "Second."),
    ];
    assert_eq!(odt_notes(&content), expected, "{content}");
    assert!(!content.contains(">Notes<"), "{content}");
}

/// The notes of margins and paragraphs are in one series with the
/// footnotes, whose references have the new numbers.
#[test]
fn margin_and_paragraph_notes_are_footnotes() {
    for (name, package, one, two) in [
        (
            "marginpar",
            "",
            r"\marginpar{N one.}",
            r"\marginpar{N two.}",
        ),
        (
            "marginnote",
            r"\usepackage{marginnote}",
            r"\marginnote{N one.}",
            r"\marginnote{N two.}",
        ),
        (
            "sidenotes",
            r"\usepackage{sidenotes}",
            r"\sidenote{N one.}",
            r"\sidenote{N two.}",
        ),
        (
            "parnotes",
            r"\usepackage{parnotes}",
            r"\parnote{N one.}",
            r"\parnote{N two.}",
        ),
    ] {
        let end = if name == "parnotes" { r"\parnotes" } else { "" };
        let tex = format!(
            "\\documentclass{{article}}{package}\\begin{{document}}\n\
             Alpha{one} beta\\footnote{{Foot.\\label{{f}}}} gamma{two} see \\ref{{f}}.\n\n\
             {end}\nEnd.\\end{{document}}\n"
        );
        let md = markdown(&format!("notes{name}"), &tex);
        let line = "Alpha[^1] beta[^2] gamma[^3] see [2](#f).";
        assert!(md.contains(line), "{name}: {md}");
        assert!(md.contains("[^1]: N one."), "{name}: {md}");
        assert!(md.contains("[^3]: N two."), "{name}: {md}");
        assert_eq!(md.matches("N one.").count(), 1, "{name}: {md}");
    }
}

/// A picture in the margin is no note, and neither has it a mark.
#[test]
fn a_picture_in_the_margin_is_no_note() {
    let tex = r"\documentclass{article}\usepackage{tikz}\begin{document}
Text\marginpar{\tikz\draw (0,0) circle (1);} with a note\footnote{Foot.}.
\end{document}
";
    let content = odt_content("marginpicture", tex);
    assert_eq!(odt_notes(&content), [note("footnote", "1", "Foot.")]);
    assert!(content.contains("<draw:image"), "{content}");
}

/// Two chapters with notes, whose footnotes start again in each.
fn chapters(preamble: &str, one: &str) -> String {
    format!(
        "\\documentclass{{book}}\\usepackage{{endnotes}}{preamble}\\begin{{document}}\n\
         \\chapter{{One}}A\\footnote{{Foot one.}} b{one} c\\footnote{{Foot two.}}\n\
         \\chapter{{Two}}D\\footnote{{Foot three.}} e{one}\n\
         f\\footnote{{Foot four.\\label{{f}}}}, see \\ref{{f}}.\n\
         \\chapter{{Three}}G{one}, see \\ref{{f}}.\n\\theendnotes\n\\end{{document}}\n"
    )
}

/// The marks of the notes in the text of a page, and the numbers that
/// start the notes.
fn marks(page: &str) -> (Vec<&str>, Vec<&str>) {
    let after = |start: &str| {
        page.split(start)
            .skip(1)
            .map(|s| {
                let s = &s[s.find('>').expect("the tag's end") + 1..];
                &s[..s.find('<').expect("the link's end")]
            })
            .collect()
    };
    (after(" id=\"fnref"), after("<a class=\"back\""))
}

/// In a document with end notes, the notes of each chapter of an EPUB are
/// numbered from 1, and the references to them follow (TeXCraft #274).
#[test]
fn epub_notes_are_numbered_by_chapter() {
    let page = |files: &std::collections::BTreeMap<String, Vec<u8>>, k: usize| {
        String::from_utf8(files[&format!("EPUB/text-{k:03}.xhtml")].clone()).unwrap()
    };
    let (files, _) = epub("notesbychapter", &chapters("", r"\endnote{End.}"));
    for (k, numbers) in [
        (1, &["1", "2", "3"][..]),
        (2, &["1", "2", "3"]),
        (3, &["1"]),
    ] {
        let page = page(&files, k);
        assert_eq!(marks(&page), (numbers.to_vec(), numbers.to_vec()), "{page}");
    }
    assert!(page(&files, 2).contains("see <a href=\"#f\">3</a>"));
    assert!(page(&files, 3).contains("see <a href=\"text-002.xhtml#f\">3</a>"));

    // Letters stay.
    let letters = r"\renewcommand\thefootnote{\alph{footnote}}";
    let (files, _) = epub("notesletters", &chapters(letters, r"\endnote{End.}"));
    assert_eq!(marks(&page(&files, 1)).0, ["a", "1", "b"]);
    assert_eq!(marks(&page(&files, 2)).0, ["a", "1", "b"]);

    // Without end notes, the numbers are the document's.
    let through = r"\counterwithout{footnote}{chapter}";
    let (files, _) = epub("notesthrough", &chapters(through, ""));
    assert_eq!(marks(&page(&files, 2)).0, ["3", "4"]);
}

/// The same on the pages of a split HTML document; one page has one
/// series.
#[test]
fn html_notes_are_numbered_by_page() {
    let dir = fresh_dir("noteshtml");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), chapters("", r"\endnote{End.}")).unwrap();
    let page = |args: &[&str], name: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_retex"))
            .args(["--force", "--output-format=html"])
            .args(args)
            .arg("a.tex")
            .env("RETEX_CACHE", dir.join("cache"))
            .current_dir(&dir)
            .output()
            .unwrap();
        std::fs::read_to_string(dir.join(name))
            .unwrap_or_else(|_| panic!("no {name}:\n{}", String::from_utf8_lossy(&out.stderr)))
    };
    let whole = page(&[], "a.html");
    assert_eq!(marks(&whole).0, ["1", "2", "3", "4", "5", "6", "7"]);
    let second = page(&["--html-split=chapter"], "a-1.html");
    assert_eq!(marks(&second).0, ["1", "2", "3"], "{second}");
    let _ = std::fs::remove_dir_all(&dir);
}
