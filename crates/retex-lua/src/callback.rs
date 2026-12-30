//! The `callback` library (LuaTeX manual §9): registration only. The
//! engine queries registered callbacks through [`crate::LuaTexHost`].

use mlua::{Function, Lua, Table, Value};
use retex_engine::Callback;

/// The callbacks that retex never calls: they concern steps
/// it does not have (reading fonts through Lua, bitmap font lookup) or
/// messages it does not print.
const NOT_CALLED: &[Callback] = &[
    Callback::CallEdit,
    Callback::FindCidmapFile,
    Callback::FindDataFile,
    Callback::FindEncFile,
    Callback::FindFormatFile,
    Callback::FindOpentypeFile,
    Callback::FindPkFile,
    Callback::FindTruetypeFile,
    Callback::FindType1File,
    Callback::FinishSynctex,
    Callback::FontDescriptorObjnumProvider,
    Callback::GlyphStreamProvider,
    Callback::ProcessPdfImageContent,
    Callback::ProvideCharprocData,
    Callback::ReadCidmapFile,
    Callback::ReadDataFile,
    Callback::ReadEncFile,
    Callback::ReadFontFile,
    Callback::ReadMapFile,
    Callback::ReadOpentypeFile,
    Callback::ReadPkFile,
    Callback::ReadTruetypeFile,
    Callback::ReadType1File,
    Callback::ReadVfFile,
    Callback::ShowIgnoredErrorMessage,
    Callback::StartRun,
];

/// Installs `callback`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let registry = lua.create_table()?;
    lua.set_named_registry_value("retex.callbacks", registry)?;
    lua.set_app_data(Hot::default());
    let t = lua.create_table()?;
    t.set(
        "register",
        lua.create_function(|lua, (name, f): (String, Value)| {
            let Some(callback) = Callback::from_name(&name) else {
                return Ok((
                    Value::Nil,
                    Value::String(lua.create_string("No such callback exists.")?),
                ));
            };
            // Not in the compatibility mode, whose log is LuaTeX's.
            if matches!(f, Value::Function(_))
                && NOT_CALLED.contains(&callback)
                && !lua.app_data_ref::<Hot>().is_some_and(|h| h.quiet)
            {
                crate::with_engine(lua, |e| {
                    if e.diagnostics.is_some() {
                        e.luatex_warning(
                            "callback",
                            &format!("retex does not call the callback '{name}'"),
                        );
                    }
                })?;
            }
            let reg: Table = lua.named_registry_value("retex.callbacks")?;
            if let Some(mut hot) = lua.app_data_mut::<Hot>() {
                let bit = 1u128 << callback as u8;
                hot.function &= !bit;
                hot.disabled &= !bit;
                match f {
                    Value::Function(_) => hot.function |= bit,
                    Value::Boolean(false) => hot.disabled |= bit,
                    _ => {}
                }
            }
            match f {
                Value::Function(_) | Value::Boolean(false) => reg.set(name.as_str(), f)?,
                _ => reg.set(name.as_str(), Value::Nil)?,
            }
            Ok((Value::Integer(callback as i64), Value::Nil))
        })?,
    )?;
    t.set(
        "find",
        lua.create_function(|lua, name: String| {
            let reg: Table = lua.named_registry_value("retex.callbacks")?;
            reg.get::<Value>(name)
        })?,
    )?;
    t.set(
        "list",
        lua.create_function(|lua, ()| {
            let reg: Table = lua.named_registry_value("retex.callbacks")?;
            let out = lua.create_table()?;
            for name in Callback::ALL.iter().map(|c| c.name()) {
                let set = matches!(reg.get::<Value>(name)?, Value::Function(_));
                out.set(name, set)?;
            }
            Ok(out)
        })?,
    )?;
    t.set(
        "known",
        lua.create_function(|lua, ()| {
            let out = lua.create_table()?;
            for callback in Callback::ALL {
                out.set(callback.name(), true)?;
            }
            Ok(out)
        })?,
    )?;
    lua.globals().set("callback", t)?;
    Ok(())
}

/// Which callbacks hold a function, and which `false` (bit masks by
/// [`Callback`]): the engine asks about some of them for every list or
/// paragraph, and the masks are cheaper than the registry.
#[derive(Default)]
struct Hot {
    function: u128,
    disabled: u128,
    /// No warning about the callbacks never called.
    quiet: bool,
}

/// Runs `f`, which may register callbacks that are never called without a
/// warning: retex's own replacement of luaotfload does.
pub fn quietly<T>(lua: &Lua, f: impl FnOnce() -> T) -> T {
    let set = |quiet| {
        if let Some(mut hot) = lua.app_data_mut::<Hot>() {
            hot.quiet = quiet;
        }
    };
    set(true);
    let r = f();
    set(false);
    r
}

const _: () = assert!(Callback::ALL.len() <= 128);

/// Whether a function is registered for `callback`, and whether `false`
/// is.
pub fn hot(lua: &Lua, callback: Callback) -> (bool, bool) {
    let Some(hot) = lua.app_data_ref::<Hot>() else {
        return (false, false);
    };
    let bit = 1u128 << callback as u8;
    (hot.function & bit != 0, hot.disabled & bit != 0)
}

/// The function registered for `callback`, if any.
pub fn get(lua: &Lua, callback: Callback) -> Option<Function> {
    let reg: Table = lua.named_registry_value("retex.callbacks").ok()?;
    reg.get::<Function>(callback.name()).ok()
}
