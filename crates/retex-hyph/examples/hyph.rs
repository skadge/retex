//! Hyphenates words with patterns given on the command line.
//!
//! ```text
//! cargo run -p retex-hyph --example hyph -- 'a1b b1c' 'ab1c' -- abc abcd
//! ```
//!
//! Each argument before `--` is one `lang.patterns` call; the arguments
//! after it are words, hyphenated with minima 1 and 1. Letters are used as
//! they are (identity hj codes).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut lang = retex_hyph::Language::new();
    for call in &args[..split] {
        lang.add_patterns(call);
    }
    for word in args.iter().skip(split + 1) {
        let chars: Vec<char> = word.chars().collect();
        let codes: Vec<u32> = chars.iter().map(|&c| c as u32).collect();
        let pos = lang.hyphenate(&codes, 1, 1);
        let mut s = String::new();
        for (i, c) in chars.iter().enumerate() {
            if pos.contains(&i) {
                s.push('-');
            }
            s.push(*c);
        }
        println!("{s}");
    }
}
