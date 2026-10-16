//! Dumps the structure of a bare CFF font (for example a `FontFile3`
//! stream extracted from a PDF).
//!
//! Usage: `cargo run -p retex-font --example cffdump -- FILE.cff`

use retex_font::cff::{Cff, Dict, op};

fn show_dict(cff: &Cff, label: &str, d: &Dict) {
    println!("{label}:");
    for (o, v) in &d.entries {
        let name = if *o >= 0x0C00 {
            format!("12 {}", o & 0xFF)
        } else {
            o.to_string()
        };
        let sid_ops = [
            op::VERSION,
            op::NOTICE,
            op::FULL_NAME,
            op::FAMILY_NAME,
            op::WEIGHT,
            op::COPYRIGHT,
            op::FONT_NAME,
        ];
        let extra = if sid_ops.contains(o) || *o == op::ROS {
            v.first()
                .and_then(|s| cff.string(s.as_i32() as u16))
                .map(|s| format!(" ({s:?})"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        println!("  {name}: {:?}{extra}", v);
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: cffdump FILE.cff");
    let mut data = std::fs::read(&path).expect("read");
    if data.starts_with(b"OTTO") || data.starts_with(b"ttcf") {
        let dir = retex_font::sfnt::TableDirectory::parse(&data, 0).expect("sfnt");
        let t = dir
            .table(&data, retex_font::Tag::new("CFF "))
            .expect("CFF")
            .expect("CFF table");
        data = t.to_vec();
    }
    let cff = Cff::parse(&data).expect("parse");
    println!(
        "name {:?} glyphs {} cid {}",
        cff.name,
        cff.num_glyphs(),
        cff.is_cid
    );
    println!("header {:02x?}", &data[..4]);
    show_dict(&cff, "top", &cff.top);
    println!("strings {}", cff.strings.len());
    for i in 0..cff.strings.len() {
        println!(
            "  {} {:?}",
            391 + i,
            String::from_utf8_lossy(cff.strings.get(&cff.data, i).unwrap_or(&[]))
        );
    }
    println!("gsubrs {}", cff.global_subrs.len());
    println!("charset {:?}", &cff.charset[..cff.charset.len().min(64)]);
    println!(
        "fdselect {:?}",
        &cff.fd_select[..cff.fd_select.len().min(64)]
    );
    for (i, (d, p)) in cff.fd_array.iter().enumerate() {
        show_dict(&cff, &format!("fd {i}"), d);
        show_dict(&cff, &format!("fd {i} private"), &p.dict);
        println!("  local subrs {}", p.subrs.len());
    }
    if !cff.is_cid {
        show_dict(&cff, "private", &cff.private.dict);
        println!("  local subrs {}", cff.private.subrs.len());
    }
    for g in 0..cff.num_glyphs() as u16 {
        let cs = cff.charstring(g).unwrap_or(&[]);
        let b = cff.bboxes(g);
        println!("cs {g} len {} bbox {:?}", cs.len(), b.map(|b| b.control));
    }
    // Layout of the file: offsets of the main structures.
    for (o, v) in &cff.top.entries {
        if [
            op::CHARSET,
            op::CHAR_STRINGS,
            op::FD_ARRAY,
            op::FD_SELECT,
            op::PRIVATE,
        ]
        .contains(o)
        {
            println!("offset op {o:#x} {:?}", v);
        }
    }
    println!("total {}", data.len());
}
