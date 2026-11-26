//! The TeX Live of the library's builds: chosen by the first build of the
//! process (`Retex::texlive`, `Retex::downloads`, `Retex::bundle`), and a
//! later build with other options refused. A file of its own, since the
//! choice is the process's.

use retex::{Downloads, Error, Retex};

#[test]
fn the_first_build_chooses_the_texlive() {
    let tex = Retex::new().downloads(Downloads::Never);
    let doc = tex
        .compile("\\documentclass{article}\\begin{document}One.\\end{document}")
        .expect("build");
    assert!(doc.pdf().starts_with(b"%PDF-"));
    // The same options: fine.
    tex.compile("\\documentclass{article}\\begin{document}Two.\\end{document}")
        .expect("a second build");
    // Other options: refused, with both named.
    match Retex::new()
        .downloads(Downloads::Never)
        .texlive(1999)
        .compile("x")
    {
        Err(Error::InvalidArgument(m)) => {
            assert!(m.contains("chosen by its first build"), "{m}");
            assert!(m.contains("texlive 1999"), "{m}");
        }
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("a build with another TeX Live year"),
    }
}
