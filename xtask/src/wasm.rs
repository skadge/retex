//! `cargo xtask wasm`: retex as a WebAssembly module (`wasm32-wasip1`), for
//! the browser.
//!
//! What it takes, and why:
//!
//! * The bundled Lua is C: it is compiled with wasi-sdk's clang and its
//!   sysroot (`WASI_SDK_PATH` or `--wasi-sdk`), whose `libsetjmp` makes
//!   Lua's `setjmp`/`longjmp` WebAssembly exceptions
//!   (`-mllvm -wasm-enable-sjlj`).
//! * TeX's `jump_out` (the end of every job) unwinds to the top of the
//!   engine: Rust's unwinding on WebAssembly exceptions needs the standard
//!   library rebuilt with `panic=unwind`, which needs a nightly toolchain
//!   with `rust-src` (`-Zbuild-std`) and the `wasm32-wasip1` target (for
//!   its `libunwind.a`). Native builds stay on stable.
//! * Both use the first encoding of exceptions ("legacy" exception
//!   handling), which every browser of the last years runs (Chrome 95,
//!   Firefox 100, Safari 15.2), as does Node 22; the newer `exnref` one,
//!   the only one wasmtime runs, needs Chrome 137 or Safari 18.4.
//! * The engine runs on a 256 MB thread natively; WASI has no threads, so
//!   the module's own stack is made large instead.
//!
//! The module is written stripped to `<target>/wasm/retex.wasm`. With
//! `--dist DIR`, the archive for embedders is written in `DIR`
//! ([`package`]: `retex-wasm-<version>.tar.gz`, and the directory it is
//! made from). `--module FILE` takes a module built before instead of
//! building one (for `--site`), and `--toolchain` names the nightly
//! toolchain (`nightly` by default). With
//! `--site DIR`, the site of the browser version is assembled in `DIR`:
//! the module, the language server's module (`retex-lsp-wasm`, for
//! `wasm32-unknown-unknown`: plain Rust, on stable), the pages of `web/`,
//! the manual and the fonts TeX Live lacks ([`FONTS`]). The site has no
//! TeX tree: in the page, retex makes its own from the TeX Live packages
//! it downloads (`web/tree.js`).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::{self, Args, Result};

/// The manual in its languages (`docs/manual`): the English one and its
/// translations, each a PDF and HTML pages on the site.
const MANUALS: [&str; 5] = [
    "retex-manual",
    "retex-manual-fr",
    "retex-manual-de",
    "retex-manual-it",
    "retex-manual-es",
];

/// The fonts of the site, which TeX Live lacks: the Arabic and Devanagari
/// of the manual's front page (as `samples/hero/hero.tex`), from Debian's
/// `fonts-noto-core`.
const FONTS: [&str; 2] = [
    "/usr/share/fonts/truetype/noto/NotoNaskhArabic-",
    "/usr/share/fonts/truetype/noto/NotoSerifDevanagari-",
];

const USAGE: &str = "usage: cargo xtask wasm [--wasi-sdk DIR] [--toolchain NAME] [--dist DIR] [--module FILE] \
     [--site DIR]";

/// The stack of the module (the engine's recursion).
const STACK: usize = 128 << 20;

/// The flags of exception handling for C and Rust code alike.
const EXCEPTIONS_C: &str =
    "-mllvm -wasm-enable-sjlj -mexception-handling -mllvm -wasm-use-legacy-eh=true";

pub fn run(mut args: Args) -> Result<bool> {
    let sdk = args
        .value(&["--wasi-sdk"])?
        .or_else(|| std::env::var("WASI_SDK_PATH").ok())
        .ok_or("wasi-sdk is needed: set WASI_SDK_PATH or pass --wasi-sdk DIR")?;
    let site = args.value(&["--site"])?.map(PathBuf::from);
    let dist = args.value(&["--dist"])?.map(PathBuf::from);
    // The nightly toolchain (CI names a dated one: `nightly-2026-10-22`).
    let toolchain = args
        .value(&["--toolchain"])?
        .unwrap_or_else(|| "nightly".to_owned());
    // A module built before (CI's `wasm` job), for the site.
    let module = args.value(&["--module"])?.map(PathBuf::from);
    if !args.positional()?.is_empty() {
        return Err(USAGE.into());
    }
    if module.is_some() && dist.is_some() {
        return Err("--dist builds its module: it does not take --module".into());
    }
    let sdk = PathBuf::from(sdk);
    let sysroot = sdk.join("share/wasi-sysroot");
    if !sdk.join("bin/clang").is_file() || !sysroot.is_dir() {
        return Err(format!("{}: not a wasi-sdk directory", sdk.display()));
    }
    let root = util::workspace_root();
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let out = match module {
        Some(m) => m,
        None => match build(&sdk, &sysroot, &toolchain, &target_dir, &root)? {
            Some(out) => out,
            None => return Ok(false),
        },
    };
    if let Some(dir) = dist {
        package(&dir, &out, &sdk, &toolchain)?;
    }
    match site {
        Some(dir) => assemble(&dir, &out, &target_dir, &sdk),
        None => Ok(true),
    }
}

/// Builds the module with `toolchain`; returns its path
/// (`<target>/wasm/retex.wasm`), or `None` if cargo failed.
fn build(
    sdk: &Path,
    sysroot: &Path,
    toolchain: &str,
    target_dir: &Path,
    root: &Path,
) -> Result<Option<PathBuf>> {
    let rustflags = format!(
        "-L {} -C link-arg=-zstack-size={STACK} -C link-arg=--export=retex_resume -C panic=unwind \
         -C target-feature=+exception-handling -C llvm-args=-wasm-use-legacy-eh=true",
        sysroot.join("lib/wasm32-wasip1").display()
    );
    eprintln!(
        "$ cargo +{toolchain} build --release --target wasm32-wasip1 -p retex \
         --no-default-features --features download"
    );
    let ok = Command::new("cargo")
        .arg(format!("+{toolchain}"))
        .args(["build", "--release", "--target", "wasm32-wasip1"])
        // Package downloads from a directory the host serves
        // (`RETEX_REPOSITORY`, docs/design/embedding.md); no JPEG XL.
        .args([
            "-Zbuild-std=std,panic_unwind",
            "-p",
            "retex",
            "--no-default-features",
            "--features",
            "download",
        ])
        .env("CC_wasm32_wasip1", sdk.join("bin/clang"))
        .env("AR_wasm32_wasip1", sdk.join("bin/llvm-ar"))
        .env(
            "CFLAGS_wasm32_wasip1",
            format!("--sysroot={} {EXCEPTIONS_C}", sysroot.display()),
        )
        .env("CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS", rustflags)
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot run cargo +{toolchain}: {e}"))?
        .success();
    if !ok {
        return Ok(None);
    }
    let built = target_dir.join("wasm32-wasip1/release/retex.wasm");
    let out = target_dir.join("wasm/retex.wasm");
    strip(sdk, &built, &out)?;
    let size = std::fs::metadata(&out)
        .map_err(|e| format!("{}: {e}", out.display()))?
        .len();
    eprintln!("{}: {:.1} MB", out.display(), size as f64 / 1e6);
    Ok(Some(out))
}

/// The files of the archive for embedders besides the module and its
/// manifest: (path in the repository, path in the archive).
const PACKAGE_FILES: [(&str, &str); 6] = [
    ("web/package/README.md", "README.md"),
    ("web/package/ABI.md", "ABI.md"),
    ("web/wasi.js", "wasi.js"),
    ("web/test/conformance.mjs", "test/conformance.mjs"),
    ("CHANGELOG.md", "CHANGELOG.md"),
    ("LICENSE", "LICENSE"),
];

/// Writes the archive for embedders of `module` in `dir`:
/// `retex-wasm-<version>/` with the module, [`PACKAGE_FILES`], the
/// manifest `retex-wasm.json` and `SHA256SUMS`, and the same as
/// `retex-wasm-<version>.tar.gz` (its files in a fixed order, with the
/// time of the commit).
fn package(dir: &Path, module: &Path, sdk: &Path, toolchain: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let root = util::workspace_root();
    let version = env!("CARGO_PKG_VERSION");
    let name = format!("retex-wasm-{version}");
    let out = dir.join(&name);
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::create_dir_all(out.join("test")).map_err(|e| format!("{}: {e}", out.display()))?;
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let hex = |b: &[u8]| -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    };
    // The versions the manifest gives, from their sources.
    let number = |file: &str, pattern: &str| -> Result<u64> {
        let text = String::from_utf8_lossy(&read(&root.join(file))?).into_owned();
        regex::Regex::new(pattern)
            .expect("a pattern")
            .captures(&text)
            .and_then(|c| c[1].parse().ok())
            .ok_or_else(|| format!("{file}: no match for `{pattern}`"))
    };
    let abi = number(
        "web/package/ABI.md",
        r"(?m)^# The host ABI of retex\.wasm, version (\d+)$",
    )?;
    let records = number(
        "crates/retex-cli/src/json.rs",
        r"pub const VERSION: u32 = (\d+);",
    )?;
    let year = number(
        "crates/retex-texlive/src/year.rs",
        r"pub const DEFAULT_YEAR: u16 = (\d+);",
    )?;
    let output = |cmd: &mut Command| {
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let rustc = output(Command::new("rustc").arg(format!("+{toolchain}")).arg("-V"))
        .ok_or_else(|| format!("cannot run rustc +{toolchain} -V"))?;
    let wasi_sdk = std::fs::read_to_string(sdk.join("VERSION"))
        .ok()
        .and_then(|v| v.lines().next().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned());
    let git = |args: &[&str]| output(Command::new("git").args(args).current_dir(&root));
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_default();
    let mtime: u64 = git(&["log", "-1", "--format=%ct"])
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);

    let wasm = read(module)?;
    let manifest = serde_json::json!({
        "name": "retex-wasm",
        "version": version,
        "abi": abi,
        "records": records,
        "texlive_year": year,
        "module": {"file": "retex.wasm", "bytes": wasm.len(), "sha256": hex(&wasm)},
        "toolchain": {"rustc": rustc, "wasi_sdk": wasi_sdk},
        "commit": commit,
    });
    let mut files: Vec<(String, Vec<u8>)> = vec![("retex.wasm".to_owned(), wasm)];
    for (from, to) in PACKAGE_FILES {
        files.push((to.to_owned(), read(&root.join(from))?));
    }
    let mut json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    json.push('\n');
    files.push(("retex-wasm.json".to_owned(), json.into_bytes()));
    let sums: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", hex(b)))
        .collect();
    files.push(("SHA256SUMS".to_owned(), sums.into_bytes()));

    let archive = dir.join(format!("{name}.tar.gz"));
    let file =
        std::fs::File::create(&archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        file,
        flate2::Compression::best(),
    ));
    for (path, bytes) in &files {
        let to = out.join(path);
        std::fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(mtime);
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, format!("{name}/{path}"), bytes.as_slice())
            .map_err(|e| format!("{}: {e}", archive.display()))?;
    }
    tar.into_inner()
        .and_then(|gz| gz.finish())
        .map_err(|e| format!("{}: {e}", archive.display()))?;
    eprintln!("{}: the archive for embedders", archive.display());
    Ok(())
}

/// Assembles the site in `dir`: the module, the pages, the manual and the
/// fonts.
fn assemble(dir: &Path, module: &Path, target_dir: &Path, sdk: &Path) -> Result<bool> {
    let root = util::workspace_root();
    eprintln!("$ cargo build --release --target wasm32-unknown-unknown -p retex-lsp-wasm");
    let ok = Command::new("cargo")
        .args(["build", "--release", "--target", "wasm32-unknown-unknown"])
        .args(["-p", "retex-lsp-wasm"])
        .current_dir(&root)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?
        .success();
    if !ok {
        return Ok(false);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lsp = dir.join("lsp.wasm");
    strip(
        sdk,
        &target_dir.join("wasm32-unknown-unknown/release/retex_lsp_wasm.wasm"),
        &lsp,
    )?;
    eprintln!("$ cargo build --release -p retex");
    let ok = Command::new("cargo")
        .args(["build", "--release", "-p", "retex"])
        .current_dir(&root)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?
        .success();
    if !ok {
        return Ok(false);
    }
    let retex = target_dir
        .join("release")
        .join(format!("retex{}", std::env::consts::EXE_SUFFIX));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // The site of an earlier version had a TeX tree and caches made with it.
    for old in ["tree", "seed"] {
        let old = dir.join(old);
        if old.exists() {
            std::fs::remove_dir_all(&old).map_err(|e| format!("{}: {e}", old.display()))?;
        }
    }
    let fonts = fonts(&dir.join("fonts"))?;
    manual(dir, &root, &retex)?;
    // The examples whose files are on the site (`site:` in
    // web/examples.js), each a directory of web/examples.
    for entry in std::fs::read_dir(root.join("web/examples")).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let name = name.to_string_lossy();
        site_files(
            &root,
            &format!("web/examples/{name}"),
            &dir.join("examples").join(&*name),
        )?;
    }
    // The site's build: what the module and the fonts are.
    let mut key = fonts.into_bytes();
    key.extend(std::fs::read(module).map_err(|e| e.to_string())?);
    key.extend(std::fs::read(&lsp).map_err(|e| e.to_string())?);
    let build = format!("{:016x}", fnv(&key));
    let (shown, commit) = version(&retex, &root);
    let web = root.join("web");
    for entry in std::fs::read_dir(&web).map_err(|e| format!("{}: {e}", web.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let page = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("html" | "js" | "css" | "svg" | "png")
        );
        if page && path.is_file() {
            let to = dir.join(path.file_name().expect("a file"));
            let mut text = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if path.ends_with("index.html") {
                // Which retex the page runs, to tell which one is tested.
                text = String::from_utf8_lossy(&text)
                    .replace("@VERSION@", &shown)
                    .replace("@COMMIT@", &commit)
                    .into_bytes();
            }
            if path.ends_with("sw.js")
                || path.ends_with("worker.js")
                || path.ends_with("lsp-worker.js")
            {
                // The caches of the service worker and the build worker
                // are the site's, and so are the addresses the workers
                // fetch the engines from.
                text = String::from_utf8_lossy(&text)
                    .replace("@BUILD@", &build)
                    .into_bytes();
            }
            std::fs::write(&to, text).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    std::fs::copy(module, dir.join("retex.wasm")).map_err(|e| e.to_string())?;
    eprintln!("{}: the site", dir.display());
    Ok(true)
}

/// The files git has in `from` (relative to the repository `root`), copied
/// to `to` with their list, `files.txt`, which the editor reads
/// (`siteFiles` in web/examples.js).
fn site_files(root: &Path, from: &str, to: &Path) -> Result<()> {
    let out = Command::new("git")
        .args(["ls-files", "-z", from])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git ls-files {from} failed"));
    }
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let mut list = String::new();
    for path in String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
    {
        let rel = path
            .strip_prefix(from)
            .and_then(|p| p.strip_prefix('/'))
            .ok_or_else(|| format!("a file of {from}"))?;
        let dest = to.join(rel);
        std::fs::create_dir_all(dest.parent().expect("a file in a directory"))
            .map_err(|e| e.to_string())?;
        std::fs::copy(root.join(path), &dest).map_err(|e| format!("{path}: {e}"))?;
        list += rel;
        list += "\n";
    }
    if list.is_empty() {
        return Err(format!("{from} has no files (in git)"));
    }
    std::fs::write(to.join("files.txt"), &list).map_err(|e| e.to_string())
}

/// The manual (`docs/manual`, the files git has) in `dir/manual/`, for
/// the editor, which opens it on a first visit (`web/examples.js`), with
/// the list of its files, `files.txt`; and each of [`MANUALS`] (the
/// English manual and its translations) as a PDF, typeset by `retex`,
/// `dir/retex-manual.pdf`, and as HTML pages beside it,
/// `dir/retex-manual.html` (the contents), `retex-manual-N.html` (a page
/// per chapter) and their files, `dir/retex-manual_files/`
/// (`retex-manual-fr.pdf`, `retex-manual-fr.html`, ... for French).
fn manual(dir: &Path, root: &Path, retex: &Path) -> Result<()> {
    let to = dir.join("manual");
    site_files(root, "docs/manual", &to)?;
    let tmp = util::TempDir::new("manual", false)?;
    util::copy_tree(&to, tmp.path())?;
    // An earlier site's pages go.
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().expect("a file").to_string_lossy();
        if name.starts_with("retex-manual") && name.ends_with("_files") && path.is_dir() {
            std::fs::remove_dir_all(&path).map_err(|e| format!("{name}: {e}"))?;
        } else if name.starts_with("retex-manual") && name.ends_with(".html") {
            std::fs::remove_file(&path).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    for job in MANUALS {
        let run = |args: &[&str], what: &str| -> Result<()> {
            eprintln!("$ retex {} {job}.tex ({what})", args.join(" "));
            let ok = Command::new(retex)
                .arg("-q")
                .args(args)
                .arg(format!("{job}.tex"))
                .current_dir(tmp.path())
                .status()
                .map_err(|e| format!("cannot run {}: {e}", retex.display()))?
                .success();
            if ok {
                Ok(())
            } else {
                Err(format!("{job}.tex: the manual's {what} has errors"))
            }
        };
        run(&[], "PDF")?;
        std::fs::copy(
            tmp.path().join(format!("{job}.pdf")),
            dir.join(format!("{job}.pdf")),
        )
        .map_err(|e| format!("{job}.pdf: {e}"))?;
        // The HTML version beside it, a page per chapter (after the PDF,
        // in the same directory: its auxiliary files are settled).
        run(&["--output-format=html", "--html-split=chapter"], "HTML")?;
        for entry in std::fs::read_dir(tmp.path()).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let name = path.file_name().expect("a file").to_string_lossy();
            // Its pages: `retex-manual-fr.html`, `retex-manual-fr-3.html`
            // (not another language's: `retex-manual-fr` is not a page of
            // `retex-manual`).
            let page = name
                .strip_prefix(job)
                .and_then(|r| r.strip_suffix(".html"))
                .is_some_and(|r| {
                    r.is_empty() || r[1..].parse::<u32>().is_ok() && r.starts_with('-')
                });
            if page {
                std::fs::copy(&path, dir.join(&*name)).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        util::copy_tree(
            &tmp.path().join(format!("{job}_files")),
            &dir.join(format!("{job}_files")),
        )?;
    }
    Ok(())
}

/// Copies the files of [`FONTS`] into `dir`, with their list,
/// `index.txt` (size and name, which `web/tree.js` reads); returns the
/// list. A font missing on this machine is said, and left out.
fn fonts(dir: &Path) -> Result<String> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut index = String::new();
    for prefix in FONTS {
        let prefix = Path::new(prefix);
        let (Some(from), Some(start)) = (prefix.parent(), prefix.file_name()) else {
            continue;
        };
        let start = start.to_string_lossy();
        let mut names: Vec<String> = std::fs::read_dir(from)
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with(&*start) && n.ends_with(".ttf"))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        if names.is_empty() {
            eprintln!(
                "warning: no {}*.ttf: the site has no such font (Debian's fonts-noto-core)",
                prefix.display()
            );
        }
        for name in names {
            let to = dir.join(&name);
            let size = std::fs::copy(from.join(&name), &to)
                .map_err(|e| format!("{}: {e}", to.display()))?;
            index.push_str(&format!("{size} {name}\n"));
        }
    }
    std::fs::write(dir.join("index.txt"), &index).map_err(|e| e.to_string())?;
    eprintln!("{}: {} fonts", dir.display(), index.lines().count());
    Ok(index)
}

/// FNV-1a.
/// The version of retex, as the editor shows it (`1.4.0 (1a2b3c4d)`,
/// with the commit when the checkout has one, `+` when it has changes),
/// and the commit (or the tag) it links to.
fn version(retex: &Path, root: &Path) -> (String, String) {
    let output = |cmd: &mut Command| {
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let version = output(Command::new(retex).arg("--version"))
        .and_then(|v| v.split_whitespace().nth(1).map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned());
    let git = |args: &[&str]| output(Command::new("git").args(args).current_dir(root));
    match git(&["rev-parse", "--short=8", "HEAD"]) {
        Some(commit) => {
            let changed = git(&["status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|s| !s.is_empty());
            let mark = if changed { "+" } else { "" };
            (format!("{version} ({commit}{mark})"), commit)
        }
        None => (version.clone(), version),
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Writes `from` without its debugging sections to `to`.
fn strip(sdk: &Path, from: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().expect("a file in a directory");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let status = Command::new(sdk.join("bin/llvm-strip"))
        .arg(from)
        .arg("-o")
        .arg(to)
        .status()
        .map_err(|e| format!("cannot run llvm-strip: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("llvm-strip failed on {}", from.display()))
    }
}
