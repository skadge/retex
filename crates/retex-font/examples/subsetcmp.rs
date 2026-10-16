//! Compares the CFF subsets embedded in a PDF (e.g. written by LuaTeX)
//! with the subsets this crate produces for the same glyphs.
//!
//! Usage: `subsetcmp FILE.pdf FONT.otf...` — each font file is matched to
//! an embedded subset by PostScript name.

use std::io::Read;

use retex_font::OpenTypeFont;
use retex_font::cff::Cff;
use retex_font::cff::subset::subset_cid_with_tag;

fn streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    let key = b"/Subtype /CIDFontType0C";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(p) = pdf[at..].windows(key.len()).position(|w| w == key) {
        let p = at + p;
        let Some(s) = pdf[p..].windows(6).position(|w| w == b"stream") else {
            break;
        };
        let mut s = p + s + 6;
        while pdf.get(s).is_some_and(|b| *b == b'\r' || *b == b'\n') {
            s += 1;
        }
        let mut data = Vec::new();
        let _ = flate2::read::ZlibDecoder::new(&pdf[s..]).read_to_end(&mut data);
        out.push(data);
        at = s;
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pdf = std::fs::read(&args[0]).expect("read pdf");
    let mut fonts = Vec::new();
    for f in &args[1..] {
        let data = std::fs::read(f).expect("read font");
        let index = 0;
        let font = OpenTypeFont::parse(&data, index).expect("parse font");
        fonts.push(font);
    }
    for theirs_bytes in streams(&pdf) {
        let theirs = Cff::parse(&theirs_bytes).expect("parse embedded");
        let (tag, base) = theirs.name.split_once('+').expect("subset name");
        let Some(font) = fonts.iter().find(|f| {
            f.postscript_name() == base || f.cff.as_ref().is_some_and(|c| c.name == base)
        }) else {
            println!("{}: no font file given", theirs.name);
            continue;
        };
        let cff = font.cff.as_ref().expect("cff");
        let ours = subset_cid_with_tag(cff, base, &theirs.charset, Some(tag)).expect("subset");
        if ours.data == theirs_bytes {
            println!("{}: identical ({} bytes)", theirs.name, ours.data.len());
            continue;
        }
        let first = ours
            .data
            .iter()
            .zip(&theirs_bytes)
            .position(|(a, b)| a != b)
            .unwrap_or(ours.data.len().min(theirs_bytes.len()));
        println!(
            "{}: DIFFER at byte {first} (ours {} bytes, theirs {})",
            theirs.name,
            ours.data.len(),
            theirs_bytes.len()
        );
        let o = Cff::parse(&ours.data).expect("ours parses");
        if o.top != theirs.top {
            println!(
                "  top ours   {:?}\n  top theirs {:?}",
                o.top.entries, theirs.top.entries
            );
        }
        for (i, ((d1, p1), (d2, p2))) in o.fd_array.iter().zip(&theirs.fd_array).enumerate() {
            if d1 != d2 {
                println!(
                    "  fd{i} ours   {:?}\n  fd{i} theirs {:?}",
                    d1.entries, d2.entries
                );
            }
            if p1.dict != p2.dict {
                println!(
                    "  priv{i} ours   {:?}\n  priv{i} theirs {:?}",
                    p1.dict.entries, p2.dict.entries
                );
            }
        }
        if o.fd_array.len() != theirs.fd_array.len() {
            println!(
                "  fd count {} vs {}",
                o.fd_array.len(),
                theirs.fd_array.len()
            );
        }
        if o.fd_select != theirs.fd_select {
            println!("  fdselect differs");
        }
        let mut ncs = 0;
        for g in 0..o.num_glyphs().min(theirs.num_glyphs()) as u16 {
            if o.charstring(g) != theirs.charstring(g) {
                ncs += 1;
                if ncs <= 2 {
                    println!(
                        "  cs {g} ours   {:?}\n  cs {g} theirs {:?}",
                        o.charstring(g),
                        theirs.charstring(g)
                    );
                }
            }
        }
        println!(
            "  {ncs} charstrings differ; gsubrs {} vs {}",
            o.global_subrs.len(),
            theirs.global_subrs.len()
        );
        let s = |c: &Cff| {
            (0..c.strings.len())
                .map(|i| {
                    String::from_utf8_lossy(c.strings.get(&c.data, i).unwrap_or(&[])).into_owned()
                })
                .collect::<Vec<_>>()
        };
        if s(&o) != s(&theirs) {
            println!(
                "  strings ours   {:?}\n  strings theirs {:?}",
                s(&o),
                s(&theirs)
            );
        }
    }
}
