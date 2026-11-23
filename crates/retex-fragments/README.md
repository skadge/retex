# retex-fragments

Pieces of TeX source (a formula, a paragraph of a given width) typeset
each on a page of its own, as tight as its box, with the `preview`
package. The crate makes the LaTeX document of a preamble and a list of
fragments, and reads back, from the log and the diagnostics of its build
with retex, each fragment's page, the dimensions of its box and its
diagnostics with lines counted from the fragment's first line. Pure
Rust, without I/O or dependencies; it builds for
`wasm32-unknown-unknown`. `retex::Worker::fragments` uses it, and a host
that builds the document with retex's WebAssembly module can too.

```rust
use retex_fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};

let batch = Batch::new(
    "\\documentclass{article}\n\\usepackage{amsmath}",
    &[Fragment { id: 1, source: "x^2".into(), mode: FragmentMode::InlineMath }],
);
// Write batch.text() under batch.file_name() and build it with
// `retex --message-format=json --passes=1`; then, with the text of the
// log, the number of pages and the places of the diagnostics:
let log = "retex-fragment:0:533465:0:668467\n";
let diagnostics: [DiagnosticRef; 0] = [];
for r in batch.results(log, 1, &diagnostics) {
    println!("{}: page {:?}, {} pt wide", r.id, r.page, r.width_pt);
}
```
