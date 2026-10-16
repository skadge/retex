//! Shapes a string with a font request and prints the result and the
//! selected lookups.
//!
//! Usage: `shapedebug FONT-FILE FEATURES TEXT [SIZE-SP]`

use retex_font::{FontRequest, OpenTypeFont, Shaper, TexFont};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&a[0]).expect("read");
    let font = OpenTypeFont::parse(&data, 0).expect("parse");
    let req = FontRequest::parse(&format!("[x]:{}", a[1])).expect("request");
    let size = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(655360);
    let tex = TexFont::new(&font, &req, a[0].clone().into(), size).expect("tex");
    let shaper = Shaper::new(&font, &req);
    println!("gsub lookups {:?}", shaper.gsub_lookups);
    println!("gpos lookups {:?}", shaper.gpos_lookups);
    if let Some(gpos) = &font.gpos {
        for &l in &shaper.gpos_lookups {
            let lk = &gpos.lookups[l as usize];
            println!(
                "  gpos {l}: type {} flag {:#x} subtables {}",
                lk.kind,
                lk.flag,
                lk.subtables.len()
            );
        }
    }
    let text: Vec<u32> = a[2].chars().map(u32::from).collect();
    for it in shaper.shape(&font, &tex, &text) {
        println!("{it:?}");
    }
}
