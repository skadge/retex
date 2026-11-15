//! The document information dictionary and the file identifier.
//!
//! LuaTeX 1.22 writes, in this order:
//!
//! ```text
//! << /Producer (LuaTeX-1.22.0) /Creator (TeX) /CreationDate (D:20261016171641+02'00')
//!    /ModDate (D:20261016171641+02'00') /Trapped /False
//!    /PTEX.FullBanner (This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian)) >>
//! ```
//!
//! The dates are the job's start time (the engine's `clock` module decides
//! it from `SOURCE_DATE_EPOCH`, the clock, the time zone and `-utc`),
//! printed in local time with the UTC offset, or with `Z` when the offset
//! is zero. The Info dictionary is written as a direct
//! object (never into an object stream) after the catalog.
//!
//! Entries can be suppressed with the bits of
//! `\pdfvariable suppressoptionalinfo` (pdfTeX/LuaTeX manuals):
//! 1 `PTEX.FullBanner`, 16 `Creator`, 32 `CreationDate`, 64 `ModDate`,
//! 128 `Producer`, 256 `Trapped`, 512 `/ID`.

use crate::md5::md5;
use crate::object::write_literal_string;

/// Contents of the Info dictionary and the `/ID`.
#[derive(Clone, Debug)]
pub struct InfoOptions {
    /// `/Producer`.
    pub producer: String,
    /// `/Creator`.
    pub creator: String,
    /// `/PTEX.FullBanner`.
    pub banner: String,
    /// `/CreationDate` and `/ModDate`, in PDF date format
    /// (`D:YYYYMMDDHHmmSSOHH'mm'`).
    pub date: String,
    /// `\pdfvariable suppressoptionalinfo`.
    pub suppress: u32,
    /// Additional entries (`\pdfextension info`, `pdf.setinfo`), already
    /// serialized, written before the standard ones; a standard entry
    /// whose key they contain (`/Producer`, `/Creator`, `/CreationDate`,
    /// `/ModDate`, `/Trapped`) is left out, as in LuaTeX.
    pub extra: Vec<u8>,
    /// The output file name, used to derive the `/ID`.
    pub file_name: String,
    /// An explicit `/ID` (`\pdfvariable trailerid`), overriding the computed
    /// one; written verbatim inside the trailer.
    pub trailer_id: Option<([u8; 16], [u8; 16])>,
    /// pdfTeX's layout (see [`InfoOptions::dictionary`]).
    pub pdftex: bool,
}

impl Default for InfoOptions {
    /// LuaLaTeX's values, dated at the epoch.
    fn default() -> Self {
        InfoOptions {
            producer: "LuaTeX-1.22.0".into(),
            creator: "TeX".into(),
            banner: "This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian)".into(),
            date: "D:19700101000000Z".into(),
            suppress: 0,
            extra: Vec::new(),
            file_name: String::new(),
            trailer_id: None,
            pdftex: false,
        }
    }
}

impl InfoOptions {
    /// Serializes the Info dictionary.
    pub fn dictionary(&self) -> Vec<u8> {
        if self.pdftex {
            return self.pdftex_dictionary();
        }
        let mut out = b"<<".to_vec();
        if !self.extra.is_empty() {
            out.push(b' ');
            out.extend_from_slice(&self.extra);
        }
        let date = &self.date;
        let given = |key: &str| {
            let k = format!("/{key}");
            self.extra.windows(k.len()).any(|w| w == k.as_bytes())
        };
        let mut entry = |key: &str, value: Option<&str>, bit: u32| {
            // Observed: an entry given by the author replaces LuaTeX's
            // (all but the banner).
            if self.suppress & bit == 0 && (key == "PTEX.FullBanner" || !given(key)) {
                out.extend_from_slice(format!(" /{key} ").as_bytes());
                match value {
                    Some(v) => write_literal_string(&mut out, v.as_bytes()),
                    None => out.extend_from_slice(b"/False"),
                }
            }
        };
        entry("Producer", Some(&self.producer), 128);
        entry("Creator", Some(&self.creator), 16);
        entry("CreationDate", Some(date), 32);
        entry("ModDate", Some(date), 64);
        entry("Trapped", None, 256);
        entry("PTEX.FullBanner", Some(&self.banner), 1);
        out.extend_from_slice(b" >>");
        out
    }

    /// pdfTeX's Info dictionary (observed with pdflatex): one entry a
    /// line, `/Producer` first, then the document's entries as given, then
    /// `/Creator`, the dates, `/Trapped` and `/PTEX.Fullbanner` (with a
    /// small b); an entry the document gives is left out.
    fn pdftex_dictionary(&self) -> Vec<u8> {
        let given = |key: &str| {
            let k = format!("/{key}");
            self.extra.windows(k.len()).any(|w| w == k.as_bytes())
        };
        let mut out = b"<<\n".to_vec();
        let entry = |out: &mut Vec<u8>, key: &str, value: Option<&str>, bit: u32| {
            if self.suppress & bit == 0 && (key == "PTEX.Fullbanner" || !given(key)) {
                out.extend_from_slice(format!("/{key} ").as_bytes());
                match value {
                    Some(v) => write_literal_string(out, v.as_bytes()),
                    None => out.extend_from_slice(b"/False"),
                }
                out.push(b'\n');
            }
        };
        entry(&mut out, "Producer", Some(&self.producer), 128);
        if !self.extra.is_empty() {
            out.extend_from_slice(&self.extra);
            out.push(b'\n');
        }
        entry(&mut out, "Creator", Some(&self.creator), 16);
        entry(&mut out, "CreationDate", Some(&self.date), 32);
        entry(&mut out, "ModDate", Some(&self.date), 64);
        entry(&mut out, "Trapped", None, 256);
        entry(&mut out, "PTEX.Fullbanner", Some(&self.banner), 1);
        out.extend_from_slice(b">>");
        out
    }

    /// The `/ID` pair, or `None` when suppressed.
    ///
    /// LuaTeX derives it from an MD5 digest whose exact input is not known
    /// (it depends on the date and the job name). This backend uses the MD5
    /// of the formatted date followed by the file name, which has the same
    /// dependencies; both parts are equal, as in LuaTeX.
    pub fn id(&self) -> Option<([u8; 16], [u8; 16])> {
        if self.suppress & 512 != 0 {
            return None;
        }
        if let Some(id) = self.trailer_id {
            return Some(id);
        }
        let mut seed = self.date.clone().into_bytes();
        seed.extend_from_slice(self.file_name.as_bytes());
        let d = md5(&seed);
        Some((d, d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_dictionary() {
        let info = InfoOptions {
            date: "D:19700101010000+01'00'".into(),
            ..Default::default()
        };
        assert_eq!(
            String::from_utf8(info.dictionary()).unwrap(),
            "<< /Producer (LuaTeX-1.22.0) /Creator (TeX) /CreationDate (D:19700101010000+01'00') \
             /ModDate (D:19700101010000+01'00') /Trapped /False /PTEX.FullBanner (This is LuaHBTeX, \
             Version 1.22.0 (TeX Live 2025/Debian)) >>"
        );
        let quiet = InfoOptions {
            suppress: 1 | 32 | 64 | 512,
            ..info
        };
        assert_eq!(
            String::from_utf8(quiet.dictionary()).unwrap(),
            "<< /Producer (LuaTeX-1.22.0) /Creator (TeX) /Trapped /False >>"
        );
        assert!(quiet.id().is_none());
    }
}
