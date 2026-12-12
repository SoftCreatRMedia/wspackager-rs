use flate2::read::GzDecoder;
use std::{collections::BTreeMap, fs, io::Read, path::Path, process::Command};
use wspackager::{Options, run};

fn write(root: &Path, file: &str, data: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn manifest(root: &Path, instructions: &str) {
    write(
        root,
        "package.xml",
        &format!(
            r#"<package name="test.package">
        <packageinformation><version>1.0.0 dev 1</version></packageinformation>
        <authorinformation><author>Test</author></authorinformation>
        <instructions type="install">{instructions}</instructions>
        <instructions type="update"><void/><instruction type="file">ignored.tar</instruction></instructions>
        </package>"#
        ),
    );
}

fn options(root: &Path) -> Options {
    Options {
        source: root.into(),
        destination: root.join("build/{name}/{version}.tgz"),
        ..Options::default()
    }
}

fn unpack(input: impl Read) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in tar::Archive::new(input).entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().replace('\\', "/");
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        assert!(files.insert(name, data).is_none());
    }
    files
}

#[test]
fn glob_deduplication_defaults_and_nested_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    manifest(
        root,
        r#"<instruction type="language"/><instruction type="language">language/en.xml</instruction>
        <instruction type="script">db/**/@(init|upgrade)[0-9].php</instruction>
        <instruction type="file"/><instruction type="acpTemplate"/><instruction type="sql"/>"#,
    );
    for file in [
        "language/en.xml",
        "language/de.xml",
        "language/.hidden.xml",
        "language/a.txt",
        "db/init1.php",
        "db/sub/upgrade2.php",
        "db/sub/no.php",
        "install.sql",
        "acptemplates/test.tpl",
        "files/lib/SomeFile.class.php",
    ] {
        write(root, file, file);
    }
    let long = format!("lib/{}.class.php", "Path".repeat(34));
    write(root, &format!("files/{long}"), "long");
    let build = run(&options(root)).unwrap();
    assert_eq!(
        build.result.path,
        root.join("build/test.package/1.0.0_dev_1.tgz")
    );
    let data = fs::read(&build.result.path).unwrap();
    let files = unpack(GzDecoder::new(data.as_slice()));
    assert_eq!(
        build.entries,
        [
            "acptemplates.tar",
            "db/init1.php",
            "db/sub/upgrade2.php",
            "files.tar",
            "install.sql",
            "language/de.xml",
            "language/en.xml",
            "package.xml"
        ]
    );
    assert_eq!(unpack(files["files.tar"].as_slice())[&long], b"long");
    assert_eq!(
        unpack(files["acptemplates.tar"].as_slice())["test.tpl"],
        b"acptemplates/test.tpl"
    );
    assert_eq!(files["db/sub/upgrade2.php"], b"db/sub/upgrade2.php");
    assert_eq!(
        fs::read(run(&options(root)).unwrap().result.path).unwrap(),
        data
    );
    assert!(!root.join("files.tar").exists());
}

#[test]
fn nested_dependency_is_a_complete_archive() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/prepack-include-package");
    let output = Command::new(env!("CARGO_BIN_EXE_wspackager"))
        .current_dir(dir.path())
        .arg("--source")
        .arg(source)
        .args(["--json", "-q", "--destination=output.tar"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["result"]["filename"], "output.tar");
    assert!(output.stderr.is_empty());
    let outer = unpack(fs::File::open(dir.path().join("output.tar")).unwrap());
    let child = unpack(GzDecoder::new(
        outer["requirements/com.example.test.level2.tar.gz"].as_slice(),
    ));
    assert!(String::from_utf8_lossy(&child["package.xml"]).contains("com.example.test.level2"));
    assert_eq!(
        unpack(child["templates.tar"].as_slice())["test.tpl"],
        include_bytes!(
            "../test/prepack-include-package/requirements/simple-package/templates/test.tpl"
        )
    );
}

#[test]
fn rejects_ambiguous_prepack_roots_and_reports_all_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    manifest(
        root,
        r#"<instruction type="file"/><instruction type="template"/>
      <instruction type="script">db.php</instruction><instruction type="script">missing.php</instruction>"#,
    );
    for path in ["files/db.php", "templates/db.php"] {
        write(root, path, "shared");
    }
    let error = run(&options(root)).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("REQUIRED_FILES_AMBIGUOUS"));
    assert_eq!(
        error.meta["ambiguous"][0]["roots"],
        serde_json::json!(["files", "templates"])
    );
    assert_eq!(error.meta["files"][0], "missing.php");
    assert!(!root.join("build").exists());
}

#[test]
fn concurrent_builds_never_share_generated_archives() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    manifest(root, r#"<instruction type="file"/>"#);
    write(root, "files/test.txt", "payload");
    std::thread::scope(|scope| {
        let jobs = (0..5)
            .map(|i| {
                scope.spawn(move || {
                    let options = Options {
                        destination: root.join(format!("{i}.tar")),
                        ..options(root)
                    };
                    fs::read(run(&options).unwrap().result.path).unwrap()
                })
            })
            .collect::<Vec<_>>();
        let archives = jobs
            .into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>();
        assert!(archives.windows(2).all(|pair| pair[0] == pair[1]));
    });
    assert!(!root.join("files.tar").exists());
}

#[cfg(unix)]
#[test]
fn special_files_are_rejected_before_reading_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    manifest(root, r#"<instruction type="file"/>"#);
    fs::create_dir(root.join("files")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(root.join("files/socket")).unwrap();
    let error = run(&options(root)).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("SOURCE_FILE_TYPE_INVALID"));
}

#[test]
fn malformed_xml_reports_the_parser_location() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "package.xml",
        "<package>\n  <name>test</invalid>\n</package>",
    );
    let error = run(&options(root.path())).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("PACKAGE_XML_INVALID"));
    assert_eq!(error.meta["line"], 2);
    assert!(error.meta["column"].as_u64().unwrap() > 0);
    assert!(error.meta["reason"].as_str().unwrap().contains("invalid"));
}
