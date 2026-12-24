//! The worker's confinement by the operating system
//! (`docs/design/embedding.md`, "Confinement"). The worker reads its
//! rules from [`VAR`], as JSON: `{"read":[dirs],"write":[dirs],
//! "network":true}`. Its builds may write in the `write` directories
//! (the projects) and in retex's caches, read there and in the `read`
//! directories, the system's directories and the TeX trees; `network`
//! allows TCP connections to the ports of HTTP and HTTPS only (for
//! package downloads), and `false` none.
//!
//! Each system has its own mechanism:
//!
//! * Linux: Landlock rules that the worker sets on itself before its
//!   first build, and that its child processes (the builds, BibTeX,
//!   biber, Ghostscript) inherit.
//! * macOS: a Seatbelt profile ([`seatbelt_profile`]), set by the worker
//!   on itself with `sandbox_init` and inherited in the same way.
//! * Windows: an AppContainer. A process cannot enter one after it
//!   started, so the worker stays outside and starts its children
//!   (`retex --serve`) in it; their own children inherit it. The
//!   container is denied the user's files by default, and the
//!   directories of the rules are granted to it in their access control
//!   lists ([`grant_plan`]).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// The variable that carries the rules.
pub const VAR: &str = "RETEX_SANDBOX";

/// The rules of a confined worker.
#[derive(Debug, Default)]
pub struct Rules {
    /// Directories read and written: the projects.
    pub write: Vec<PathBuf>,
    /// Directories read only, besides those of the system.
    pub read: Vec<PathBuf>,
    /// Whether TCP connections to ports 80 and 443 are allowed.
    pub network: bool,
}

impl Rules {
    /// The rules in [`VAR`], if it is set.
    pub fn from_env() -> Option<Result<Rules, String>> {
        let v = std::env::var(VAR).ok()?;
        Some(Rules::parse(&v))
    }

    fn parse(v: &str) -> Result<Rules, String> {
        let j: serde_json::Value = serde_json::from_str(v).map_err(|e| format!("{VAR}: {e}"))?;
        let dirs = |k: &str| -> Vec<PathBuf> {
            j[k].as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|d| d.as_str().map(PathBuf::from))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(Rules {
            write: dirs("write"),
            read: dirs("read"),
            network: j["network"].as_bool().unwrap_or(false),
        })
    }

    /// Whether `dir` is in one of the `write` directories.
    pub fn writable(&self, dir: &Path) -> bool {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        self.write.iter().any(|w| {
            let w = w.canonicalize().unwrap_or_else(|_| w.clone());
            dir.starts_with(&w)
        })
    }
}

/// The directory for the temporary files of a confined worker's
/// programs (`TMPDIR`, and `TMP` and `TEMP` on Windows): the system's
/// temporary directory is not writable for them.
pub fn temp_dir() -> PathBuf {
    crate::cache_dir().join("tmp")
}

/// The directories of a sandbox, sorted by what the builds may do there.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Read, and the programs in them run: the system's directories, the
    /// TeX trees, retex's own program and settings, the fonts.
    pub system: Vec<PathBuf>,
    /// Read only: the `read` directories of the rules.
    pub read: Vec<PathBuf>,
    /// Read and written: the projects and retex's caches.
    pub write: Vec<PathBuf>,
    /// Whether TCP connections to ports 80 and 443 are allowed.
    pub network: bool,
}

/// The plan of `rules` on this machine: the directories that exist,
/// resolved on macOS, whose sandbox compares resolved paths (`/etc` is
/// `/private/etc` there).
fn plan(rules: &Rules) -> Plan {
    let resolve = |v: Vec<PathBuf>| -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = v
            .into_iter()
            .filter(|d| d.exists())
            .map(|d| {
                if cfg!(target_os = "macos") {
                    d.canonicalize().unwrap_or(d)
                } else {
                    d
                }
            })
            .collect();
        out.dedup();
        out
    };
    let mut write = rules.write.clone();
    write.push(crate::cache_dir());
    // The TeX Live packages retex downloads, shared by its versions.
    write.push(crate::texlive_cache());
    Plan {
        system: resolve(system_read_dirs()),
        read: resolve(rules.read.clone()),
        write: resolve(write),
        network: rules.network,
    }
}

/// The directories a build reads besides the projects: the system's, the
/// TeX trees, the fonts and the user's settings for retex.
fn system_read_dirs() -> Vec<PathBuf> {
    let mut dirs = os_read_dirs();
    if let Ok(exe) = std::env::current_exe() {
        // On Windows the program alone: its directory may be a large
        // build directory, whose access lists would all change.
        if cfg!(windows) {
            dirs.push(exe);
        } else if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(d) = crate::config::path().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(d);
    }
    if let Some(home) = home() {
        dirs.push(home.join("texmf"));
        // The user's TeX Live trees (`~/.texlive2026`, ...).
        if let Ok(entries) = std::fs::read_dir(&home) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with(".texlive") {
                    dirs.push(e.path());
                }
            }
        }
    }
    // The TeX tree kpathsea finds, wherever it is installed.
    if let Ok(k) = retex_kpath::Kpathsea::new(crate::setup::kpath_options(false)) {
        for var in [
            "TEXMFROOT",
            "TEXMFDIST",
            "TEXMFLOCAL",
            "TEXMFSYSVAR",
            "TEXMFSYSCONFIG",
            "TEXMFHOME",
        ] {
            if let Some(v) = k.var_value(var) {
                dirs.push(PathBuf::from(v));
            }
        }
    }
    dirs
}

/// The user's home directory.
fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(target_os = "linux")]
fn os_read_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/usr",
        "/lib",
        "/lib32",
        "/lib64",
        "/bin",
        "/sbin",
        "/etc",
        "/opt",
        "/var/lib",
        "/nix/store",
        "/gnu/store",
        "/proc",
        "/sys/devices/system/cpu",
        "/sys/fs/cgroup",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(home) = home() {
        for d in [
            ".fonts",
            ".local/share/fonts",
            ".config/fontconfig",
            ".cache/fontconfig",
        ] {
            dirs.push(home.join(d));
        }
    }
    dirs
}

/// The system's directories on macOS: the system itself (`/System`
/// holds the shared cache of its libraries), the programs and libraries
/// of `/usr` (with MacTeX's `/usr/local/texlive`), those of Homebrew and
/// MacPorts (`/opt`), MacTeX's `/Library/TeX`, the fonts, and in
/// `/private/etc` and `/private/var/db/timezone` the files the C library
/// reads (names, time zones, certificates).
#[cfg(target_os = "macos")]
fn os_read_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/System",
        "/usr",
        "/bin",
        "/sbin",
        "/opt",
        "/Library/TeX",
        "/Library/Fonts",
        "/private/etc",
        "/private/var/db/timezone",
        "/nix/store",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(home) = home() {
        dirs.push(home.join("Library/Fonts"));
        // MacTeX's TEXMFHOME.
        dirs.push(home.join("Library/texmf"));
    }
    dirs
}

/// On Windows, the system's directories are readable in an AppContainer
/// already (see [`windows_preset`]); the user's fonts are not.
#[cfg(windows)]
fn os_read_dirs() -> Vec<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| vec![PathBuf::from(d).join(r"Microsoft\Windows\Fonts")])
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn os_read_dirs() -> Vec<PathBuf> {
    Vec::new()
}

/// What [`confine`] enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enforced {
    /// Every rule.
    Full,
    /// The rules on files; the network is restricted less than the rules
    /// say (Linux before 6.7: not at all; Windows: every port).
    #[cfg_attr(target_os = "macos", allow(dead_code))] // Seatbelt enforces all
    Partial,
}

/// A confined worker: its rules, and on Windows the container its
/// children run in.
pub struct Confined {
    /// The rules.
    pub rules: Rules,
    /// What is enforced.
    pub enforced: Enforced,
    #[cfg(windows)]
    container: windows::Container,
}

/// Confines this process and its future children to `rules` (on
/// Windows, prepares the container its children will run in). Call it
/// before any other thread starts: Landlock restricts the calling thread
/// and what it creates.
pub fn confine(rules: Rules) -> Result<Confined, String> {
    let _ = std::fs::create_dir_all(temp_dir());
    let _ = std::fs::create_dir_all(crate::texlive_cache());
    let plan = plan(&rules);
    confine_os(rules, &plan)
}

#[cfg(target_os = "linux")]
fn confine_os(rules: Rules, plan: &Plan) -> Result<Confined, String> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus, path_beneath_rules,
    };
    let err = |e: landlock::RulesetError| format!("Landlock: {e}");
    // The rights of files up to ABI 5; newer kernels' rights (Unix
    // sockets, among others) are not handled, so that name lookups keep
    // working.
    let abi = ABI::V5;
    let read = AccessFs::from_read(abi);
    let all = AccessFs::from_all(abi);
    let read_dirs: Vec<&PathBuf> = plan.system.iter().chain(&plan.read).collect();
    let ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))
        .map_err(err)?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(all)
        .map_err(err)?
        .handle_access(AccessNet::ConnectTcp | AccessNet::BindTcp)
        .map_err(err)?
        .create()
        .map_err(err)?
        .add_rules(path_beneath_rules(read_dirs, read))
        .map_err(err)?
        .add_rules(path_beneath_rules(&plan.write, all))
        .map_err(err)?
        // The null device, which programs open for writing.
        .add_rules(path_beneath_rules(["/dev/null", "/dev/zero"], all))
        .map_err(err)?
        .add_rules(path_beneath_rules(["/dev/urandom", "/dev/random"], read))
        .map_err(err)?;
    let ruleset = if plan.network {
        ruleset
            .add_rule(NetPort::new(443, AccessNet::ConnectTcp))
            .map_err(err)?
            .add_rule(NetPort::new(80, AccessNet::ConnectTcp))
            .map_err(err)?
    } else {
        ruleset
    };
    let status = ruleset.restrict_self().map_err(err)?;
    let enforced = match status.ruleset {
        RulesetStatus::FullyEnforced => Enforced::Full,
        RulesetStatus::PartiallyEnforced => Enforced::Partial,
        RulesetStatus::NotEnforced => {
            return Err("Landlock is not enabled in this kernel".to_owned());
        }
    };
    Ok(Confined { rules, enforced })
}

#[cfg(target_os = "macos")]
fn confine_os(rules: Rules, plan: &Plan) -> Result<Confined, String> {
    macos::init(&seatbelt_profile(plan))?;
    Ok(Confined {
        rules,
        enforced: Enforced::Full,
    })
}

#[cfg(windows)]
fn confine_os(rules: Rules, plan: &Plan) -> Result<Confined, String> {
    let container = windows::Container::create(&container_name(&rules), plan.network)?;
    let grants = grant_plan(plan, &windows_preset());
    container.apply(&grants, &crate::cache_dir().join("sandbox-grants.txt"))?;
    // The container may connect anywhere on the internet, not only to
    // ports 80 and 443.
    let enforced = if plan.network {
        Enforced::Partial
    } else {
        Enforced::Full
    };
    Ok(Confined {
        rules,
        enforced,
        container,
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn confine_os(_rules: Rules, _plan: &Plan) -> Result<Confined, String> {
    Err("the worker's sandbox needs Linux, macOS or Windows".to_owned())
}

/// A child process of the worker, started by [`spawn`].
pub enum Proc {
    /// Started by `std`.
    Std(Child),
    /// Started in the worker's AppContainer.
    #[cfg(windows)]
    Contained(windows::Contained),
}

impl Proc {
    /// Its process id.
    pub fn id(&self) -> u32 {
        match self {
            Proc::Std(c) => c.id(),
            #[cfg(windows)]
            Proc::Contained(c) => c.id(),
        }
    }

    /// Whether it ended (an error if that cannot be known).
    pub fn ended(&mut self) -> std::io::Result<bool> {
        match self {
            Proc::Std(c) => c.try_wait().map(|s| s.is_some()),
            #[cfg(windows)]
            Proc::Contained(c) => Ok(c.ended()),
        }
    }

    /// Ends it and waits for its end.
    pub fn kill(&mut self) {
        match self {
            Proc::Std(c) => {
                let _ = c.kill();
                let _ = c.wait();
            }
            #[cfg(windows)]
            Proc::Contained(c) => c.kill(),
        }
    }
}

/// A child process with its stdin and stdout.
pub struct Spawned {
    /// The process.
    pub proc: Proc,
    /// Its standard input.
    pub stdin: Box<dyn Write + Send>,
    /// Its standard output.
    pub stdout: Box<dyn Read + Send>,
}

/// Starts `cmd`, with its stdin and stdout piped and its stderr
/// discarded, in the container of `sandbox` on Windows.
pub fn spawn(sandbox: Option<&Confined>, cmd: &mut Command) -> std::io::Result<Spawned> {
    #[cfg(windows)]
    if let Some(s) = sandbox {
        let (proc, stdin, stdout) = s.container.spawn(cmd)?;
        return Ok(Spawned {
            proc: Proc::Contained(proc),
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
        });
    }
    #[cfg(not(windows))]
    let _ = sandbox;
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let missing = || std::io::Error::other("no pipe to the child");
    let stdin = child.stdin.take().ok_or_else(missing)?;
    let stdout = child.stdout.take().ok_or_else(missing)?;
    Ok(Spawned {
        proc: Proc::Std(child),
        stdin: Box::new(stdin),
        stdout: Box::new(stdout),
    })
}

/// The Seatbelt profile (SBPL) of `plan`: everything denied, then what a
/// build needs.
///
/// * Files: the metadata of any file (as with Landlock, which does not
///   restrict it), reading in the system's and the `read` directories,
///   reading and writing in the `write` ones, and the devices programs
///   use (`/dev/null`, `/dev/zero`, the random devices, and
///   `/dev/dtracehelper`, which the dynamic loader opens).
/// * Processes: forking, running the programs of the system's
///   directories (retex itself, biber, Ghostscript), and signals to the
///   processes of the same sandbox (a cancel, `SIGUSR1`).
/// * The system: reading `sysctl` values (the number of processors, the
///   page size), and the Mach services of the C library for user and
///   group names (`getpwuid`) and its notifications.
/// * The network, if allowed: TCP to ports 80 and 443, and the local
///   socket of the name resolver (`mDNSResponder`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn seatbelt_profile(plan: &Plan) -> String {
    let mut p = String::from("(version 1)\n(deny default)\n");
    let filters = |dirs: &[&PathBuf]| -> String {
        dirs.iter()
            .filter_map(|d| d.to_str())
            .map(|d| format!("\n    (subpath {})", sbpl_string(d)))
            .collect()
    };
    let system: Vec<&PathBuf> = plan.system.iter().collect();
    let read: Vec<&PathBuf> = plan.system.iter().chain(&plan.read).collect();
    let write: Vec<&PathBuf> = plan.write.iter().collect();
    p.push_str("(allow process-fork)\n");
    p.push_str(&format!("(allow process-exec{})\n", filters(&system)));
    p.push_str("(allow signal (target same-sandbox))\n");
    p.push_str("(allow sysctl-read)\n");
    p.push_str(
        "(allow mach-lookup\n    (global-name \"com.apple.system.opendirectoryd.libinfo\")\n    \
         (global-name \"com.apple.system.notification_center\")\n    \
         (global-name \"com.apple.logd\"))\n",
    );
    p.push_str(
        "(allow ipc-posix-shm-read-data (ipc-posix-name \"apple.shm.notification_center\"))\n",
    );
    p.push_str("(allow file-read-metadata)\n");
    p.push_str(&format!("(allow file-read*{})\n", filters(&read)));
    if !write.is_empty() {
        p.push_str(&format!(
            "(allow file-read* file-write*{})\n",
            filters(&write)
        ));
    }
    p.push_str(
        "(allow file-read* file-write-data\n    (literal \"/dev/null\")\n    \
         (literal \"/dev/zero\")\n    (literal \"/dev/dtracehelper\"))\n",
    );
    p.push_str("(allow file-ioctl (literal \"/dev/dtracehelper\"))\n");
    p.push_str(
        "(allow file-read*\n    (literal \"/dev/urandom\")\n    (literal \"/dev/random\"))\n",
    );
    if plan.network {
        p.push_str("(allow system-socket)\n");
        p.push_str(
            "(allow network-outbound\n    (remote tcp \"*:80\")\n    (remote tcp \"*:443\")\n    \
             (literal \"/private/var/run/mDNSResponder\"))\n",
        );
    }
    p
}

/// `s` as a string of SBPL (a Scheme string: `"` and `\` escaped).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sbpl_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Whom a directory is granted to in its access control list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Trustee {
    /// Every AppContainer (`ALL APPLICATION PACKAGES`, `S-1-15-2-1`), as
    /// the system's own directories and `Program Files` are: for what
    /// is not private (the TeX trees, the fonts, retex's program and
    /// settings).
    AllPackages,
    /// The worker's container only: the directories of its rules.
    Container,
}

/// A grant to the container, on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Grant {
    /// The directory (or file), with what is below it.
    pub path: PathBuf,
    /// Whom to.
    pub trustee: Trustee,
    /// Reading and writing (`Modify`); otherwise reading and running.
    pub write: bool,
}

/// The grants that let a container do what `plan` allows, besides the
/// directories in `preset` (readable in a container already). A
/// directory below one granted as much is not granted again: the
/// grants are inherited.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn grant_plan(plan: &Plan, preset: &[PathBuf]) -> Vec<Grant> {
    let mut wanted: Vec<Grant> = Vec::new();
    for d in &plan.write {
        wanted.push(Grant {
            path: d.clone(),
            trustee: Trustee::Container,
            write: true,
        });
    }
    for d in &plan.read {
        wanted.push(Grant {
            path: d.clone(),
            trustee: Trustee::Container,
            write: false,
        });
    }
    for d in &plan.system {
        if !preset.iter().any(|p| d.starts_with(p)) {
            wanted.push(Grant {
                path: d.clone(),
                trustee: Trustee::AllPackages,
                write: false,
            });
        }
    }
    // Parents first, and at one path, writing first.
    wanted.sort_by_key(|g| (g.path.components().count(), !g.write));
    let mut out: Vec<Grant> = Vec::new();
    for g in wanted {
        if !out
            .iter()
            .any(|o| g.path.starts_with(&o.path) && (o.write || !g.write))
        {
            out.push(g);
        }
    }
    out
}

/// The directories an AppContainer reads without a grant: the system's
/// and the programs installed for all users.
#[cfg(windows)]
fn windows_preset() -> Vec<PathBuf> {
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect()
}

/// The name of the AppContainer of `rules`: one per set of directories,
/// so that the grants made for one sandbox serve no other.
#[cfg_attr(not(windows), allow(dead_code))]
fn container_name(rules: &Rules) -> String {
    // FNV-1a: stable across Rust versions, unlike `DefaultHasher`.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (tag, dirs) in [(b"w", &rules.write), (b"r", &rules.read)] {
        for d in dirs {
            add(tag);
            add(d.to_string_lossy().as_bytes());
            add(&[0]);
        }
    }
    format!("retex.worker.{h:016x}")
}

/// Appends `arg` to the command line `out` (UTF-16), quoted as the C
/// runtime of Windows parses it: in double quotes if it is empty or has
/// spaces, tabs or quotes, with the backslashes before a quote doubled.
#[cfg_attr(not(windows), allow(dead_code))]
fn push_arg(out: &mut Vec<u16>, arg: &[u16]) {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    if !out.is_empty() {
        out.push(u16::from(b' '));
    }
    let plain = !arg.is_empty()
        && !arg
            .iter()
            .any(|&c| c == QUOTE || c == u16::from(b' ') || c == u16::from(b'\t'));
    if plain {
        out.extend_from_slice(arg);
        return;
    }
    out.push(QUOTE);
    let mut backslashes = 0;
    for &c in arg {
        if c == BACKSLASH {
            backslashes += 1;
        } else {
            if c == QUOTE {
                // Each backslash before a quote doubled, and the quote
                // escaped.
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    // Backslashes before the closing quote doubled.
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    out.push(QUOTE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_from_json() {
        let r = Rules::parse(r#"{"write":["/p"],"read":["/r"],"network":true}"#).unwrap();
        assert_eq!(r.write, [PathBuf::from("/p")]);
        assert_eq!(r.read, [PathBuf::from("/r")]);
        assert!(r.network);
        assert!(r.writable(Path::new("/p/sub")));
        assert!(!r.writable(Path::new("/pq")));
        assert!(!Rules::parse("{}").unwrap().network);
    }

    fn sample(network: bool) -> Plan {
        Plan {
            system: vec!["/usr".into(), "/Library/TeX".into()],
            read: vec!["/Users/u/fonts \"x\"".into()],
            write: vec![
                "/Users/u/paper".into(),
                "/Users/u/Library/Caches/retex".into(),
            ],
            network,
        }
    }

    #[test]
    fn seatbelt_profile_of_a_plan() {
        let p = seatbelt_profile(&sample(false));
        assert!(p.starts_with("(version 1)\n(deny default)\n"), "{p}");
        // Programs run from the system's directories only.
        assert!(
            p.contains(
                "(allow process-exec\n    (subpath \"/usr\")\n    (subpath \"/Library/TeX\"))\n"
            ),
            "{p}"
        );
        // Reading: the system's and the `read` directories, quoted.
        assert!(
            p.contains(
                "(allow file-read*\n    (subpath \"/usr\")\n    (subpath \"/Library/TeX\")\n    \
                 (subpath \"/Users/u/fonts \\\"x\\\"\"))\n"
            ),
            "{p}"
        );
        assert!(
            p.contains(
                "(allow file-read* file-write*\n    (subpath \"/Users/u/paper\")\n    \
                 (subpath \"/Users/u/Library/Caches/retex\"))\n"
            ),
            "{p}"
        );
        assert!(!p.contains("network"), "{p}");
        // The parentheses balance.
        let depth = p.chars().fold(0i32, |d, c| match c {
            '(' => d + 1,
            ')' => d - 1,
            _ => d,
        });
        assert_eq!(depth, 0);

        let n = seatbelt_profile(&sample(true));
        assert!(
            n.contains("(remote tcp \"*:80\")\n    (remote tcp \"*:443\")"),
            "{n}"
        );
        assert!(!n.contains("network-inbound"), "{n}");
    }

    #[test]
    fn grants_of_a_plan() {
        let plan = Plan {
            system: vec![
                "/w/texlive/2026".into(),
                "/w/texlive/2026/texmf-dist".into(),
                "/sys/fonts".into(),
                "/u/cache/retex/fonts".into(),
            ],
            read: vec!["/u/extra".into(), "/u/paper/figures".into()],
            write: vec!["/u/paper".into(), "/u/cache/retex".into()],
            network: false,
        };
        let g = grant_plan(&plan, &["/sys".into()]);
        let shown: Vec<(&str, Trustee, bool)> = g
            .iter()
            .map(|g| (g.path.to_str().unwrap(), g.trustee, g.write))
            .collect();
        assert_eq!(
            shown,
            [
                ("/u/paper", Trustee::Container, true),
                ("/u/extra", Trustee::Container, false),
                ("/u/cache/retex", Trustee::Container, true),
                ("/w/texlive/2026", Trustee::AllPackages, false),
            ]
        );
    }

    #[test]
    fn container_names() {
        let r = |w: &str| Rules {
            write: vec![w.into()],
            ..Rules::default()
        };
        let a = container_name(&r("/a"));
        assert!(a.starts_with("retex.worker.") && a.len() == 13 + 16, "{a}");
        assert_eq!(a, container_name(&r("/a")));
        assert_ne!(a, container_name(&r("/b")));
        // A directory read is not one written.
        let read = Rules {
            read: vec!["/a".into()],
            ..Rules::default()
        };
        assert_ne!(a, container_name(&read));
    }

    #[test]
    fn command_lines() {
        let line = |args: &[&str]| {
            let mut out = Vec::new();
            for a in args {
                push_arg(&mut out, &a.encode_utf16().collect::<Vec<_>>());
            }
            String::from_utf16(&out).unwrap()
        };
        assert_eq!(
            line(&[r"C:\retex\retex.exe", "--serve"]),
            r"C:\retex\retex.exe --serve"
        );
        assert_eq!(
            line(&[r"C:\Program Files\retex.exe", ""]),
            r#""C:\Program Files\retex.exe" """#
        );
        assert_eq!(line(&[r#"a"b"#]), r#""a\"b""#);
        assert_eq!(line(&[r#"a\"b"#]), r#""a\\\"b""#);
        assert_eq!(line(&[r"dir with space\"]), r#""dir with space\\""#);
        assert_eq!(line(&[r"a\b"]), r"a\b");
    }
}
