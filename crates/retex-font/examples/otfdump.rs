//! Dumps the glyphs of an OpenType font: one line per glyph with its id,
//! name, advance, control box and exact box, then the layout features.
//!
//! Usage: `cargo run -p retex-font --example otfdump -- FILE.otf`

use retex_font::OpenTypeFont;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: otfdump FILE.otf");
        std::process::exit(2);
    };
    let data = std::fs::read(&path).expect("read font");
    let f = OpenTypeFont::parse(&data, 0).expect("parse font");
    println!(
        "upem {} glyphs {} italic {:?} xheight {:?}",
        f.units_per_em(),
        f.num_glyphs,
        f.post.as_ref().map(|p| p.italic_angle),
        f.os2.map(|o| o.x_height)
    );
    for n in &f.names {
        println!(
            "NAME {} {} {} {} {:?}",
            n.platform_id, n.encoding_id, n.language_id, n.name_id, n.value
        );
    }
    let mut rev = std::collections::HashMap::new();
    for &(c, g) in &f.cmap.mappings {
        rev.entry(g).or_insert_with(Vec::new).push(c);
    }
    for g in 0..f.num_glyphs {
        let b = f.cff.as_ref().map(|c| c.bboxes(g));
        let (cb, eb) = match b {
            Some(Ok(b)) => (b.control, b.exact),
            _ => (f.glyph_bbox(g).ok().flatten(), None),
        };
        println!(
            "G {g} {} {} {:?} {:?} {:?}",
            f.glyph_name(g).unwrap_or("?"),
            f.advance(g),
            cb,
            eb,
            rev.get(&g)
        );
    }
    for (name, t) in [
        (
            "GSUB",
            f.gsub.as_ref().map(|t| {
                (
                    &t.scripts,
                    &t.features,
                    t.lookups
                        .iter()
                        .map(|l| (l.kind, l.flag, l.subtables.len()))
                        .collect::<Vec<_>>(),
                )
            }),
        ),
        (
            "GPOS",
            f.gpos.as_ref().map(|t| {
                (
                    &t.scripts,
                    &t.features,
                    t.lookups
                        .iter()
                        .map(|l| (l.kind, l.flag, l.subtables.len()))
                        .collect::<Vec<_>>(),
                )
            }),
        ),
    ] {
        if let Some((s, fe, l)) = t {
            println!("{name} scripts:");
            for s in s {
                println!(
                    "  {} default {:?} langs {:?}",
                    s.tag,
                    s.default,
                    s.langs
                        .iter()
                        .map(|l| (l.0, &l.1.features))
                        .collect::<Vec<_>>()
                );
            }
            for (i, f) in fe.iter().enumerate() {
                println!("  feature {i} {} {:?}", f.tag, f.lookups);
            }
            for (i, l) in l.iter().enumerate() {
                println!("  lookup {i} {:?}", l);
            }
        }
    }
}
