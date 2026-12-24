//! Malformed fonts produce errors, never panics: truncations and random
//! byte corruptions of a real font are pushed through parsing, TeX font
//! building, shaping and subsetting.

mod common;

use retex_font::cff::subset::subset_cid;
use retex_font::{FontRequest, OpenTypeFont, Shaper, TexFont};

/// Exercises everything the crate does with a font file.
fn exercise(data: &[u8]) {
    let Ok(font) = OpenTypeFont::parse(data, 0) else {
        return;
    };
    let req = FontRequest::parse("[x]:+tlig;+onum;+dlig").expect("request");
    let Ok(tex) = TexFont::new(&font, &req, "x".into(), 655360) else {
        return;
    };
    for (_, m) in tex.chars() {
        std::hint::black_box(m);
    }
    let shaper = Shaper::new(&font, &req);
    let text: Vec<u32> = "office ``AV'' -- Wo fi 1/2 Ünï"
        .chars()
        .map(u32::from)
        .collect();
    std::hint::black_box(shaper.shape(&font, &tex, &text));
    if let Some(cff) = &font.cff {
        let glyphs: Vec<u16> = (0..font.num_glyphs.min(64)).collect();
        let _ = subset_cid(cff, "X", &glyphs);
    }
    for g in 0..font.num_glyphs {
        std::hint::black_box(tex.glyph_metrics(g));
    }
}

/// A small deterministic generator (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn corrupted_fonts_do_not_panic() {
    let Some(mut k) = common::kpse() else { return };
    let Some(path) = common::find_font(&mut k, "lmroman10-regular") else {
        return;
    };
    let data = std::fs::read(path).expect("read");
    exercise(&data);
    // Truncations.
    for n in (0..data.len()).step_by(data.len() / 97 + 1) {
        exercise(&data[..n]);
    }
    // Random corruption, concentrated on the table directory and the
    // start of tables where structure lives.
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let iterations = std::env::var("RETEX_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 150 } else { 1000 });
    for _ in 0..iterations {
        let mut d = data.clone();
        for _ in 0..1 + rng.next() % 8 {
            let pos = if rng.next().is_multiple_of(2) {
                (rng.next() % 512) as usize
            } else {
                (rng.next() % d.len() as u64) as usize
            };
            d[pos] = rng.next() as u8;
        }
        exercise(&d);
    }
}

#[test]
fn garbage_does_not_panic() {
    let mut rng = Rng(42);
    for len in [0usize, 1, 4, 12, 64, 1000] {
        for _ in 0..50 {
            let mut d: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            if d.len() >= 4 {
                d[..4].copy_from_slice(b"OTTO");
            }
            exercise(&d);
        }
    }
}
