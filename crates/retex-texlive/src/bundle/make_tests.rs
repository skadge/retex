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
