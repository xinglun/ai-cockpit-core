use super::*;
use std::os::unix::fs::symlink;

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        static ORDINAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = ORDINAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let label = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "cache-closeout-test-{}-{label}-{serial}",
            std::process::id()
        ));
        let mut b = fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn root(&self) -> std::path::PathBuf {
        self.0.join("managed")
    }
    fn native_child(&self) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        static IMAGE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let bytes = IMAGE.get_or_init(|| {
            let source = self.0.join("native_fixture.rs");
            fs::write(&source, include_str!("native_fixture.rs")).unwrap();
            let output = self.0.join("fixture-build");
            let result = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
                .args(["--edition", "2024"])
                .arg(source)
                .arg("-o")
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            fs::read(output).unwrap()
        });
        let out = self.0.join("native-child");
        fs::write(&out, bytes).unwrap();
        fs::set_permissions(&out, fs::Permissions::from_mode(0o700)).unwrap();
        out
    }
    fn id(&self) -> String {
        fs::read_dir(self.root())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .find(|id| valid_id(id))
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn age(path: &Path, t: SystemTime) {
    File::open(path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(t))
        .unwrap();
}

#[test]
fn same_owned_target_reuses_and_live_lease_excludes() {
    let f = Fixture::new();
    let root = f.root();
    let wrapper = f.native_child();
    assert_eq!(run(&root, None, &wrapper, &["cold".to_owned()]).unwrap(), 0);
    let id = f.id();
    assert_eq!(
        run(&root, Some(&id), &wrapper, &["+warm".to_owned()]).unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(root.join(&id).join("product")).unwrap(),
        "cold+warm"
    );
    let _lock = lease(&root, &id, false).unwrap();
    assert!(run(&root, Some(&id), &wrapper, &["forbidden".to_owned()]).is_err());
    assert!(clean(&root, &id, true).is_err());
    drop(_lock);
    assert_eq!(
        run(&root, Some(&id), &wrapper, &["ordinary-failure".into()]).unwrap(),
        37
    );
    assert!(run(&root, Some(&id), &wrapper, &["terminated".into()]).is_err());
    assert!(retire(&root, &id, "--cleanup-confirmed").is_err());
    assert!(run(&root, Some(&id), &wrapper, &[]).is_err());
}

#[test]
fn foreign_unretired_and_freshly_retired_are_held() {
    let f = Fixture::new();
    let root = f.root();
    let wrapper = f.native_child();
    assert_eq!(run(&root, None, &wrapper, &["test".to_owned()]).unwrap(), 0);
    let id = f.id();
    assert!(clean(&root, &id, true).is_err());
    assert!(retire(&root, &id, "--not-confirmed").is_err());
    retire(&root, &id, "--cleanup-confirmed").unwrap();
    assert!(clean(&root, &id, true).is_err());
    assert!(run(&root, Some(&id), &wrapper, &["forbidden".to_owned()]).is_err());
    assert!(clean(&root, "..", true).is_err());
    let foreign = "ffffffffffffffffffffffffffffffff";
    fs::create_dir(root.join(foreign)).unwrap();
    assert!(clean(&root, foreign, true).is_err());
    assert!(root.join(foreign).is_dir());
    summary(&root).unwrap();
    fs::write(f.0.join(".git"), b"gitdir: unavailable\n").unwrap();
    assert!(run(&root, None, &wrapper, &[]).is_err());
}

#[test]
fn old_confirmed_target_dry_run_and_link_refusal_before_synthetic_cleanup() {
    let f = Fixture::new();
    let root = f.root();
    let wrapper = f.native_child();
    assert_eq!(run(&root, None, &wrapper, &["test".to_owned()]).unwrap(), 0);
    let id = f.id();
    let target = root.join(&id);
    let product = target.join("product");
    let outside = f.0.join("preserved");
    fs::write(&outside, "git/logs/receipts").unwrap();
    let old = SystemTime::now() - Duration::from_secs(AGE * 2);
    {
        let mut lock = lease(&root, &id, false).unwrap();
        let mut r = Record::read(&mut lock).unwrap();
        r.state = State::Retired(old.duration_since(UNIX_EPOCH).unwrap().as_secs());
        r.write(&mut lock).unwrap();
    }
    age(&product, old);
    let link = target.join("link");
    symlink(&outside, &link).unwrap();
    age(&target, old);
    assert!(clean(&root, &id, true).is_err());
    fs::remove_file(link).unwrap();
    age(&target, old);
    clean(&root, &id, false).unwrap();
    assert!(product.is_file());
    clean(&root, &id, true).unwrap();
    assert!(!target.exists());
    assert_eq!(fs::read_to_string(outside).unwrap(), "git/logs/receipts");
}

#[test]
fn owned_shebang_script_is_refused_before_any_child_effect() {
    let f = Fixture::new();
    let root = f.root();
    let candidate = f.0.join("local-executable");
    let marker = f.0.join("interpreter-ran");
    fs::write(&candidate, "#!/bin/bash\n: > \"$2\"\n").unwrap();
    fs::set_permissions(
        &candidate,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
    )
    .unwrap();
    let outcome = run(
        &root,
        None,
        &candidate,
        &[marker.to_str().unwrap().to_owned()],
    );
    assert!(
        !marker.exists(),
        "an interpreter executed the supposedly refused child: {outcome:?}"
    );
    assert!(
        outcome.is_err(),
        "owned and executable is not equivalent to native"
    );
}

#[test]
fn mismatched_architecture_and_changed_native_image_are_held() {
    let f = Fixture::new();
    let exe = f.native_child();
    let admitted = NativeChild::admit(&exe).unwrap();
    let mut wrong = fs::read(&exe).unwrap();
    wrong[4..8].copy_from_slice(&0u32.to_le_bytes());
    fs::write(&exe, wrong).unwrap();
    assert!(admitted.recheck().is_err());
    assert!(run(&f.root(), None, &exe, &["must-not-run".to_owned()]).is_err());
    assert!(!f.root().exists());
}

#[test]
fn cache_lease_rejects_unobserved_return_and_only_retired_age_reaches_scan() {
    for state in [State::Incomplete, State::Returned, State::Retired(100)] {
        assert_eq!(
            reuse_lease!(state),
            (state == State::Returned).then_some(State::Incomplete)
        );
        assert_eq!(return_lease!(state, None::<u8>), None);
        assert_eq!(
            return_lease!(state, Some(9u8)),
            (state == State::Incomplete).then_some((State::Returned, 9))
        );
        assert_eq!(
            retire_lease!(
                state,
                "--not-confirmed",
                100,
                |left: &str, right: &str| left == right
            ),
            None
        );
        assert_eq!(
            retire_lease!(
                state,
                "--cleanup-confirmed",
                100,
                |left: &str, right: &str| left == right
            ),
            (state == State::Returned).then_some(State::Retired(100))
        );
        assert!(!age_candidate!(state, 99));
        assert_eq!(age_candidate!(state, 100), state == State::Retired(100));
    }
}

#[test]
fn actual_target_identity_and_exit_code_are_exact() {
    for status in [
        None,
        Some(-1),
        Some(0),
        Some(37),
        Some(255),
        Some(256),
        Some(i32::MAX),
    ] {
        assert_eq!(
            observed_wrapper_exit_code!(status),
            status.and_then(|n| u8::try_from(n).ok())
        );
    }
    for (kind, owner, current_owner, mode, links, expected) in [
        (true, 501u32, 501u32, 0o600u32, 1u64, true),
        (true, 501u32, 502u32, 0o600u32, 1u64, false),
        (true, 501u32, 501u32, 0o640u32, 1u64, false),
        (true, 501u32, 501u32, 0o600u32, 2u64, false),
    ] {
        assert_eq!(
            private_owned_lease_metadata!(kind, owner, current_owner, mode, links),
            expected
        );
    }
    let f = Fixture::new();
    let root = f.root();
    let wrapper = f.native_child();
    run(&root, None, &wrapper, &["fixture".to_owned()]).unwrap();
    let id = f.id();
    let original = root.join(&id);
    fs::rename(&original, f.0.join("displaced-owned-target")).unwrap();
    let mut b = fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(&original).unwrap();
    assert!(run(&root, Some(&id), &wrapper, &["must-not-run".to_owned()]).is_err());
    assert!(retire(&root, &id, "--cleanup-confirmed").is_err());
    assert!(clean(&root, &id, false).is_err());
    assert!(!original.join("product").exists());
    assert!(f.0.join("displaced-owned-target").join("product").is_file());
}
