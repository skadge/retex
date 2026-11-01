//! Prints HarfBuzz's (HarfRust's) shaping of a text, for comparisons with
//! luaotfload's `mode=harf`.
//!
//! Usage: `hbshape FONT-FILE TEXT [ltr|rtl] [SCRIPT]`

use harfrust::{Buffer, Direction, Font, Script, ShapeOptions, ShaperFont, Tag};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[0]).expect("font file");
    let font = Font::new(data, 0).expect("a font");
    let shaper = ShaperFont::new(&font);
    let mut buf = Buffer::new();
    buf.push_str(&args[1]);
    buf.set_direction(match args.get(2).map(String::as_str) {
        Some("rtl") => Direction::RightToLeft,
        _ => Direction::LeftToRight,
    });
    if let Some(s) = args.get(3) {
        let mut t = [b' '; 4];
        for (i, b) in s.bytes().take(4).enumerate() {
            t[i] = b;
        }
        buf.set_script(Script::from_iso15924_tag(Tag::new(&t)));
    } else {
        buf.guess_segment_properties();
    }
    // The clusters retex asks for (see `retex_font::harf`).
    buf.set_cluster_level(harfrust::ClusterLevel::MonotoneCharacters);
    harfrust::shape(&shaper, &mut buf, ShapeOptions::new()).expect("shaping");
    for (i, p) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
        println!(
            "gid={} cluster={} adv={} xoff={} yoff={} hmtx={} unsafe={}",
            i.glyph_id,
            i.cluster,
            p.x_advance,
            p.x_offset,
            p.y_offset,
            shaper.glyph_h_advance(harfrust::GlyphId::new(i.glyph_id)),
            i.unsafe_to_break()
        );
    }
}
