Which parts of retex are a public API.

# Crates

All of retex's crates are published on crates.io with the same
version number. The public API, which follows semantic versioning, is:

* this crate, `retex`;
* the crates it re-exports, `retex-synctex` ([`retex::synctex`](crate::synctex))
  and `retex-fragments` ([`retex::fragments`](crate::fragments));
* the language server `retex-lsp`, whose `Server` and typed queries
  hosts embed (see [`editors`](super::editors)).

The other crates (`retex-engine`, `retex-pdf`, `retex-kpath`,
`retex-font`, `retex-lua`, `retex-svg`, `retex-odf`, `retex-image`,
`retex-pdf-reader` and the rest) are parts of retex published so that `retex` can be
installed from crates.io. Their API may change in any release; a
program uses them through this crate. The module `alloc` of this crate
is hidden from its documentation for the same reason.

# Types

Types marked `#[non_exhaustive]` may gain fields or variants in a
minor release: [`Identity`], [`Progress`], [`PdfX`], [`PrintCheck`],
[`PdfxRule`], [`Outcome`], [`Downloads`], [`WorkerConfig`],
[`Sandbox`], [`Confinement`], [`Typeset`] and
[`FragmentMode`](crate::FragmentMode). A `match` on one of these enums
ends with a wildcard arm, and the structures are made with their
constructors ([`WorkerConfig::new`], [`Sandbox::new`]) and changed
field by field.

The other public types ([`Error`], [`Severity`], [`Diagnostic`],
[`Fix`], [`Image`], [`Markdown`], [`BuildRequest`]) are not marked.
Their values are meant to be read; [`Diagnostic`] and [`Fix`] have
nevertheless gained fields in minor releases (`end_column` and `fixes`
in 2.1.0, `title` in 2.2.0), which code that made them with a struct
literal had to add. [`Error`] keeps its variants until 3.0, which is
why a cancelled build is reported by [`Outcome::cancelled`] and not by
an error of its own.

The documentation of the repository lists the changes of each version
for hosts, in `CHANGELOG.md` and in the sections "For hosts: API
changes" of
[`docs/design/embedding.md`](https://gitlab.com/severin-lemaignan/retex/-/blob/main/docs/design/embedding.md).

[`Identity`]: crate::Identity
[`Progress`]: crate::Progress
[`PdfX`]: crate::PdfX
[`PrintCheck`]: crate::PrintCheck
[`PdfxRule`]: crate::PdfxRule
[`Outcome`]: crate::Outcome
[`Outcome::cancelled`]: crate::Outcome::cancelled
[`Downloads`]: crate::Downloads
[`WorkerConfig`]: crate::WorkerConfig
[`WorkerConfig::new`]: crate::WorkerConfig::new
[`Sandbox`]: crate::Sandbox
[`Sandbox::new`]: crate::Sandbox::new
[`Confinement`]: crate::Confinement
[`Typeset`]: crate::Typeset
[`Error`]: crate::Error
[`Severity`]: crate::Severity
[`Diagnostic`]: crate::Diagnostic
[`Fix`]: crate::Fix
[`Image`]: crate::Image
[`Markdown`]: crate::Markdown
[`BuildRequest`]: crate::BuildRequest
