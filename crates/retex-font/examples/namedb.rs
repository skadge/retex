//! Resolves a font name like a `name:` request would.
//!
//! Usage: `namedb NAME [SIZE-PT]`

use retex_font::Style;
use retex_font::names::NameDatabase;
use retex_kpath::{FileFormat, Kpathsea, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut k = Kpathsea::new(Options::lualatex()).expect("kpathsea");
    let dirs: Vec<std::path::PathBuf> = k
        .search_path(FileFormat::OpenType)
        .iter()
        .map(|e| e.trim_start_matches("!!").trim_end_matches('/').into())
        .collect();
    let db = NameDatabase::scan(&dirs);
    let size = args
        .get(1)
        .and_then(|s| s.parse::<f64>().ok())
        .map(|p| (p * 65536.0) as i32)
        .unwrap_or(655360);
    let n = retex_font::names::normalize(&args[0]);
    for e in &db.entries {
        if e.families.contains(&n) {
            println!("{:?}({}) {:?} {:?}", e.path, e.index, e.style, e.size);
        }
    }
    let found = db.lookup(&args[0], Style::Regular, size);
    println!("=> {:?}", found.map(|e| (&e.path, e.index)));
}
