//! Output compared with LuaTeX 1.22's for the same inputs.

use super::*;
use crate::writer::{Trailer, WriterOptions};

fn file(name: &str) -> PdfFile {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../retex-pdf-reader/tests/data");
    PdfFile::open(&dir.join(name)).unwrap()
}

fn writer(compress: u32, objcompress: u32) -> PdfWriter<Vec<u8>> {
    PdfWriter::new(
        Vec::new(),
        WriterOptions {
            compress_level: compress,
            obj_compress_level: objcompress,
            ..Default::default()
        },
    )
    .unwrap()
}

/// The objects of `out` (from `N 0 obj` to `endobj`), in file order.
fn objects(out: &[u8]) -> Vec<u8> {
    let start = out.iter().position(|&b| b == b'\n').unwrap() + 1;
    let start = start + out[start..].iter().position(|&b| b == b'\n').unwrap() + 1;
    let end = out.windows(6).rposition(|w| w == b"\nxref\n").unwrap();
    out[start..=end].to_vec()
}

/// `copy.pdf`, page 1 with `attr`, then page 2 (sharing a font), written
/// uncompressed: the objects are LuaTeX's (`import/copy-luatex.txt`, its
/// output renumbered from 1). This covers the form layout, the order of
/// copying, number and string formatting, the missing object, page tree
/// objects reached through resources, decoding at compresslevel 0 and the
/// joining of content streams.
#[test]
fn copies_like_luatex() {
    let f = file("copy.pdf");
    let mut w = writer(0, 0);
    let mut imp = PdfImport::new();
    let form = w.alloc();
    let opts = ImportOptions {
        attr: b"/Interpolate true /Group << /S /Transparency >>",
        ..Default::default()
    };
    let warn = imp.write_page(&mut w, &f, 1, &opts, form).unwrap();
    assert_eq!(warn, ["ignoring missing object 99, case 1"]);
    let form2 = w.alloc();
    let warn = imp
        .write_page(&mut w, &f, 2, &ImportOptions::default(), form2)
        .unwrap();
    assert!(warn.is_empty());
    let out = w.finish(&Trailer::default()).unwrap();
    let expected = include_bytes!("copy-luatex.txt");
    let got = objects(&out);
    assert_eq!(
        String::from_utf8_lossy(&got),
        String::from_utf8_lossy(expected)
    );
}

/// With compression on, a single content stream is copied as is,
/// filters included; a stream array is decoded, joined and recompressed.
#[test]
fn compressed_streams_are_copied_raw() {
    let f = file("objstm.pdf");
    let mut w = writer(9, 0);
    let mut imp = PdfImport::new();
    let form = w.alloc();
    imp.write_page(&mut w, &f, 1, &ImportOptions::default(), form)
        .unwrap();
    let out = w.finish(&Trailer::default()).unwrap();
    let p = f.page(1).unwrap();
    let Some(Object::Ref(c, _)) = p.contents() else {
        panic!()
    };
    let Object::Stream(s) = &*f.get(*c).unwrap() else {
        panic!()
    };
    let raw = f.stream_data(s);
    let mut expected = b"1 0 obj\n<< /Type /XObject /Subtype /Form /FormType 1 /PTEX.PageNumber 1 /BBox [ 0 0 120 140 ] /Resources << >> /Length 27 /Filter /FlateDecode >>\nstream\n".to_vec();
    assert_eq!(raw.len(), 27);
    expected.extend_from_slice(raw);
    expected.extend_from_slice(b"\nendstream\nendobj\n");
    assert_eq!(
        String::from_utf8_lossy(&objects(&out)),
        String::from_utf8_lossy(&expected)
    );

    let f = file("copy.pdf");
    let mut w = writer(9, 2);
    let form = w.alloc();
    PdfImport::new()
        .write_page(&mut w, &f, 1, &ImportOptions::default(), form)
        .unwrap();
    let out = w.finish(&Trailer::default()).unwrap();
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("/ProcSet [ /PDF /Text ] >> /Filter /FlateDecode /Length "));
    // The image stream keeps its (absent) filter and is not padded.
    assert!(s.contains("/BitsPerComponent 8 /Length 2 >>\nstream\n\x00\u{FFFD}\nendstream"));
}

/// Joined contents compressed through the cache are the same bytes, and
/// the next run takes them from the cache.
#[test]
fn joined_contents_are_cached() {
    let dir = std::env::temp_dir().join(format!("retex-import-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let f = file("copy.pdf");
    let write = |imp: &mut PdfImport| {
        let mut w = writer(9, 0);
        let form = w.alloc();
        imp.write_page(&mut w, &f, 1, &ImportOptions::default(), form)
            .unwrap();
        w.finish(&Trailer::default()).unwrap()
    };
    let plain = write(&mut PdfImport::new());
    assert_eq!(write(&mut PdfImport::with_cache(dir.clone())), plain);
    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(entries.len(), 1);
    let path = entries[0].path();
    assert!(path.to_string_lossy().ends_with("-9.flate"));
    // A changed cache entry shows that it is read.
    let mut c = std::fs::read(&path).unwrap();
    c.push(b'%');
    std::fs::write(&path, &c).unwrap();
    assert_ne!(write(&mut PdfImport::with_cache(dir.clone())), plain);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn suppressed_ptex_keys() {
    let f = file("copy.pdf");
    let mut w = writer(0, 0);
    let form = w.alloc();
    let opts = ImportOptions {
        page_number: false,
        info_dict: false,
        ..Default::default()
    };
    PdfImport::new()
        .write_page(&mut w, &f, 2, &opts, form)
        .unwrap();
    let out = w.finish(&Trailer::default()).unwrap();
    assert!(
        String::from_utf8_lossy(&out).contains("/FormType 1 /BBox [ 10 10 290 190 ] /Resources")
    );
}

#[test]
fn page_errors() {
    let f = file("copy.pdf");
    let mut w = writer(0, 0);
    let form = w.alloc();
    let e = PdfImport::new()
        .write_page(&mut w, &f, 3, &ImportOptions::default(), form)
        .unwrap_err();
    assert_eq!(e.to_string(), "required page '3' does not exist");
}

#[test]
fn reals() {
    // LuaTeX's output for the inputs on the left.
    for (v, s) in [
        (0.98765432199, "0.987654322"),
        (0.0000000005, "0.000000001"),
        (0.0000000004, "0"),
        (-0.0000000006, "-0.000000001"),
        (99999.9999999999, "100000"),
        (300.123456789, "300.123456789"),
        (3.0, "3"),
        (-0.25, "-0.25"),
        (1234567.1234567, "1234567.1234567"),
    ] {
        let mut out = Vec::new();
        write_real(&mut out, v);
        assert_eq!(String::from_utf8(out).unwrap(), s, "{v}");
    }
}

#[test]
fn placement_matrices() {
    // LuaTeX: `\useimageresource width 100bp height 50bp depth 10bp` of
    // boxes.pdf pages 1, 2, 3 and 7; translations relative to the box's
    // lower-left corner (72, 709.89).
    let close = |a: [f64; 6], b: [f64; 6]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 5e-4);
    let f = file("boxes.pdf");
    for (page, e) in [
        (1, [0.5, 0.0, 0.0, 0.2, 0.0, 0.0]),
        (
            2,
            [
                0.606061,
                0.0,
                0.0,
                0.218182,
                62.909 - 72.0,
                704.435 - 709.89,
            ],
        ),
        (3, [0.0, -0.3, 0.333333, 0.0, 0.0, 769.89 - 709.89]),
        (
            7,
            [
                0.0,
                0.363636,
                -0.363636,
                0.0,
                181.091 - 72.0,
                704.435 - 709.89,
            ],
        ),
    ] {
        let p = f.page(page).unwrap();
        let m = form_matrix(p.bbox(PageBox::Crop), p.rotate, 100.0, 60.0);
        assert!(close(m, e), "page {page}: {m:?}");
    }
    // Page 12: rotated by 180, natural size.
    let p = f.page(12).unwrap();
    let m = form_matrix(p.bbox(PageBox::Crop), 180, 165.0, 275.0);
    assert!(close(m, [-1.0, 0.0, 0.0, -1.0, 180.0, 300.0]), "{m:?}");
}

/// The scale and the offset of a cropped page follow from its corner and
/// size in whole scaled points: the values that LuaTeX 1.22 writes.
#[test]
fn scale_of_a_cropped_page_as_luatex() {
    let bp = |pt: f64| (pt * 65536.0).round() / 65_781.76;
    let of = |bbox| form_matrix(bbox, 0, bp(71.3), bp(33.1));
    let micro = |v: f64| (v * 1e6).round() as i64;
    let m = of([51.0228, 700.4567, 90.1, 712.3]);
    assert_eq!((micro(m[0]), micro(m[3])), (1_817_777, 2_784_389));
    let m = of([10.5, 1999.99, 60.25, 2010.01]);
    assert_eq!((micro(m[0]), micro(m[3])), (1_427_811, 3_291_054));
}
