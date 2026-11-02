# retex-highlight

Syntax highlighting for retex. It does natively, without Python, what
minted (version 3) asks of Pygments through its `latexminted` program. It
gives the `.highlight.minted` file of a piece of code (the code in
Pygments' LaTeX format, `\PYG{k}{def}`) and the `.style.minted` file of a
style, the same byte for byte as TeX Live's latexminted for the languages
it has lexers for:

| language | minted's names |
|---|---|
| Python | `python`, `py`, `python3`, `py3`, `sage`, `pyi`, `bazel`, `starlark` |
| C | `c` |
| C++ | `cpp`, `c++` |
| CUDA | `cuda`, `cu` |
| Rust | `rust`, `rs` |
| Java | `java` |
| Go | `go`, `golang` |
| JavaScript | `javascript`, `js` |
| TypeScript | `typescript`, `ts` |
| JSON | `json`, `json-object` |
| Bash | `bash`, `sh`, `shell`, `zsh`, `ksh`, `openrc` |
| TeX and LaTeX | `tex`, `latex` |
| XML | `xml` |
| YAML | `yaml` |
| Markdown | `markdown`, `md` |
| R | `r`, `splus`, `s` |
| Julia | `julia`, `jl` |
| MATLAB | `matlab` |
| plain text | `text` |

Code in another language Pygments knows is typeset without colours, with
a warning (retex-cli's `minted.rs`).

This crate is a component of [retex](https://gitlab.com/severin-lemaignan/retex),
a TeX engine written in Rust that replaces `lualatex`. See the retex README for
the project as a whole. The API serves retex and may change between versions.

License: CC0-1.0.
