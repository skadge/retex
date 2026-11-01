//! What identifies a PDF/X: the XMP metadata and the Info dictionary
//! (which must agree), `Trapped`, the output intent, the page boxes.

use retex_image::pdf::{Dict, Object};

use crate::table::{Entry, Table, name, set, text};
use crate::{Options, Variant};

/// Gives the file its identification as a `opts.variant`. Returns notes on
/// what was replaced.
pub fn identify(t: &mut Table, opts: &Options) -> Vec<String> {
    let mut notes = Vec::new();
    let info = info(t, opts);
    output_intent(t, opts, &mut notes);
    xmp(t, opts, &info, &mut notes);
    trim_boxes(t);
    notes
}

/// The Info dictionary's texts, as the XMP packet repeats them.
#[derive(Default)]
struct Info {
    title: Option<String>,
    author: Option<String>,
    creator: Option<String>,
    producer: Option<String>,
    created: Option<String>,
    modified: Option<String>,
}

/// Completes the Info dictionary: `Trapped` (False unless it says True),
/// a title, and for PDF/X-1a the version keys.
fn info(t: &mut Table, opts: &Options) -> Info {
    let n = match t.info {
        Some(n) if t.get(n).and_then(Entry::dict).is_some() => n,
        _ => {
            let n = t.add(Entry::Plain(Object::Dict(Dict::default())));
            t.info = Some(n);
            n
        }
    };
    let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) else {
        return Info::default();
    };
    if d.get(b"Trapped").and_then(Object::as_name) != Some(b"True") {
        set(d, b"Trapped", name(b"False"));
    }
    if d.get(b"Title").is_none() {
        set(d, b"Title", text(&opts.title));
    }
    match opts.variant {
        Variant::X1a => {
            set(d, b"GTS_PDFXVersion", text("PDF/X-1:2001"));
            set(d, b"GTS_PDFXConformance", text("PDF/X-1a:2001"));
        }
        Variant::X4 => {
            crate::table::remove(d, b"GTS_PDFXVersion");
            crate::table::remove(d, b"GTS_PDFXConformance");
        }
    }
    let s = |k: &[u8]| match d.get(k) {
        Some(Object::String(s)) => Some(decode_string(s)),
        _ => None,
    };
    Info {
        title: s(b"Title"),
        author: s(b"Author"),
        creator: s(b"Creator"),
        producer: s(b"Producer"),
        created: s(b"CreationDate").and_then(|d| xmp_date(&d)),
        modified: s(b"ModDate").and_then(|d| xmp_date(&d)),
    }
}

/// The catalog's output intent: kept if the document has a PDF/X one
/// (pdfx writes it), added from `opts` otherwise.
fn output_intent(t: &mut Table, opts: &Options, notes: &mut Vec<String>) {
    let has = t
        .get(t.root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"OutputIntents"))
        .and_then(|o| t.resolve(o))
        .is_some_and(|o| match o {
            Object::Array(a) => a.iter().any(|i| {
                t.dict(i)
                    .and_then(|d| d.get(b"S"))
                    .and_then(Object::as_name)
                    == Some(b"GTS_PDFX")
            }),
            _ => false,
        });
    if has {
        return;
    }
    let mut pd = Dict::default();
    set(&mut pd, b"N", Object::Int(4));
    let profile = t.add_stream(pd, &opts.output_profile);
    let mut oi = Dict::default();
    set(&mut oi, b"Type", name(b"OutputIntent"));
    set(&mut oi, b"S", name(b"GTS_PDFX"));
    set(&mut oi, b"OutputCondition", text(&opts.output_condition));
    set(
        &mut oi,
        b"OutputConditionIdentifier",
        text(&opts.output_condition_id),
    );
    set(&mut oi, b"Info", text(&opts.output_condition));
    set(&mut oi, b"RegistryName", text("http://www.color.org"));
    set(&mut oi, b"DestOutputProfile", Object::Ref(profile, 0));
    let root = t.root;
    if let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) {
        if d.get(b"OutputIntents").is_some() {
            notes.push("the document's output intents replaced by a PDF/X one".into());
        }
        set(d, b"OutputIntents", Object::Array(vec![Object::Dict(oi)]));
    }
}

/// The XMP packet: kept if it names the variant already, written anew
/// otherwise (from the Info dictionary, which it must agree with).
fn xmp(t: &mut Table, opts: &Options, info: &Info, notes: &mut Vec<String>) {
    let version = match opts.variant {
        Variant::X1a => "PDF/X-1:2001",
        Variant::X4 => "PDF/X-4",
    };
    let current = t
        .get(t.root)
        .and_then(Entry::dict)
        .and_then(|d| d.get(b"Metadata"))
        .and_then(|m| match m {
            Object::Ref(n, _) => Some(*n),
            _ => None,
        });
    if let Some(n) = current {
        if let Some(x) = xmp_text(t, n) {
            // The document's own packet (pdfx, \DocumentMetadata): kept,
            // with what a PDF/X needs added if it is missing.
            if !x.contains("GTS_PDFXVersion") || has_version(&x, version) {
                let added = missing(&x, opts.variant);
                let x = match x.rfind("</rdf:RDF>") {
                    _ if added.is_empty() => Some(x.clone()),
                    Some(at) => Some(format!("{}{added}{}", &x[..at], &x[at..])),
                    None => None,
                };
                // Stored uncompressed: validators read it as text.
                if let Some(x) = x
                    && let Some(Entry::Stream { dict, data }) = t.get_mut(n)
                {
                    crate::table::remove(dict, b"Filter");
                    crate::table::remove(dict, b"DecodeParms");
                    *data = x.into_bytes();
                    return;
                }
            }
        }
        notes.push("the document's XMP metadata replaced by a PDF/X one".into());
    }
    let id = uuid(t.id.as_ref());
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut x = String::from(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\"\n \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n \
         xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n \
         xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\"\n \
         xmlns:pdfx=\"http://ns.adobe.com/pdfx/1.3/\"\n \
         xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\">\n\
         <dc:format>application/pdf</dc:format>\n",
    );
    if let Some(s) = &info.title {
        x += &format!(
            "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>\n",
            esc(s)
        );
    }
    if let Some(s) = &info.author {
        x += &format!(
            "<dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>\n",
            esc(s)
        );
    }
    if let Some(s) = &info.created {
        x += &format!("<xmp:CreateDate>{s}</xmp:CreateDate>\n");
    }
    if let Some(s) = &info.modified {
        x += &format!("<xmp:ModifyDate>{s}</xmp:ModifyDate>\n");
        x += &format!("<xmp:MetadataDate>{s}</xmp:MetadataDate>\n");
    }
    if let Some(s) = &info.creator {
        x += &format!("<xmp:CreatorTool>{}</xmp:CreatorTool>\n", esc(s));
    }
    if let Some(s) = &info.producer {
        x += &format!("<pdf:Producer>{}</pdf:Producer>\n", esc(s));
    }
    x += "<pdf:Trapped>False</pdf:Trapped>\n";
    x += &format!(
        "<xmpMM:DocumentID>uuid:{id}</xmpMM:DocumentID>\n\
         <xmpMM:InstanceID>uuid:{id}</xmpMM:InstanceID>\n\
         <xmpMM:VersionID>1</xmpMM:VersionID>\n\
         <xmpMM:RenditionClass>default</xmpMM:RenditionClass>\n"
    );
    match opts.variant {
        Variant::X1a => {
            x += "<pdfx:GTS_PDFXVersion>PDF/X-1:2001</pdfx:GTS_PDFXVersion>\n\
                  <pdfx:GTS_PDFXConformance>PDF/X-1a:2001</pdfx:GTS_PDFXConformance>\n";
        }
        Variant::X4 => x += "<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>\n",
    }
    x += "</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n";
    // Room for editors to change it in place, as is customary.
    for _ in 0..20 {
        x += &" ".repeat(99);
        x.push('\n');
    }
    x += "<?xpacket end=\"w\"?>";
    let mut d = Dict::default();
    set(&mut d, b"Type", name(b"Metadata"));
    set(&mut d, b"Subtype", name(b"XML"));
    // Uncompressed: validators and editors read it as text.
    let n = t.add(Entry::Stream {
        dict: d,
        data: x.into_bytes(),
    });
    let root = t.root;
    if let Some(d) = t.get_mut(root).and_then(Entry::dict_mut) {
        set(d, b"Metadata", Object::Ref(n, 0));
    }
}

/// The text of XMP stream `n` (decompressed).
fn xmp_text(t: &Table, n: u32) -> Option<String> {
    let Some(Entry::Stream { dict, data }) = t.get(n) else {
        return None;
    };
    let data = match dict.get(b"Filter").and_then(Object::as_name) {
        None => data.clone(),
        Some(b"FlateDecode") => {
            use std::io::Read as _;
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&data[..])
                .read_to_end(&mut out)
                .ok()?;
            out
        }
        Some(_) => return None,
    };
    String::from_utf8(data).ok()
}

/// Whether XMP text `x` names PDF/X version `v`.
fn has_version(x: &str, v: &str) -> bool {
    x.contains(&format!("GTS_PDFXVersion>{v}<")) || x.contains(&format!("GTS_PDFXVersion=\"{v}\""))
}

/// An `rdf:Description` with the properties a PDF/X needs that XMP text
/// `x` lacks (empty if it lacks none).
fn missing(x: &str, variant: Variant) -> String {
    let mut props = Vec::new();
    if !x.contains("Trapped") {
        props.push("<pdf:Trapped>False</pdf:Trapped>");
    }
    if !x.contains("VersionID") {
        props.push("<xmpMM:VersionID>1</xmpMM:VersionID>");
    }
    if !x.contains("RenditionClass") {
        props.push("<xmpMM:RenditionClass>default</xmpMM:RenditionClass>");
    }
    match variant {
        Variant::X1a => {
            if !x.contains("GTS_PDFXVersion") {
                props.push("<pdfx:GTS_PDFXVersion>PDF/X-1:2001</pdfx:GTS_PDFXVersion>");
            }
            if !x.contains("GTS_PDFXConformance") {
                props.push("<pdfx:GTS_PDFXConformance>PDF/X-1a:2001</pdfx:GTS_PDFXConformance>");
            }
        }
        Variant::X4 => {
            if !x.contains("GTS_PDFXVersion") {
                props.push("<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>");
            }
        }
    }
    if props.is_empty() {
        return String::new();
    }
    format!(
        "<rdf:Description rdf:about=\"\"\n \
         xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n \
         xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\"\n \
         xmlns:pdfx=\"http://ns.adobe.com/pdfx/1.3/\"\n \
         xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\">\n{}\n</rdf:Description>\n",
        props.join("\n")
    )
}

/// A TrimBox for each page that has neither a TrimBox nor an ArtBox: the
/// CropBox, or the MediaBox.
fn trim_boxes(t: &mut Table) {
    for (n, page) in t.pages() {
        if page.get(b"TrimBox").is_some() || page.get(b"ArtBox").is_some() {
            continue;
        }
        let Some(b) = page.get(b"CropBox").or_else(|| page.get(b"MediaBox")) else {
            continue;
        };
        let b = t.resolve(b).cloned().unwrap_or(Object::Null);
        if let Some(d) = t.get_mut(n).and_then(Entry::dict_mut) {
            set(d, b"TrimBox", b);
        }
    }
}

/// The text of a PDF string as written: `(…)` with its escapes, or
/// `<…>`; UTF-16BE with a byte order mark, PDFDocEncoding (taken as
/// Latin-1) otherwise.
pub fn decode_string(s: &[u8]) -> String {
    let bytes: Vec<u8> = if s.first() == Some(&b'<') {
        let hex: Vec<u8> = s.iter().copied().filter(u8::is_ascii_hexdigit).collect();
        hex.chunks(2)
            .map(|c| {
                let v = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                v(c[0]) << 4 | c.get(1).map_or(0, |&b| v(b))
            })
            .collect()
    } else {
        let inner = s.get(1..s.len().saturating_sub(1)).unwrap_or(&[]);
        let mut out = Vec::new();
        let mut i = 0;
        while i < inner.len() {
            let c = inner[i];
            i += 1;
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let Some(&e) = inner.get(i) else { break };
            i += 1;
            match e {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'0'..=b'7' => {
                    let mut v = u32::from(e - b'0');
                    for _ in 0..2 {
                        match inner.get(i) {
                            Some(&d @ b'0'..=b'7') => {
                                v = v * 8 + u32::from(d - b'0');
                                i += 1;
                            }
                            _ => break,
                        }
                    }
                    out.push(v as u8);
                }
                b'\r' | b'\n' => {
                    if e == b'\r' && inner.get(i) == Some(&b'\n') {
                        i += 1;
                    }
                }
                e => out.push(e),
            }
        }
        out
    };
    if bytes.starts_with(&[0xfe, 0xff]) {
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|c| u16::from(c[0]) << 8 | u16::from(*c.get(1).unwrap_or(&0)))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        bytes.iter().map(|&b| b as char).collect()
    }
}

/// A PDF date (`D:20261101194812+01'00'`) in XMP's form
/// (`2026-11-01T19:48:12+01:00`).
pub fn xmp_date(d: &str) -> Option<String> {
    let d = d.strip_prefix("D:").unwrap_or(d);
    let digits =
        |r: std::ops::Range<usize>| d.get(r).filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
    let year = digits(0..4)?;
    let part = |r: std::ops::Range<usize>, default: &'static str| digits(r).unwrap_or(default);
    let mut s = format!(
        "{year}-{}-{}T{}:{}:{}",
        part(4..6, "01"),
        part(6..8, "01"),
        part(8..10, "00"),
        part(10..12, "00"),
        part(12..14, "00")
    );
    match d.get(14..15) {
        Some("Z") => s.push('Z'),
        Some(sign @ ("+" | "-")) => {
            let h = digits(15..17)?;
            let m = digits(18..20).unwrap_or("00");
            s += &format!("{sign}{h}:{m}");
        }
        _ => {}
    }
    Some(s)
}

/// A UUID from the document's `/ID` (its first string), so that the
/// same document gets the same identifier.
fn uuid(id: Option<&Object>) -> String {
    let first = match id {
        Some(Object::Array(a)) => a.first(),
        _ => None,
    };
    let bytes: Vec<u8> = match first {
        Some(Object::String(s)) => decode_string(s).chars().map(|c| c as u32 as u8).collect(),
        _ => Vec::new(),
    };
    let mut b = [0u8; 16];
    for (i, v) in bytes.iter().take(16).enumerate() {
        b[i] = *v;
    }
    let h: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_and_dates() {
        assert_eq!(decode_string(b"(a\\(b\\) \\303\\251)"), "a(b) \u{c3}\u{a9}");
        assert_eq!(decode_string(b"<FEFF00E9>"), "é");
        assert_eq!(
            xmp_date("D:20261101194812+01'00'").as_deref(),
            Some("2026-11-01T19:48:12+01:00")
        );
        assert_eq!(xmp_date("D:2026").as_deref(), Some("2026-01-01T00:00:00"));
    }
}
