//! Direction nodes take the current attributes when they are made, as in
//! LuaTeX (tagpdf reads its marked-content attribute on them: pgf 3.1.12
//! sets `\textdirection` in every picture).

use std::process::Command;

#[test]
fn dir_nodes_have_the_current_attributes() {
    let dir = std::env::temp_dir().join(format!("retex-dirattr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("d.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\
         \\directlua{tex.enableprimitives('', tex.extraprimitives())}\n\
         \\setbox0\\hbox{\\attribute1=7 x\\textdirection=1 y}\n\
         \\directlua{\n\
           for n in node.traverse(tex.box[0].head) do\n\
             if n.id == node.id('dir') then\n\
               texio.write_nl('[dir ' .. tostring(node.has_attribute(n, 1)) .. ']')\n\
             end\n\
           end}\n\
         \\csname end\\endcsname\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_retex"))
        .args(["-ini", "-interaction=nonstopmode", "d.tex"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(
        term.contains("[dir 7]") && !term.contains("[dir nil]"),
        "{term}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
