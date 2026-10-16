//! Times hyphenation with Knuth's US English patterns.
//!
//! ```text
//! cargo run --release -p retex-hyph --example bench -- $(kpsewhich hyphen.tex)
//! ```

use std::time::Instant;

use retex_hyph::files::extract_tex_hyphenation;
use retex_hyph::{Language, LanguageView};

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: bench HYPHEN.TEX");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(&path).expect("reading the pattern file");
    let t0 = Instant::now();
    let tex = extract_tex_hyphenation(&text);
    let mut lang = Language::new();
    for p in &tex.patterns {
        lang.add_patterns(p);
    }
    for e in &tex.exceptions {
        lang.add_exceptions(e).expect("valid exceptions");
    }
    let bytes = lang.to_bytes();
    println!(
        "loaded {} patterns, {} exceptions in {:?}; serialized: {} bytes",
        lang.pattern_count(),
        lang.exception_count(),
        t0.elapsed(),
        bytes.len()
    );

    let words: Vec<Vec<u32>> = include_str!("../tests/data/words-en.txt")
        .lines()
        .map(|w| w.chars().map(|c| c as u32).collect())
        .collect();
    let t0 = Instant::now();
    let view = LanguageView::new(&bytes).expect("valid bytes");
    println!("view from bytes: {:?}", t0.elapsed());

    bench("Language", &words, |w, out| {
        lang.hyphenate_into(w, 2, 3, out);
    });
    bench("LanguageView", &words, |w, out| {
        view.hyphenate_into(w, 2, 3, out);
    });
    let mut bare = lang.clone();
    bare.clear_exceptions();
    bench("Language without exceptions", &words, |w, out| {
        bare.hyphenate_into(w, 2, 3, out);
    });
    let mut tiny = Language::new();
    tiny.add_patterns("1q");
    bench("Language with one pattern (overhead)", &words, |w, out| {
        tiny.hyphenate_into(w, 2, 3, out);
    });
}

fn bench(name: &str, words: &[Vec<u32>], mut f: impl FnMut(&[u32], &mut Vec<usize>)) {
    let mut out = Vec::with_capacity(32);
    let rounds = 2000;
    let mut total = 0usize;
    let t0 = Instant::now();
    for _ in 0..rounds {
        for w in words {
            out.clear();
            f(w, &mut out);
            total += out.len();
        }
    }
    let dt = t0.elapsed();
    let n = rounds * words.len();
    println!(
        "{name}: {:.1} ns/word over {n} words (avg {:.1} letters, {total} breaks)",
        dt.as_nanos() as f64 / n as f64,
        words.iter().map(Vec::len).sum::<usize>() as f64 / words.len() as f64,
    );
}
