Threads, concurrent builds, and the state that a process shares
between its builds.

# `Send` and `Sync`

[`Retex`], [`Document`], [`Outcome`], [`Worker`], [`CancelToken`] and
[`BuildCanceller`] are `Send` and `Sync`. [`BuildHandle`] is `Send`
but not `Sync`: it is moved to the thread that waits for the build,
and [`BuildHandle::canceller`] gives what other threads share. The
example below is compiled as a test of these properties.

```
fn send_sync<T: Send + Sync>() {}
fn send<T: Send>() {}

send_sync::<retex::Retex>();
send_sync::<retex::Document>();
send_sync::<retex::Outcome>();
send_sync::<retex::Worker>();
send_sync::<retex::CancelToken>();
send_sync::<retex::BuildCanceller>();
send::<retex::BuildHandle>();
```

A [`Retex`] is cheap to clone: its progress function is shared by its
clones, behind a lock.

# One build at a time in a process

Builds in one process run one after the other: a static lock in the
crate serializes [`Retex::compile`], [`Retex::compile_file`], their
`_outcome` forms, [`Retex::spawn`] and the conversions that build the
document again (to ODT, DOCX, ODP, PPTX, HTML and Markdown). Builds
started from several threads wait for each other, each on a thread of
its own with a stack of 256 MB (reserved, used as TeX's recursion
needs it).

TeX opens files relative to the current directory in many places, so a
build sets the process's current directory to its working directory
while it runs and puts it back at its end. Another thread of the host
that opens files by relative names during a build opens them relative
to the build's directory: a host with threads of its own uses absolute
paths.

What does not build runs in parallel with builds and with itself:
[`Document::to_svg`], [`Document::page_to_svg`],
[`Document::pages_to_svg`], [`Document::render`] and its forms,
[`render_pdf`](crate::render_pdf), and the reading of SyncTeX data.
[`Document::render_all`] draws pages on as many threads as the machine
has processors.

Builds in parallel need several processes: a [`Worker`] per project,
each a process of its own (see [`worker`](super::worker)).

# State shared by the builds of a process

How messages are reported is set by the first build of a process and
kept for the later ones. Builds in process read the environment
(`RETEX_CACHE`, the variables of kpathsea) each time, use the TeX Live
that kpathsea finds, and download no packages. A host that needs a
particular TeX Live year (`RETEX_TL`), a download policy, or package
downloads at all uses a [`Worker`], whose [`WorkerConfig`] sets them
for its process.

The engine sets some per-thread state on its build thread (how fonts
are found for the text of SVG images in a document); nothing of it
needs to be set up by the host.

[`Retex`]: crate::Retex
[`Retex::compile`]: crate::Retex::compile
[`Retex::compile_file`]: crate::Retex::compile_file
[`Retex::spawn`]: crate::Retex::spawn
[`Document`]: crate::Document
[`Document::to_svg`]: crate::Document::to_svg
[`Document::page_to_svg`]: crate::Document::page_to_svg
[`Document::pages_to_svg`]: crate::Document::pages_to_svg
[`Document::render`]: crate::Document::render
[`Document::render_all`]: crate::Document::render_all
[`Outcome`]: crate::Outcome
[`Worker`]: crate::Worker
[`WorkerConfig`]: crate::WorkerConfig
[`CancelToken`]: crate::CancelToken
[`BuildCanceller`]: crate::BuildCanceller
[`BuildHandle`]: crate::BuildHandle
[`BuildHandle::canceller`]: crate::BuildHandle::canceller
