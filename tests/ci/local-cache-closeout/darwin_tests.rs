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
    fn wrapper(&self) -> std::path::PathBuf {
        let p = self.0.join("wrapper.sh");
        fs::write(&p, "set -eu\n[[ \"$1\" == \"$CARGO_TARGET_DIR\" ]]\nprintf '%s' \"$2\" >> \"$1/product\"\n").unwrap();
        p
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
    let wrapper = f.wrapper();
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
    fs::write(&wrapper, "kill -KILL $$\n").unwrap();
    assert!(run(&root, Some(&id), &wrapper, &[]).is_err());
    assert!(retire(&root, &id).is_err());
    assert!(run(&root, Some(&id), &wrapper, &[]).is_err());
}

#[test]
fn foreign_unretired_and_freshly_retired_are_held() {
    let f = Fixture::new();
    let root = f.root();
    let wrapper = f.wrapper();
    assert_eq!(run(&root, None, &wrapper, &["test".to_owned()]).unwrap(), 0);
    let id = f.id();
    assert!(clean(&root, &id, true).is_err());
    retire(&root, &id).unwrap();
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
    let wrapper = f.wrapper();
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
