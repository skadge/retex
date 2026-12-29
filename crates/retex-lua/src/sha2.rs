//! LuaTeX's `sha2` library: `sha2.digest256`, `digest384` and `digest512`,
//! the binary digests of a string (SHA-2, FIPS 180-4).

use mlua::Lua;
use sha2::{Digest, Sha256, Sha384, Sha512};

/// Installs the `sha2` table.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let sha2 = lua.create_table()?;
    sha2.set(
        "digest256",
        lua.create_function(|lua, s: mlua::LuaString| {
            lua.create_string(Sha256::digest(&*s.as_bytes()))
        })?,
    )?;
    sha2.set(
        "digest384",
        lua.create_function(|lua, s: mlua::LuaString| {
            lua.create_string(Sha384::digest(&*s.as_bytes()))
        })?,
    )?;
    sha2.set(
        "digest512",
        lua.create_function(|lua, s: mlua::LuaString| {
            lua.create_string(Sha512::digest(&*s.as_bytes()))
        })?,
    )?;
    lua.globals().set("sha2", sha2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    // The examples of FIPS 180-4 (NIST's "Example Algorithms").
    #[test]
    fn digests_of_the_standard_examples() {
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&Sha256::digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&Sha256::digest(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex(&Sha512::digest(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            hex(&Sha384::digest(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7"
        );
    }
}
