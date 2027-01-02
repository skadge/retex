use super::*;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retex-bundle-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn make_twice_and_extract() {
    use crate::bundle::read;
    let d = temp("make");
    let repo = Repository::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo"));
    let tlpdb =
        String::from_utf8(repo::unxz(&repo.get("tlpkg/texlive.tlpdb.xz").unwrap()).unwrap())
            .unwrap();
    let packages: BTreeSet<String> = ["demo", "hyphen-base", "kpathsea"]
        .map(str::to_owned)
        .into();
    let exclude = ["*.cfg".to_owned()];
    let fetcher = Fetcher {
        repository: repo.clone(),
        containers: Some(d.join("containers")),
    };
    let make_at = |out: &Path, locked: Option<&Lock>| {
        make(&Input {
            name: "test",
            year: 2025,
            tlpdb: &tlpdb,
            tlpdb_url: repo.base(),
            repository_tlpdb: None,
            packages: &packages,
            exclude: &exclude,
            licences: &d,
            source: Source::Repository,
            fetcher: &fetcher,
            out,
            locked,
            sizes: true,
        })
        .unwrap()
    };
    let a = make_at(&d.join("a"), None);
    let b = make_at(&d.join("b"), Some(&a.lock));
    assert_eq!(a.lock, b.lock);
    assert_eq!(a.archive.file_name().unwrap(), "retex-test-2025.tar.xz");
    assert!(d.join("containers/demo.r42.tar.xz").is_file());
    let demo = a.packages.iter().find(|p| p.name == "demo").unwrap();
    assert_eq!((demo.files, demo.excluded), (2, 1));
    assert!(demo.xz_bytes > 0);
    let sum = std::fs::read_to_string(d.join("a/retex-test-2025.tar.xz.sha256")).unwrap();
    assert_eq!(
        sum,
        format!("{}  retex-test-2025.tar.xz\n", a.lock.archive_sha256)
    );

    let cache = d.join("cache");
    let archive = std::fs::read(&a.archive).unwrap();
    assert!(read::extract(&archive, Some("00"), &cache).is_err());
    let bundle = read::extract(&archive, Some(&a.lock.archive_sha256), &cache).unwrap();
    assert_eq!((bundle.name.as_str(), bundle.year), ("test", 2025));
    assert_eq!(bundle.root, cache.join(&a.lock.archive_sha256[..16]));
    assert!(bundle.is_complete());
    assert_eq!(bundle.packages.len(), 3);
    let sty = bundle.root.join("texmf-dist/tex/latex/demo/demo.sty");
    assert_eq!(
        std::fs::metadata(&sty).unwrap().modified().unwrap(),
        std::time::UNIX_EPOCH
    );
    assert!(
        !bundle
            .root
            .join("texmf-dist/tex/latex/demo/demo.cfg")
            .exists()
    );
    // The excluded file is still in the bundle's database.
    let index = bundle.index().unwrap();
    assert!(
        index
            .package("demo")
            .unwrap()
            .runfiles
            .iter()
            .any(|f| f.ends_with("demo.cfg"))
    );
    let map = std::fs::read_to_string(
        bundle
            .root
            .join("texmf-var/fonts/map/pdftex/updmap/pdftex.map"),
    )
    .unwrap();
    assert!(map.contains("demo10 Demo-Regular"), "{map}");
    assert!(!bundle.root.join("installed.tsv").exists());
    // Again: the tree is there.
    let again = read::extract(&archive, None, &cache).unwrap();
    assert_eq!(again, bundle);
    assert!(read::unused(&cache, Some(&bundle.root)).is_empty());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_lock_of_other_revisions_fails_before_fetching() {
    let d = temp("moved");
    let repo = Repository::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo"));
    let tlpdb =
        String::from_utf8(repo::unxz(&repo.get("tlpkg/texlive.tlpdb.xz").unwrap()).unwrap())
            .unwrap();
    let packages: BTreeSet<String> = ["demo", "hyphen-base", "kpathsea"]
        .map(str::to_owned)
        .into();
    let make_with = |fetcher: &Fetcher, out: &Path, locked: Option<&Lock>| {
        make(&Input {
            name: "test",
            year: 2025,
            tlpdb: &tlpdb,
            tlpdb_url: repo.base(),
            repository_tlpdb: None,
            packages: &packages,
            exclude: &[],
            licences: &d,
            source: Source::Repository,
            fetcher,
            out,
            locked,
            sizes: false,
        })
    };
    let kept = Fetcher {
        repository: repo.clone(),
        containers: Some(d.join("containers")),
    };
    let a = make_with(&kept, &d.join("a"), None).unwrap();
    // The lock's packages from another address of the repository (a
    // mirror): the lock's archive, whose manifest has the lock's address.
    let elsewhere = make(&Input {
        name: "test",
        year: 2025,
        tlpdb: &tlpdb,
        tlpdb_url: "https://mirror.example.org/tlnet",
        repository_tlpdb: None,
        packages: &packages,
        exclude: &[],
        licences: &d,
        source: Source::Repository,
        fetcher: &kept,
        out: &d.join("e"),
        locked: Some(&a.lock),
        sizes: false,
    })
    .unwrap();
    assert_eq!(elsewhere.lock.tar_sha256, a.lock.tar_sha256);
    assert_eq!(elsewhere.lock.tlpdb_url, "https://mirror.example.org/tlnet");
    // The lock has revision 41 of `demo`, the repository 42.
    let mut lock = a.lock.clone();
    let demo = lock.packages.iter_mut().find(|p| p.name == "demo").unwrap();
    demo.revision = 41;
    let sum = demo.container_sha512.clone();
    // A repository that cannot be read: the error comes before any fetch.
    let nowhere = Fetcher {
        repository: Repository::new(&d.join("nowhere").to_string_lossy()),
        containers: None,
    };
    let e = make_with(&nowhere, &d.join("b"), Some(&lock)).unwrap_err();
    assert!(e.contains("`demo` (lock r41, repository r42)"), "{e}");
    assert!(e.contains("--containers"), "{e}");
    assert!(!e.contains("hyphen-base"), "{e}");
    // The same revision with another container checksum.
    let mut other = a.lock.clone();
    let demo = other
        .packages
        .iter_mut()
        .find(|p| p.name == "demo")
        .unwrap();
    demo.container_sha512 = "0".repeat(128);
    let e = make_with(&kept, &d.join("c"), Some(&other)).unwrap_err();
    assert!(
        e.contains("`demo` (lock r42, repository r42 with another container checksum)"),
        "{e}"
    );
    // A locked container among the kept ones is used: the check passes.
    std::fs::copy(
        d.join("containers/demo.r42.tar.xz"),
        d.join("containers/demo.r41.tar.xz"),
    )
    .unwrap();
    assert_eq!(
        sha512_hex(&std::fs::read(d.join("containers/demo.r41.tar.xz")).unwrap()),
        sum
    );
    let e = make_with(&kept, &d.join("d"), Some(&lock)).unwrap_err();
    assert!(
        e.contains("its container of revision 41 has no entry"),
        "{e}"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

/// A container `NAME.tar.xz` with these files.
fn container(files: &[(&str, &str)]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, text) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(text.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, name, text.as_bytes()).unwrap();
    }
    xz(&b.into_inner().unwrap()).unwrap()
}

/// A locked revision that the repository no longer has: the licence files
/// and the sources come from the kept containers of that revision, and a
/// missing one is an error.
#[test]
fn licences_and_sources_of_a_locked_revision() {
    let d = temp("locked-licences");
    let repo = Repository::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo"));
    let tlpdb =
        String::from_utf8(repo::unxz(&repo.get("tlpkg/texlive.tlpdb.xz").unwrap()).unwrap())
            .unwrap();
    let packages: BTreeSet<String> = ["hyphen-base", "kpathsea", "old"].map(str::to_owned).into();
    std::fs::write(d.join("GPL-2.0.txt"), "GPL").unwrap();
    let containers = d.join("containers");
    std::fs::create_dir_all(&containers).unwrap();
    let head = "name old\ncategory Package\nrevision 7\nrelocated 1\ncatalogue-license gpl2\n";
    let run = container(&[
        ("tex/latex/old/old.sty", "\\relax\n"),
        (
            "tlpkg/tlpobj/old.tlpobj",
            &format!("{head}runfiles size=1\n RELOC/tex/latex/old/old.sty\n"),
        ),
    ]);
    std::fs::write(containers.join("old.r7.tar.xz"), &run).unwrap();
    // The database has revision 8.
    let sum = "0".repeat(128);
    let tlpdb = format!(
        "{}\n\n{}containersize 1\ncontainerchecksum {sum}\ndoccontainersize 1\n\
         doccontainerchecksum {sum}\ndocfiles size=1\n RELOC/doc/latex/old/COPYING\n\
         srccontainersize 1\nsrccontainerchecksum {sum}\n\
         srcfiles size=1\n RELOC/source/latex/old/old.dtx\n\
         runfiles size=1\n RELOC/tex/latex/old/old.sty\n\n",
        tlpdb.trim_end(),
        head.replace("revision 7", "revision 8")
    );
    let fetcher = Fetcher {
        repository: repo.clone(),
        containers: Some(containers.clone()),
    };
    let lock_of = |name: &str| {
        let e = entry::parse(&tlpdb).remove(name).unwrap();
        let (revision, container_sha512) = match name {
            "old" => (7, sha512_hex(&run)),
            _ => (e.revision, e.run.checksum),
        };
        crate::bundle::lock::Locked {
            name: name.to_owned(),
            revision,
            container_sha512,
        }
    };
    let lock = Lock {
        name: "test".into(),
        year: 2025,
        packages: packages.iter().map(|p| lock_of(p)).collect(),
        ..Lock::default()
    };
    let make = || {
        make(&Input {
            name: "test",
            year: 2025,
            tlpdb: &tlpdb,
            tlpdb_url: repo.base(),
            repository_tlpdb: None,
            packages: &packages,
            exclude: &[],
            licences: &d,
            source: Source::Repository,
            fetcher: &fetcher,
            out: &d.join("out"),
            locked: Some(&lock),
            sizes: false,
        })
    };
    let e = make().unwrap_err();
    assert!(e.contains("lacks old.doc.r7.tar.xz"), "{e}");
    let doc = |revision: u32| {
        container(&[
            ("doc/latex/old/COPYING", "terms"),
            (
                "tlpkg/tlpobj/old.doc.tlpobj",
                &format!("name old.doc\nrevision {revision}\n"),
            ),
        ])
    };
    std::fs::write(containers.join("old.doc.r7.tar.xz"), doc(8)).unwrap();
    let e = make().unwrap_err();
    assert!(e.contains("is not revision 7"), "{e}");
    std::fs::write(containers.join("old.doc.r7.tar.xz"), doc(7)).unwrap();
    let e = make().unwrap_err();
    assert!(e.contains("lacks old.source.r7.tar.xz"), "{e}");
    let source = container(&[
        ("source/latex/old/old.dtx", "%"),
        (
            "tlpkg/tlpobj/old.source.tlpobj",
            "name old.source\nrevision 7\n",
        ),
    ]);
    std::fs::write(containers.join("old.source.r7.tar.xz"), &source).unwrap();
    let made = make().unwrap();
    let old = made.packages.iter().find(|p| p.name == "old").unwrap();
    assert!(
        old.licence_files
            .contains(&"LICENSES/old/COPYING".to_owned()),
        "{:?}",
        old.licence_files
    );
    let archive = std::fs::read(&made.archive).unwrap();
    let root = crate::bundle::read::extract(&archive, None, &d.join("cache"))
        .unwrap()
        .root;
    assert_eq!(
        std::fs::read(root.join("sources/old.source.r7.tar.xz")).unwrap(),
        source
    );
    std::fs::remove_dir_all(&d).unwrap();
}

/// A package without a `catalogue-license`: the licences of its files
/// come from `files.toml`, and a file that it does not name is `unknown`.
#[test]
fn licences_by_file() {
    let d = temp("licences");
    std::fs::write(d.join("PD.txt"), "public domain\n").unwrap();
    std::fs::write(
        d.join("files.toml"),
        "[[files]]\npackage = \"kpathsea\"\nlicence = \"lgpl\"\n\
         basis = \"directory\"\npaths = [\"texmf-dist/\", \"texmf-dist/none/\"]\n\
         [[files]]\npackage = \"hyphen-base\"\nlicence = \"pd\"\n\
         licence-files = [\"PD.txt\"]\nbasis = \"header\"\n\
         paths = [\"texmf-dist/tex/generic/config/language.us\", \"texmf-dist/gone.tex\", \
         \"texmf-var/tex/generic/config/language.dat\"]\n",
    )
    .unwrap();
    let repo = Repository::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/repo"));
    let tlpdb =
        String::from_utf8(repo::unxz(&repo.get("tlpkg/texlive.tlpdb.xz").unwrap()).unwrap())
            .unwrap();
    let report = make(&Input {
        name: "test",
        year: 2025,
        tlpdb: &tlpdb,
        tlpdb_url: repo.base(),
        repository_tlpdb: None,
        packages: &["hyphen-base", "kpathsea"].map(str::to_owned).into(),
        exclude: &[],
        licences: &d,
        source: Source::Repository,
        fetcher: &Fetcher {
            repository: repo.clone(),
            containers: None,
        },
        out: &d.join("out"),
        locked: None,
        sizes: false,
    })
    .unwrap();
    let p = report
        .packages
        .iter()
        .find(|p| p.name == "hyphen-base")
        .unwrap();
    assert_eq!(p.licence, ["pd"]);
    assert_eq!(p.licence_files, ["LICENSES/PD.txt"]);
    let [known, unknown] = &p.file_licences[..] else {
        panic!("{:?}", p.file_licences);
    };
    assert_eq!(
        known.paths,
        [
            "texmf-dist/tex/generic/config/language.us",
            "texmf-var/tex/generic/config/language.dat"
        ]
    );
    assert_eq!(unknown.licence, UNKNOWN);
    assert_eq!(known.paths.len() - 1 + unknown.paths.len(), p.files);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("`hyphen-base`: no licence is known for")
                && w.contains("language.us.def")),
        "{:?}",
        report.warnings
    );
    // The manifest has both tables, and still opens as a bundle.
    let archive = std::fs::read(&report.archive).unwrap();
    let bundle = crate::bundle::read::extract(&archive, None, &d.join("cache")).unwrap();
    let text = std::fs::read_to_string(bundle.root.join("MANIFEST.toml")).unwrap();
    let doc = crate::bundle::toml::parse(&text).unwrap();
    let files: Vec<_> = doc
        .tables("files")
        .filter(|t| t.str("package") == Some("hyphen-base"))
        .map(|t| (t.str("licence").unwrap(), t.list("licence-files")))
        .collect();
    assert_eq!(
        files,
        [
            ("pd", vec!["LICENSES/PD.txt".to_owned()]),
            (UNKNOWN, vec![])
        ]
    );
    assert!(bundle.root.join("LICENSES/PD.txt").is_file());
    std::fs::remove_dir_all(&d).unwrap();
}
