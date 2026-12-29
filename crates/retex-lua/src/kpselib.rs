//! The `kpse` library (LuaTeX manual §10.7) and the `require` searcher that
//! finds Lua modules through kpathsea.

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value};
use retex_kpath::{Access, FileFormat};

use crate::with_engine;

/// Maps kpathsea format names to [`FileFormat`].
pub fn format_by_name(s: &str) -> Option<FileFormat> {
    Some(match s {
        "tex" => FileFormat::Tex,
        "other text files" => FileFormat::Text,
        "lua" => FileFormat::Lua,
        "opentype fonts" => FileFormat::OpenType,
        "truetype fonts" => FileFormat::TrueType,
        "type1 fonts" => FileFormat::Type1,
        "tfm" => FileFormat::Tfm,
        "map" => FileFormat::Map,
        "enc files" | "enc" => FileFormat::Enc,
        "vf" => FileFormat::Vf,
        "fmt" => FileFormat::Fmt,
        "bib" => FileFormat::Bib,
        "bst" => FileFormat::Bst,
        "ist" => FileFormat::Ist,
        "graphic/figure" => FileFormat::Pict,
        "PostScript header" => FileFormat::PsHeader,
        "mp" => FileFormat::Mp,
        _ => return None,
    })
}

/// The format of a file called `name`, from its suffix; TeX's otherwise.
fn format_of(name: &str) -> FileFormat {
    const FORMATS: [FileFormat; 14] = [
        FileFormat::Lua,
        FileFormat::OpenType,
        FileFormat::TrueType,
        FileFormat::Type1,
        FileFormat::Tfm,
        FileFormat::Vf,
        FileFormat::Map,
        FileFormat::Enc,
        FileFormat::Fmt,
        FileFormat::Bib,
        FileFormat::Bst,
        FileFormat::Ist,
        FileFormat::PsHeader,
        FileFormat::Mp,
    ];
    let fits = |f: &&FileFormat| f.info().suffixes.iter().any(|s| name.ends_with(s));
    FORMATS
        .iter()
        .find(fits)
        .copied()
        .unwrap_or(FileFormat::Tex)
}

/// `kpse.lookup(name, options)`: the files `kpsewhich` with these options
/// finds. The options are `format` (otherwise it follows from the suffix),
/// `path`, `all` and `subdir`, a directory or a list of them that the
/// files must be in; the options about bitmap fonts have no effect.
fn lookup(lua: &Lua, (name, options): (String, Option<mlua::Table>)) -> mlua::Result<MultiValue> {
    let option = |key: &str| match &options {
        Some(t) => t.get::<Value>(key),
        None => Ok(Value::Nil),
    };
    let text = |v: &Value| v.as_string().map(|s| s.to_string_lossy());
    let format = match text(&option("format")?) {
        Some(f) => format_by_name(&f)
            .ok_or_else(|| mlua::Error::runtime(format!("kpse.lookup: invalid option '{f}'")))?,
        None => format_of(&name),
    };
    let path = text(&option("path")?);
    let subdirs: Vec<String> = match option("subdir")? {
        Value::Table(t) => t.sequence_values().collect::<mlua::Result<_>>()?,
        v => text(&v).into_iter().collect(),
    };
    let all = option("all")?.as_boolean() == Some(true);
    if path.is_none() && subdirs.is_empty() && !all {
        return match find(lua, &name, format)? {
            Some(p) => p.into_lua_multi(lua),
            None => Value::Nil.into_lua_multi(lua),
        };
    }
    let found = with_engine(lua, |e| {
        e.kpse.as_ref().map_or(Vec::new(), |k| {
            k.borrow_mut().find_all(&name, format, path.as_deref())
        })
    })?;
    let mut found: Vec<String> = found
        .iter()
        .filter(|p| {
            let dir = p.parent().unwrap_or(std::path::Path::new(""));
            subdirs.is_empty() || subdirs.iter().any(|s| dir.ends_with(s))
        })
        .map(|p| retex_kpath::kpse_path(p))
        .collect();
    if !all {
        found.truncate(1);
    }
    if found.is_empty() {
        return Value::Nil.into_lua_multi(lua);
    }
    mlua::Variadic::from_iter(found).into_lua_multi(lua)
}

fn find(lua: &Lua, name: &str, fmt: FileFormat) -> mlua::Result<Option<String>> {
    with_engine(lua, |e| {
        // Files the job wrote are in the output directory (as for TeX's
        // own file lookup), with the format's suffixes as in the search
        // path (observed: `kpse.find_file("y")` finds `y.tex` there).
        let in_output = e
            .files
            .output_dir
            .as_ref()
            .filter(|_| std::path::Path::new(name).is_relative())
            .and_then(|d| {
                retex_kpath::candidate_names(name, fmt)
                    .into_iter()
                    .map(|c| d.join(c))
                    .find(|p| p.is_file())
            });
        let found = in_output.or_else(|| {
            e.kpse
                .as_ref()
                .and_then(|k| k.borrow_mut().find_file(name, fmt))
        });
        // The pass driver must see job files appear or change.
        e.record_probe(name, found.as_deref());
        if found.is_none() {
            e.record_missing(name);
        }
        found.map(|p| p.to_string_lossy().into_owned())
    })
}

/// `io.open` and `io.lines` check names as LuaTeX's do when it typesets
/// (observed): a name refused by the extended `openout_any` check (modes
/// with `w`, `a` or `+`) or `openin_any` check (reading) is not opened, and
/// `io.lines` then raises an error whose value is nil. `io.open` returns
/// a single nil when it fails, refused or not, without the message and
/// error number of standard Lua.
const CHECKED_IO: &str = r#"
local record = ...
local find, open, lines = string.find, io.open, io.lines
local out_ok, in_ok = kpse.out_name_ok_silent_extended, kpse.in_name_ok_silent_extended
function io.open(name, mode)
  local writes = type(mode) == "string" and find(mode, "[wa+]") ~= nil
  if type(name) == "string" then
    if writes then
      if not out_ok(name) then return nil end
    elseif not in_ok(name) then
      return nil
    end
  end
  local f = open(name, mode)
  if f then
    record(name, writes)
    return f
  end
  return nil
end
function io.lines(name, ...)
  if type(name) == "string" and not in_ok(name) then error() end
  if type(name) == "string" then record(name, false) end
  return lines(name, ...)
end
local dofile0, loadfile0 = dofile, loadfile
function dofile(name)
  if type(name) == "string" then record(name, false) end
  return dofile0(name)
end
function loadfile(name, ...)
  if type(name) == "string" then record(name, false) end
  return loadfile0(name, ...)
end
"#;

/// Makes `io.open` and `io.lines` check file names (see [`CHECKED_IO`]).
pub fn check_io_names(lua: &Lua) -> mlua::Result<()> {
    // What Lua code reads and writes itself is kept for the record of the
    // build (retex-cli's `uptodate.rs`).
    let record = lua.create_function(|lua, (name, writes): (mlua::LuaString, bool)| {
        let path = std::path::PathBuf::from(name.to_string_lossy());
        with_engine(lua, |e| {
            let list = if writes {
                &mut e.files.lua_written
            } else {
                &mut e.files.lua_read
            };
            if !list.contains(&path) {
                list.push(path);
            }
        })
    })?;
    lua.load(CHECKED_IO)
        .set_name("=[retex io checks]")
        .call(record)
}

/// Installs `kpse` and the kpathsea-based `require` searcher.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "find_file",
        lua.create_function(|lua, args: MultiValue| {
            let mut it = args.into_iter();
            let name = match it.next() {
                Some(Value::String(s)) => s.to_str()?.to_owned(),
                _ => return Ok(Value::Nil),
            };
            let fmt = match it.next() {
                Some(Value::String(s)) => format_by_name(&s.to_str()?).unwrap_or(FileFormat::Tex),
                _ => FileFormat::Tex,
            };
            match find(lua, &name, fmt)? {
                Some(p) => Ok(Value::String(lua.create_string(&p)?)),
                None => {
                    with_engine(lua, |e| e.record_absent_file(&name))?;
                    Ok(Value::Nil)
                }
            }
        })?,
    )?;
    t.set("lookup", lua.create_function(lookup)?)?;
    // The recorder (LuaTeX manual §10.7.2): a file a callback read is a
    // dependency of the job, for `--watch` and `-recorder`.
    t.set(
        "record_input_file",
        lua.create_function(|lua, name: String| {
            with_engine(lua, |e| {
                let p = std::path::PathBuf::from(name);
                if !e.files.watched.contains(&p) {
                    e.files.watched.push(p);
                }
            })
        })?,
    )?;
    t.set(
        "record_output_file",
        lua.create_function(|_, _name: String| Ok(()))?,
    )?;
    t.set(
        "var_value",
        lua.create_function(|lua, name: String| {
            with_engine(lua, |e| {
                e.kpse.as_ref().and_then(|k| k.borrow().var_value(&name))
            })
        })?,
    )?;
    t.set(
        "expand_var",
        lua.create_function(|lua, s: String| {
            let name = s.trim_start_matches('$').to_owned();
            with_engine(lua, |e| {
                e.kpse
                    .as_ref()
                    .and_then(|k| k.borrow().var_value(&name))
                    .unwrap_or_default()
            })
        })?,
    )?;
    t.set(
        "show_path",
        lua.create_function(|lua, fmt: String| {
            let f = format_by_name(&fmt).unwrap_or(FileFormat::Tex);
            with_engine(lua, |e| {
                e.kpse
                    .as_ref()
                    .map(|k| k.borrow_mut().search_path(f).join(":"))
                    .unwrap_or_default()
            })
        })?,
    )?;
    // The name checks of `openin_any` and `openout_any`; the plain ones
    // print kpathsea's warning when they refuse a name.
    for (field, access, extended) in [
        ("in_name_ok", Access::Read, false),
        ("out_name_ok", Access::Write, false),
        ("in_name_ok_silent_extended", Access::Read, true),
        ("out_name_ok_silent_extended", Access::Write, true),
    ] {
        t.set(
            field,
            lua.create_function(move |lua, name: String| {
                with_engine(lua, |e| {
                    if extended {
                        e.kpse
                            .as_ref()
                            .is_none_or(|k| k.borrow().name_ok(&name, access, true).is_ok())
                    } else {
                        e.name_ok(&name, access)
                    }
                })
            })?,
        )?;
    }
    t.set(
        "set_program_name",
        lua.create_function(|_, _a: MultiValue| Ok(()))?,
    )?;
    t.set(
        "version",
        lua.create_function(|lua, ()| {
            Ok(with_engine(lua, |e| e.kpathsea_version()).unwrap_or("kpathsea version 6.4.1"))
        })?,
    )?;
    lua.globals().set("kpse", t)?;
    // `kpse.new(prog, progname)`: an instance whose methods are the
    // library's functions (luamplib finds MetaPost files through one).
    // The program name does not change the search here.
    lua.load(
        r#"
        local kpse = kpse
        function kpse.new()
          local o = {}
          for k, f in pairs(kpse) do
            if type(f) == "function" and k ~= "new" then
              o[k] = function(_, ...) return f(...) end
            end
          end
          return o
        end
        "#,
    )
    .set_name("=[kpse.new]")
    .exec()?;

    // A searcher for `require` that uses kpathsea (inserted after the
    // preload searcher, as LuaTeX does).
    let package: Table = lua.globals().get("package")?;
    let searchers: Table = package.get("searchers")?;
    let searcher = lua.create_function(|lua, name: String| {
        let file = name.replace('.', "/");
        let found = find(lua, &file, FileFormat::Lua)?.or(find(lua, &name, FileFormat::Lua)?);
        match found {
            Some(path) => {
                let mut code = std::fs::read(&path).map_err(mlua::Error::external)?;
                // Like `luaL_loadfile`, ignore a first line starting with
                // `#` (keeping its newline, for line numbers).
                if code.first() == Some(&b'#') {
                    let end = code.iter().position(|&b| b == b'\n').unwrap_or(code.len());
                    code.drain(..end);
                }
                let chunk_name = format!("@{path}");
                let f = lua
                    .load(&*crate::names::ascii_names(&code))
                    .set_name(chunk_name)
                    .into_function()?;
                Ok(MultiValue::from_iter([
                    Value::Function(f),
                    Value::String(lua.create_string(&path)?),
                ]))
            }
            None => Ok(MultiValue::from_iter([Value::String(lua.create_string(
                format!("\n\t[kpse lua searcher] file not found: '{name}'"),
            )?)])),
        }
    })?;
    let n = searchers.raw_len();
    // Shift entries 2..n up by one and insert at position 2.
    for i in (2..=n).rev() {
        let v: Value = searchers.raw_get(i)?;
        searchers.raw_set(i + 1, v)?;
    }
    searchers.raw_set(2, searcher)?;
    Ok(())
}
