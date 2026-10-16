//! The `callback` library (LuaTeX manual §9): registration only. The
//! engine queries registered callbacks through [`crate::LuaTexHost`].

use mlua::{Function, Lua, Table, Value};

/// Callback names LuaTeX knows (LuaTeX manual, chapter 9).
pub const KNOWN: &[&str] = &[
    "find_read_file",
    "find_write_file",
    "find_font_file",
    "find_output_file",
    "find_format_file",
    "find_vf_file",
    "find_map_file",
    "find_enc_file",
    "find_pk_file",
    "find_data_file",
    "find_opentype_file",
    "find_truetype_file",
    "find_type1_file",
    "find_image_file",
    "open_read_file",
    "read_font_file",
    "read_vf_file",
    "read_map_file",
    "read_enc_file",
    "read_pk_file",
    "read_data_file",
    "read_truetype_file",
    "read_type1_file",
    "read_opentype_file",
    "read_cidmap_file",
    "find_cidmap_file",
    "process_input_buffer",
    "process_output_buffer",
    "process_jobname",
    "input_level_string",
    "contribute_filter",
    "buildpage_filter",
    "build_page_insert",
    "pre_linebreak_filter",
    "linebreak_filter",
    "append_to_vlist_filter",
    "post_linebreak_filter",
    "hpack_filter",
    "vpack_filter",
    "hpack_quality",
    "vpack_quality",
    "process_rule",
    "pre_output_filter",
    "hyphenate",
    "ligaturing",
    "kerning",
    "insert_local_par",
    "pre_mlist_to_hlist_filter",
    "mlist_to_hlist",
    "post_mlist_to_hlist_filter",
    "new_graf",
    "pre_dump",
    "start_run",
    "stop_run",
    "start_page_number",
    "stop_page_number",
    "show_error_hook",
    "show_error_message",
    "show_lua_error_hook",
    "start_file",
    "stop_file",
    "call_edit",
    "finish_synctex",
    "wrapup_run",
    "finish_pdffile",
    "finish_pdfpage",
    "page_order_index",
    "process_pdf_image_content",
    "define_font",
    "glyph_info",
    "glyph_not_found",
    "glyph_stream_provider",
    "make_extensible",
    "font_descriptor_objnum_provider",
    "input_level_string",
    "provide_charproc_data",
    "missing_character",
    "page_objnum_provider",
    "process_pdf_image_content",
    "pre_dump",
];

/// Installs `callback`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let registry = lua.create_table()?;
    lua.set_named_registry_value("retex.callbacks", registry)?;
    let t = lua.create_table()?;
    t.set(
        "register",
        lua.create_function(|lua, (name, f): (String, Value)| {
            if !KNOWN.contains(&name.as_str()) {
                return Ok((
                    Value::Nil,
                    Value::String(lua.create_string("No such callback exists.")?),
                ));
            }
            let reg: Table = lua.named_registry_value("retex.callbacks")?;
            match f {
                Value::Function(_) | Value::Boolean(false) => reg.set(name.as_str(), f)?,
                _ => reg.set(name.as_str(), Value::Nil)?,
            }
            let id = KNOWN.iter().position(|n| *n == name).unwrap_or(0) as i64;
            Ok((Value::Integer(id), Value::Nil))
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
            for name in KNOWN {
                let set = matches!(reg.get::<Value>(*name)?, Value::Function(_));
                out.set(*name, set)?;
            }
            Ok(out)
        })?,
    )?;
    t.set(
        "known",
        lua.create_function(|lua, ()| {
            let out = lua.create_table()?;
            for name in KNOWN {
                out.set(*name, true)?;
            }
            Ok(out)
        })?,
    )?;
    lua.globals().set("callback", t)?;
    Ok(())
}

/// The function registered for callback `name`, if any.
#[allow(dead_code)]
pub fn get(lua: &Lua, name: &str) -> Option<Function> {
    let reg: Table = lua.named_registry_value("retex.callbacks").ok()?;
    reg.get::<Function>(name).ok()
}
