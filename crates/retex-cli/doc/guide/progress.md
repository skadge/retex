Following a build as it runs, showing drafts, and stopping it.

# Progress reports

[`Retex::on_progress`] takes a function that the build calls with a
[`Progress`] value:

* [`Progress::Pass`]: a pass starts, with its number (from 1) and why
  it runs (the files that changed; `None` for the first);
* [`Progress::Pages`]: the pages shipped so far in this pass, and the
  pages of the previous pass when there was one, for a progress bar;
* [`Progress::File`]: a file is read, before the first page of a pass;
* [`Progress::Step`]: a step between passes (`running biber`,
  `running makeindex`);
* [`Progress::Draft`]: the PDF of a pass that is not the last, to show
  while the next passes run (its references may still be undefined).

The function runs on the build's thread: when a pass starts and
between passes at once, for pages and files at most every 100
milliseconds. It should return quickly. A program with a user
interface sends the value on a channel to the thread that draws.
`Progress` is `#[non_exhaustive]`, so a `match` on it ends with a
wildcard arm.

```no_run
use std::sync::mpsc;

let (tx, rx) = mpsc::channel();
let ui = std::thread::spawn(move || {
    for p in rx {
        match p {
            retex::Progress::Pass { n, .. } => println!("pass {n}"),
            retex::Progress::Pages { shipped, expected } => {
                println!("{shipped} of {expected:?} pages")
            }
            retex::Progress::Draft { pdf, .. } => println!("a draft of {} bytes", pdf.len()),
            _ => {}
        }
    }
});
let doc = retex::Retex::new()
    .on_progress(move |p| {
        let _ = tx.send(p);
    })
    .compile_file("thesis.tex")?;
// The document keeps the build's options, and with them the sender.
drop(doc);
ui.join().unwrap();
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Cancelling

A [`CancelToken`] given with [`Retex::cancel_token`] stops the build
when another thread calls [`CancelToken::cancel`]. TeX stops at the end
of the macro it expands, no further pass runs, and neither do BibTeX,
biber and makeindex. Lua code is interrupted too: with a token, the
build runs Lua with a count hook that checks it every 2^22
instructions (which slows loops in pure Lua by a quarter to a half, as
measured for the design note `docs/design/embedding.md`). The
[`Outcome`] of a cancelled build has `cancelled` set; without a PDF,
its result is [`Error::Failed`](crate::Error::Failed), as
[`Retex::compile`] returns it.

```no_run
use std::time::Duration;

let token = retex::CancelToken::new();
let stop = token.clone();
std::thread::spawn(move || {
    std::thread::sleep(Duration::from_secs(10));
    stop.cancel(); // too long: give up
});
let outcome = retex::Retex::new()
    .cancel_token(token)
    .compile_file_outcome("slow.tex");
if outcome.cancelled {
    eprintln!("cancelled after 10 s");
}
```

A token stays cancelled: every later build given the same token stops
at once. A host makes a new token for each build it may cancel. The
conversions to the office formats, HTML and Markdown build the document
again with the options of the first build (see
[`formats`](super::formats)), and so with its token.

# Time limits

[`Retex::timeout`] cancels a build that runs longer than a wall-clock
limit, counted from its start: every pass, BibTeX, biber and
makeindex, and the format when the build makes it. The build stops as
with a token (a thread of the build's own sets its cancel flag when
the time is over, or when the build's [`CancelToken`] is cancelled),
and its [`Outcome`] has `timed_out` set as well as `cancelled`. Its
diagnostics end with an error that names the limit, and the log of a
failed build ([`Error::Failed`](crate::Error::Failed)) goes up to
where TeX stopped.

```no_run
use std::time::Duration;

let outcome = retex::Retex::new()
    .timeout(Duration::from_secs(60))
    .compile_file_outcome("slow.tex");
if outcome.timed_out {
    if let Err(retex::Error::Failed { log, .. }) = &outcome.result {
        let last: Vec<&str> = log.lines().rev().take(5).collect();
        eprintln!("stopped after 60 s; the log ends with {last:?}");
    }
}
```

There is no limit by default: a long document (a manual of a thousand
pages) may need many minutes, and only the host knows what its users
wait for. A host that typesets what users type sets one. A worker's
builds take the limit of their [`BuildRequest`](crate::BuildRequest)
options; the worker cancels the build when it is over and ends its
process if the build has not stopped 4 seconds later (a computation in
Lua). [`Worker::fragments`](crate::Worker::fragments) has a limit by
default, 60 seconds
([`WorkerConfig::fragments_timeout`](crate::WorkerConfig::fragments_timeout)),
since an interface waits for its fragments.

In process, a build stops only where it checks its flag: TeX at the
end of each token list, Lua every 2^22 instructions, the driver
between passes and tools. A package download or a long step of the
PDF writer runs to its end first. A host that must be able to end any
build at once runs it in a [`Worker`](crate::Worker), whose process is
ended when the build does not stop.

Two of TeX's endless loops do not need a limit: a macro that expands to
itself (an expl3 variable that holds `\q_no_value`, say) is an error,
and 100 million macro expansions without progress stop the pass with
a fatal error that names the macros (see the manual's section on
endless expansions; `RETEX_MAX_EXPANSIONS` sets the number).

# Builds on a thread of their own

[`Retex::spawn`] and [`Retex::spawn_file`] start a build on a new
thread and return a [`BuildHandle`] at once, the same handle as a
[`Worker`](crate::Worker)'s builds give:

* [`BuildHandle::wait`] waits for the build's [`Outcome`];
* [`BuildHandle::wait_with_progress`] waits and calls a function with
  each [`Progress`] value on the waiting thread, so the function need
  not be `Send`;
* [`BuildHandle::cancel`] cancels the build, and
  [`BuildHandle::canceller`] gives a [`BuildCanceller`] that can be
  cloned and sent to another thread (a Stop button), since waiting
  consumes the handle. Cancelling a build that has ended does nothing.

The handle's progress and cancelling replace an `on_progress` function
and a `cancel_token` set on the options.

```no_run
let handle = retex::Retex::new().spawn_file("paper.tex");
let stop = handle.canceller();
// Elsewhere, on the interface's thread: stop.cancel();
# let _ = &stop;
let outcome = handle.wait_with_progress(|p| {
    if let retex::Progress::Pass { n, reason } = p {
        println!("pass {n}: {}", reason.unwrap_or_default());
    }
});
match outcome.result {
    Ok(doc) => println!("{} pages", doc.pages()),
    Err(e) if outcome.cancelled => println!("stopped: {e}"),
    Err(e) => println!("failed: {e}"),
}
```

Builds in a process still run one at a time (see
[`threads`](super::threads)): a spawned build waits for the one that
runs.

[`Retex::on_progress`]: crate::Retex::on_progress
[`Retex::cancel_token`]: crate::Retex::cancel_token
[`Retex::timeout`]: crate::Retex::timeout
[`Retex::compile`]: crate::Retex::compile
[`Retex::spawn`]: crate::Retex::spawn
[`Retex::spawn_file`]: crate::Retex::spawn_file
[`Progress`]: crate::Progress
[`Progress::Pass`]: crate::Progress::Pass
[`Progress::Pages`]: crate::Progress::Pages
[`Progress::File`]: crate::Progress::File
[`Progress::Step`]: crate::Progress::Step
[`Progress::Draft`]: crate::Progress::Draft
[`CancelToken`]: crate::CancelToken
[`CancelToken::cancel`]: crate::CancelToken::cancel
[`Outcome`]: crate::Outcome
[`BuildHandle`]: crate::BuildHandle
[`BuildHandle::wait`]: crate::BuildHandle::wait
[`BuildHandle::wait_with_progress`]: crate::BuildHandle::wait_with_progress
[`BuildHandle::cancel`]: crate::BuildHandle::cancel
[`BuildHandle::canceller`]: crate::BuildHandle::canceller
[`BuildCanceller`]: crate::BuildCanceller
