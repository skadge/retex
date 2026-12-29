//! The `zip` library of LuaTeX (LuaZip 1.2.2), which reads the files in a
//! zip archive (odsfile reads OpenDocument spreadsheets with it).
//!
//! `zip.open` gives the archive, with the methods `files`, `open` and
//! `close`; `archive:open` a file in it, with `read`, `lines`, `seek` and
//! `close`. Observed with TeX Live 2025: what cannot be opened gives nil
//! and ``could not open file `name'``, and a closed file is an error.
//! `zip.openfile` also finds `dir/archive/file` in `dir/archive.zip`.
//!
//! Stored and deflated files are read; encrypted ones and archives of more
//! than 4 GB are not.

use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;

use mlua::{IntoLua, IntoLuaMulti, Lua, MultiValue, Table, UserData, UserDataMethods, Value};
use mlua::{MetaMethod, Variadic};

use crate::with_engine;

/// The most a file in an archive may hold (512 MB).
const MAX_SIZE: u64 = 1 << 29;

/// An entry of an archive's directory.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: Vec<u8>,
    method: u16,
    compressed: u32,
    size: u32,
    /// Where its local header is.
    offset: u32,
}

/// An archive.
struct Archive {
    data: Vec<u8>,
    entries: Vec<Entry>,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    let b = d.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Archive {
    /// Reads the directory at the end of `data`.
    fn parse(data: Vec<u8>) -> Option<Archive> {
        // The end record is 22 bytes long, and a comment follows it.
        let last = data.len().checked_sub(22)?;
        let end = (last.saturating_sub(0xFFFF)..=last)
            .rev()
            .find(|&i| data[i..].starts_with(b"PK\x05\x06"))?;
        let count = u16_at(&data, end + 10)?;
        let mut at = u32_at(&data, end + 16)? as usize;
        let mut entries = Vec::new();
        for _ in 0..count {
            if !data.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let len = |i| u16_at(&data, at + i).map(usize::from);
            let (name, extra, comment) = (len(28)?, len(30)?, len(32)?);
            entries.push(Entry {
                name: data.get(at + 46..at + 46 + name)?.to_vec(),
                method: u16_at(&data, at + 10)?,
                compressed: u32_at(&data, at + 20)?,
                size: u32_at(&data, at + 24)?,
                offset: u32_at(&data, at + 42)?,
            });
            at += 46 + name + extra + comment;
        }
        Some(Archive { data, entries })
    }

    fn open(lua: &Lua, path: &str) -> mlua::Result<Option<Archive>> {
        Ok(read_file(lua, path)?.and_then(Archive::parse))
    }

    /// The content of file `name`.
    fn file(&self, name: &[u8]) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.name == name)?;
        let at = e.offset as usize;
        if !self.data.get(at..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let len = |i| u16_at(&self.data, at + i).map(usize::from);
        let start = at + 30 + len(26)? + len(28)?;
        let packed = self
            .data
            .get(start..start.checked_add(e.compressed as usize)?)?;
        match e.method {
            0 => Some(packed.to_vec()),
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(packed)
                    .take(MAX_SIZE)
                    .read_to_end(&mut out)
                    .ok()?;
                Some(out)
            }
            _ => None,
        }
    }
}

/// An archive for Lua; `None` once closed.
struct LuaArchive(Option<Rc<Archive>>);

/// A file of an archive, and the position in it.
struct Reader {
    data: Vec<u8>,
    pos: usize,
}

/// A file for Lua; `None` once closed.
struct LuaFile(Rc<RefCell<Option<Reader>>>);

impl Reader {
    /// The next line, without its end.
    fn line(&mut self) -> Option<Vec<u8>> {
        let rest = self.data.get(self.pos..).filter(|r| !r.is_empty())?;
        let end = rest.iter().position(|&b| b == b'\n');
        let line = rest[..end.unwrap_or(rest.len())].to_vec();
        self.pos += end.map_or(rest.len(), |e| e + 1);
        Some(line)
    }

    /// The next `n` bytes, or fewer at the end.
    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let rest = self.data.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        let part = rest[..n.min(rest.len())].to_vec();
        self.pos += part.len();
        Some(part)
    }
}

fn closed() -> mlua::Error {
    mlua::Error::runtime("attempt to use a closed zip file")
}

/// What the functions that open return when they cannot.
fn not_opened(lua: &Lua, name: &str) -> mlua::Result<MultiValue> {
    (Value::Nil, format!("could not open file `{name}'")).into_lua_multi(lua)
}

/// `file:read(formats...)`.
fn read(lua: &Lua, r: &mut Reader, formats: &[Value]) -> mlua::Result<MultiValue> {
    if formats.is_empty() {
        return line(lua, r)?.into_lua_multi(lua);
    }
    let mut out = MultiValue::new();
    for f in formats {
        let part = match f {
            Value::Integer(n) => r.bytes(usize::try_from(*n).unwrap_or(0)),
            Value::Number(x) => r.bytes(*x as usize),
            Value::String(s) => match &*s.as_bytes() {
                b"*l" | b"l" => r.line(),
                b"*a" | b"a" => Some(r.bytes(usize::MAX).unwrap_or_default()),
                _ => {
                    return Err(mlua::Error::runtime(
                        "bad argument to 'read' (invalid format)",
                    ));
                }
            },
            _ => {
                return Err(mlua::Error::runtime(
                    "bad argument to 'read' (invalid format)",
                ));
            }
        };
        let ended = part.is_none();
        out.push_back(match part {
            Some(p) => lua.create_string(p)?.into_lua(lua)?,
            None => Value::Nil,
        });
        if ended {
            break;
        }
    }
    Ok(out)
}

fn line(lua: &Lua, r: &mut Reader) -> mlua::Result<Value> {
    match r.line() {
        Some(l) => lua.create_string(l)?.into_lua(lua),
        None => Ok(Value::Nil),
    }
}

impl UserData for LuaArchive {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("files", |lua, this, ()| {
            let archive = this.0.clone().ok_or_else(closed)?;
            let mut i = 0;
            lua.create_function_mut(move |lua, _: MultiValue| {
                let Some(e) = archive.entries.get(i) else {
                    return Ok(None);
                };
                i += 1;
                let t = lua.create_table()?;
                t.set("filename", lua.create_string(&e.name)?)?;
                t.set("compression_method", e.method)?;
                t.set("compressed_size", e.compressed)?;
                t.set("uncompressed_size", e.size)?;
                Ok(Some(t))
            })
        });
        m.add_method("open", |lua, this, name: mlua::LuaString| {
            let archive = this.0.as_ref().ok_or_else(closed)?;
            match archive.file(&name.as_bytes()) {
                Some(data) => file(data).into_lua_multi(lua),
                None => not_opened(lua, &name.to_string_lossy()),
            }
        });
        m.add_method_mut("close", |_, this, ()| {
            this.0.take().map(|_| true).ok_or_else(closed)
        });
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(match &this.0 {
                Some(a) => format!("zip file ({:p})", Rc::as_ptr(a)),
                None => "zip file (closed)".to_owned(),
            })
        });
    }
}

fn file(data: Vec<u8>) -> LuaFile {
    LuaFile(Rc::new(RefCell::new(Some(Reader { data, pos: 0 }))))
}

impl LuaFile {
    /// `f` with the file, which must be open.
    fn with<R>(&self, f: impl FnOnce(&mut Reader) -> mlua::Result<R>) -> mlua::Result<R> {
        f(self.0.borrow_mut().as_mut().ok_or_else(closed)?)
    }
}

impl UserData for LuaFile {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("read", |lua, this, formats: Variadic<Value>| {
            this.with(|r| read(lua, r, &formats))
        });
        m.add_method("lines", |lua, this, ()| {
            let f = LuaFile(this.0.clone());
            f.with(|_| Ok(()))?;
            lua.create_function(move |lua, _: MultiValue| f.with(|r| line(lua, r)))
        });
        m.add_method(
            "seek",
            |_, this, (whence, offset): (Option<String>, Option<i64>)| {
                this.with(|r| {
                    let from = match whence.as_deref() {
                        Some("set") => 0,
                        Some("end") => r.data.len(),
                        _ => r.pos,
                    };
                    let to = (from as i64).saturating_add(offset.unwrap_or(0));
                    r.pos = usize::try_from(to).unwrap_or(0).min(r.data.len());
                    Ok(r.pos)
                })
            },
        );
        m.add_method("close", |_, this, ()| {
            this.0.borrow_mut().take().map(|_| true).ok_or_else(closed)
        });
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(match &*this.0.borrow() {
                Some(_) => format!("file in zip file ({:p})", Rc::as_ptr(&this.0)),
                None => "file in zip file (closed)".to_owned(),
            })
        });
    }
}

/// The content of the file `path`, which the job then depends on.
fn read_file(lua: &Lua, path: &str) -> mlua::Result<Option<Vec<u8>>> {
    with_engine(lua, |e| e.read_file_recorded(Path::new(path)))
}

/// The content of `path`: a file, or a file in an archive that has the
/// name of one of its directories with an extension of `extensions`.
fn open_path(lua: &Lua, path: &str, extensions: &[String]) -> mlua::Result<Option<Vec<u8>>> {
    if let Some(data) = read_file(lua, path)? {
        return Ok(Some(data));
    }
    for (i, _) in path.match_indices('/') {
        for x in extensions {
            let archive = Archive::open(lua, &format!("{}.{x}", &path[..i]))?;
            if let Some(data) = archive.and_then(|a| a.file(&path.as_bytes()[i + 1..])) {
                return Ok(Some(data));
            }
        }
    }
    Ok(None)
}

/// Installs `zip`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set("_VERSION", "LuaZip 1.2.2")?;
    t.set("_DESCRIPTION", "Reading files inside zip files")?;
    t.set(
        "open",
        lua.create_function(|lua, name: String| match Archive::open(lua, &name)? {
            Some(a) => LuaArchive(Some(Rc::new(a))).into_lua_multi(lua),
            None => not_opened(lua, &name),
        })?,
    )?;
    t.set(
        "openfile",
        lua.create_function(|lua, (name, ext): (String, Value)| {
            let extensions = match ext {
                Value::String(s) => vec![s.to_string_lossy()],
                Value::Table(t) => Table::sequence_values(&t).collect::<mlua::Result<_>>()?,
                _ => vec!["zip".to_owned()],
            };
            match open_path(lua, &name, &extensions)? {
                Some(data) => file(data).into_lua_multi(lua),
                None => not_opened(lua, &name),
            }
        })?,
    )?;
    t.set(
        "close",
        lua.create_function(|_, a: mlua::AnyUserData| {
            a.borrow_mut::<LuaArchive>()?
                .0
                .take()
                .map(|_| true)
                .ok_or_else(closed)
        })?,
    )?;
    t.set(
        "type",
        lua.create_function(|_, v: Value| {
            let Value::UserData(u) = v else {
                return Ok(None);
            };
            Ok(u.borrow::<LuaArchive>().ok().map(|a| match a.0 {
                Some(_) => "zip file",
                None => "closed zip file",
            }))
        })?,
    )?;
    lua.globals().set("zip", t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Damaged archives give nothing, whatever is cut or changed.
    #[test]
    fn damaged_archives() {
        let mut z = b"PK\x03\x04".to_vec();
        z.extend([0; 22]);
        z.extend([1, 0, 0, 0]); // a name of one byte
        z.extend(b"ahello");
        let at = z.len() as u32;
        let mut d = b"PK\x01\x02".to_vec();
        d.extend([0; 16]);
        d.extend(5u32.to_le_bytes());
        d.extend(5u32.to_le_bytes());
        d.extend([1, 0]);
        d.extend([0; 16]);
        d.extend(b"a");
        let mut e = b"PK\x05\x06".to_vec();
        e.extend([0; 6]);
        e.extend([1, 0]);
        e.extend((d.len() as u32).to_le_bytes());
        e.extend(at.to_le_bytes());
        e.extend([0, 0]);
        let z = [z, d, e].concat();
        let a = Archive::parse(z.clone()).unwrap();
        assert_eq!(a.file(b"a").as_deref(), Some(&b"hello"[..]));
        assert_eq!(a.file(b"b"), None);
        for i in 0..z.len() {
            if let Some(a) = Archive::parse(z[..i].to_vec()) {
                a.file(b"a");
            }
            for b in [0, 0xFF] {
                let mut bad = z.clone();
                bad[i] = b;
                if let Some(a) = Archive::parse(bad) {
                    a.file(b"a");
                }
            }
        }
    }
}
