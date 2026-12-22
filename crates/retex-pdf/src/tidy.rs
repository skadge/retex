//! Small corrections to what documents write, made outside the
//! compatibility mode: invisible on screen, and what printers' checks
//! (and the PDF standard) expect.
//!
//! - Page boxes (`\pdfvariable pageattr`) inside the MediaBox, and the
//!   TrimBox and ArtBox inside the BleedBox: PDF readers clip them to the
//!   MediaBox anyway (ISO 32000-1, §14.11.2), but a box that sticks out
//!   by a rounding error fails a printer's preflight.
//! - Info entries with an empty text (hyperref's `/Subject ()` and
//!   `/Keywords ()` when none are given) left out: an empty title or
//!   subject says nothing, and has to be repeated as empty in XMP
//!   metadata.

/// The boxes a page attribute text may set, besides the MediaBox.
const BOXES: [&[u8]; 4] = [b"CropBox", b"BleedBox", b"TrimBox", b"ArtBox"];

/// A box of four numbers found in a text: where it is (the bytes of the
/// array) and its numbers, ordered.
struct Found {
    span: (usize, usize),
    rect: [f64; 4],
}

/// Finds `/key [a b c d]` in `attr`.
fn find(attr: &[u8], key: &[u8]) -> Option<Found> {
    let mut pat = b"/".to_vec();
    pat.extend_from_slice(key);
    let at = attr.windows(pat.len()).position(|w| w == pat.as_slice())?;
    let after = at + pat.len();
    // Not a longer name (`/TrimBoxes`).
    if attr
        .get(after)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    {
        return None;
    }
    let mut i = after;
    while attr.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    if attr.get(i) != Some(&b'[') {
        return None;
    }
    let close = i + attr[i..].iter().position(|&c| c == b']')?;
    let text = std::str::from_utf8(&attr[i + 1..close]).ok()?;
    let v: Vec<f64> = text
        .split_ascii_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let [a, b, c, d] = v[..] else { return None };
    Some(Found {
        span: (i, close + 1),
        rect: [a.min(c), b.min(d), a.max(c), b.max(d)],
    })
}

/// A box as written: `[a b c d]`, numbers with at most three decimals.
fn write_box(r: [f64; 4]) -> Vec<u8> {
    let n: Vec<String> = r
        .iter()
        .map(|v| {
            let s = format!("{:.3}", (v * 1000.0).round() / 1000.0);
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s == "-0" {
                "0".to_owned()
            } else {
                s.to_owned()
            }
        })
        .collect();
    format!("[{}]", n.join(" ")).into_bytes()
}

/// Page attributes `attr` with their boxes inside `media` (the
/// MediaBox, in points) and the TrimBox and ArtBox inside the BleedBox.
/// Boxes that are not literal arrays of four numbers are left as they
/// are.
pub fn page_boxes(attr: &[u8], media: [f64; 4]) -> Vec<u8> {
    let inside = |b: [f64; 4], o: [f64; 4]| {
        [
            b[0].max(o[0]),
            b[1].max(o[1]),
            b[2].min(o[2]),
            b[3].min(o[3]),
        ]
    };
    let mut found: Vec<(usize, Found)> = BOXES
        .iter()
        .enumerate()
        .filter_map(|(i, k)| Some((i, find(attr, k)?)))
        .collect();
    if found.is_empty() {
        return attr.to_vec();
    }
    let mut rects: [Option<[f64; 4]>; 4] = [None; 4];
    for (i, f) in &found {
        rects[*i] = Some(inside(f.rect, media));
    }
    // The bleed contains what is trimmed and the art.
    if let Some(mut b) = rects[1] {
        for r in [rects[2], rects[3]].into_iter().flatten() {
            b = [
                b[0].min(r[0]),
                b[1].min(r[1]),
                b[2].max(r[2]),
                b[3].max(r[3]),
            ];
        }
        rects[1] = Some(b);
    }
    // Written back from the last span to the first.
    found.sort_by_key(|(_, f)| std::cmp::Reverse(f.span.0));
    let mut out = attr.to_vec();
    for (i, f) in found {
        let Some(r) = rects[i] else { continue };
        if r.iter().zip(f.rect).all(|(a, b)| (a - b).abs() < 1e-9) {
            continue;
        }
        out.splice(f.span.0..f.span.1, write_box(r));
    }
    out
}

/// Empty texts, as written: plain, in hexadecimal, a byte order mark
/// alone.
const EMPTY: [&[u8]; 6] = [
    b"()",
    b"<>",
    b"<FEFF>",
    b"<feff>",
    b"(\\376\\377)",
    b"(\xfe\xff)",
];

/// Info entries `extra` (serialized `/Key value` pairs) without those
/// whose value is an empty text: `()`, `<>`, or a byte order mark
/// alone.
pub fn info_entries(extra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(extra.len());
    let mut i = 0;
    while i < extra.len() {
        if extra[i] != b'/' {
            out.push(extra[i]);
            i += 1;
            continue;
        }
        // A key, then white space, then maybe an empty text.
        let mut j = i + 1;
        while j < extra.len() && !extra[j].is_ascii_whitespace() && !b"/([<".contains(&extra[j]) {
            j += 1;
        }
        let mut k = j;
        while k < extra.len() && extra[k].is_ascii_whitespace() {
            k += 1;
        }
        let empty = EMPTY.iter().find(|e| extra[k..].starts_with(e));
        match empty {
            Some(e) => {
                // The entry goes, with the space before it.
                while out.last().is_some_and(u8::is_ascii_whitespace) {
                    out.pop();
                }
                i = k + e.len();
            }
            None => {
                out.extend_from_slice(&extra[i..j]);
                i = j;
            }
        }
    }
    // What was separated by the entries taken out stays separated.
    out
}

/// Whether `text` is the producer LaTeX's PDF management writes for the
/// engine: `\c_sys_engine_exec_str`, a hyphen and
/// `\c_sys_engine_version_str` (`luahbtex-1.24.0`).
fn is_engine_producer(text: &[u8]) -> bool {
    [&b"luahbtex-"[..], b"luatex-", b"pdftex-"]
        .iter()
        .find_map(|e| text.strip_prefix(*e))
        .is_some_and(|v| {
            v.split(|&c| c == b'.')
                .all(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
        })
}

/// `data` with `producer` for the text between `open` and `close`, if
/// that text is LaTeX's name for the engine; other texts stay.
fn replace_engine_producer(data: &[u8], open: &[u8], close: &[u8], producer: &str) -> Vec<u8> {
    let find = |b: &[u8], p: &[u8]| b.windows(p.len()).position(|w| w == p);
    let mut out = Vec::with_capacity(data.len());
    let mut rest = data;
    while let Some(i) = find(rest, open) {
        let (head, tail) = rest.split_at(i + open.len());
        out.extend_from_slice(head);
        rest = tail;
        if let Some(n) = find(rest, close)
            && is_engine_producer(&rest[..n])
        {
            out.extend_from_slice(producer.as_bytes());
            rest = &rest[n..];
        }
    }
    out.extend_from_slice(rest);
    out
}

/// Info entries `extra` with `producer` in place of the one that LaTeX
/// gives with `\DocumentMetadata`, which names the engine. A producer
/// the author gives stays.
pub fn info_producer(extra: &[u8], producer: &str) -> Vec<u8> {
    let out = replace_engine_producer(extra, b"/Producer (", b")", producer);
    replace_engine_producer(&out, b"/Producer(", b")", producer)
}

/// The same in an XMP packet, whose producer is that of the Info
/// dictionary.
pub fn xmp_producer(packet: &[u8], producer: &str) -> Vec<u8> {
    replace_engine_producer(packet, b"<pdf:Producer>", b"</pdf:Producer>", producer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producer_of_the_pdf_management() {
        assert_eq!(
            info_producer(
                b"/Title (a) /Producer (luahbtex-1.24.0) /Creator (LaTeX)",
                "retex-9"
            ),
            b"/Title (a) /Producer (retex-9) /Creator (LaTeX)".to_vec()
        );
        assert_eq!(
            info_producer(b"/Producer(pdftex-1.40.29)", "retex-9"),
            b"/Producer(retex-9)".to_vec()
        );
        assert_eq!(
            xmp_producer(
                b"<a/><pdf:Producer>luahbtex-1.22.0</pdf:Producer>\n<b/>",
                "retex-9"
            ),
            b"<a/><pdf:Producer>retex-9</pdf:Producer>\n<b/>".to_vec()
        );
        // The author's, and texts that only look like it.
        for p in [
            "Me",
            "luahbtex-",
            "luahbtex-1.24.0 and me",
            "luahbtex-NN.NN.NN",
        ] {
            let info = format!("/Producer ({p})").into_bytes();
            assert_eq!(info_producer(&info, "retex-9"), info);
        }
    }

    #[test]
    fn boxes_inside_the_paper_and_trim_inside_bleed() {
        let media = [0.0, 0.0, 436.535, 314.646];
        assert_eq!(
            page_boxes(
                b" /TrimBox [8.504 8.504 428.03 306.14] /BleedBox [0 0 436.54 314.65]",
                media
            ),
            b" /TrimBox [8.504 8.504 428.03 306.14] /BleedBox [0 0 436.535 314.646]".to_vec()
        );
        assert_eq!(
            page_boxes(
                b" /TrimBox [-10 -10 500 400] /BleedBox [20 20 300 200]",
                media
            ),
            b" /TrimBox [0 0 436.535 314.646] /BleedBox [0 0 436.535 314.646]".to_vec()
        );
        // Nothing to do, nothing changed; other entries are kept.
        let a = b" /Rotate 90 /TrimBox [10 10 20 20] /Group 3 0 R";
        assert_eq!(page_boxes(a, media), a.to_vec());
    }

    #[test]
    fn empty_info_texts_left_out() {
        assert_eq!(
            info_entries(b"/Author (A. Writer) /Title () /Subject <FEFF> /Keywords ()"),
            b"/Author (A. Writer)".to_vec()
        );
        assert_eq!(info_entries(b"/Title (X)"), b"/Title (X)".to_vec());
    }
}
