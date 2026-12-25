//! What a PDF file says of its document: its XMP packet, or its
//! information dictionary.

use std::cell::OnceCell;

use retex_flow::Metadata;
use retex_pdf_reader::{Object, PdfFile};

/// The metadata of `pdf`: each entry from its XMP packet or, without one
/// there, from its information dictionary.
pub fn read(pdf: &PdfFile) -> Metadata {
    let xmp = OnceCell::new();
    let xmp = |property: (&str, &str)| -> Vec<String> {
        xmp.get_or_init(|| packet(pdf))
            .as_deref()
            .map_or(Vec::new(), |x| values(x, property))
    };
    let first = |property| xmp(property).into_iter().next();
    let mut authors = xmp((DC, "creator"));
    if authors.is_empty() {
        authors = info(pdf, b"Author").map_or(Vec::new(), |a| list(&a, &[";", " and "]));
    }
    let mut keywords = xmp((DC, "subject"));
    if keywords.is_empty() {
        let k = first((PDF, "Keywords")).or_else(|| info(pdf, b"Keywords"));
        keywords = k.map_or(Vec::new(), |k| list(&k, &[";", ","]));
    }
    Metadata {
        title: first((DC, "title")).or_else(|| info(pdf, b"Title")),
        authors,
        subject: first((DC, "description")).or_else(|| info(pdf, b"Subject")),
        keywords,
        identifier: first((DC, "identifier")),
        ..Metadata::default()
    }
}

const DC: &str = "http://purl.org/dc/elements/1.1/";
const PDF: &str = "http://ns.adobe.com/pdf/1.3/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// The XMP packet of the document.
fn packet(pdf: &PdfFile) -> Option<String> {
    let root = pdf.resolve(pdf.trailer().get(b"Root")?)?;
    let packet = pdf.resolve(root.as_dict()?.get(b"Metadata")?)?;
    let Object::Stream(s) = &*packet else {
        return None;
    };
    String::from_utf8(pdf.decode_stream(s).ok()?).ok()
}

/// The values of `property` (its namespace and name) in the packet `xmp`:
/// those of its array (of the languages of a text, the first), or its
/// own, as an element or an attribute.
fn values(xmp: &str, property: (&str, &str)) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(xmp.trim_start_matches('\u{feff}').trim()) else {
        return Vec::new();
    };
    for n in doc.descendants() {
        if let Some(v) = n.attribute(property).map(spaces).filter(|v| !v.is_empty()) {
            return vec![v];
        }
        if !n.has_tag_name(property) {
            continue;
        }
        let items = n.descendants().filter(|i| i.has_tag_name((RDF, "li")));
        let mut out: Vec<String> = items.filter_map(|i| i.text()).map(spaces).collect();
        if out.is_empty() {
            out.extend(n.text().map(spaces));
        }
        out.retain(|v| !v.is_empty());
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// Entry `key` of the information dictionary.
fn info(pdf: &PdfFile, key: &[u8]) -> Option<String> {
    let info = pdf.resolve(pdf.trailer().get(b"Info")?)?;
    let value = pdf.resolve(info.as_dict()?.get(key)?)?;
    let Object::String(s) = &*value else {
        return None;
    };
    Some(spaces(&retex_pdf_reader::string::text(s))).filter(|s| !s.is_empty())
}

/// When `pdf` was made, in UTC (`2026-12-25T10:00:00Z`): as it says, or
/// else now.
pub fn modified(pdf: &PdfFile) -> String {
    let date = info(pdf, b"ModDate").or_else(|| info(pdf, b"CreationDate"));
    let time = date.and_then(|d| seconds(&d)).unwrap_or_else(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        now.map_or(0, |d| d.as_secs() as i64)
    });
    let (days, rest) = (time.div_euclid(86400), time.rem_euclid(86400));
    // The date in years that start in March, in the cycles of 400 years.
    let z = days + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let m = (5 * day + 2) / 153;
    let (d, month) = (
        day - (153 * m + 2) / 5 + 1,
        if m < 10 { m + 3 } else { m - 9 },
    );
    let year = year + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// The seconds since 1970 of a date of PDF (`D:20261225110000+01'00'`).
fn seconds(date: &str) -> Option<i64> {
    let s = date.strip_prefix("D:")?;
    let part = |from: usize, len: usize, default: i64| match s.get(from..from + len) {
        Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => p.parse().unwrap_or(default),
        _ => default,
    };
    let year = part(0, 4, -1);
    let (month, day) = (part(4, 2, 1), part(6, 2, 1));
    if year < 0 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let (era, y) = (y.div_euclid(400), y.rem_euclid(400));
    let m = if month > 2 { month - 3 } else { month + 9 };
    let days = era * 146_097 + y * 365 + y / 4 - y / 100 + (153 * m + 2) / 5 + day - 1 - 719_468;
    let zone = part(15, 2, 0) * 3600 + part(18, 2, 0) * 60;
    let zone = match s.as_bytes().get(14) {
        Some(b'+') => zone,
        Some(b'-') => -zone,
        _ => 0,
    };
    Some(days * 86400 + part(8, 2, 0) * 3600 + part(10, 2, 0) * 60 + part(12, 2, 0) - zone)
}

/// The parts of `text` between `separators`.
fn list(text: &str, separators: &[&str]) -> Vec<String> {
    let mut parts = vec![text.to_owned()];
    for s in separators {
        let split = parts.iter().flat_map(|p| p.split(s));
        parts = split.map(spaces).filter(|p| !p.is_empty()).collect();
    }
    parts
}

/// `text` with one space between its words, without what XML forbids.
fn spaces(text: &str) -> String {
    let text = crate::inlines::clean(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF file of one empty page, whose title is written `title`.
    fn pdf(title: &str) -> PdfFile {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]>>".to_owned(),
            format!("<</Title{title}>>"),
        ];
        let mut d = "%PDF-1.7\n".to_owned();
        let mut xref = "xref\n0 5\n0000000000 65535 f \n".to_owned();
        for (i, o) in objects.iter().enumerate() {
            xref += &format!("{:010} 00000 n \n", d.len());
            d += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let at = d.len();
        d += &format!("{xref}trailer\n<</Size 5/Root 1 0 R/Info 4 0 R>>\nstartxref\n{at}\n%%EOF\n");
        PdfFile::from_vec(d.into_bytes()).unwrap()
    }

    #[test]
    fn titles_as_literal_and_hexadecimal_strings() {
        let title = |t| read(&pdf(t)).title;
        assert_eq!(title("(A \\(b\\))").as_deref(), Some("A (b)"));
        assert_eq!(title("(\\376\\377\\000\\351)").as_deref(), Some("é"));
        assert_eq!(title("<FEFF00E9>").as_deref(), Some("é"));
        assert_eq!(title("( )"), None);
    }

    #[test]
    fn values_of_a_packet() {
        let xmp = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:pdf="http://ns.adobe.com/pdf/1.3/">
<rdf:Description rdf:about="" pdf:Keywords="one, two">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">A
 title</rdf:li></rdf:Alt></dc:title>
<dc:creator><rdf:Seq><rdf:li>Ada B.</rdf:li><rdf:li>C. D.</rdf:li></rdf:Seq></dc:creator>
<dc:identifier>doi:10.1000/1</dc:identifier><dc:description/>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#;
        let of = |ns, name| values(xmp, (ns, name));
        assert_eq!(of(DC, "title"), ["A title"]);
        assert_eq!(of(DC, "creator"), ["Ada B.", "C. D."]);
        assert_eq!(of(DC, "identifier"), ["doi:10.1000/1"]);
        assert_eq!(of(PDF, "Keywords"), ["one, two"]);
        assert_eq!(of(DC, "description"), [""; 0]);
        assert_eq!(values("no packet", (DC, "title")), [""; 0]);
    }

    #[test]
    fn lists_of_names() {
        let authors = |a| list(a, &[";", " and "]);
        assert_eq!(authors("Ada B. and  C. D."), ["Ada B.", "C. D."]);
        assert_eq!(authors("B., Ada; D., C.;"), ["B., Ada", "D., C."]);
    }
}
