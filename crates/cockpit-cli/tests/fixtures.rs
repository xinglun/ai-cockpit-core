use std::{fs, path::PathBuf};

use cockpit_release::manifest::ReleaseManifest;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/release/fixtures")
        .join(name)
}

#[test]
fn valid_release_fixture_matches_the_wire_contract() {
    let value = fs::read_to_string(fixture("manifest-valid.json")).unwrap();
    let manifest = ReleaseManifest::parse_str(&value).unwrap();
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(manifest.artifacts().len(), 4);
}

#[test]
fn invalid_release_fixture_is_rejected_strictly() {
    let value = fs::read_to_string(fixture("manifest-invalid.json")).unwrap();
    let error = ReleaseManifest::parse_str(&value).expect_err("unknown fields must fail closed");
    assert!(error.to_string().contains("unknown"));
}

#[test]
fn formula_archive_reference_uses_the_manifest_tag_and_target_filename() {
    let run = |manifest: &str, target: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .arg("formula-archive-reference")
            .arg("--manifest")
            .arg(fixture(manifest))
            .args(["--target", target])
            .output()
            .unwrap()
    };
    let output = run("manifest-valid.json", "aarch64-apple-darwin");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"v0.1.0\tai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz\n"
    );
    for (manifest, target) in [
        ("manifest-invalid.json", "aarch64-apple-darwin"),
        ("manifest-valid.json", "unknown-target"),
    ] {
        let failed = run(manifest, target);
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(failed.stdout.is_empty());
    }
}

#[test]
fn formula_smoke_serves_one_archive_over_loopback() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Ipv4Addr, TcpStream},
        process::{Child, Command, Stdio},
        time::Duration,
    };

    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let manifest = fixture("manifest-valid.json");
    let archive = "ai-cockpit-v0.1.0-aarch64-apple-darwin.tar.gz";
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args(["serve-formula-archive", "--manifest"])
            .arg(&manifest)
            .arg("--dist")
            .arg(directory.path())
            .args(["--target", "aarch64-apple-darwin"]);
        command
    };
    let missing = command().output().unwrap();
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(missing.stdout.is_empty(), "{missing:?}");

    fs::write(directory.path().join(archive), b"x").unwrap();
    let mut server = Server(command().stdout(Stdio::piped()).spawn().unwrap());
    let mut port = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let port: u16 = port
        .trim()
        .parse()
        .expect("server must publish its loopback port");
    assert_ne!(port, 0);
    let address = (Ipv4Addr::LOCALHOST, port);
    let request = |method: &str, path: &str| {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        (headers.to_owned(), body.to_owned())
    };
    let route = format!("/v0.1.0/{archive}");
    for (method, expected) in [("GET", "x"), ("HEAD", ""), ("GET", "x")] {
        let (headers, body) = request(method, &route);
        assert!(headers.starts_with("HTTP/1.0 200 OK\r\n"), "{headers}");
        assert!(headers.contains("\r\nContent-Length: 1\r\n"), "{headers}");
        assert_eq!(body, expected);
    }
    let (headers, body) = request("GET", "/v0.1.0/another.tar.gz");
    assert!(
        headers.starts_with("HTTP/1.0 404 Not Found\r\n"),
        "{headers}"
    );
    assert!(body.is_empty());
    drop(server);
    assert!(TcpStream::connect(address).is_err());
}
