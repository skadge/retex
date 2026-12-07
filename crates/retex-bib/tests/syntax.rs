//! The lossless reader on the `.bib` files of retex's tests and fixtures:
//! the items cover the text, and the values read are biber's.

use std::path::{Path, PathBuf};

use retex_bib::syntax::{self, Item};

fn bib_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        if name == "target" || name == ".git" || name == "node_modules" {
            continue;
        }
        if p.is_dir() {
            bib_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "bib") {
            out.push(p);
        }
    }
}

#[test]
fn bib_files_round_trip() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for sub in ["crates", "samples", "docs", "tests"] {
        bib_files(&root.join(sub), &mut files);
    }
    assert!(files.len() >= 20, "{files:?}");
    for path in files {
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        let file = syntax::parse(&text);
        let mut at = 0;
        for item in &file.items {
            let s = item.span();
            assert_eq!(s.start, at, "{}: gap or overlap", path.display());
            assert!(s.end > s.start, "{}", path.display());
            assert!(text.is_char_boundary(s.end), "{}", path.display());
            at = s.end;
        }
        assert_eq!(at, text.len(), "{}", path.display());
        let concatenated: String = file.items.iter().map(|i| i.span().text(&text)).collect();
        assert_eq!(concatenated, text);

        // What editors list is what biber reads, for the entries before
        // the first error (biber stops reading there).
        let read: Vec<_> = file
            .items
            .iter()
            .take_while(|i| i.error().is_none())
            .filter_map(|i| match i {
                Item::Entry(e) => Some((e.key.clone().unwrap().text, e.ty_lower.clone())),
                _ => None,
            })
            .collect();
        let listed: Vec<_> = retex_bib::entries(&text)
            .into_iter()
            .map(|e| (e.key, e.kind))
            .take(read.len())
            .collect();
        assert_eq!(read, listed, "{}", path.display());
    }
}
