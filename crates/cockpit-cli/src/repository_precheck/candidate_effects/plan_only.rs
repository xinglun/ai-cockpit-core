use super::*;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const MAX_PRECISE_BATCHES: usize = 8;
const INVENTORY_BUDGET: Duration = Duration::from_secs(30);
const LIST_BUDGET: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum InventoryState {
    DeclaredOnly,
    PendingNoExactSelector,
    PendingStaticOrBroadPlan,
    PendingBudget,
    PendingUnavailable,
    ActualSelectorsListed,
}

type Check<'a> = (&'a str, Vec<OsString>, bool);

pub(super) fn inspect<'a>(
    root: &Path,
    cargo_path: &Path,
    checks: &[Check<'a>],
    probe: bool,
) -> Result<BTreeMap<&'a str, InventoryState>> {
    let mut result = BTreeMap::new();
    let mut eligible = BTreeMap::<Vec<String>, Vec<&str>>::new();
    for (id, args, behavior) in checks {
        if !behavior {
            result.insert(*id, InventoryState::DeclaredOnly);
            continue;
        }
        result.insert(*id, InventoryState::PendingNoExactSelector);
        let args = args
            .iter()
            .map(|arg| {
                arg.to_str()
                    .context("test argument is not UTF-8")
                    .map(str::to_owned)
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            args.first().is_some_and(|arg| arg == "test")
                && !args.iter().any(|arg| arg == "--no-run" || arg == "--list"),
            "candidate behavior {id} is not a Cargo test"
        );
        let Some(split) = args.iter().position(|arg| arg == "--") else {
            continue;
        };
        let selectors = crate::no_warnings::exact_harness_selectors(&args[split + 1..])
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("invalid declared selectors: {id}"))?;
        if selectors.is_some() {
            result.insert(*id, InventoryState::PendingBudget);
            eligible.entry(args).or_default().push(id);
        }
    }
    if !probe || eligible.len() > MAX_PRECISE_BATCHES {
        for id in eligible.values().flatten() {
            result.insert(id, InventoryState::PendingStaticOrBroadPlan);
        }
        return Ok(result);
    }
    let custom_runner = std::env::vars_os().any(|(name, _)| {
        let name = name.to_string_lossy();
        name.starts_with("CARGO_TARGET_") && name.ends_with("_RUNNER")
    });
    if custom_runner {
        for id in eligible.values().flatten() {
            result.insert(id, InventoryState::PendingUnavailable);
        }
    }
    if eligible.is_empty() || custom_runner {
        return Ok(result);
    }
    let deadline = Instant::now() + INVENTORY_BUDGET;
    let cargo = CargoIdentity::from_host_toolchain(cargo_path, root)?;
    for (args, ids) in eligible {
        if Instant::now() >= deadline {
            break;
        }
        cargo.require_current()?;
        let listed = inspect_exact(root, &cargo.path, &args, deadline)
            .with_context(|| format!("known selector inventory mismatch: {}", ids.join(", ")))?;
        let state = if listed {
            InventoryState::ActualSelectorsListed
        } else {
            InventoryState::PendingUnavailable
        };
        for id in ids {
            result.insert(id, state);
        }
        cargo.require_current()?;
    }
    Ok(result)
}

fn inspect_exact(root: &Path, cargo: &Path, args: &[String], deadline: Instant) -> Result<bool> {
    let split = args
        .iter()
        .position(|arg| arg == "--")
        .context("missing Cargo argument separator")?;
    let harness = &args[split + 1..];
    let expected = crate::no_warnings::exact_harness_selectors(harness)
        .map_err(anyhow::Error::msg)?
        .context("missing exact selectors")?;
    let list = |only_ignored: bool| -> Result<Option<BTreeSet<String>>> {
        let mut command = Command::new(cargo);
        command.current_dir(root).args(&args[..split]);
        if !args[..split].iter().any(|arg| arg == "--offline") {
            command.arg("--offline");
        }
        command.args(["--", "--list", "--exact"]).args(&expected);
        if only_ignored {
            command.arg("--ignored");
        }
        let env_args = std::iter::once("cargo".to_owned())
            .chain(args.iter().cloned())
            .collect::<Vec<_>>();
        command.envs(crate::native_gate_execution::registered_test_environment::for_cargo_tests_with_executable(&env_args, cargo)?);
        let bound = deadline.min(Instant::now() + LIST_BUDGET);
        let output = cockpit_git::with_observation_deadline(bound, || {
            cockpit_git::observation_output(command)
        });
        let Ok(output) = output else { return Ok(None) };
        if !output.success {
            return Ok(None);
        }
        let stdout = std::str::from_utf8(&output.stdout).context("test inventory is not UTF-8")?;
        ensure!(
            stdout
                .lines()
                .any(|line| line.contains(" tests, ") || line.contains(" test, ")),
            "no libtest inventory was produced"
        );
        let mut observed = BTreeSet::new();
        for name in stdout
            .lines()
            .filter_map(|line| line.strip_suffix(": test"))
        {
            ensure!(
                observed.insert(name.to_owned()),
                "ambiguous named test: {name}"
            );
        }
        Ok(Some(observed))
    };
    let ignored_only = harness.iter().any(|arg| arg == "--ignored");
    let Some(observed) = list(ignored_only)? else {
        return Ok(false);
    };
    ensure!(
        observed == expected,
        "declared exact tests absent from actual inventory: {:?}",
        expected.difference(&observed).collect::<Vec<_>>()
    );
    if !ignored_only && !harness.iter().any(|arg| arg == "--include-ignored") {
        let Some(ignored) = list(true)? else {
            return Ok(false);
        };
        ensure!(
            ignored.is_empty(),
            "declared exact tests are ignored: {ignored:?}"
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_inventory_reports_named_missing_and_ignored_without_running_bodies() {
        load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        const CHILD: &str = "COCKPIT_TEST_PLAN_INVENTORY_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let scratch = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "repository_precheck::candidate_effects::plan_only::tests::actual_inventory_reports_named_missing_and_ignored_without_running_bodies"])
                .env(CHILD, "1")
                .env("CARGO_TARGET_DIR", scratch.path())
                .output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
                "{output:?}"
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='plan-fixture'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        fs::write(
            root.join("Cargo.lock"),
            "version = 4\n[[package]]\nname = \"plan-fixture\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(root.join("src/lib.rs"), "#[test] fn actual() { panic!(\"must not execute\"); }\n#[test] #[ignore] fn ignored() {}\n").unwrap();
        let invoke = |name: &str| {
            let args = [
                "test",
                "--locked",
                "--offline",
                "--lib",
                "--",
                "--exact",
                name,
            ]
            .map(str::to_owned);
            inspect_exact(
                root,
                Path::new(env!("CARGO")),
                &args,
                Instant::now() + Duration::from_secs(20),
            )
        };
        assert!(invoke("actual").unwrap());
        assert!(
            invoke("not_a_real_test")
                .unwrap_err()
                .to_string()
                .contains("absent")
        );
        assert!(
            invoke("ignored")
                .unwrap_err()
                .to_string()
                .contains("ignored")
        );
    }
}
