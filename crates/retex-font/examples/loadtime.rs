//! Measures the time to parse a font and build its TeX font.
//!
//! Usage: `cargo run --release -p retex-font --example loadtime -- FILE.otf`

use std::time::Instant;

use retex_font::layout::{parse_gpos, parse_gsub};
use retex_font::sfnt::TableDirectory;
use retex_font::{FontRequest, OpenTypeFont, Shaper, Tag, TexFont};

fn time<T>(label: &str, runs: u32, mut f: impl FnMut() -> T) -> T {
    let mut out = f();
    let start = Instant::now();
    for _ in 0..runs {
        out = std::hint::black_box(f());
    }
    println!("{label:>12}: {:?}", start.elapsed() / runs);
    out
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: loadtime FILE.otf");
    let data = std::fs::read(&path).expect("read");
    let runs = 200;
    let dir = TableDirectory::parse(&data, 0).expect("dir");
    let table = |t: &str| dir.table(&data, Tag::new(t)).ok().flatten().unwrap_or(&[]);
    time("CFF", runs, || {
        retex_font::cff::Cff::parse(table("CFF ")).ok()
    });
    time("GSUB", runs, || parse_gsub(table("GSUB")).ok());
    time("GPOS", runs, || parse_gpos(table("GPOS")).ok());
    time("cmap", runs, || {
        retex_font::cmap::Cmap::parse(table("cmap")).ok()
    });
    let font = time("parse", runs, || {
        OpenTypeFont::parse(&data, 0).expect("parse")
    });
    let req = FontRequest::parse("[x]:+tlig;").expect("request");
    time("TexFont", runs, || {
        TexFont::new(&font, &req, path.clone().into(), 655360).expect("tex")
    });
    time("Shaper", runs, || Shaper::new(&font, &req));
    time("all glyph boxes", runs, || font.glyph_bboxes());
    time("total", runs, || {
        let font = OpenTypeFont::parse(&data, 0).expect("parse");
        let tex = TexFont::new(&font, &req, path.clone().into(), 655360).expect("tex");
        (Shaper::new(&font, &req), tex)
    });
}
