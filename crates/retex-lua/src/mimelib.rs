//! `texconfig`, and luasocket's `ltn12`, `mime` and `mime.core`, which
//! LuaTeX carries: written after luasocket's documentation (`ltn12.lua`,
//! `mime.lua`), for packages that `require` them (luaimageembed decodes
//! base64 with them) and for ConTeXt's runner.

use mlua::{Lua, Table, Value};

const LTN12_LUA: &str = include_str!("ltn12.lua");
const MIME_LUA: &str = include_str!("mime.lua");

/// Installs `texconfig` (an empty table, as LuaTeX has it before a
/// startup script sets it) and makes `ltn12`, `mime` and `mime.core`
/// available to `require`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    lua.globals().set("texconfig", lua.create_table()?)?;
    let package: Table = lua.globals().get("package")?;
    let preload: Table = package.get("preload")?;
    preload.set(
        "ltn12",
        lua.create_function(|lua, ()| {
            let t: Value = lua.load(LTN12_LUA).set_name("=ltn12").call(())?;
            Ok(t)
        })?,
    )?;
    // `mime` and `mime.core` come from one chunk: the module and its
    // low-level functions.
    let load_mime = |lua: &Lua, core: bool| -> mlua::Result<Value> {
        let loaded: Table = lua.globals().get::<Table>("package")?.get("loaded")?;
        let key = if core { "mime.core" } else { "mime" };
        if let Ok(v @ Value::Table(_)) = loaded.get::<Value>(key) {
            return Ok(v);
        }
        let (mime, core_t): (Value, Value) = lua.load(MIME_LUA).set_name("=mime").call(())?;
        loaded.set("mime.core", core_t.clone())?;
        loaded.set("mime", mime.clone())?;
        Ok(if core { core_t } else { mime })
    };
    preload.set(
        "mime",
        lua.create_function(move |lua, ()| load_mime(lua, false))?,
    )?;
    preload.set(
        "mime.core",
        lua.create_function(move |lua, ()| load_mime(lua, true))?,
    )?;
    // LuaTeX has `mime` and `ltn12` as globals too (observed).
    let require: mlua::Function = lua.globals().get("require")?;
    lua.globals()
        .set("ltn12", require.call::<Value>("ltn12")?)?;
    lua.globals().set("mime", require.call::<Value>("mime")?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use mlua::Lua;

    fn eval(code: &str) -> String {
        let lua = Lua::new();
        super::install(&lua).unwrap();
        lua.load(code).eval::<String>().unwrap()
    }

    // The expected values are texlua's (LuaTeX 1.22).
    #[test]
    fn base64_as_texlua() {
        assert_eq!(
            eval(
                r#"local m = require("mime")
                local a1 = m.b64("hello")
                local a2, b2 = m.b64("hel", "lo")
                local a3, b3 = m.unb64("aGVsbG", "")
                local d = m.decode("base64")
                local e = m.encode("base64")
                return table.concat({a1, a2, b2, m.unb64("aGVsbG8="), a3, b3,
                  d("aGVs"), d("bG8="), tostring(d(nil)), e("hel"), e("lo"), e(nil)}, "|")"#
            ),
            "aGVsbG8=|aGVs|lo|hello|hel|bG|hel|lo|nil|aGVs||bG8="
        );
    }

    #[test]
    fn wrap_as_texlua() {
        assert_eq!(
            eval(r#"local a, n = require("mime").wrp(4, "abcdefghij") return a .. "|" .. n"#),
            "abcd\r\nefghij|70.0"
        );
    }

    #[test]
    fn a_pump_through_a_filter() {
        assert_eq!(
            eval(
                r#"local l, m = require("ltn12"), require("mime")
                local out = {}
                l.pump.all(l.source.string("aGVsbG8gd29ybGQ="),
                  l.sink.chain(m.decode("base64"), (l.sink.table(out))))
                return table.concat(out) .. "|" .. type(texconfig)"#
            ),
            "hello world|table"
        );
    }
}
