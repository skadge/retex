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
//! The dates come from `SOURCE_DATE_EPOCH` when it is set, otherwise from
//! the clock, and are printed in local time with the UTC offset, or with `Z`
//! when the offset is zero. The Info dictionary is written as a direct
//! object (never into an object stream) after the catalog.
//!
//! Entries can be suppressed with the bits of
//! `\pdfvariable suppressoptionalinfo` (pdfTeX/LuaTeX manuals):
//! 1 `PTEX.FullBanner`, 16 `Creator`, 32 `CreationDate`, 64 `ModDate`,
//! 128 `Producer`, 256 `Trapped`, 512 `/ID`.

use crate::md5::md5;
use crate::object::write_literal_string;
use crate::tz::{civil_from_days, local_offset};

/// A date in PDF format, as a Unix time and a UTC offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdfDate {
    /// Seconds since 1970-01-01 00:00:00 UTC.
    pub unix: i64,
    /// Offset of the local time zone, in seconds east of UTC.
    pub offset: i64,
}

impl PdfDate {
    /// The date for Unix time `unix` in the local time zone.
    pub fn local(unix: i64) -> PdfDate {
        PdfDate {
            unix,
            offset: local_offset(unix),
        }
    }

    /// LuaTeX's creation date: `SOURCE_DATE_EPOCH` if it is set to a valid
    /// integer, the current time otherwise; in the local time zone.
    pub fn from_environment() -> PdfDate {
        let unix = std::env::var("SOURCE_DATE_EPOCH")
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64)
            });
        PdfDate::local(unix)
    }

    /// Formats the date: `D:YYYYMMDDHHmmSS` followed by `Z` or `+HH'mm'`.
    pub fn format(&self) -> String {
        let local = self.unix + self.offset;
        let (y, m, d) = civil_from_days(local.div_euclid(86400));
        let secs = local.rem_euclid(86400);
        let mut s = format!(
            "D:{y:04}{m:02}{d:02}{:02}{:02}{:02}",
            secs / 3600,
            secs / 60 % 60,
            secs % 60
        );
        if self.offset == 0 {
            s.push('Z');
        } else {
            let sign = if self.offset < 0 { '-' } else { '+' };
            let o = self.offset.abs() / 60;
            s.push_str(&format!("{sign}{:02}'{:02}'", o / 60, o % 60));
        }
        s
    }
}

/// Contents of the Info dictionary and the `/ID`.
#[derive(Clone, Debug)]
pub struct InfoOptions {
    /// `/Producer`.
    pub producer: String,
    /// `/Creator`.
    pub creator: String,
    /// `/PTEX.FullBanner`.
    pub banner: String,
    /// `/CreationDate` and `/ModDate`.
    pub date: PdfDate,
    /// `\pdfvariable suppressoptionalinfo`.
    pub suppress: u32,
    /// Additional entries (`\pdfextension info`), already serialized, written
    /// after the standard ones.
    pub extra: Vec<u8>,
    /// The output file name, used to derive the `/ID`.
    pub file_name: String,
    /// An explicit `/ID` (`\pdfvariable trailerid`), overriding the computed
    /// one; written verbatim inside the trailer.
    pub trailer_id: Option<([u8; 16], [u8; 16])>,
}

impl Default for InfoOptions {
    /// LuaLaTeX's values, dated from the environment.
    fn default() -> Self {
        InfoOptions {
            producer: "LuaTeX-1.22.0".into(),
            creator: "TeX".into(),
            banner: "This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian)".into(),
            date: PdfDate::from_environment(),
            suppress: 0,
            extra: Vec::new(),
            file_name: String::new(),
            trailer_id: None,
        }
    }
}

impl InfoOptions {
    /// Serializes the Info dictionary.
    pub fn dictionary(&self) -> Vec<u8> {
        let mut out = b"<<".to_vec();
        let date = self.date.format();
        let mut entry = |key: &str, value: Option<&str>, bit: u32| {
            if self.suppress & bit == 0 {
                out.extend_from_slice(format!(" /{key} ").as_bytes());
                match value {
                    Some(v) => write_literal_string(&mut out, v.as_bytes()),
                    None => out.extend_from_slice(b"/False"),
                }
            }
        };
        entry("Producer", Some(&self.producer), 128);
        entry("Creator", Some(&self.creator), 16);
        entry("CreationDate", Some(&date), 32);
        entry("ModDate", Some(&date), 64);
        entry("Trapped", None, 256);
        entry("PTEX.FullBanner", Some(&self.banner), 1);
        if !self.extra.is_empty() {
            out.push(b' ');
            out.extend_from_slice(&self.extra);
        }
        out.extend_from_slice(b" >>");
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
        let mut seed = self.date.format().into_bytes();
        seed.extend_from_slice(self.file_name.as_bytes());
        let d = md5(&seed);
        Some((d, d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_like_luatex() {
        assert_eq!(PdfDate { unix: 0, offset: 0 }.format(), "D:19700101000000Z");
        assert_eq!(
            PdfDate {
                unix: 0,
                offset: 3600
            }
            .format(),
            "D:19700101010000+01'00'"
        );
        assert_eq!(
            PdfDate {
                unix: 0,
                offset: -18000
            }
            .format(),
            "D:19691231190000-05'00'"
        );
        assert_eq!(
            PdfDate {
                unix: 0,
                offset: 19800
            }
            .format(),
            "D:19700101053000+05'30'"
        );
        assert_eq!(
            PdfDate {
                unix: 1700000000,
                offset: 3600
            }
            .format(),
            "D:20231114231320+01'00'"
        );
    }

    #[test]
    fn info_dictionary() {
        let info = InfoOptions {
            date: PdfDate {
                unix: 0,
                offset: 3600,
            },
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
