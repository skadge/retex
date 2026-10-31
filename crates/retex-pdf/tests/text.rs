//! A two-page LaTeX document with eleven fonts (several families, shapes
//! and optical sizes), kerning, ligatures, stretched and shrunk interword
//! glue, raised and lowered boxes, `\TeX`, footnotes and rules.
//!
//! `tests/data/text.tex` was run through `lualatex` (`SOURCE_DATE_EPOCH=0`,
//! `TZ=UTC`, uncompressed output) with `tests/data/walk.lua`, a
//! `pre_shipout_filter` that records the absolute position of every glyph
//! and rule through LuaTeX's node API (`tests/data/text.pos`). This test
//! replays those positions through the backend and compares the whole file
//! with lualatex's (`tests/data/text-uncompressed.pdf`), ignoring only the
//! font program bytes, xref offsets and `/ID`. Glyph widths, Unicode
//! mappings, descriptors and subset tags are taken from the reference file
//! (they are the font loader's job, not the backend's). Then it compares
//! the 300 dpi rasters of both pages, embedding whole CFF tables.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use retex_pdf::{
    Document, FontDescriptor, FontId, FontKind, FontProgram, FontSpec, GlyphInfo, InfoOptions,
    Options, WriterOptions,
};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// Objects of an uncompressed PDF: number → text (lossy).
fn objects(pdf: &[u8]) -> BTreeMap<u32, String> {
    let s = String::from_utf8_lossy(pdf);
    let mut map = BTreeMap::new();
    let mut rest = &s[..];
    while let Some(i) = rest.find(" 0 obj\n") {
        let num_start = rest[..i].rfind('\n').map_or(0, |p| p + 1);
        let num: u32 = rest[num_start..i].parse().unwrap_or(0);
        let body_start = i + 7;
        let end = rest[body_start..]
            .find("\nendobj")
            .map_or(rest.len(), |e| body_start + e);
        map.insert(num, rest[body_start..end].to_string());
        rest = &rest[end..];
    }
    map
}

fn after<'a>(s: &'a str, key: &str) -> &'a str {
    let i = s.find(key).unwrap_or_else(|| panic!("{key} not in {s}"));
    s[i + key.len()..].trim_start()
}

fn int_after(s: &str, key: &str) -> i32 {
    after(s, key).split(' ').next().unwrap().parse().unwrap()
}

fn ref_after(s: &str, key: &str) -> u32 {
    int_after(s, key) as u32
}

struct RefFont {
    tag: String,
    descriptor: FontDescriptor,
    glyphs: HashMap<u16, GlyphInfo>,
}

/// Reads the fonts of the reference file, by PostScript name.
fn reference_fonts(objs: &BTreeMap<u32, String>) -> HashMap<String, RefFont> {
    let mut fonts = HashMap::new();
    for body in objs.values() {
        if !body.contains("/Subtype /Type0") {
            continue;
        }
        let base = after(body, "/BaseFont /").split(' ').next().unwrap();
        let (tag, ps) = base.split_once('+').unwrap();
        let cidfont = &objs[&ref_after(body, "/DescendantFonts [")];
        let fd = &objs[&ref_after(cidfont, "/FontDescriptor")];
        let w = &objs[&ref_after(cidfont, "/W")];
        let tu = &objs[&ref_after(body, "/ToUnicode")];
        let bbox: Vec<i32> = after(fd, "/FontBBox [")
            .split(' ')
            .take(4)
            .map(|t| t.parse().unwrap())
            .collect();
        let descriptor = FontDescriptor {
            flags: int_after(fd, "/Flags") as u32,
            bbox: [bbox[0], bbox[1], bbox[2], bbox[3]],
            italic_angle: int_after(fd, "/ItalicAngle"),
            ascent: int_after(fd, "/Ascent"),
            descent: int_after(fd, "/Descent"),
            cap_height: int_after(fd, "/CapHeight"),
            x_height: int_after(fd, "/XHeight"),
            stem_v: int_after(fd, "/StemV"),
        };
        let mut glyphs: HashMap<u16, GlyphInfo> = HashMap::new();
        // /W: c [ w1 w2 ... ] runs.
        let toks: Vec<&str> = w.split_whitespace().collect();
        let mut i = 1;
        while i + 1 < toks.len() {
            let mut cid: u16 = toks[i].parse().unwrap();
            i += 2;
            while toks[i] != "]" {
                let g = glyphs.entry(cid).or_default();
                g.advance = toks[i].parse().unwrap();
                g.width10 = g.advance * 10;
                cid += 1;
                i += 1;
            }
            i += 1;
        }
        for line in tu.lines() {
            if let Some((c, u)) = line.strip_prefix('<').and_then(|l| l.split_once("> <")) {
                let cid = u16::from_str_radix(c, 16).unwrap();
                let units: Vec<u16> = (0..u.len() - 1)
                    .step_by(4)
                    .map(|k| u16::from_str_radix(&u[k..k + 4], 16).unwrap())
                    .collect();
                glyphs.entry(cid).or_default().unicode = String::from_utf16(&units).unwrap();
            }
        }
        fonts.insert(
            ps.to_string(),
            RefFont {
                tag: tag.to_string(),
                descriptor,
                glyphs,
            },
        );
    }
    fonts
}

fn build(writer: WriterOptions, with_programs: bool) -> Vec<u8> {
    let reference = std::fs::read(data("text-uncompressed.pdf")).unwrap();
    let refs = reference_fonts(&objects(&reference));
    let pos = std::fs::read_to_string(data("text.pos")).unwrap();

    let info = InfoOptions {
        date: "D:19700101000000Z".into(),
        ..Default::default()
    };
    let mut doc = Document::new(
        Vec::new(),
        Options {
            writer,
            info,
            ..Default::default()
        },
    )
    .unwrap();
    let mut files: HashMap<FontId, String> = HashMap::new();
    let mut tags: HashMap<FontId, String> = HashMap::new();
    let mut open = false;
    for line in pos.lines() {
        let fields: HashMap<&str, &str> = line
            .split(' ')
            .skip(1)
            .filter_map(|f| f.split_once('='))
            .collect();
        let n = |k: &str| fields[k].parse::<i32>().unwrap();
        match line.split(' ').next() {
            Some("page") => {
                if open {
                    doc.end_page().unwrap();
                }
                doc.begin_page(n("w"), n("h")).unwrap();
                open = true;
            }
            Some("font") => {
                let ps = fields["psname"];
                let r = &refs[ps];
                let id = doc.add_font(FontSpec {
                    kind: FontKind::CidCff,
                    ps_name: ps.to_string(),
                    descriptor: r.descriptor,
                    glyphs: r.glyphs.clone(),
                    units_per_em: 1000,
                    position_by_widths: false,
                    vertical: false,
                });
                let file = Path::new(fields["file"])
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                files.insert(id, file);
                tags.insert(id, r.tag.clone());
                doc.define_font(n("id") as u32, id, n("size")).unwrap();
            }
            Some("glyph") => doc
                .glyph(n("font") as u32, n("cid") as u16, n("x"), n("y"))
                .unwrap(),
            Some("rule") => doc.rule(n("x"), n("y"), n("w"), n("h")).unwrap(),
            _ => {}
        }
    }
    doc.end_page().unwrap();
    doc.finish(|id, _, _| {
        let data = if with_programs {
            let path = common::kpsewhich(&files[&id]).ok_or("font not found")?;
            let otf = std::fs::read(path).map_err(|e| e.to_string())?;
            common::sfnt_table(&otf, b"CFF ")
                .ok_or("no CFF table")?
                .to_vec()
        } else {
            Vec::new()
        };
        Ok(FontProgram {
            tag: Some(tags[&id].clone()),
            data,
        })
    })
    .unwrap()
}

#[test]
fn uncompressed_file_matches_lualatex() {
    let ours = build(
        WriterOptions {
            compress_level: 0,
            obj_compress_level: 0,
            ..Default::default()
        },
        false,
    );
    let theirs = std::fs::read(data("text-uncompressed.pdf")).unwrap();
    let (a, b) = (common::normalize(&ours), common::normalize(&theirs));
    for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        assert_eq!(x, y, "line {}", i + 1);
    }
    assert_eq!(a.lines().count(), b.lines().count());
}

#[test]
fn rasters_match_lualatex() {
    if common::kpsewhich("lmroman10-regular.otf").is_none() {
        eprintln!("fonts not found: skipped");
        return;
    }
    let ours = build(WriterOptions::default(), true);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("text");
    std::fs::create_dir_all(&dir).unwrap();
    let ours_pdf = dir.join("ours.pdf");
    std::fs::write(&ours_pdf, ours).unwrap();
    for page in 1..=2 {
        let (Some(a), Some(b)) = (
            common::render_page(&ours_pdf, page, &dir.join(format!("ours-{page}"))),
            common::render_page(
                &data("text-uncompressed.pdf"),
                page,
                &dir.join(format!("ref-{page}")),
            ),
        ) else {
            eprintln!("pdftoppm not available: skipped");
            return;
        };
        let (a, b) = (common::read_png(&a), common::read_png(&b));
        let diff = common::differing_pixels(&a, &b).expect("raster sizes differ");
        eprintln!(
            "text page {page}: {}x{} pixels, {diff} differ",
            a.width, a.height
        );
        assert_eq!(diff, 0, "page {page}: {diff} differing pixels");
    }
}
