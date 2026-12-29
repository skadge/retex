//! The `zlib` library of LuaTeX (lualibs' zip and gzip helpers read it
//! at load time, luatexja through them).
//!
//! The LuaTeX manual lists the library without describing it; what is
//! here was observed with `luatex -ini` (TeX Live 2025 and 2026):
//!
//! * `compress(s [, level [, method [, windowBits [, memLevel]]]])`
//!   returns the compressed string and the status `1.0` (a float, as
//!   every number of the library); a level outside -1..9 gives
//!   `nil, -2.0`. Window bits 8..15 make a zlib stream, -8..-15 raw
//!   deflate, 16 more a gzip stream.
//! * `decompress(s [, windowBits])` returns the data and the status:
//!   `1.0` at the end of the stream (trailing bytes are ignored), `""`
//!   and `-3.0` for invalid data, what was decoded and `-5.0` for a
//!   truncated stream. Window bits of 32 or more detect zlib or gzip.
//! * `crc32([crc, s])` and `adler32([adler, s])` continue a checksum;
//!   without arguments they give the initial values `0.0` and `1.0`.
//! * `compressobj(...)` and `decompressobj([windowBits])` return
//!   `zlib.zstream` objects with `compress` or `decompress` (what is
//!   ready so far), `flush` (finishes a deflate stream), `adler`,
//!   `reset` and `close`; a closed stream raises "attempt to use invalid
//!   zlib stream".
//! * `version()` is the zlib version.
//!
//! The compressed bytes are flate2's, not zlib's: they decompress to the
//! same data but may differ from LuaTeX's.

use std::io::{Read, Write};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use mlua::{Lua, MetaMethod, UserData, UserDataMethods, Value};

/// zlib status codes, as LuaTeX returns them.
const Z_STREAM_END: f64 = 1.0;
const Z_STREAM_ERROR: f64 = -2.0;
const Z_DATA_ERROR: f64 = -3.0;
const Z_BUF_ERROR: f64 = -5.0;

/// The container a window-bits argument selects.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Wrap {
    Zlib,
    Raw,
    Gzip,
    /// zlib or gzip, from the first bytes (decompression only).
    Auto,
}

fn wrap_of(bits: i64) -> Wrap {
    match bits {
        b if b < 0 => Wrap::Raw,
        b if b >= 32 => Wrap::Auto,
        b if b >= 16 => Wrap::Gzip,
        _ => Wrap::Zlib,
    }
}

fn level_of(level: Option<i64>) -> Option<Compression> {
    match level.unwrap_or(-1) {
        -1 => Some(Compression::default()),
        l @ 0..=9 => Some(Compression::new(l as u32)),
        _ => None,
    }
}

/// CRC-32 (ISO 3309, as zlib's `crc32`) continued from `crc`.
pub(crate) fn crc32(crc: u32, data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    let mut c = !crc;
    for &b in data {
        c = table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

/// Adler-32 (RFC 1950) continued from `adler`.
pub(crate) fn adler32(adler: u32, data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (adler & 0xffff, adler >> 16);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

fn deflate_all(data: &[u8], level: Compression, wrap: Wrap) -> Vec<u8> {
    if wrap == Wrap::Gzip {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), level);
        // Writing to a vector cannot fail.
        let _ = e.write_all(data);
        return e.finish().unwrap_or_default();
    }
    let mut c = Compress::new(level, wrap == Wrap::Zlib);
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    loop {
        let before = c.total_in() as usize;
        match c.compress_vec(&data[before..], &mut out, FlushCompress::Finish) {
            Ok(Status::StreamEnd) => break,
            Ok(_) => out.reserve(out.capacity().max(64)),
            Err(_) => break,
        }
    }
    out
}

/// Inflates a zlib or raw stream: the output and the status.
fn inflate_all(data: &[u8], wrap: Wrap) -> (Vec<u8>, f64) {
    let wrap = match wrap {
        Wrap::Auto if data.starts_with(&[0x1f, 0x8b]) => Wrap::Gzip,
        Wrap::Auto => Wrap::Zlib,
        w => w,
    };
    if wrap == Wrap::Gzip {
        let mut out = Vec::new();
        return match flate2::read::GzDecoder::new(data).read_to_end(&mut out) {
            Ok(_) => (out, Z_STREAM_END),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => (out, Z_BUF_ERROR),
            Err(_) => (Vec::new(), Z_DATA_ERROR),
        };
    }
    let mut d = Decompress::new(wrap == Wrap::Zlib);
    let mut out = Vec::with_capacity(data.len() * 3 + 64);
    loop {
        let before_in = d.total_in() as usize;
        let before_out = d.total_out();
        // Not `Finish`: that needs the whole output to fit at once.
        match d.decompress_vec(&data[before_in..], &mut out, FlushDecompress::None) {
            Ok(Status::StreamEnd) => return (out, Z_STREAM_END),
            Ok(_) => {
                if out.len() == out.capacity() {
                    out.reserve(out.capacity().max(64));
                } else if d.total_in() as usize == before_in && d.total_out() == before_out {
                    // No progress with room left: the input is cut short.
                    return (out, Z_BUF_ERROR);
                }
            }
            Err(_) => return (Vec::new(), Z_DATA_ERROR),
        }
    }
}

/// A `zlib.zstream`: a deflate or inflate stream object.
struct ZStream {
    kind: Option<StreamKind>,
    /// The Adler-32 of the uncompressed data so far.
    adler: u32,
    deflate: bool,
}

enum StreamKind {
    Deflate(Compress),
    /// With whether the stream has a zlib header.
    Inflate(Decompress, bool),
    /// gzip: the data, compressed at the flush.
    GzipDeflate(Vec<u8>, Compression),
    /// gzip (or detection): the compressed data, inflated as it comes
    /// from the start.
    Buffered(Vec<u8>, Wrap, usize),
}

const INVALID: &str = "bad argument #1 to '?' (attempt to use invalid zlib stream)";

fn run_deflate(c: &mut Compress, input: &[u8], flush: FlushCompress) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 64);
    let start = c.total_in();
    loop {
        let done = (c.total_in() - start) as usize;
        let before_out = c.total_out();
        match c.compress_vec(&input[done..], &mut out, flush) {
            Ok(Status::StreamEnd) => break,
            Ok(_) => {
                let consumed = (c.total_in() - start) as usize == input.len();
                if out.len() < out.capacity() && consumed {
                    break;
                }
                if c.total_out() == before_out && out.len() < out.capacity() {
                    break;
                }
                out.reserve(out.capacity().max(64));
            }
            Err(_) => break,
        }
    }
    out
}

fn run_inflate(d: &mut Decompress, input: &[u8]) -> mlua::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 + 64);
    let start = d.total_in();
    loop {
        let done = (d.total_in() - start) as usize;
        match d.decompress_vec(&input[done..], &mut out, FlushDecompress::None) {
            Ok(Status::StreamEnd) => break,
            Ok(_) => {
                if (d.total_in() - start) as usize == input.len() && out.len() < out.capacity() {
                    break;
                }
                if out.len() == out.capacity() {
                    out.reserve(out.capacity().max(64));
                } else if (d.total_in() - start) as usize == done {
                    break;
                }
            }
            Err(_) => {
                return Err(mlua::Error::runtime(format!(
                    "failed to decompress [{}]",
                    Z_DATA_ERROR as i64
                )));
            }
        }
    }
    Ok(out)
}

impl UserData for ZStream {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let kind = if this.deflate { "deflate" } else { "inflate" };
            Ok(format!("zlib {kind} stream ({:p})", this as *const ZStream))
        });
        m.add_method_mut("compress", |lua, this, s: mlua::LuaString| {
            let data = s.as_bytes();
            this.adler = adler32(this.adler, &data);
            let out = match this.kind.as_mut() {
                Some(StreamKind::Deflate(c)) => run_deflate(c, &data, FlushCompress::None),
                Some(StreamKind::GzipDeflate(buf, _)) => {
                    buf.extend_from_slice(&data);
                    Vec::new()
                }
                _ => return Err(mlua::Error::runtime(INVALID)),
            };
            lua.create_string(&out)
        });
        m.add_method_mut("decompress", |lua, this, s: mlua::LuaString| {
            let data = s.as_bytes();
            let out = match this.kind.as_mut() {
                Some(StreamKind::Inflate(d, _)) => run_inflate(d, &data)?,
                Some(StreamKind::Buffered(buf, wrap, given)) => {
                    buf.extend_from_slice(&data);
                    let (all, status) = inflate_all(buf, *wrap);
                    if status == Z_DATA_ERROR {
                        return Err(mlua::Error::runtime("failed to decompress [-3]"));
                    }
                    let new = all.get(*given..).unwrap_or_default().to_vec();
                    *given = all.len();
                    new
                }
                _ => return Err(mlua::Error::runtime(INVALID)),
            };
            this.adler = adler32(this.adler, &out);
            lua.create_string(&out)
        });
        m.add_method_mut("flush", |lua, this, _mode: Option<i64>| {
            let out = match this.kind.as_mut() {
                Some(StreamKind::Deflate(c)) => run_deflate(c, &[], FlushCompress::Finish),
                Some(StreamKind::GzipDeflate(buf, level)) => {
                    let out = deflate_all(buf, *level, Wrap::Gzip);
                    buf.clear();
                    out
                }
                Some(_) => Vec::new(),
                None => return Err(mlua::Error::runtime(INVALID)),
            };
            lua.create_string(&out)
        });
        m.add_method("adler", |_, this, ()| {
            if this.kind.is_none() {
                return Err(mlua::Error::runtime(INVALID));
            }
            Ok(f64::from(this.adler))
        });
        m.add_method_mut("reset", |_, this, ()| {
            match this.kind.as_mut() {
                Some(StreamKind::Deflate(c)) => c.reset(),
                Some(StreamKind::Inflate(d, zlib)) => d.reset(*zlib),
                Some(StreamKind::GzipDeflate(buf, _)) => buf.clear(),
                Some(StreamKind::Buffered(buf, _, given)) => {
                    buf.clear();
                    *given = 0;
                }
                None => return Err(mlua::Error::runtime(INVALID)),
            }
            this.adler = 1;
            Ok(0.0)
        });
        m.add_method_mut("close", |_, this, ()| {
            if this.kind.take().is_none() {
                return Err(mlua::Error::runtime(INVALID));
            }
            Ok(())
        });
    }
}

/// Installs `zlib`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "compress",
        lua.create_function(
            |lua,
             (s, level, _method, bits): (
                mlua::LuaString,
                Option<i64>,
                Option<i64>,
                Option<i64>,
            )| {
                let Some(level) = level_of(level) else {
                    return Ok((Value::Nil, Z_STREAM_ERROR));
                };
                let out = deflate_all(&s.as_bytes(), level, wrap_of(bits.unwrap_or(15)));
                Ok((Value::String(lua.create_string(&out)?), Z_STREAM_END))
            },
        )?,
    )?;
    t.set(
        "decompress",
        lua.create_function(|lua, (s, bits): (mlua::LuaString, Option<i64>)| {
            let (out, status) = inflate_all(&s.as_bytes(), wrap_of(bits.unwrap_or(15)));
            Ok((lua.create_string(&out)?, status))
        })?,
    )?;
    t.set(
        "crc32",
        lua.create_function(|_, (crc, s): (Option<f64>, Option<mlua::LuaString>)| {
            Ok(match (crc, s) {
                (Some(c), Some(s)) => f64::from(crc32(c as u32, &s.as_bytes())),
                _ => 0.0,
            })
        })?,
    )?;
    t.set(
        "adler32",
        lua.create_function(|_, (adler, s): (Option<f64>, Option<mlua::LuaString>)| {
            Ok(match (adler, s) {
                (Some(a), Some(s)) => f64::from(adler32(a as u32, &s.as_bytes())),
                _ => 1.0,
            })
        })?,
    )?;
    t.set(
        "compressobj",
        lua.create_function(
            |_, (level, _method, bits): (Option<i64>, Option<i64>, Option<i64>)| {
                let level = level_of(level).unwrap_or_default();
                let kind = match wrap_of(bits.unwrap_or(15)) {
                    Wrap::Gzip | Wrap::Auto => StreamKind::GzipDeflate(Vec::new(), level),
                    w => StreamKind::Deflate(Compress::new(level, w == Wrap::Zlib)),
                };
                Ok(ZStream {
                    kind: Some(kind),
                    adler: 1,
                    deflate: true,
                })
            },
        )?,
    )?;
    t.set(
        "decompressobj",
        lua.create_function(|_, bits: Option<i64>| {
            let kind = match wrap_of(bits.unwrap_or(15)) {
                w @ (Wrap::Gzip | Wrap::Auto) => StreamKind::Buffered(Vec::new(), w, 0),
                w => StreamKind::Inflate(Decompress::new(w == Wrap::Zlib), w == Wrap::Zlib),
            };
            Ok(ZStream {
                kind: Some(kind),
                adler: 1,
                deflate: false,
            })
        })?,
    )?;
    t.set("version", lua.create_function(|_, ()| Ok("1.3.1"))?)?;
    lua.globals().set("zlib", t.clone())?;
    // The argument errors LuaTeX raises, worded as observed (raised from
    // Lua so that `pcall` returns them as plain strings).
    lua.load(ARG_CHECKS).set_name("=[zlib]").call::<()>(t)
}

const ARG_CHECKS: &str = "local zlib = ...
local function bad(n, f, want, v)
  error(('bad argument #%d to %s (%s expected, got %s)'):format(n, f, want,
    v == nil and 'no value' or type(v)), 0)
end
local compress, decompress, crc32, adler32 = zlib.compress, zlib.decompress, zlib.crc32, zlib.adler32
local function str(v) return type(v) == 'string' or type(v) == 'number' end
function zlib.compress(s, ...)
  if not str(s) then bad(1, \"'zlib.compress'\", 'string', s) end
  return compress(s, ...)
end
function zlib.decompress(s, ...)
  if not str(s) then bad(1, \"'zlib.decompress'\", 'string', s) end
  return decompress(s, ...)
end
local function checksum(raw, name)
  local f = \"'zlib.\" .. name .. \"'\"
  return function(...)
    if select('#', ...) == 0 then return raw() end
    local c, s = ...
    if tonumber(c) == nil then bad(1, f, 'number', c) end
    if not str(s) then bad(2, f, 'string', s) end
    return raw(c, s)
  end
end
zlib.crc32 = checksum(crc32, 'crc32')
zlib.adler32 = checksum(adler32, 'adler32')
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_observed_values() {
        // Observed with LuaTeX: crc32(0, "hello"), adler32(1, "hello"),
        // adler32(0, "hello").
        assert_eq!(crc32(0, b"hello"), 907060870);
        assert_eq!(crc32(crc32(0, b"hel"), b"lo"), 907060870);
        assert_eq!(adler32(1, b"hello"), 103547413);
        assert_eq!(adler32(0, b"hello"), 103219732);
    }

    #[test]
    fn round_trips() {
        let long = b"hello ".repeat(40);
        let c = deflate_all(&long, Compression::default(), Wrap::Zlib);
        assert_eq!(inflate_all(&c, Wrap::Zlib), (long.clone(), Z_STREAM_END));
        let s = b"hello hello hello hello";
        for (bits, w) in [(15, Wrap::Zlib), (-15, Wrap::Raw), (31, Wrap::Gzip)] {
            let c = deflate_all(s, Compression::default(), w);
            assert_eq!(inflate_all(&c, wrap_of(bits)), (s.to_vec(), Z_STREAM_END));
            assert_eq!(
                inflate_all(&c, Wrap::Auto).1,
                if w == Wrap::Raw {
                    Z_DATA_ERROR
                } else {
                    Z_STREAM_END
                }
            );
        }
        assert_eq!(
            inflate_all(b"garbage", Wrap::Zlib),
            (Vec::new(), Z_DATA_ERROR)
        );
        assert_eq!(inflate_all(b"", Wrap::Zlib).1, Z_BUF_ERROR);
        let c = deflate_all(s, Compression::default(), Wrap::Zlib);
        assert_eq!(inflate_all(&c[..8], Wrap::Zlib).1, Z_BUF_ERROR);
    }
}
