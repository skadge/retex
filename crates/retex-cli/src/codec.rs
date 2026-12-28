//! Values as bytes: a pass's result through the pipe between processes
//! (`snapshot.rs`), and the record of a build (`uptodate.rs`).

use std::path::PathBuf;

use retex_engine::diag::{Diagnostic, Severity};

/// Writes values one after the other.
pub(crate) struct Enc(pub(crate) Vec<u8>);

impl Enc {
    pub(crate) fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        self.u64(b.len() as u64);
        self.0.extend_from_slice(b);
    }
    pub(crate) fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    pub(crate) fn path(&mut self, p: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            self.bytes(p.as_os_str().as_bytes());
        }
        #[cfg(not(unix))]
        self.str(&p.to_string_lossy());
    }
    pub(crate) fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut Self, &T)) {
        match v {
            Some(x) => {
                self.0.push(1);
                f(self, x);
            }
            None => self.0.push(0),
        }
    }
    /// Diagnostics, with all they say.
    pub(crate) fn diagnostics(&mut self, list: &[Diagnostic]) {
        self.u64(list.len() as u64);
        for d in list {
            self.0.push(match d.severity {
                Severity::Error => 0,
                Severity::Warning => 1,
                Severity::Note => 2,
            });
            self.opt(&d.origin, |e, s| e.str(s));
            self.str(&d.message);
            self.opt(&d.file, |e, s| e.str(s));
            self.opt(&d.line, |e, l| e.u64(u64::from(*l)));
            self.opt(&d.source, |e, s| e.str(s));
            self.opt(&d.column, |e, c| e.u64(*c as u64));
            self.u64(d.help.len() as u64);
            for h in &d.help {
                self.str(h);
            }
            self.u64(d.notes.len() as u64);
            for n in &d.notes {
                self.str(n);
            }
            self.u64(d.facts.len() as u64);
            for (k, v) in &d.facts {
                self.str(k);
                self.str(v);
            }
        }
    }
}

/// Reads what [`Enc`] wrote; `None` where the data does not fit.
pub(crate) struct Dec<'a>(pub(crate) &'a [u8]);

impl Dec<'_> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    pub(crate) fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    pub(crate) fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = usize::try_from(self.u64()?).ok()?;
        self.take(n).map(<[u8]>::to_vec)
    }
    pub(crate) fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }
    pub(crate) fn path(&mut self) -> Option<PathBuf> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            Some(PathBuf::from(std::ffi::OsString::from_vec(self.bytes()?)))
        }
        #[cfg(not(unix))]
        self.str().map(PathBuf::from)
    }
    pub(crate) fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        match self.u8()? {
            0 => Some(None),
            _ => f(self).map(Some),
        }
    }
    pub(crate) fn vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.u64()?;
        (0..n).map(|_| f(self)).collect()
    }
    pub(crate) fn diagnostics(&mut self) -> Option<Vec<Diagnostic>> {
        self.vec(|d| {
            let severity = match d.u8()? {
                0 => Severity::Error,
                1 => Severity::Warning,
                _ => Severity::Note,
            };
            let mut x = Diagnostic::new(severity, String::new());
            x.origin = d.opt(Dec::str)?;
            x.message = d.str()?;
            x.file = d.opt(Dec::str)?;
            x.line = d.opt(|d| d.u64().map(|l| l as u32))?;
            x.source = d.opt(Dec::str)?;
            x.column = d.opt(|d| d.u64().map(|c| c as usize))?;
            x.help = d.vec(Dec::str)?;
            x.notes = d.vec(Dec::str)?;
            x.facts = d.vec(|d| Some((d.str()?, d.str()?)))?;
            Some(x)
        })
    }
}
