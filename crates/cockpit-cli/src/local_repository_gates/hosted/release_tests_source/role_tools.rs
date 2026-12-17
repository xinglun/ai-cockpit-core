use super::*;

#[derive(Clone)]
pub(super) struct ShadowPins {
    pub(super) base: String,
    pub(super) head: String,
    pub(super) tree: String,
    pub(super) runtime_sha: String,
    pub(super) shadow_sha: String,
}

pub(super) fn with_pinned_tools(
    runtime: &Path,
    pins: &ShadowPins,
    base: &str,
    head: &str,
    tree: &str,
    run: impl FnOnce(&RuntimeTools) -> Result<Value>,
) -> Result<Value> {
    ensure!(
        pins.base == base && pins.head == head && pins.tree == tree,
        "reviewed shadow tool pins are not bound to this base, candidate and tree"
    );
    let tools = RuntimeTools::at(
        runtime,
        &runtime.with_file_name("cockpit-runtime-shadow-policy"),
    )?;
    ensure!(
        tools.runtime_sha == pins.runtime_sha && tools.shadow_sha == pins.shadow_sha,
        "registered Runtime or shadow policy executable differs from the reviewed parent pin"
    );
    let row = run(&tools)?;
    tools.recheck()?;
    Ok(row)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RuntimeTools {
    pub(super) runtime: PathBuf,
    pub(super) runtime_sha: String,
    pub(super) shadow: PathBuf,
    pub(super) shadow_sha: String,
}

impl RuntimeTools {
    fn at(runtime: &Path, shadow: &Path) -> Result<Self> {
        ensure!(
            runtime.is_absolute()
                && runtime.file_name().is_some_and(|name| name == "ai-cockpit")
                && shadow.is_absolute()
                && runtime.canonicalize()? == runtime
                && shadow.canonicalize()? == shadow
                && runtime.parent() == shadow.parent()
                && shadow
                    .file_name()
                    .is_some_and(|name| name == "cockpit-runtime-shadow-policy")
                && fs::symlink_metadata(runtime)?.is_file()
                && fs::symlink_metadata(shadow)?.is_file(),
            "diagnostic Runtime and shadow tool are not in the same exact owned bundle"
        );
        Ok(Self {
            runtime: runtime.to_owned(),
            runtime_sha: cockpit_release::manifest::sha256_file(runtime)?,
            shadow: shadow.to_owned(),
            shadow_sha: cockpit_release::manifest::sha256_file(shadow)?,
        })
    }

    pub(super) fn recheck(&self) -> Result<()> {
        ensure!(
            Self::at(&self.runtime, &self.shadow)? == *self,
            "diagnostic Runtime or shadow executable changed before terminal observation"
        );
        Ok(())
    }
}

#[test]
fn shadow_tool_readback_refuses_foreign_directory_and_changed_executable() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let bundle = root.join("bundle");
    fs::create_dir(&bundle).unwrap();
    let runtime = bundle.join("ai-cockpit");
    let shadow = bundle.join("cockpit-runtime-shadow-policy");
    fs::write(&runtime, b"runtime identity fixture").unwrap();
    fs::write(&shadow, b"shadow identity fixture").unwrap();
    let tools = RuntimeTools::at(&runtime, &shadow).unwrap();
    assert!(tools.recheck().is_ok());
    let foreign = root.join("cockpit-runtime-shadow-policy");
    fs::write(&foreign, b"shadow identity fixture").unwrap();
    assert!(RuntimeTools::at(&runtime, &foreign).is_err());
    fs::write(&shadow, b"shadow changed mid-run").unwrap();
    assert!(tools.recheck().is_err());
}

#[test]
fn shadow_receipt_requires_bound_pins_before_and_after_operation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let runtime = root.join("ai-cockpit");
    let shadow = root.join("cockpit-runtime-shadow-policy");
    fs::write(&runtime, b"trusted runtime fixture").unwrap();
    fs::write(&shadow, b"trusted shadow fixture").unwrap();
    let pins = ShadowPins {
        base: "a".repeat(40),
        head: "b".repeat(40),
        tree: "c".repeat(40),
        runtime_sha: cockpit_release::manifest::sha256_file(&runtime).unwrap(),
        shadow_sha: cockpit_release::manifest::sha256_file(&shadow).unwrap(),
    };
    let foreign_scope = with_pinned_tools(
        &runtime,
        &pins,
        &pins.head,
        &pins.head,
        &pins.tree,
        |_| -> Result<Value> { panic!("foreign base reached shadow child") },
    );
    assert!(foreign_scope.is_err());

    let mut invalid = pins.clone();
    invalid.runtime_sha = "0".repeat(64);
    let unavailable = with_pinned_tools(
        &runtime,
        &invalid,
        &pins.base,
        &pins.head,
        &pins.tree,
        |_| -> Result<Value> { panic!("unapproved runtime reached shadow child") },
    );
    assert!(unavailable.is_err());

    fs::write(&shadow, b"changed before launch").unwrap();
    let mismatch = with_pinned_tools(
        &runtime,
        &pins,
        &pins.base,
        &pins.head,
        &pins.tree,
        |_| -> Result<Value> { panic!("unapproved shadow reached shadow child") },
    );
    assert!(mismatch.is_err());
    fs::write(&shadow, b"trusted shadow fixture").unwrap();

    let mut run = false;
    let result = with_pinned_tools(&runtime, &pins, &pins.base, &pins.head, &pins.tree, |_| {
        run = true;
        fs::write(&shadow, b"changed after launch").unwrap();
        Ok(json!({"state":"observed"}))
    });
    assert!(run);
    assert!(
        result.is_err(),
        "terminal must not carry an observation after mutation"
    );
}
