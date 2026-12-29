//! The `pdfe` library of LuaTeX: reading PDF files from Lua (newpax,
//! rpgicons, show-pdf-tags).
//!
//! The functions are those the LuaTeX manual describes; the details were
//! observed with `luatex -ini` (TeX Live 2025):
//!
//! * A function given an object of the wrong kind warns and returns
//!   nothing; for a key that is not there it only returns nothing.
//! * `getinteger`, `getstring`... follow references; `getfromdictionary`,
//!   `getfromarray` and the tables of `dictionarytotable` and
//!   `arraytotable` do not. They describe a value as its type (1 null, 2
//!   boolean, 3 integer, 4 number, 5 name, 6 string, 7 array, 8
//!   dictionary, 9 stream, 10 reference), the value, and for some types a
//!   third value: whether a string is hexadecimal, the size of an array or
//!   dictionary, the number of the object referred to.
//! * `getinteger(array, i)` and its like count from 0, `getfromarray` and
//!   `array[i]` from 1.
//! * Strings come as written in the file, without delimiters, unless
//!   decoding is asked for; `getstring(..., false)` also tells whether the
//!   string is hexadecimal.
//! * `readfromstream` gives the whole stream at once, then empty strings.
//!
//! LuaTeX crashes when a closed document is used; here it is like an
//! object of the wrong kind. `pdfe.new` does not take a third argument
//! (the name of a stream for the `img` library).

use std::rc::Rc;

use mlua::{AnyUserData, FromLua, IntoLua, IntoLuaMulti, Lua, MetaMethod, MultiValue, Table};
use mlua::{UserData, UserDataMethods, Value};
use retex_pdf_reader::{Dict, Object, PdfFile, Stream, string};

use crate::with_engine;

type File = Rc<PdfFile>;

/// `pdfe`: a document, until it is closed.
struct Document(Option<File>);
/// `pdfe.dictionary`.
#[derive(Clone)]
struct Dictionary(File, Rc<Dict>);
/// `pdfe.array`.
#[derive(Clone)]
struct Array(File, Rc<Vec<Object>>);
/// `pdfe.stream`, with the data `openstream` left to read.
struct PdfStream(File, Rc<Stream>, Option<Vec<u8>>);
/// `pdfe.reference`.
struct Reference(File, u32);

/// No value.
fn nothing() -> MultiValue {
    MultiValue::new()
}

/// Warns that a function did not get an object of kind `kind`; no value.
fn expected(lua: &Lua, kind: &str) -> mlua::Result<MultiValue> {
    warn(lua, &format!("lua <pdfe {kind}> expected"))
}

fn warn(lua: &Lua, text: &str) -> mlua::Result<MultiValue> {
    with_engine(lua, |e| e.luatex_warning("pdfe lib", text))?;
    Ok(nothing())
}

/// A name or key without its `#xx` escapes.
fn name_bytes(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = |k: usize| raw.get(i + k).and_then(|&c| (c as char).to_digit(16));
        match (raw[i], hex(1), hex(2)) {
            (b'#', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// A string as written, without its delimiters, and whether it is
/// hexadecimal.
fn raw_string(raw: &[u8]) -> (&[u8], bool) {
    let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or_default();
    (inner, raw.first() == Some(&b'<'))
}

fn dictionary(lua: &Lua, file: &File, d: &Dict) -> mlua::Result<Value> {
    Dictionary(file.clone(), Rc::new(d.clone())).into_lua(lua)
}

fn array(lua: &Lua, file: &File, a: &[Object]) -> mlua::Result<Value> {
    Array(file.clone(), Rc::new(a.to_vec())).into_lua(lua)
}

fn stream(lua: &Lua, file: &File, s: &Rc<Stream>) -> mlua::Result<Value> {
    PdfStream(file.clone(), s.clone(), None).into_lua(lua)
}

/// A real number: always a Lua float.
fn number(x: f64) -> Value {
    Value::Number(x)
}

/// The type of `o`, its value and what else describes it.
fn describe(lua: &Lua, file: &File, o: &Object) -> mlua::Result<Vec<Value>> {
    let int = |n: usize| Value::Integer(n as i64);
    Ok(match o {
        Object::Null => vec![int(1), Value::Nil],
        Object::Bool(b) => vec![int(2), Value::Boolean(*b)],
        Object::Int(i) => vec![int(3), Value::Integer(*i)],
        Object::Real(r) => vec![int(4), number(*r)],
        Object::Name(n) => vec![int(5), lua.create_string(name_bytes(n))?.into_lua(lua)?],
        Object::String(s) => {
            let (text, hex) = raw_string(s);
            let text = lua.create_string(text)?.into_lua(lua)?;
            vec![int(6), text, Value::Boolean(hex)]
        }
        Object::Array(a) => vec![int(7), array(lua, file, a)?, int(a.len())],
        Object::Dict(d) => vec![int(8), dictionary(lua, file, d)?, int(d.0.len())],
        Object::Stream(s) => vec![
            int(9),
            stream(lua, file, s)?,
            dictionary(lua, file, &s.dict)?,
            int(s.dict.0.len()),
        ],
        Object::Ref(n, _) => vec![
            int(10),
            Reference(file.clone(), *n).into_lua(lua)?,
            Value::Integer(i64::from(*n)),
        ],
    })
}

/// The value of `o`, references followed, as `dictionary.Key` gives it.
fn plain(lua: &Lua, file: &File, o: &Object) -> mlua::Result<Value> {
    let Some(o) = file.resolve(o) else {
        return Ok(Value::Nil);
    };
    let value = describe(lua, file, &o)?.into_iter().nth(1);
    Ok(value.unwrap_or(Value::Nil))
}

/// Entry `i` (from 1) of `list`.
fn nth<T>(list: &[T], i: i64) -> Option<&T> {
    list.get(usize::try_from(i).ok()?.checked_sub(1)?)
}

/// The integer a Lua value is, if it is one.
fn index_of(v: &Value) -> Option<i64> {
    match v {
        Value::Integer(i) => Some(*i),
        Value::Number(x) if x.fract() == 0.0 => Some(*x as i64),
        _ => None,
    }
}

/// Entry `key` (decoded) of `d`.
fn entry<'a>(d: &'a Dict, key: &[u8]) -> Option<&'a Object> {
    d.get(key).or_else(|| {
        let mut entries = d.0.iter();
        entries.find(|(k, _)| name_bytes(k) == key).map(|(_, o)| o)
    })
}

/// The object at `key` of the dictionary or array `container` (an array's
/// indices count from 0), references followed, with its file.
fn lookup(container: &Value, key: &Value) -> Option<(File, Rc<Object>)> {
    let ud = container.as_userdata()?;
    if let Ok(d) = ud.borrow::<Dictionary>() {
        let Value::String(k) = key else { return None };
        let o = entry(&d.1, &k.as_bytes())?;
        return Some((d.0.clone(), d.0.resolve(o)?));
    }
    let a = ud.borrow::<Array>().ok()?;
    let o = a.1.get(usize::try_from(index_of(key)?).ok()?)?;
    Some((a.0.clone(), a.0.resolve(o)?))
}

/// The document `v` is, if it is open.
fn document(v: &Value) -> Option<File> {
    v.as_userdata()?.borrow::<Document>().ok()?.0.clone()
}

/// The dictionary at `key` of the trailer.
fn trailer_entry(lua: &Lua, file: &File, key: &[u8]) -> mlua::Result<Value> {
    let o = file.trailer().get(key).and_then(|o| file.resolve(o));
    match o.as_deref() {
        Some(Object::Dict(d)) => dictionary(lua, file, d),
        _ => Ok(Value::Nil),
    }
}

/// The dictionaries of the pages.
fn pages(lua: &Lua, file: &File) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for n in 1..=file.page_count() {
        if let Ok(p) = file.page(n) {
            t.push(dictionary(lua, file, &p.dict)?)?;
        }
    }
    Ok(t)
}

/// The data of stream `s`, decoded or as stored.
fn stream_bytes(file: &PdfFile, s: &Stream, decode: bool) -> Vec<u8> {
    if decode && let Ok(data) = file.decode_stream(s) {
        return data;
    }
    file.stream_data(s).to_vec()
}

/// The decoded data of a stream or of an array of streams, for
/// `pdfscanner`; the array may be a Lua table.
pub(crate) fn content(v: &Value) -> Option<Vec<u8>> {
    let join = |parts: Vec<Vec<u8>>| parts.join(&b'\n');
    match v {
        Value::Table(t) => t
            .sequence_values::<Value>()
            .map(|v| content(&v.ok()?))
            .collect::<Option<_>>()
            .map(join),
        Value::UserData(u) => {
            if let Ok(s) = u.borrow::<PdfStream>() {
                return Some(stream_bytes(&s.0, &s.1, true));
            }
            if let Ok(r) = u.borrow::<Reference>() {
                return r.0.get(r.1).and_then(|o| object_content(&r.0, &o));
            }
            let a = u.borrow::<Array>().ok()?;
            let parts = a.1.iter().map(|o| object_content(&a.0, o));
            parts.collect::<Option<_>>().map(join)
        }
        _ => None,
    }
}

/// The decoded data of `o`, a stream or a reference to one.
fn object_content(file: &PdfFile, o: &Object) -> Option<Vec<u8>> {
    match &*file.resolve(o)? {
        Object::Stream(s) => Some(stream_bytes(file, s, true)),
        _ => None,
    }
}

/// A string and its length, as the functions that read streams return.
fn data_and_length(lua: &Lua, data: &[u8]) -> mlua::Result<MultiValue> {
    (lua.create_string(data)?, data.len() as i64).into_lua_multi(lua)
}

/// Entry `key` of `d`, by name (its description) or by position (its name
/// before that).
fn from_dict(lua: &Lua, file: &File, d: &Dict, key: &Value) -> mlua::Result<MultiValue> {
    if let Value::String(k) = key {
        return match entry(d, &k.as_bytes()) {
            Some(o) => Ok(MultiValue::from_iter(describe(lua, file, o)?)),
            None => Ok(nothing()),
        };
    }
    let Some((k, o)) = index_of(key).and_then(|i| nth(&d.0, i)) else {
        return Ok(nothing());
    };
    let mut out = vec![lua.create_string(name_bytes(k))?.into_lua(lua)?];
    out.extend(describe(lua, file, o)?);
    Ok(MultiValue::from_iter(out))
}

/// `dictionary.Key` or `dictionary[i]`.
fn index_dict(lua: &Lua, file: &File, d: &Dict, key: &Value) -> mlua::Result<Value> {
    let o = match key {
        Value::String(k) => entry(d, &k.as_bytes()),
        _ => index_of(key).and_then(|i| nth(&d.0, i)).map(|(_, o)| o),
    };
    o.map_or(Ok(Value::Nil), |o| plain(lua, file, o))
}

/// The metamethod `tostring` of kind `name`.
fn add_tostring<T: UserData + 'static, M: UserDataMethods<T>>(m: &mut M, name: &'static str) {
    m.add_meta_method(MetaMethod::ToString, move |_, this, ()| {
        Ok(format!("<{name} {:p}>", this as *const T))
    });
}

impl UserData for Document {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        add_tostring(m, "pdfe");
        m.add_meta_method(MetaMethod::Index, |lua, this, key: Value| {
            let (Some(file), Value::String(key)) = (&this.0, &key) else {
                return Ok(Value::Nil);
            };
            match key.as_bytes().to_ascii_lowercase().as_slice() {
                b"catalog" => trailer_entry(lua, file, b"Root"),
                b"info" => trailer_entry(lua, file, b"Info"),
                b"trailer" => dictionary(lua, file, file.trailer()),
                b"pages" => pages(lua, file)?.into_lua(lua),
                _ => Ok(Value::Nil),
            }
        });
    }
}

impl UserData for Dictionary {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        add_tostring(m, "pdfe.dictionary");
        m.add_meta_method(MetaMethod::Len, |_, this, ()| Ok(this.1.0.len()));
        m.add_meta_method(MetaMethod::Index, |lua, this, key: Value| {
            index_dict(lua, &this.0, &this.1, &key)
        });
    }
}

impl UserData for Array {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        add_tostring(m, "pdfe.array");
        m.add_meta_method(MetaMethod::Len, |_, this, ()| Ok(this.1.len()));
        m.add_meta_method(MetaMethod::Index, |lua, this, key: Value| {
            let o = index_of(&key).and_then(|i| nth(&this.1, i));
            o.map_or(Ok(Value::Nil), |o| plain(lua, &this.0, o))
        });
    }
}

impl UserData for PdfStream {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        add_tostring(m, "pdfe.stream");
        m.add_meta_method(MetaMethod::Len, |_, this, ()| Ok(this.1.dict.0.len()));
        m.add_meta_method(MetaMethod::Index, |lua, this, key: Value| {
            index_dict(lua, &this.0, &this.1.dict, &key)
        });
        m.add_meta_method(MetaMethod::Call, |lua, this, decode: Option<bool>| {
            data_and_length(
                lua,
                &stream_bytes(&this.0, &this.1, decode.unwrap_or(false)),
            )
        });
    }
}

impl UserData for Reference {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        add_tostring(m, "pdfe.reference");
    }
}

/// Sets `pdfe.<name>` to a function of an open document.
fn of_document<R: IntoLuaMulti>(
    lua: &Lua,
    t: &Table,
    name: &str,
    f: impl Fn(&Lua, &File) -> mlua::Result<R> + 'static,
) -> mlua::Result<()> {
    let call = move |lua: &Lua, v: Value| match document(&v) {
        Some(file) => f(lua, &file)?.into_lua_multi(lua),
        None => expected(lua, "document"),
    };
    t.set(name, lua.create_function(call)?)
}

/// No value for a key `lookup` did not find, with a warning if `container`
/// is not a userdata at all (observed).
fn not_found(lua: &Lua, container: &Value) -> mlua::Result<MultiValue> {
    match container {
        Value::UserData(_) => Ok(nothing()),
        _ => expected(lua, "array"),
    }
}

/// Sets `pdfe.<name>` to a function of the object at a key of a dictionary
/// or array; `f` returns `None` for an object of another kind.
fn of_entry(
    lua: &Lua,
    t: &Table,
    name: &str,
    f: impl Fn(&Lua, &File, &Object) -> mlua::Result<Option<Value>> + 'static,
) -> mlua::Result<()> {
    let call = move |lua: &Lua, (container, key): (Value, Value)| {
        let Some((file, o)) = lookup(&container, &key) else {
            return not_found(lua, &container);
        };
        let value = f(lua, &file, &o)?;
        Ok(value.map_or_else(nothing, |v| MultiValue::from_iter([v])))
    };
    t.set(name, lua.create_function(call)?)
}

/// Installs `pdfe`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    install_documents(lua, &t)?;
    install_entries(lua, &t)?;
    install_tables(lua, &t)?;
    install_streams(lua, &t)?;
    t.set(
        "type",
        lua.create_function(|lua, v: Value| match v.as_userdata().and_then(kind) {
            Some(name) => name.into_lua_multi(lua),
            None => Ok(nothing()),
        })?,
    )?;
    lua.globals().set("pdfe", t)
}

/// The name `pdfe.type` gives an object.
fn kind(ud: &AnyUserData) -> Option<&'static str> {
    Some(match () {
        () if ud.is::<Document>() => "pdfe",
        () if ud.is::<Dictionary>() => "pdfe.dictionary",
        () if ud.is::<Array>() => "pdfe.array",
        () if ud.is::<PdfStream>() => "pdfe.stream",
        () if ud.is::<Reference>() => "pdfe.reference",
        () => return None,
    })
}

/// Opening, closing and what concerns the whole document.
fn install_documents(lua: &Lua, t: &Table) -> mlua::Result<()> {
    let opened = |lua: &Lua, data: Option<Vec<u8>>| match data.map(PdfFile::from_vec) {
        Some(Ok(file)) => Document(Some(Rc::new(file))).into_lua_multi(lua),
        _ => Ok(nothing()),
    };
    t.set(
        "open",
        lua.create_function(move |lua, name: mlua::LuaString| {
            let path = std::path::PathBuf::from(name.to_string_lossy());
            opened(lua, with_engine(lua, |e| e.read_file_recorded(&path))?)
        })?,
    )?;
    t.set(
        "new",
        lua.create_function(move |lua, (data, len): (mlua::LuaString, i64)| {
            let data = data.as_bytes();
            let part = usize::try_from(len).ok().and_then(|n| data.get(..n));
            let file = opened(lua, part.map(<[u8]>::to_vec))?;
            match file.is_empty() {
                true => warn(lua, "no valid pdf mem stream"),
                false => Ok(file),
            }
        })?,
    )?;
    t.set(
        "close",
        lua.create_function(
            |lua, v: Value| match with_mut(&v, |d: &mut Document| d.0 = None) {
                Some(()) => Ok(nothing()),
                None => expected(lua, "document"),
            },
        )?,
    )?;
    // Files that need a password are not opened at all.
    of_document(lua, t, "getstatus", |_, _| Ok(0))?;
    of_document(lua, t, "unencrypt", |_, _| Ok(0))?;
    of_document(lua, t, "getversion", |_, f| Ok(f.version()))?;
    of_document(lua, t, "getsize", |_, f| Ok(f.data().len()))?;
    of_document(lua, t, "getmemoryusage", |_, f| {
        Ok((f.data().len(), f.data().len()))
    })?;
    of_document(lua, t, "getnofobjects", |_, f| Ok(f.object_count()))?;
    of_document(lua, t, "getnofpages", |_, f| Ok(f.page_count()))?;
    of_document(lua, t, "getcatalog", |lua, f| {
        trailer_entry(lua, f, b"Root")
    })?;
    of_document(lua, t, "getinfo", |lua, f| trailer_entry(lua, f, b"Info"))?;
    of_document(lua, t, "gettrailer", |lua, f| {
        dictionary(lua, f, f.trailer())
    })?;
    of_document(lua, t, "getpages", pages)?;
    of_document(lua, t, "pagestotable", |lua, f| {
        let t = lua.create_table()?;
        for n in 1..=f.page_count() {
            if let Ok(p) = f.page(n) {
                t.push((dictionary(lua, f, &p.dict)?, p.dict.0.len(), p.obj).into_table(lua)?)?;
            }
        }
        Ok(t)
    })?;
    t.set(
        "getpage",
        lua.create_function(|lua, (v, n): (Value, i64)| {
            let Some(f) = document(&v) else {
                return expected(lua, "document");
            };
            match u32::try_from(n).ok().and_then(|n| f.page(n).ok()) {
                Some(p) => Ok(MultiValue::from_iter([dictionary(lua, &f, &p.dict)?])),
                None => Ok(nothing()),
            }
        })?,
    )
}

trait IntoTable {
    fn into_table(self, lua: &Lua) -> mlua::Result<Table>;
}

impl<T: IntoLuaMulti> IntoTable for T {
    fn into_table(self, lua: &Lua) -> mlua::Result<Table> {
        lua.create_sequence_from(self.into_lua_multi(lua)?)
    }
}

/// The functions that give the value at a key.
fn install_entries(lua: &Lua, t: &Table) -> mlua::Result<()> {
    of_entry(lua, t, "getinteger", |_, _, o| {
        Ok(match o {
            Object::Int(i) => Some(Value::Integer(*i)),
            _ => None,
        })
    })?;
    of_entry(lua, t, "getnumber", |_, _, o| Ok(o.as_f64().map(number)))?;
    of_entry(lua, t, "getboolean", |_, _, o| {
        Ok(match o {
            Object::Bool(b) => Some(Value::Boolean(*b)),
            _ => None,
        })
    })?;
    of_entry(lua, t, "getname", |lua, _, o| {
        let Some(n) = o.as_name() else {
            return Ok(None);
        };
        Ok(Some(lua.create_string(name_bytes(n))?.into_lua(lua)?))
    })?;
    of_entry(lua, t, "getdictionary", |lua, f, o| match o {
        Object::Dict(d) => dictionary(lua, f, d).map(Some),
        _ => Ok(None),
    })?;
    of_entry(lua, t, "getarray", |lua, f, o| match o {
        Object::Array(a) => array(lua, f, a).map(Some),
        _ => Ok(None),
    })?;
    t.set(
        "getstream",
        lua.create_function(|lua, (container, key): (Value, Value)| {
            let Some((f, o)) = lookup(&container, &key) else {
                return not_found(lua, &container);
            };
            match &*o {
                Object::Stream(s) => {
                    (stream(lua, &f, s)?, dictionary(lua, &f, &s.dict)?).into_lua_multi(lua)
                }
                _ => Ok(nothing()),
            }
        })?,
    )?;
    t.set(
        "getstring",
        lua.create_function(
            |lua, (container, key, decode): (Value, Value, Option<bool>)| {
                let Some((_, o)) = lookup(&container, &key) else {
                    return not_found(lua, &container);
                };
                let Object::String(raw) = &*o else {
                    return Ok(nothing());
                };
                let (text, hex) = raw_string(raw);
                match decode {
                    Some(true) => lua.create_string(string::bytes(raw))?.into_lua_multi(lua),
                    Some(false) => (lua.create_string(text)?, hex).into_lua_multi(lua),
                    None => lua.create_string(text)?.into_lua_multi(lua),
                }
            },
        )?,
    )
}

/// The functions that describe entries, and the tables of all of them.
fn install_tables(lua: &Lua, t: &Table) -> mlua::Result<()> {
    of_kind(
        lua,
        t,
        "getfromdictionary",
        "dictionary",
        |lua, d: &Dictionary, key| from_dict(lua, &d.0, &d.1, &key),
    )?;
    of_kind(
        lua,
        t,
        "getfromstream",
        "stream",
        |lua, s: &PdfStream, key| from_dict(lua, &s.0, &s.1.dict, &key),
    )?;
    of_kind(lua, t, "getfromarray", "array", |lua, a: &Array, key| {
        let i = i64::from_lua(key, lua)?;
        match nth(&a.1, i) {
            Some(o) => Ok(MultiValue::from_iter(describe(lua, &a.0, o)?)),
            None => Ok(nothing()),
        }
    })?;
    of_kind(
        lua,
        t,
        "getfromreference",
        "reference",
        |lua, r: &Reference, _| match r.0.resolve(&Object::Ref(r.1, 0)) {
            Some(o) => Ok(MultiValue::from_iter(describe(lua, &r.0, &o)?)),
            None => Ok(nothing()),
        },
    )?;
    of_kind(
        lua,
        t,
        "dictionarytotable",
        "dictionary",
        |lua, d: &Dictionary, _| {
            let t = lua.create_table()?;
            for (k, o) in &d.1.0 {
                let e = lua.create_sequence_from(describe(lua, &d.0, o)?)?;
                t.set(lua.create_string(name_bytes(k))?, e)?;
            }
            t.into_lua_multi(lua)
        },
    )?;
    of_kind(lua, t, "arraytotable", "array", |lua, a: &Array, _| {
        let t = lua.create_table()?;
        for o in a.1.iter() {
            t.push(lua.create_sequence_from(describe(lua, &a.0, o)?)?)?;
        }
        t.into_lua_multi(lua)
    })?;
    // A box of a page, inherited or not, without fallback to another box.
    of_kind(
        lua,
        t,
        "getbox",
        "dictionary",
        |lua, d: &Dictionary, key| {
            let name = mlua::LuaString::from_lua(key, lua)?;
            match page_box(d, &name.as_bytes()) {
                Some(r) => lua.create_sequence_from(r.map(number))?.into_lua_multi(lua),
                None => Ok(nothing()),
            }
        },
    )
}

/// Sets `pdfe.<name>` to a function of an object of type `T` (called
/// `kind` in the warning about another) and a second argument.
fn of_kind<T: 'static>(
    lua: &Lua,
    t: &Table,
    name: &str,
    kind: &'static str,
    f: impl Fn(&Lua, &T, Value) -> mlua::Result<MultiValue> + 'static,
) -> mlua::Result<()> {
    let call = move |lua: &Lua, (v, key): (Value, Value)| match v
        .as_userdata()
        .and_then(|ud| ud.borrow::<T>().ok())
    {
        Some(x) => f(lua, &x, key),
        None => expected(lua, kind),
    };
    t.set(name, lua.create_function(call)?)
}

/// What `f` does with the `T` that `v` is, or `None`.
fn with_mut<T: 'static, R>(v: &Value, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    Some(f(&mut *v.as_userdata()?.borrow_mut::<T>().ok()?))
}

/// The numbers of box `name` of page dictionary `page` or of the nodes of
/// the page tree above it.
fn page_box(page: &Dictionary, name: &[u8]) -> Option<[f64; 4]> {
    let file = &page.0;
    let mut dict = page.1.clone();
    // The depth limit is for a tree with a loop.
    for _ in 0..64 {
        if let Some(o) = dict.get(name) {
            let o = file.resolve(o)?;
            let Object::Array(a) = &*o else { return None };
            let mut r = [0.0; 4];
            for (i, x) in r.iter_mut().enumerate() {
                *x = file.resolve(a.get(i)?)?.as_f64()?;
            }
            return (a.len() == 4).then_some(r);
        }
        let parent = file.resolve(dict.get(b"Parent")?)?;
        dict = Rc::new(parent.as_dict()?.clone());
    }
    None
}

/// The functions that read streams.
fn install_streams(lua: &Lua, t: &Table) -> mlua::Result<()> {
    let decode = |v: &Value| matches!(v, Value::Boolean(true));
    of_kind(
        lua,
        t,
        "readwholestream",
        "stream",
        move |lua, s: &PdfStream, d| data_and_length(lua, &stream_bytes(&s.0, &s.1, decode(&d))),
    )?;
    t.set(
        "openstream",
        lua.create_function(move |lua, (v, d): (Value, Value)| {
            let open = |s: &mut PdfStream| s.2 = Some(stream_bytes(&s.0, &s.1, decode(&d)));
            match with_mut(&v, open) {
                Some(()) => true.into_lua_multi(lua),
                None => expected(lua, "stream"),
            }
        })?,
    )?;
    t.set(
        "readfromstream",
        lua.create_function(|lua, v: Value| {
            let rest = |s: &mut PdfStream| s.2.as_mut().map(std::mem::take);
            match with_mut(&v, rest) {
                Some(Some(data)) => data_and_length(lua, &data),
                Some(None) => Ok(nothing()),
                None => expected(lua, "stream"),
            }
        })?,
    )?;
    t.set(
        "closestream",
        lua.create_function(
            |lua, v: Value| match with_mut(&v, |s: &mut PdfStream| s.2 = None) {
                Some(()) => Ok(nothing()),
                None => expected(lua, "stream"),
            },
        )?,
    )
}
