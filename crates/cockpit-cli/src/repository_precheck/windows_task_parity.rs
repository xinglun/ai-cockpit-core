use anyhow::{Context, Result, bail, ensure};
use cockpit_verification::workflow_structure::windows_native_checks::{CHECKS, WindowsRole};
use std::{fs, path::Path};

pub(super) fn validate_windows_task_parity_registration(root: &Path, workflow: &str) -> Result<()> {
    const ID: &str = "ci_hci_mcp_single_grant_termination";
    let path = root.join("tests/ci/repository_gate_manifest.json");
    let manifest = crate::repository_gate_inventory::parse_manifest(&fs::read(&path)?)?;
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == ID)
        .context("Windows task caller parity gate is not in the repository manifest")?;
    let words = gate
        .command
        .iter()
        .map(String::as_str)
        .filter(|word| *word != "--offline")
        .collect::<Vec<_>>();
    let [
        cargo,
        test,
        locked,
        package_flag,
        package,
        target_flag,
        target,
        delimiter,
        harness @ ..,
    ] = words.as_slice()
    else {
        bail!("Windows task caller parity registration must contain one Cargo test target");
    };
    ensure!(
        [
            *cargo,
            *test,
            *locked,
            *package_flag,
            *package,
            *target_flag,
            *target,
            *delimiter
        ] == [
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "contract_amendment_processes",
            "--"
        ],
        "Windows task caller parity registration changed its package or target"
    );
    let mut selectors = crate::no_warnings::exact_harness_selectors(
        &harness
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>(),
    )
    .map_err(anyhow::Error::msg)?;
    let mut selectors = selectors
        .take()
        .context("Windows task caller parity must use --exact")?;
    ensure!(
        selectors.len() == 1,
        "Windows task caller parity must register exactly one test"
    );
    let selector = selectors.pop_first().expect("validated sole selector");
    let expected = format!(
        "cargo test --locked -p {package} --test {target} -- --exact {selector} --test-threads=1"
    );
    super::job_block(workflow, "windows-runtime-suites")?;
    ensure!(
        CHECKS
            .iter()
            .filter(|check| check.role == WindowsRole::Boundaries
                && expected.strip_prefix("cargo ") == Some(check.arguments))
            .count()
            == 1,
        "Windows task caller parity exact selector must match its registered repository gate"
    );
    Ok(())
}
