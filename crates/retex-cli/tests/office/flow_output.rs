//! What the formats of flowing text have in common: the document found in
//! the PDF.

use crate::html_output::html_of;
use crate::odt_output::odt_content;

/// A table of contents where the number of columns changes: the section of
/// columns and the index are one in the other (the elements overlapped,
/// and the document could not be opened).
#[test]
fn contents_where_the_columns_change() {
    let entries = "\\tableofcontents\n\\section{One}\nText.\n\\section{Two}\nText.\n";
    for (name, tex) in [
        (
            "tocincolumns",
            format!(
                "\\documentclass[twocolumn]{{article}}\n\\title{{T}}\\author{{A}}\n\
                 \\begin{{document}}\n\\maketitle\n{entries}\\end{{document}}\n"
            ),
        ),
        (
            "tocaftercolumns",
            format!(
                "\\documentclass{{article}}\n\\usepackage{{multicol}}\n\\begin{{document}}\n\
                 \\begin{{multicols}}{{2}}\nSome text in two columns, before the contents. \
                 Some text in two columns, before the contents.\n\\end{{multicols}}\n\
                 {entries}\\end{{document}}\n"
            ),
        ),
    ] {
        let content = odt_content(name, &tex);
        let doc = roxmltree::Document::parse(&content).expect(name);
        let index = doc
            .descendants()
            .find(|n| n.tag_name().name() == "table-of-content")
            .expect(name);
        let in_section = index.ancestors().any(|a| a.tag_name().name() == "section");
        assert_eq!(in_section, name == "tocincolumns", "{content}");
    }
}

/// The bold and italic fonts of a family whose files are not named after
/// their styles (`utmb8a.pfb`) are declared as such: the browser made
/// them from the regular one.
#[test]
fn fonts_are_bold_and_italic_by_their_names() {
    let html = html_of(
        "fontstyles",
        "\\documentclass{article}\n\\usepackage[T1]{fontenc}\n\\usepackage{mathptmx}\n\
         \\begin{document}\nRoman, \\textit{italic}, \\textbf{bold}, \
         \\textbf{\\textit{both}}.\n\\end{document}\n",
    );
    let mut styles: Vec<&str> = html
        .split("@font-face{")
        .skip(1)
        .filter_map(|f| Some(f.split_once("font-weight:")?.1.split_once(";src:")?.0))
        .collect();
    styles.sort_unstable();
    assert_eq!(
        styles,
        [
            "bold;font-style:italic",
            "bold;font-style:normal",
            "normal;font-style:italic",
            "normal;font-style:normal"
        ]
    );
}
