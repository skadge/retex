//! The `mplib` library (LuaTeX manual §11.2): MetaPost instances, run by
//! retex-mp in process.

use mlua::{
    AnyUserData, Function, Lua, MetaMethod, MultiValue, ObjectLike, Table, UserData,
    UserDataMethods, Value,
};
use retex_mp::export::{Color, Figure, GrKnot, GrObject, GrPath};
use retex_mp::files::{FILETYPE_TEXT, Host};
use retex_mp::number::Mode;
use retex_mp::{Mp, Options, RunResult};

/// The registry key of the function through which a running script reads
/// its instance's variables.
const READER: &str = "retex.mplib.reader";

/// The callbacks of `mplib.new`.
struct LuaHost {
    lua: mlua::WeakLua,
    find_file: Option<Function>,
    make_text: Option<Function>,
    run_script: Option<Function>,
}

/// The file type names `find_file` gets; text files get their number.
fn file_type(lua: &Lua, ftype: i32) -> mlua::Result<Value> {
    let name = match ftype {
        2 => "mp",
        3 => "log",
        4 => "ps",
        5 => "png",
        6 => "mem",
        7 => "tfm",
        8 => "map",
        9 => "pfb",
        10 => "enc",
        t if t >= FILETYPE_TEXT => return Ok(Value::Integer((t - FILETYPE_TEXT).into())),
        _ => "",
    };
    Ok(Value::String(lua.create_string(name)?))
}

/// Prints a warning on the terminal, as `print` does.
fn warn(lua: &Lua, msg: &str) {
    if let Ok(print) = lua.globals().get::<Function>("print") {
        let _ = print.call::<()>(msg);
    }
}

/// What a script returns, as MetaPost input: strings and numbers (in
/// Lua's conversion); anything else gives nothing.
fn script_result(lua: &Lua, r: mlua::Result<Value>) -> Option<Vec<u8>> {
    match r {
        Ok(v @ (Value::String(_) | Value::Integer(_) | Value::Number(_))) => lua
            .coerce_string(v)
            .ok()
            .flatten()
            .map(|s| s.as_bytes().to_vec()),
        Ok(_) => None,
        Err(e) => {
            warn(
                lua,
                &format!("mplib warning: error in script: {}", error_text(&e)),
            );
            None
        }
    }
}

/// The message of a Lua error, without mlua's traceback.
fn error_text(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { cause, .. } => error_text(cause),
        mlua::Error::RuntimeError(s) => match s.find("\nstack traceback:") {
            Some(i) => s[..i].to_owned(),
            None => s.clone(),
        },
        e => e.to_string(),
    }
}

impl Host for LuaHost {
    fn find_file(&mut self, name: &str, mode: &str, ftype: i32) -> Option<String> {
        let Some(f) = &self.find_file else {
            // Only local files, as mplib's default.
            return retex_mp::files::LocalHost.find_file(name, mode, ftype);
        };
        let lua = self.lua.try_upgrade()?;
        let t = file_type(&lua, ftype).ok()?;
        match f.call::<Option<String>>((name, mode, t)) {
            Ok(r) => r,
            Err(e) => {
                warn(&lua, &format!("Error in mp.find_file: {}", error_text(&e)));
                None
            }
        }
    }

    fn write_file(&mut self, path: &str, data: &[u8]) {
        if let Err(e) = std::fs::write(path, data)
            && let Some(lua) = self.lua.try_upgrade()
        {
            warn(&lua, &format!("mplib warning: cannot write {path}: {e}"));
        }
    }

    fn run_script(&mut self, mp: &Mp, code: &[u8]) -> Option<Vec<u8>> {
        let f = self.run_script.as_ref()?;
        let lua = self.lua.try_upgrade()?;
        let r = lua.scope(|scope| {
            // While the script runs, `mp:get_numeric` and the others read
            // this instance through the reader.
            let reader = scope.create_function(|lua, (kind, name): (String, mlua::String)| {
                read_value(lua, mp, &kind, &name.as_bytes())
            })?;
            let saved: Value = lua.named_registry_value(READER)?;
            lua.set_named_registry_value(READER, reader)?;
            let r = f.call::<Value>(lua.create_string(code)?);
            lua.set_named_registry_value(READER, saved)?;
            Ok(script_result(&lua, r))
        });
        r.ok().flatten()
    }

    fn make_text(&mut self, text: &[u8], mode: i32) -> Option<Vec<u8>> {
        let f = self.make_text.as_ref()?;
        let lua = self.lua.try_upgrade()?;
        let s = lua.create_string(text).ok()?;
        script_result(&lua, f.call::<Value>((s, mode)))
    }
}

/// `get_numeric`, `get_boolean`, `get_string` and `get_path` of `mp`.
fn read_value(lua: &Lua, mp: &Mp, kind: &str, name: &[u8]) -> mlua::Result<MultiValue> {
    let v = match kind {
        "numeric" => Value::Number(mp.get_numeric_value(name)),
        "boolean" => Value::Boolean(mp.get_boolean_value(name)),
        // An unknown string is empty (observed).
        "string" => {
            let s = mp.get_string_value(name);
            Value::String(lua.create_string(s.as_deref().unwrap_or_default())?)
        }
        _ => match mp.get_path_value(name) {
            Some(p) => Value::Table(solved_path(lua, &p)?),
            // Nothing at all, not even nil.
            None => return Ok(MultiValue::new()),
        },
    };
    Ok(MultiValue::from_iter([v]))
}

/// A path as `get_path` returns it: knots of six numbers (point,
/// precontrol, postcontrol) and `cycle`.
fn solved_path(lua: &Lua, p: &GrPath) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for (i, k) in p.knots.iter().enumerate() {
        t.set(
            i + 1,
            lua.create_sequence_from([
                k.x_coord, k.y_coord, k.left_x, k.left_y, k.right_x, k.right_y,
            ])?,
        )?;
    }
    t.set("cycle", p.is_cycle())?;
    Ok(t)
}

/// A MetaPost instance (`mplib.new`).
struct LMp {
    mp: Mp,
}

impl UserData for LMp {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method_mut("execute", |lua, this, code: mlua::String| {
            let r = this.mp.execute(&code.as_bytes());
            result_table(lua, r)
        });
        m.add_method_mut("finish", |lua, this, ()| {
            let r = this.mp.finish();
            result_table(lua, r)
        });
        m.add_method("statistics", |lua, this, ()| {
            let t = lua.create_table()?;
            let s = this.mp.statistics();
            t.set("memory", s.0)?;
            t.set("hash", s.1)?;
            t.set("params", s.2)?;
            t.set("open", s.3)?;
            Ok(t)
        });
        for (name, dim) in [
            ("char_width", b'w'),
            ("char_height", b'h'),
            ("char_depth", b'd'),
        ] {
            m.add_method(name, move |_, this, (font, c): (mlua::String, i32)| {
                Ok(this.mp.get_char_dimension(&font.as_bytes(), c, dim))
            });
        }
        for (name, kind) in [
            ("get_numeric", "numeric"),
            ("get_number", "numeric"),
            ("get_boolean", "boolean"),
            ("get_string", "string"),
            ("get_path", "path"),
        ] {
            m.add_function(
                name,
                move |lua, (ud, var): (AnyUserData, mlua::String)| match ud.borrow::<LMp>() {
                    Ok(this) => read_value(lua, &this.mp, kind, &var.as_bytes()),
                    // The instance is running a script: read it through
                    // the scope's reader.
                    Err(_) => {
                        let reader: Option<Function> = lua.named_registry_value(READER)?;
                        match reader {
                            Some(f) => f.call((kind, var)),
                            None => Ok(MultiValue::new()),
                        }
                    }
                },
            );
        }
        m.add_function("solve_path", |_, _: MultiValue| {
            Ok((false, "retex's mplib has no solve_path"))
        });
        m.add_meta_function(MetaMethod::ToString, |_, ud: AnyUserData| {
            Ok(format!("<MP {:p}>", ud.to_pointer()))
        });
    }
}

/// The table `execute` and `finish` return.
fn result_table(lua: &Lua, r: RunResult) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("status", r.status)?;
    for (k, v) in [("log", &r.log), ("term", &r.term), ("error", &r.error)] {
        if !v.is_empty() {
            t.set(k, lua.create_string(v)?)?;
        }
    }
    if !r.figures.is_empty() {
        let figs = lua.create_table()?;
        for (i, f) in r.figures.into_iter().enumerate() {
            figs.set(i + 1, LFig(f))?;
        }
        t.set("fig", figs)?;
    }
    Ok(t)
}

/// A figure of a result table.
struct LFig(Figure);

impl UserData for LFig {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("boundingbox", |lua, this, ()| {
            lua.create_sequence_from(this.0.boundingbox())
        });
        for name in ["objects", "copy_objects"] {
            m.add_method(name, |lua, this, ()| {
                lua.create_sequence_from(this.0.objects.iter().map(|o| LObj(o.clone())))
            });
        }
        m.add_method("filename", |_, this, ()| Ok(this.0.filename.clone()));
        m.add_method("width", |_, this, ()| Ok(this.0.width));
        m.add_method("height", |_, this, ()| Ok(this.0.height));
        m.add_method("depth", |_, this, ()| Ok(this.0.depth));
        m.add_method("italcorr", |_, this, ()| Ok(this.0.ital_corr));
        m.add_method("charcode", |_, this, ()| Ok(this.0.charcode));
        for name in ["postscript", "svg", "png"] {
            m.add_function(name, move |_, _: MultiValue| -> mlua::Result<()> {
                Err(mlua::Error::runtime(format!(
                    "retex's mplib has no {name} output: figures are drawn \
                     from their objects"
                )))
            });
        }
        m.add_meta_function(MetaMethod::ToString, |_, ud: AnyUserData| {
            Ok(format!("<figure {:p}>", ud.to_pointer()))
        });
    }
}

/// A graphic object of a figure.
struct LObj(GrObject);

/// The fields of each type of object, in `mplib.fields`'s order.
fn fields(o: &GrObject) -> &'static [&'static str] {
    match o {
        GrObject::Fill(_) => &[
            "type",
            "path",
            "htap",
            "pen",
            "color",
            "linejoin",
            "miterlimit",
            "prescript",
            "postscript",
        ],
        GrObject::Outline(_) => &[
            "type",
            "path",
            "pen",
            "color",
            "linejoin",
            "miterlimit",
            "linecap",
            "dash",
            "prescript",
            "postscript",
        ],
        GrObject::Text(_) => &[
            "type",
            "text",
            "dsize",
            "font",
            "color",
            "width",
            "height",
            "depth",
            "transform",
            "prescript",
            "postscript",
        ],
        GrObject::Special(_) => &["type", "prescript"],
        GrObject::StartClip(_) | GrObject::StartBounds(_) => &["type", "path"],
        GrObject::StopClip | GrObject::StopBounds => &["type"],
    }
}

/// A knot list as objects have it: knots with `left_type` and
/// `right_type` only at the ends of an open path; pens have no types, and
/// an elliptical pen has `type = "elliptical"`.
fn knots(lua: &Lua, p: &GrPath, pen: bool) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for (i, k) in p.knots.iter().enumerate() {
        t.set(i + 1, knot(lua, k, pen)?)?;
    }
    if pen && p.is_elliptical() {
        t.set("type", "elliptical")?;
    }
    Ok(t)
}

fn knot(lua: &Lua, k: &GrKnot, pen: bool) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    if !pen {
        if k.left_type == retex_mp::codes::ENDPOINT {
            t.set("left_type", "endpoint")?;
        }
        if k.right_type == retex_mp::codes::ENDPOINT {
            t.set("right_type", "endpoint")?;
        }
    }
    t.set("x_coord", k.x_coord)?;
    t.set("y_coord", k.y_coord)?;
    t.set("left_x", k.left_x)?;
    t.set("left_y", k.left_y)?;
    t.set("right_x", k.right_x)?;
    t.set("right_y", k.right_y)?;
    Ok(t)
}

fn color(lua: &Lua, c: &Color) -> mlua::Result<Table> {
    lua.create_sequence_from(c.values())
}

fn script(lua: &Lua, s: &Option<Vec<u8>>) -> mlua::Result<Value> {
    Ok(match s {
        Some(s) => Value::String(lua.create_string(s)?),
        None => Value::Nil,
    })
}

/// Field `key` of object `o`.
fn field(lua: &Lua, o: &GrObject, key: &str) -> mlua::Result<Value> {
    use mlua::IntoLua;
    if key == "type" {
        return o.type_name().into_lua(lua);
    }
    let path = |p: &GrPath| knots(lua, p, false).map(Value::Table);
    let pen = |p: &Option<GrPath>| match p {
        Some(p) => knots(lua, p, true).map(Value::Table),
        None => Ok(Value::Nil),
    };
    match o {
        GrObject::Fill(f) => match key {
            "path" => path(&f.path),
            "htap" => match &f.htap {
                Some(h) => path(h),
                None => Ok(Value::Nil),
            },
            "pen" => pen(&f.pen),
            "color" => color(lua, &f.color).map(Value::Table),
            "linejoin" => f.ljoin.into_lua(lua),
            "miterlimit" => f.miterlim.into_lua(lua),
            "prescript" => script(lua, &f.pre_script),
            "postscript" => script(lua, &f.post_script),
            _ => Ok(Value::Nil),
        },
        GrObject::Outline(s) => match key {
            "path" => path(&s.path),
            "pen" => pen(&s.pen),
            "color" => color(lua, &s.color).map(Value::Table),
            "linejoin" => s.ljoin.into_lua(lua),
            "miterlimit" => s.miterlim.into_lua(lua),
            "linecap" => s.lcap.into_lua(lua),
            "dash" => match &s.dash {
                Some(d) => {
                    let t = lua.create_table()?;
                    t.set(
                        "dashes",
                        lua.create_sequence_from(d.dashes.iter().copied())?,
                    )?;
                    t.set("offset", d.offset)?;
                    Ok(Value::Table(t))
                }
                None => Ok(Value::Nil),
            },
            "prescript" => script(lua, &s.pre_script),
            "postscript" => script(lua, &s.post_script),
            _ => Ok(Value::Nil),
        },
        GrObject::Text(t) => match key {
            "text" => lua.create_string(&t.text).map(Value::String),
            "dsize" => t.font_dsize.into_lua(lua),
            "font" => lua.create_string(&t.font_name).map(Value::String),
            "color" => color(lua, &t.color).map(Value::Table),
            "width" => t.width.into_lua(lua),
            "height" => t.height.into_lua(lua),
            "depth" => t.depth.into_lua(lua),
            "transform" => lua.create_sequence_from(t.transform()).map(Value::Table),
            "prescript" => script(lua, &t.pre_script),
            "postscript" => script(lua, &t.post_script),
            _ => Ok(Value::Nil),
        },
        GrObject::Special(s) if key == "prescript" => lua.create_string(s).map(Value::String),
        GrObject::StartClip(p) | GrObject::StartBounds(p) if key == "path" => path(p),
        _ => Ok(Value::Nil),
    }
}

impl UserData for LObj {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |lua, this, key: mlua::String| {
            field(lua, &this.0, &key.to_str()?)
        });
    }
}

/// Installs `mplib`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let mplib = lua.create_table()?;
    mplib.set("version", lua.create_function(|_, ()| Ok("2.11"))?)?;
    mplib.set(
        "new",
        lua.create_function(|lua, opts: Option<Table>| {
            let opts = match opts {
                Some(t) => t,
                None => lua.create_table()?,
            };
            let mode = match opts.get::<Option<String>>("math_mode")?.as_deref() {
                Some("double") => Mode::Double,
                // Not yet in retex-mp: decimal runs in double.
                Some("decimal") => Mode::Double,
                _ => Mode::Scaled,
            };
            let interaction = match opts.get::<Option<String>>("interaction")?.as_deref() {
                Some("batch") => retex_mp::BATCH_MODE,
                Some("nonstop") => retex_mp::NONSTOP_MODE,
                Some("scroll") => retex_mp::SCROLL_MODE,
                _ => retex_mp::ERROR_STOP_MODE,
            };
            let host = LuaHost {
                lua: lua.weak(),
                find_file: opts.get("find_file")?,
                make_text: opts.get("make_text")?,
                run_script: opts.get("run_script")?,
            };
            // mplib's date: UTC from SOURCE_DATE_EPOCH, local time
            // otherwise.
            let date = if retex_engine::clock::source_date_epoch().is_some() {
                None
            } else {
                let c = retex_engine::clock::StartTime::new(None, false).civil();
                Some((
                    c.year as i32,
                    c.month as i32,
                    c.day as i32,
                    (c.hour * 60 + c.minute) as i32,
                ))
            };
            let d = Options::default();
            let mp = Mp::initialize(Options {
                mode,
                random_seed: opts.get::<Option<i32>>("random_seed")?.unwrap_or(0),
                job_name: opts.get("job_name")?,
                interaction,
                utf8_mode: opts.get::<Option<bool>>("utf8_mode")?.unwrap_or(false),
                error_line: opts
                    .get::<Option<i32>>("error_line")?
                    .unwrap_or(d.error_line),
                half_error_line: d.half_error_line,
                max_print_line: opts
                    .get::<Option<i32>>("print_line")?
                    .unwrap_or(d.max_print_line),
                extensions: opts.get::<Option<i32>>("extensions")?.unwrap_or(0),
                host: Box::new(host),
                date,
                ..d
            });
            Ok(LMp { mp })
        })?,
    )?;
    mplib.set(
        "fields",
        lua.create_function(|lua, o: AnyUserData| {
            let o = o.borrow::<LObj>()?;
            lua.create_sequence_from(fields(&o.0).iter().copied())
        })?,
    )?;
    mplib.set(
        "pen_info",
        lua.create_function(|lua, o: AnyUserData| {
            let o = o.borrow::<LObj>()?;
            let Some(p) = o.0.pen_info(false) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.set("width", p.width)?;
            t.set("sx", p.sx)?;
            t.set("rx", p.rx)?;
            t.set("ry", p.ry)?;
            t.set("sy", p.sy)?;
            t.set("tx", p.tx)?;
            t.set("ty", p.ty)?;
            Ok(Value::Table(t))
        })?,
    )?;
    // The instance methods are also functions of the library.
    for name in [
        "execute",
        "finish",
        "statistics",
        "char_width",
        "char_height",
        "char_depth",
        "get_numeric",
        "get_number",
        "get_boolean",
        "get_string",
        "get_path",
        "solve_path",
    ] {
        let f = lua.create_function(move |_, (ud, rest): (AnyUserData, MultiValue)| {
            let m: Function = ud.get(name)?;
            m.call::<MultiValue>((ud, rest))
        })?;
        mplib.set(name, f)?;
    }
    lua.globals().set("mplib", mplib)?;
    Ok(())
}
