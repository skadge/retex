The worker process: builds of a project in a separate process that
keeps state between them, with unsaved buffers and confinement.

# Starting a worker

[`Worker::spawn`] starts the process `retex worker` and waits until it
is ready (at most 30 seconds). [`WorkerConfig`] says how:

* [`WorkerConfig::program`]: the program to run, by default `retex` on
  the `PATH`. The worker's protocol belongs to the version of this
  crate, so a host that embeds retex runs its own executable and calls
  [`worker_entry`](crate::worker_entry) first in `main`, which returns
  `Some` in the worker's processes;
* [`WorkerConfig::cache_dir`]: retex's cache (`RETEX_CACHE`);
* [`WorkerConfig::texlive_year`]: the TeX Live year (`RETEX_TL`);
* [`WorkerConfig::bundle`]: a bundle of TeX Live packages
  (`RETEX_BUNDLE`, see the chapter [`texlive`](crate::guide::texlive));
* [`WorkerConfig::downloads`]: whether missing packages are downloaded
  ([`Downloads`]: as retex's settings say, always, or never);
* [`WorkerConfig::sandbox`]: the confinement of its builds (below).

```no_run
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(code) = retex::worker_entry() {
        std::process::exit(if code == std::process::ExitCode::SUCCESS { 0 } else { 1 });
    }
    let mut config = retex::WorkerConfig::new();
    config.program = Some(std::env::current_exe()?);
    config.downloads = retex::Downloads::Never;
    let worker = retex::Worker::spawn(config)?;
    // ... builds
#   drop(worker);
    Ok(())
}
```

Dropping the [`Worker`] asks the process to end and kills it if it has
not ended 2 seconds later.

# Builds

[`Worker::build`] sends a [`BuildRequest`] and returns a
[`BuildHandle`] at once (see [`progress`](super::progress) for the
handle). A request names the project's directory, the main file
relative to it, the options, and the overlay:

```no_run
use retex::{BuildRequest, Retex, Worker, WorkerConfig};

let worker = Worker::spawn(WorkerConfig::new())?;
let unsaved = String::from("The chapter as typed, not yet saved.\n");
let request = BuildRequest {
    options: Retex::new().synctex(true).symbols(true),
    overlay: vec![("chapters/intro.tex".to_owned(), unsaved)],
    ..BuildRequest::new("/home/me/thesis", "thesis.tex")
};
let outcome = worker.build(request)?.wait_with_progress(|p| eprintln!("{p:?}"));
if let Ok(doc) = outcome.result {
    std::fs::write("preview.pdf", doc.pdf())?;
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

* The worker keeps a process for each of the last three combinations
  of project, main file and options, each with a snapshot of itself at
  `\begin{document}`. When the preamble and the files read before
  `\begin{document}` are unchanged, a build resumes from the snapshot:
  after a change in the body of an article, a rebuild takes tens of
  milliseconds. Windows has no `fork`, so there every build runs from
  the start.
* The files of [`BuildRequest::overlay`] (text, by name relative to the
  project; subdirectories, new files, the main file and `.bib` files
  included) stand for the project's files of the same name, which are
  not changed. They are written to `.retex/overlay/<job>/` in the
  project, which is searched before it; diagnostics and SyncTeX data
  give the project's names.
* The build files are in `.retex/worker-<job>/` in the project's
  directory and stay there for the next build; the [`Document`]'s PDF,
  log and other files are read from there.
* A worker runs one build at a time. A new request cancels the build
  that runs, whose [`Outcome`] then has `cancelled` set. A build with a
  time limit ([`Retex::timeout`](crate::Retex::timeout) in its
  request's options) is cancelled when it is over, and its outcome has
  `timed_out` set too. A cancelled
  pass that has not stopped 2 seconds later is killed.

A [`Retex`] value in a request carries the options;
[`BuildRequest::options`] lists those a worker uses. The others (files
in memory, the working directory, the job name, `keep_files`,
`accessible`, progress functions and cancel tokens) have no effect on
a worker build: the handle gives progress and cancelling.

A project per worker builds projects in parallel, each worker with its
own cache, TeX Live year and download policy if needed.

# Confinement

A worker with [`WorkerConfig::sandbox`] confines its builds and every
program they start (BibTeX, biber, makeindex, Ghostscript for EPS
figures) before it reads its first request. A confined build reads
and writes in the projects of the [`Sandbox`] and in retex's caches;
it reads in [`Sandbox::read`], in the system's directories, in the TeX
trees and in the user's font directories; it connects to the network
only to download packages, and only when downloads are allowed. The
shell escape is off whatever the options say. A file outside these
rules is not found: `\input` reports `file ... not found`, and Lua's
`io.open` returns `nil`.

```no_run
use retex::{BuildRequest, Confinement, Downloads, Sandbox, Worker, WorkerConfig};

let mut sandbox = Sandbox::new(["/home/me/thesis"]);
sandbox.read.push("/home/me/shared-bibliography".into());
let mut config = WorkerConfig::new();
config.sandbox = Some(sandbox);
config.downloads = Downloads::Never;
let worker = Worker::spawn(config)?;
if worker.confinement() != Confinement::Full {
    eprintln!("the network is not confined on this system");
}
let outcome = worker.build(BuildRequest::new("/home/me/thesis", "thesis.tex"))?.wait();
# let _ = outcome;
# Ok::<(), Box<dyn std::error::Error>>(())
```

The operating system enforces the rules: Landlock on Linux (from Linux
5.13; the rules on the network need Linux 6.7), Seatbelt on macOS, an
AppContainer on Windows. [`Worker::spawn`] fails where they cannot be
set up (a kernel without Landlock, another system).
[`Worker::confinement`] says what is enforced:
[`Confinement::Full`], or [`Confinement::FilesOnly`] on Linux before
6.7 and on Windows with downloads allowed (where a container's network
access cannot be limited to the ports of HTTP and HTTPS). A request for
a directory outside the projects gives
[`Error::InvalidArgument`](crate::Error::InvalidArgument). The
confinement on macOS and Windows has been compiled and checked on
Linux, not yet run on those systems. The manual's section
"Confinement" describes what a refused file looks like and the grants
the worker adds on Windows.

# Conversions of a worker's document

A [`Document`] from a worker has the PDF, the diagnostics, the log and
the outputs of the worker's build. Its SVG and images are made from
that PDF. Its conversions to ODT, DOCX, ODP, PPTX, HTML and Markdown,
however, build the document again in the calling process (see
[`formats`](super::formats)), from the project's files on disk, without
the overlay and without the confinement.

# Programs in other languages

`retex worker` reads requests on its standard input and writes the
build's records (those of `--message-format=json`) on its standard
output, one JSON object per line. The design note
[`docs/design/embedding.md`](https://gitlab.com/severin-lemaignan/retex/-/blob/main/docs/design/embedding.md)
of the repository describes this protocol; [`Worker`] is its client in
Rust.

[`Worker`]: crate::Worker
[`Worker::spawn`]: crate::Worker::spawn
[`Worker::build`]: crate::Worker::build
[`Worker::confinement`]: crate::Worker::confinement
[`WorkerConfig`]: crate::WorkerConfig
[`WorkerConfig::program`]: crate::WorkerConfig::program
[`WorkerConfig::cache_dir`]: crate::WorkerConfig::cache_dir
[`WorkerConfig::texlive_year`]: crate::WorkerConfig::texlive_year
[`WorkerConfig::bundle`]: crate::WorkerConfig::bundle
[`WorkerConfig::downloads`]: crate::WorkerConfig::downloads
[`WorkerConfig::sandbox`]: crate::WorkerConfig::sandbox
[`Downloads`]: crate::Downloads
[`Sandbox`]: crate::Sandbox
[`Sandbox::read`]: crate::Sandbox::read
[`Confinement::Full`]: crate::Confinement::Full
[`Confinement::FilesOnly`]: crate::Confinement::FilesOnly
[`BuildRequest`]: crate::BuildRequest
[`BuildRequest::overlay`]: crate::BuildRequest::overlay
[`BuildRequest::options`]: crate::BuildRequest::options
[`BuildHandle`]: crate::BuildHandle
[`Document`]: crate::Document
[`Outcome`]: crate::Outcome
[`Retex`]: crate::Retex
