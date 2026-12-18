use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: u64 = 1024 * 1024;
const LANES: [&str; 5] = ["libraries", "harness-a", "harness-b", "rustdoc", "scanner"];

pub(super) fn read(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= LIMIT,
        "invalid Mac receipt input file"
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "oversized Mac receipt input");
    Ok(bytes)
}

fn json_file(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read(path)?).context("decode Mac receipt input")
}

fn now_utc_ms() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

fn keyset(value: &Value) -> Result<BTreeSet<(String, String, String)>> {
    let values = value.as_array().context("missing scoped Mac target set")?;
    ensure!(
        !values.is_empty() && values.len() <= 4096,
        "invalid scoped Mac target count"
    );
    let mut keys = BTreeSet::new();
    for id in values {
        let package = id["package"].as_str().context("missing Mac package")?;
        let target = id["target"].as_str().context("missing Mac target")?;
        let source = id["source"].as_str().context("missing Mac target source")?;
        ensure!(
            !package.is_empty()
                && !target.is_empty()
                && !source.is_empty()
                && Path::new(source)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))),
            "invalid scoped Mac target identity"
        );
        ensure!(
            keys.insert((package.into(), target.into(), source.into())),
            "duplicate scoped Mac target identity"
        );
    }
    Ok(keys)
}

fn verify_head(scope: &Value) -> Result<String> {
    let head = Command::new("git").args(["rev-parse", "HEAD"]).output()?;
    let status = Command::new("git")
        .args(["status", "--porcelain=v1"])
        .output()?;
    ensure!(
        head.status.success()
            && status.status.success()
            && status.stdout.is_empty()
            && std::str::from_utf8(&head.stdout)?.trim()
                == scope["source"]
                    .as_str()
                    .context("missing Mac source binding")?,
        "Mac receipt checkout does not match sealed scope"
    );
    let lock = read(Path::new("Cargo.lock"))?;
    ensure!(
        scope["cargoLock"] == format!("{:x}", Sha256::digest(lock)),
        "Mac receipt Cargo.lock differs"
    );
    Ok(std::str::from_utf8(&head.stdout)?.trim().to_owned())
}

type TargetKey = (String, String, String);
type Namespace = BTreeMap<TargetKey, (String, Vec<String>)>;

fn namespace(inventory: &Value, lane: &str) -> Result<Namespace> {
    let scoped = keyset(&inventory["lanes"][lane]["logical"])?;
    let native = inventory["native"]
        .as_array()
        .context("missing Mac feature inventory")?;
    let mut found = BTreeMap::new();
    for entry in native {
        let id = keyset(&json!([entry["logicalIdentity"]]))?
            .into_iter()
            .next()
            .context("missing logical identity")?;
        if !scoped.contains(&id) {
            continue;
        }
        let kind = entry["kind"].as_str().context("missing Mac target kind")?;
        ensure!(
            matches!(kind, "lib" | "bin" | "test"),
            "invalid Mac target kind"
        );
        ensure!(
            lane != "rustdoc" || kind == "lib",
            "Rustdoc scope is not a library"
        );
        let mut features = entry["features"]
            .as_array()
            .context("missing Mac target features")?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .context("invalid Mac feature name")
            })
            .collect::<Result<Vec<_>>>()?;
        features.sort_unstable();
        ensure!(
            features.windows(2).all(|pair| pair[0] != pair[1]),
            "duplicate Mac feature name"
        );
        let kind = if lane == "rustdoc" { "doc" } else { kind };
        ensure!(
            found.insert(id, (kind.to_owned(), features)).is_none(),
            "duplicate Mac scoped feature identity"
        );
    }
    ensure!(
        found.keys().eq(scoped.iter()),
        "incomplete Mac scoped feature namespace"
    );
    Ok(found)
}

fn check_command(plan: &Value, lane: &str, expected: &Namespace) -> Result<()> {
    let argv = plan["command"]
        .as_array()
        .context("missing Mac role command")?;
    if lane == "scanner" {
        ensure!(
            argv.is_empty()
                && expected.len() == 1
                && expected
                    .keys()
                    .any(|(package, target, _)| package == "cockpit-isolation"
                        && target == "scanner"),
            "invalid reserved Mac scanner command"
        );
        return Ok(());
    }
    ensure!(
        argv.len() >= 6
            && argv[0].as_str().is_some_and(|name| {
                let path = Path::new(name);
                path.is_absolute() && path.file_name().is_some_and(|file| file == "cargo")
            })
            && argv[1..5] == ["test", "--locked", "--offline", "--workspace"],
        "Mac role command is not exact locked workspace mode"
    );
    if lane == "libraries" || lane == "rustdoc" {
        let flag = if lane == "libraries" {
            "--lib"
        } else {
            "--doc"
        };
        let kind = if lane == "libraries" { "lib" } else { "doc" };
        ensure!(
            argv[5..] == [flag] && expected.values().all(|(entry, _)| entry == kind),
            "Mac role command mode differs"
        );
        return Ok(());
    }
    let exact = expected
        .iter()
        .map(|((_, target, _), (kind, _))| {
            ensure!(
                matches!(kind.as_str(), "test" | "bin"),
                "Mac harness contains non-harness target"
            );
            Ok((format!("--{kind}"), target.as_str()))
        })
        .collect::<Result<BTreeSet<_>>>()?;
    let mut actual = BTreeSet::new();
    let (pairs, remainder) = argv[5..].as_chunks::<2>();
    for [flag, target] in pairs {
        let flag = flag.as_str().context("invalid Mac role selector")?;
        let target = target.as_str().context("invalid Mac role target")?;
        ensure!(
            actual.insert((flag.to_owned(), target)),
            "duplicate Mac role selector"
        );
    }
    ensure!(
        remainder.is_empty() && actual == exact,
        "Mac role selectors differ from authoritative namespace"
    );
    Ok(())
}

fn scoped_rows(plan: &Value, root: &Path, lane: &str, expected: &Namespace) -> Result<Value> {
    ensure!(
        root.is_absolute()
            && root.components().all(|part| matches!(
                part,
                std::path::Component::RootDir | std::path::Component::Normal(_)
            )),
        "invalid Mac worker source root"
    );
    ensure!(plan["parent"] == 0, "Mac downloaded plan is not a template");
    check_command(plan, lane, expected)?;
    let mut found = BTreeMap::new();
    let mode = if lane == "rustdoc" {
        "rustdoc"
    } else {
        "native"
    };
    for entry in plan["entries"]
        .as_array()
        .context("missing Mac lane entries")?
    {
        let mut identity = entry["identity"].clone();
        let source = Path::new(
            identity["source"]
                .as_str()
                .context("missing Mac planned source")?,
        )
        .strip_prefix(root)?;
        identity["source"] = json!(source);
        let id = keyset(&json!([identity]))?
            .into_iter()
            .next()
            .context("missing Mac planned identity")?;
        let (kind, features) = expected
            .get(&id)
            .context("Mac plan crosses authoritative role scope")?;
        let program = entry["program"]
            .as_str()
            .context("missing Mac planned executable")?;
        let sha = entry["sha256"]
            .as_str()
            .context("missing Mac planned executable hash")?;
        ensure!(
            Path::new(program).is_absolute() && is_digest(sha) && entry["mode"]["kind"] == mode,
            "invalid Mac lane executable binding"
        );
        ensure!(
            found
                .insert(
                    id,
                    json!({"identity":identity,"kind":kind,"features":features,"programSha256":sha})
                )
                .is_none(),
            "duplicate Mac planned target"
        );
    }
    ensure!(
        found.keys().eq(expected.keys()),
        "missing Mac planned target"
    );
    Ok(json!(found.into_values().collect::<Vec<_>>()))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct DiagnosticTarget {
    pub(super) kind: String,
    pub(super) package: String,
    pub(super) target: String,
}

fn diagnostic_token(value: &str) -> bool {
    value.len() <= 64
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn diagnostic_scope_matches(
    scope: &Value,
    source: &str,
    workflow: &str,
    run: u64,
    attempt: u64,
) -> bool {
    source.len() == 40
        && workflow.len() == 40
        && [source, workflow]
            .into_iter()
            .all(|id| id.bytes().all(|b| b.is_ascii_hexdigit()))
        && scope["source"].as_str() == Some(source)
        && scope["workflow"].as_str() == Some(workflow)
        && scope["run"].as_u64() == Some(run)
        && scope["attempt"].as_u64() == Some(attempt)
        && run > 0
        && attempt > 0
}

fn diagnostic_targets(
    plan: &Value,
    scoped: &Value,
    source_root: &Path,
) -> Option<Vec<Option<DiagnosticTarget>>> {
    let inventory = scoped.as_array()?;
    let plan_entries = plan["entries"].as_array()?;
    if inventory.is_empty() || inventory.len() > 4096 || inventory.len() != plan_entries.len() {
        return None;
    }
    let mut exact = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    let key = |entry: &Value, hash_key: &str, relative_to: Option<&Path>| -> Option<_> {
        let identity = entry.get("identity")?;
        let package = identity["package"].as_str()?;
        let target = identity["target"].as_str()?;
        let source = Path::new(identity["source"].as_str()?);
        let source = if let Some(root) = relative_to {
            source.strip_prefix(root).ok()?
        } else {
            source
        };
        let digest = entry[hash_key].as_str()?;
        if !is_digest(digest) {
            return None;
        }
        Some((
            package.to_owned(),
            target.to_owned(),
            source.to_path_buf(),
            digest.to_owned(),
        ))
    };
    for row in inventory {
        let id = key(row, "programSha256", None)?;
        let kind = row["kind"].as_str()?;
        let label = DiagnosticTarget {
            kind: kind.into(),
            package: id.0.clone(),
            target: id.1.clone(),
        };
        if !names.insert(label.clone()) {
            ambiguous.insert(label.clone());
        }
        if exact.insert(id, label).is_some() {
            return None;
        }
    }
    let mut seen = BTreeSet::new();
    plan_entries
        .iter()
        .map(|row| {
            let id = key(row, "sha256", Some(source_root))?;
            if !seen.insert(id.clone()) {
                return None;
            }
            let label = exact.get(&id)?;
            Some(
                (!ambiguous.contains(label)
                    && matches!(label.kind.as_str(), "doc" | "lib" | "bin" | "test")
                    && diagnostic_token(&label.package)
                    && diagnostic_token(&label.target))
                .then(|| label.clone()),
            )
        })
        .collect()
}

pub(super) struct Pending {
    lane: String,
    path: PathBuf,
    scope: Value,
    candidate: Value,
    logical: Value,
    source_root: PathBuf,
    scoped: Value,
    plan_sha256: String,
    verified_head: String,
    began_utc_ms: u64,
    start: Instant,
}

impl Pending {
    pub(super) fn new(
        name: String,
        inventory: &Path,
        receipt: PathBuf,
        plan: &Value,
        plan_bytes: &[u8],
    ) -> Result<Self> {
        ensure!(
            LANES.contains(&name.as_str()) || name == "diagnostic-pair",
            "unknown Mac receipt lane"
        );
        ensure!(!receipt.exists(), "Mac receipt already exists");
        let inventory = json_file(inventory)?;
        let scope = inventory["binding"]["scope"].clone();
        let verified_head = verify_head(&scope)?;
        for field in ["run", "attempt"] {
            ensure!(
                scope[field].as_u64().is_some_and(|value| value > 0) && scope[field] == plan[field],
                "unbound Mac plan context"
            );
        }
        ensure!(
            plan["candidate"] == inventory["candidate"]
                && plan["candidate"].as_str().is_some_and(is_digest),
            "Mac plan candidate differs"
        );
        let plan_sha256 = format!("{:x}", Sha256::digest(plan_bytes));
        ensure!(
            inventory["lanes"][&name]["planSha256"] == plan_sha256,
            "Mac plan is not admitted for lane"
        );
        let logical = inventory["lanes"][&name]["logical"].clone();
        let root = fs::canonicalize(".")?;
        let scoped = scoped_rows(plan, &root, &name, &namespace(&inventory, &name)?)?;
        Ok(Self {
            lane: name,
            path: receipt,
            scope,
            candidate: inventory["candidate"].clone(),
            logical,
            source_root: root,
            scoped,
            plan_sha256,
            verified_head,
            began_utc_ms: now_utc_ms()?,
            start: Instant::now(),
        })
    }

    pub(super) fn diagnostic_target_binding(
        &self,
        plan: &Value,
    ) -> Option<(String, Vec<Option<DiagnosticTarget>>)> {
        let workflow = env::var("GITHUB_WORKFLOW_SHA").ok()?;
        let run = env::var("GITHUB_RUN_ID").ok()?.parse().ok()?;
        let attempt = env::var("GITHUB_RUN_ATTEMPT").ok()?.parse().ok()?;
        let host = match env::consts::ARCH {
            "aarch64" => "aarch64-apple-darwin",
            "x86_64" => "x86_64-apple-darwin",
            _ => return None,
        };
        if !diagnostic_scope_matches(&self.scope, &self.verified_head, &workflow, run, attempt)
            || self.scope["host"] != host
            || plan["candidate"] != self.candidate
            || plan["run"].as_u64() != Some(run)
            || plan["attempt"].as_u64() != Some(attempt)
        {
            return None;
        }
        let targets = diagnostic_targets(plan, &self.scoped, &self.source_root)?;
        Some((self.plan_sha256.clone(), targets))
    }

    pub(super) fn success(self) -> Result<()> {
        verify_head(&self.scope)?;
        let ended_utc_ms = now_utc_ms()?;
        ensure!(
            ended_utc_ms >= self.began_utc_ms,
            "Mac receipt clock moved backward"
        );
        let elapsed_ms: u64 = self.start.elapsed().as_millis().try_into()?;
        let receipt = json!({"schemaVersion":1,"kind":"mac_observed_execution","lane":self.lane,
            "scope":self.scope,"candidate":self.candidate,"logical":self.logical,"sourceRoot":self.source_root,"scoped":self.scoped,
            "planSha256":self.plan_sha256,"startUtcMillis":self.began_utc_ms,"endUtcMillis":ended_utc_ms,
            "elapsedMillis":elapsed_ms});
        serde_json::to_writer_pretty(File::create_new(self.path)?, &receipt)?;
        Ok(())
    }
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn check_receipt(receipt: &Value, plan_bytes: &[u8], inventory: &Value, lane: &str) -> Result<()> {
    ensure!(
        receipt["schemaVersion"] == 1
            && receipt["kind"] == "mac_observed_execution"
            && receipt["lane"] == lane
            && receipt["scope"] == inventory["binding"]["scope"]
            && receipt["candidate"] == inventory["candidate"],
        "unbound Mac lane receipt"
    );
    let start = receipt["startUtcMillis"]
        .as_u64()
        .context("missing Mac start time")?;
    let end = receipt["endUtcMillis"]
        .as_u64()
        .context("missing Mac end time")?;
    ensure!(
        start > 0 && end >= start && receipt["elapsedMillis"].as_u64().is_some(),
        "invalid Mac lane time"
    );
    ensure!(
        receipt["planSha256"].as_str().is_some_and(is_digest)
            && receipt["planSha256"] == format!("{:x}", Sha256::digest(plan_bytes)),
        "Mac receipt plan digest differs"
    );
    ensure!(
        keyset(&receipt["logical"])? == keyset(&inventory["lanes"][lane]["logical"])?,
        "Mac lane has missing or unexpected targets"
    );
    let plan: Value =
        serde_json::from_slice(plan_bytes).context("decode separately admitted Mac role plan")?;
    let scope = &inventory["binding"]["scope"];
    ensure!(
        plan["candidate"] == inventory["candidate"]
            && plan["run"] == scope["run"]
            && plan["attempt"] == scope["attempt"],
        "unbound downloaded Mac role plan"
    );
    let root = Path::new(
        receipt["sourceRoot"]
            .as_str()
            .context("missing Mac worker source root")?,
    );
    ensure!(
        receipt["scoped"] == scoped_rows(&plan, root, lane, &namespace(inventory, lane)?)?,
        "Mac receipt differs from exact executable/feature scope"
    );
    Ok(())
}

pub(super) fn aggregate(
    test_only: bool,
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<i32> {
    let diagnostic_source = if test_only {
        Some(
            args.next()
                .and_then(|arg| arg.into_string().ok())
                .context("missing Mac tests-only aggregation source")?,
        )
    } else {
        None
    };
    let input = PathBuf::from(args.next().context("missing trusted Mac inventory")?);
    let receipts = PathBuf::from(args.next().context("missing Mac receipt directory")?);
    ensure!(args.next().is_none(), "unexpected Mac aggregate arguments");
    let inventory = json_file(&input)?;
    let scope = &inventory["binding"]["scope"];
    verify_head(scope)?;
    let source = diagnostic_source.or_else(|| env::var("GITHUB_SHA").ok());
    ensure!(
        source.as_deref() == scope["source"].as_str()
            && scope["source"].is_string()
            && env::var("GITHUB_WORKFLOW_SHA").ok().as_deref() == scope["workflow"].as_str()
            && scope["workflow"].is_string(),
        "Mac aggregate trusted Git scope differs"
    );
    for (var, field) in [("GITHUB_RUN_ID", "run"), ("GITHUB_RUN_ATTEMPT", "attempt")] {
        ensure!(
            env::var(var).ok().and_then(|v| v.parse::<u64>().ok()) == scope[field].as_u64()
                && scope[field].is_u64(),
            "Mac aggregate run scope differs"
        );
    }
    if !test_only {
        ensure!(
            env::var("MAC_MATRIX_RESULT").as_deref() == Ok("success")
                && env::var("MAC_CLEANUP_STEP_OUTCOME").as_deref() == Ok("success"),
            "Mac suite or explicit ignored cleanup did not pass"
        );
    }
    let expected_files = LANES
        .iter()
        .flat_map(|lane| [format!("{lane}.receipt.json"), format!("{lane}.plan.json")])
        .collect::<BTreeSet<_>>();
    let files = fs::read_dir(&receipts)?
        .map(|file| -> Result<String> {
            file?
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid Mac receipt filename"))
        })
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        files == expected_files,
        "Mac receipt directory has missing or unexpected lanes"
    );
    let mut native = BTreeSet::new();
    for lane in LANES {
        let receipt = json_file(&receipts.join(format!("{lane}.receipt.json")))?;
        let plan = read(&receipts.join(format!("{lane}.plan.json")))?;
        check_receipt(&receipt, &plan, &inventory, lane)?;
        if lane != "rustdoc" {
            for id in keyset(&receipt["logical"])? {
                ensure!(
                    native.insert(id),
                    "Mac native target completed in multiple lanes"
                );
            }
        }
    }
    let expected = inventory["native"]
        .as_array()
        .context("missing full Mac native inventory")?
        .iter()
        .map(|e| e["logicalIdentity"].clone())
        .collect::<Vec<_>>();
    ensure!(
        native == keyset(&json!(expected))?,
        "Mac native aggregate does not cover entire inventory"
    );
    if test_only {
        eprintln!(
            "Mac tests-only aggregate observed {} native targets and all Rustdoc packages; parent must verify actual cleanup terminal",
            native.len()
        );
    } else {
        eprintln!(
            "Mac aggregate verified {} exact native targets, all Rustdoc packages, and explicit ignored cleanup",
            native.len()
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_roster_binding_requires_fresh_scope_and_unique_safe_exact_target() {
        let source = "a".repeat(40);
        let workflow = "b".repeat(40);
        let scope = json!({"source":source,"workflow":workflow,"run":27,"attempt":1});
        assert!(diagnostic_scope_matches(&scope, &source, &workflow, 27, 1));
        assert!(!diagnostic_scope_matches(
            &scope,
            &"c".repeat(40),
            &workflow,
            27,
            1
        ));
        assert!(!diagnostic_scope_matches(
            &scope,
            &source,
            &"c".repeat(40),
            27,
            1
        ));
        assert!(!diagnostic_scope_matches(&scope, &source, &workflow, 28, 1));
        assert!(!diagnostic_scope_matches(&scope, &source, &workflow, 27, 2));
        let hash = "ab".repeat(32);
        let bound = json!({
            "identity":{"package":"fixture","target":"stable_target","source":"a.rs"},
            "programSha256":hash,"kind":"test"
        });
        let plan_entry = json!({
            "identity":{"package":"fixture","target":"stable_target","source":"/source/a.rs"},
            "sha256":hash
        });
        let one = json!({"entries":[plan_entry]});
        let scoped = json!([bound]);
        let labels = diagnostic_targets(&one, &scoped, Path::new("/source")).unwrap();
        assert_eq!(
            labels[0],
            Some(DiagnosticTarget {
                kind: "test".into(),
                package: "fixture".into(),
                target: "stable_target".into()
            })
        );
        let mut wrong = one.clone();
        wrong["entries"][0]["sha256"] = json!("ce".repeat(32));
        assert!(diagnostic_targets(&wrong, &scoped, Path::new("/source")).is_none());
        wrong = one.clone();
        wrong["entries"][0]["identity"]["source"] = json!("/foreign/a.rs");
        assert!(diagnostic_targets(&wrong, &scoped, Path::new("/source")).is_none());
        let mut alias = bound.clone();
        alias["identity"]["source"] = json!("b.rs");
        let mut other = plan_entry.clone();
        other["identity"]["source"] = json!("/source/b.rs");
        assert_eq!(
            diagnostic_targets(
                &json!({"entries":[plan_entry,other]}),
                &json!([bound, alias]),
                Path::new("/source")
            ),
            Some(vec![None, None])
        );
        assert!(
            diagnostic_targets(
                &json!({"entries":[plan_entry,plan_entry]}),
                &json!([bound, bound]),
                Path::new("/source")
            )
            .is_none()
        );
        let mut unsafe_alias = bound;
        unsafe_alias["identity"]["target"] = json!("../secret");
        let mut unsafe_entry = plan_entry;
        unsafe_entry["identity"]["target"] = json!("../secret");
        assert_eq!(
            diagnostic_targets(
                &json!({"entries":[unsafe_entry]}),
                &json!([unsafe_alias]),
                Path::new("/source")
            ),
            Some(vec![None])
        );
    }

    #[test]
    fn harness_command_requires_exact_unique_selector_pairs() {
        let expected = Namespace::from([
            (
                ("cockpit-cli".into(), "alpha".into(), "test".into()),
                ("test".into(), Vec::new()),
            ),
            (
                ("cockpit-cli".into(), "beta".into(), "bin".into()),
                ("bin".into(), Vec::new()),
            ),
        ]);
        let check = |selectors: &[&str]| {
            let mut argv = vec![
                "/tools/cargo",
                "test",
                "--locked",
                "--offline",
                "--workspace",
            ];
            argv.extend_from_slice(selectors);
            check_command(
                &serde_json::json!({"command": argv}),
                "harness-a",
                &expected,
            )
        };

        assert!(check(&["--bin", "beta", "--test", "alpha"]).is_ok());
        assert!(check(&["--test", "alpha", "--bin", "beta", "--test"]).is_err());
        assert!(check(&["--test", "alpha", "--test", "alpha"]).is_err());
        assert!(check(&["--test", "alpha", "--bin", "other"]).is_err());
    }

    #[test]
    fn portable_binding_ignores_authoritative_inventory_raw_path_hash() {
        let identity = json!({"package":"p","target":"t","source":"crates/p/tests/t.rs"});
        let scope = json!({"source":"s","workflow":"w","run":1,"attempt":2});
        let inventory = json!({"binding":{"scope":scope},"candidate":"current",
            "native":[{"logicalIdentity":identity,"kind":"test","features":["test-feature"]}],
            "lanes":{"harness-a":{"logical":[identity],"planSha256":"not-a-worker-plan"}}});
        let plan = json!({"parent":0,"candidate":"current","run":1,"attempt":2,
            "command":["/worker/bin/cargo","test","--locked","--offline","--workspace","--test","t"],
            "entries":[{"identity":{"package":"p","target":"t","source":"/worker/source/crates/p/tests/t.rs"},
                "program":"/worker/build/t","sha256":"a".repeat(64),"mode":{"kind":"native"}}]});
        let bytes = serde_json::to_vec_pretty(&plan).unwrap();
        let rows = scoped_rows(
            &plan,
            Path::new("/worker/source"),
            "harness-a",
            &namespace(&inventory, "harness-a").unwrap(),
        )
        .unwrap();
        let receipt = json!({"schemaVersion":1,"kind":"mac_observed_execution","lane":"harness-a","scope":scope,
            "candidate":"current","logical":[identity],"sourceRoot":"/worker/source","scoped":rows,
            "planSha256":format!("{:x}",Sha256::digest(&bytes)),"startUtcMillis":1,"endUtcMillis":2,"elapsedMillis":1});
        assert!(check_receipt(&receipt, &bytes, &inventory, "harness-a").is_ok());
        let mut forged = receipt.clone();
        forged["scoped"][0]["programSha256"] = json!("b".repeat(64));
        assert!(check_receipt(&forged, &bytes, &inventory, "harness-a").is_err());
        let mut forged = receipt;
        forged["planSha256"] = json!("c".repeat(64));
        assert!(check_receipt(&forged, &bytes, &inventory, "harness-a").is_err());
    }

    #[test]
    #[ignore = "requires an independently captured actual Intel plan directory"]
    fn real_portable_lane_and_runner_specific_bindings() {
        let directory =
            env::var("MAC_ACTUAL_PLAN_DIRECTORY").expect("provide the real Intel plan directory");
        let directory = Path::new(&directory);
        let inventory = json_file(&directory.join("inventory.json")).unwrap();
        let plan_file = read(&directory.join("harness-a.json")).unwrap();
        let original: Value = serde_json::from_slice(&plan_file).unwrap();
        let source = original["entries"][0]["identity"]["source"]
            .as_str()
            .unwrap();
        let root = Path::new(source)
            .ancestors()
            .find(|part| part.file_name().is_some_and(|entry| entry == "source"))
            .unwrap();
        let relocated = Path::new("/private/runner-b/checkout");
        let mut plan = original.clone();
        for row in plan["entries"].as_array_mut().unwrap() {
            let original_path = Path::new(row["identity"]["source"].as_str().unwrap());
            row["identity"]["source"] =
                json!(relocated.join(original_path.strip_prefix(root).unwrap()));
            row["program"] = json!(format!(
                "/private/runner-b/exe/{}",
                row["sha256"].as_str().unwrap()
            ));
            row["sha256"] = json!("f".repeat(64));
        }
        let canonical = namespace(&inventory, "harness-a").unwrap();
        let mut receipt = json!({"schemaVersion":1,"kind":"mac_observed_execution","lane":"harness-a",
            "scope":inventory["binding"]["scope"],"candidate":inventory["candidate"],"logical":inventory["lanes"]["harness-a"]["logical"],
            "startUtcMillis":100,"endUtcMillis":200,"elapsedMillis":100,"sourceRoot":relocated});
        let export = |receipt: &mut Value, plan: &Value| {
            let raw = serde_json::to_vec_pretty(plan).unwrap();
            receipt["planSha256"] = json!(format!("{:x}", Sha256::digest(&raw)));
            raw
        };
        receipt["scoped"] = scoped_rows(&plan, relocated, "harness-a", &canonical).unwrap();
        let raw = export(&mut receipt, &plan);
        assert_ne!(
            format!("{:x}", Sha256::digest(&plan_file)),
            receipt["planSha256"].as_str().unwrap()
        );
        assert!(check_receipt(&receipt, &raw, &inventory, "harness-a").is_ok());
        assert!(check_receipt(&receipt, &raw, &inventory, "harness-b").is_err());
        let mut altered = receipt.clone();
        altered["scoped"][0]["features"] = json!(["changed"]);
        assert!(check_receipt(&altered, &raw, &inventory, "harness-a").is_err());
        let mut altered = receipt.clone();
        altered["scope"]["attempt"] = 999.into();
        assert!(check_receipt(&altered, &raw, &inventory, "harness-a").is_err());
        let mut wrong_plan = plan.clone();
        wrong_plan["attempt"] = 999.into();
        let mut altered = receipt.clone();
        let wrong = export(&mut altered, &wrong_plan);
        assert!(check_receipt(&altered, &wrong, &inventory, "harness-a").is_err());
        let mut wrong_plan = plan.clone();
        wrong_plan["entries"][0]["identity"]["target"] = "arbitrary".into();
        let mut altered = receipt.clone();
        let wrong = export(&mut altered, &wrong_plan);
        assert!(check_receipt(&altered, &wrong, &inventory, "harness-a").is_err());
        let mut wrong_plan = plan.clone();
        wrong_plan["entries"][0]["identity"]["source"] = json!("/foreign/source.rs");
        let mut altered = receipt.clone();
        let wrong = export(&mut altered, &wrong_plan);
        assert!(check_receipt(&altered, &wrong, &inventory, "harness-a").is_err());
        let mut wrong_plan = plan.clone();
        wrong_plan["entries"].as_array_mut().unwrap().pop();
        let mut altered = receipt.clone();
        let wrong = export(&mut altered, &wrong_plan);
        assert!(check_receipt(&altered, &wrong, &inventory, "harness-a").is_err());
    }
}
