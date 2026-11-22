//! The worker's confinement by the operating system
//! (`docs/design/embedding.md`, "Confinement"): on Linux, Landlock
//! rules that the worker sets on itself before its first build, and that
//! its child processes (the builds, BibTeX, biber, Ghostscript) inherit.
//!
//! The worker reads its rules from [`VAR`], as JSON:
//! `{"read":[dirs],"write":[dirs],"network":true}`. It may write in the
//! `write` directories (the projects) and in retex's cache, read there
//! and in the `read` directories, the system's directories and the TeX
//! trees; `network` allows TCP connections to the ports of HTTP and
//! HTTPS only (for package downloads), and `false` none.

use std::path::{Path, PathBuf};

/// The variable that carries the rules.
pub const VAR: &str = "RETEX_SANDBOX";

/// The rules of a confined worker.
#[derive(Debug, Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // confined on Linux only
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
/// programs (`TMPDIR`): `/tmp` is not writable for them.
pub fn temp_dir() -> PathBuf {
    crate::cache_dir().join("tmp")
}

/// The directories a build reads besides the projects: the system's, the
/// TeX trees, the fonts and the user's settings for retex.
#[cfg(target_os = "linux")]
fn system_read_dirs() -> Vec<PathBuf> {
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
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        dirs.push(d.to_path_buf());
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for d in [
            "texmf",
            ".fonts",
            ".local/share/fonts",
            ".config/fontconfig",
            ".cache/fontconfig",
            ".config/retex",
        ] {
            dirs.push(home.join(d));
        }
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
    if let Ok(k) = retex_kpath::Kpathsea::new(crate::kpath_options(false)) {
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

/// What [`confine`] enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Enforced {
    /// Every rule.
    Full,
    /// The rules on files, and on the network only if the kernel can.
    Partial,
}

/// Confines this process and its future children to `rules`. Call it
/// before any other thread starts: it restricts the calling thread and
/// what it creates.
#[cfg(target_os = "linux")]
pub fn confine(rules: &Rules) -> Result<Enforced, String> {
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
    let cache = crate::cache_dir();
    let _ = std::fs::create_dir_all(temp_dir());
    let mut read_dirs = system_read_dirs();
    read_dirs.extend(rules.read.iter().cloned());
    let existing =
        |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter(|d| d.exists()).cloned().collect() };
    let mut write_dirs = rules.write.clone();
    write_dirs.push(cache);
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
        .add_rules(path_beneath_rules(existing(&read_dirs), read))
        .map_err(err)?
        .add_rules(path_beneath_rules(existing(&write_dirs), all))
        .map_err(err)?
        // The null device, which programs open for writing.
        .add_rules(path_beneath_rules(["/dev/null", "/dev/zero"], all))
        .map_err(err)?
        .add_rules(path_beneath_rules(["/dev/urandom", "/dev/random"], read))
        .map_err(err)?;
    let ruleset = if rules.network {
        ruleset
            .add_rule(NetPort::new(443, AccessNet::ConnectTcp))
            .map_err(err)?
            .add_rule(NetPort::new(80, AccessNet::ConnectTcp))
            .map_err(err)?
    } else {
        ruleset
    };
    let status = ruleset.restrict_self().map_err(err)?;
    match status.ruleset {
        RulesetStatus::FullyEnforced => Ok(Enforced::Full),
        RulesetStatus::PartiallyEnforced => Ok(Enforced::Partial),
        RulesetStatus::NotEnforced => Err("Landlock is not enabled in this kernel".to_owned()),
    }
}

/// Confines this process: not available on this system.
#[cfg(not(target_os = "linux"))]
pub fn confine(_rules: &Rules) -> Result<Enforced, String> {
    Err("the worker's sandbox needs Linux (Landlock)".to_owned())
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
}
