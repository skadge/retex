//! `cargo xtask ooxml`: validates the WordprocessingML parts of DOCX files
//! (`word/document.xml`, `styles.xml`, `numbering.xml`, `footnotes.xml`,
//! `settings.xml`, `fontTable.xml`, the headers and footers) and the
//! PresentationML and DrawingML parts of PPTX files (every XML part under
//! `ppt/`: the presentation, slides, layouts, masters, notes, themes,
//! properties and table styles) against the transitional XML schemas of
//! ECMA-376 with `xmllint --schema`.
//!
//! The schemas are not in the repository. They are in Part 4 of ECMA-376
//! (5th edition, Ecma International's site), as
//! `OfficeOpenXML-XMLSchema-Transitional.zip`; `--xsd DIR` (or
//! `RETEX_OOXML_XSD`) names the folder of its files (`wml.xsd`, ...).
//! `wml.xsd` imports the XML namespace (`xml:space`) without a location:
//! a schema of those attributes is written beside the wrapper that
//! imports both.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{Args, Result, TempDir, require_tools};

/// The parts of a DOCX file that are validated, where the package has
/// them (a PPTX file's are every XML part under `ppt/`).
const PARTS: &[&str] = &[
    "word/document.xml",
    "word/styles.xml",
    "word/numbering.xml",
    "word/footnotes.xml",
    "word/settings.xml",
    "word/fontTable.xml",
];

const XML_XSD: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
  targetNamespace="http://www.w3.org/XML/1998/namespace">
  <xs:attribute name="space">
    <xs:simpleType><xs:restriction base="xs:NCName">
      <xs:enumeration value="default"/><xs:enumeration value="preserve"/>
    </xs:restriction></xs:simpleType>
  </xs:attribute>
  <xs:attribute name="lang" type="xs:language"/>
</xs:schema>
"#;

pub fn run(mut args: Args) -> Result<bool> {
    let xsd = args
        .value(&["--xsd"])?
        .or_else(|| std::env::var("RETEX_OOXML_XSD").ok())
        .ok_or(
            "the folder of ECMA-376's transitional schemas (wml.xsd, ...) is needed: \
             --xsd DIR or RETEX_OOXML_XSD (OfficeOpenXML-XMLSchema-Transitional.zip, \
             in ECMA-376 Part 4)",
        )?;
    let keep = args.flag("--keep");
    let files = args.positional()?;
    if files.is_empty() {
        return Err("no DOCX or PPTX file given".to_owned());
    }
    require_tools(&["xmllint", "unzip"])?;
    let xsd = fs::canonicalize(&xsd).map_err(|e| format!("{xsd}: {e}"))?;
    if !xsd.join("wml.xsd").is_file() {
        return Err(format!("{}: no wml.xsd", xsd.display()));
    }
    let tmp = TempDir::new("ooxml", keep)?;
    let wrapper = schemas(tmp.path(), &xsd)?;
    let mut ok = true;
    for (k, file) in files.iter().enumerate() {
        let dir = tmp.path().join(format!("p{k}"));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let unzipped = Command::new("unzip")
            .args(["-q", "-o"])
            .arg(file)
            .arg("-d")
            .arg(&dir)
            .status()
            .map_err(|e| format!("unzip: {e}"))?;
        if !unzipped.success() {
            eprintln!("{file}: not a ZIP file");
            ok = false;
            continue;
        }
        let mut parts: Vec<String> = PARTS.iter().map(|p| (*p).to_owned()).collect();
        xml_parts(&dir, &dir.join("ppt"), &mut parts);
        // DOCX's headers and footers (`word/header1.xml`, ...).
        let mut heads = Vec::new();
        xml_parts(&dir, &dir.join("word"), &mut heads);
        parts.extend(heads.into_iter().filter(|p| {
            let name = p.rsplit('/').next().unwrap_or("");
            name.starts_with("header") || name.starts_with("footer")
        }));
        for part in &parts {
            let path = dir.join(part);
            if !path.is_file() {
                continue;
            }
            let out = Command::new("xmllint")
                .args(["--noout", "--schema"])
                .arg(&wrapper)
                .arg(&path)
                .output()
                .map_err(|e| format!("xmllint: {e}"))?;
            if out.status.success() {
                println!("{file}: {part} validates");
            } else {
                ok = false;
                println!("{file}: {part} does not validate");
                let err = String::from_utf8_lossy(&out.stderr);
                for line in err
                    .lines()
                    .filter(|l| !l.ends_with("fails to validate"))
                    .take(10)
                {
                    println!("  {}", line.replace(&*dir.to_string_lossy(), ""));
                }
            }
        }
    }
    Ok(ok)
}

/// The XML parts under folder `folder` (not the relationships), by name
/// from `root`, sorted.
fn xml_parts(root: &Path, folder: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "_rels") {
                xml_parts(root, &p, out);
            }
        } else if p.extension().is_some_and(|e| e == "xml")
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
}

/// Writes the schema of the XML namespace's attributes and the wrapper
/// that imports it, WordprocessingML's and PresentationML's (which
/// imports DrawingML's, the themes'), in `dir`; the wrapper's path.
fn schemas(dir: &Path, xsd: &Path) -> Result<PathBuf> {
    let xml = dir.join("xml.xsd");
    fs::write(&xml, XML_XSD).map_err(|e| format!("{}: {e}", xml.display()))?;
    let wml = xsd.join("wml.xsd");
    let pml = xsd.join("pml.xsd");
    let wrapper = dir.join("ooxml-check.xsd");
    // The XML namespace's import first: the first import of a namespace
    // is the one used.
    let text = format!(
        r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:import namespace="http://www.w3.org/XML/1998/namespace" schemaLocation="xml.xsd"/>
  <xs:import namespace="http://schemas.openxmlformats.org/wordprocessingml/2006/main" schemaLocation="{}"/>
  <xs:import namespace="http://schemas.openxmlformats.org/presentationml/2006/main" schemaLocation="{}"/>
</xs:schema>
"#,
        url(&wml),
        url(&pml)
    );
    fs::write(&wrapper, text).map_err(|e| format!("{}: {e}", wrapper.display()))?;
    Ok(wrapper)
}

/// A `file:` URL of `path`, the characters URLs reserve escaped.
fn url(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
