//! Runs `benches/lpeg_bench.lua` with this crate's `lpeg`.
//!
//! Compare with the reference: `texlua crates/retex-lpeg/benches/lpeg_bench.lua`.

fn main() -> mlua::Result<()> {
    let lua = mlua::Lua::new();
    retex_lpeg::install(&lua)?;
    let src = include_str!("../benches/lpeg_bench.lua");
    lua.load(src).set_name("=lpeg_bench").exec()
}
