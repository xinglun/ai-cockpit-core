use super::{Node, parse};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const RUST_ACTION: &str = "dtolnay/rust-toolchain@6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772";
const CHECKOUT_ACTION: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
const PIN: &str = "1.100.1";
const MAC_ONLY: &str = "runner.os == 'macOS'";
const MATRIX_COMPONENT: &str = "${{ runner.os == 'macOS' && 'llvm-tools-preview' || '' }}";

struct Job {
    id: &'static str,
    immutable_source: &'static str,
    first_build: &'static str,
    matrix: bool,
}

const JOBS: [Job; 3] = [
    Job {
        id: "build",
        immutable_source: "target/release-helper-verifier-source",
        first_build: "cargo build --locked --profile release-helper --package cockpit-cli --bin cockpit-release --target-dir ../release-helper-build",
        matrix: true,
    },
    Job {
        id: "staged_intel_candidate",
        immutable_source: "target/release-intel-driver-source",
        first_build: "cargo run --quiet --locked --release --manifest-path target/release-intel-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir \"$RUNNER_TEMP/release-intel-driver\" --bin cockpit-ci-release-close -- intel-predecessor",
        matrix: false,
    },
    Job {
        id: "public_intel_acceptance",
        immutable_source: "target/release-intel-driver-source",
        first_build: "cargo build --locked --release --package cockpit-cli --bin cockpit-release",
        matrix: false,
    },
];

fn scalar<'a>(fields: &'a Fields<'_>, key: &str) -> Result<Option<&'a str>, String> {
    fields.get(key).map(Node::scalar).transpose()
}

fn field<'a, 's>(map: &'a Fields<'s>, name: &str) -> Result<&'a Node<'s>, String> {
    map.get(name).ok_or_else(|| format!("missing {name}"))
}

fn unique_step<'a, 's>(
    steps: &'a [Node<'s>],
    label: &str,
    matches: impl Fn(&Fields<'s>) -> Result<bool, String>,
) -> Result<(usize, &'a Fields<'s>), String> {
    let mut outcome = None;
    for (index, step) in steps.iter().enumerate() {
        let step = step.map()?;
        if matches(step)? && outcome.replace((index, step)).is_some() {
            return Err(format!("duplicate {label}"));
        }
    }
    outcome.ok_or_else(|| format!("missing {label}"))
}

fn verify_job(job: &Job, nodes: &Fields<'_>) -> Result<(), String> {
    let steps = field(nodes, "steps")?.seq()?;
    let (pin_at, pin) = unique_step(steps, "pinned Rust provisioning", |step| {
        Ok(scalar(step, "uses")?.is_some_and(|uses| uses.starts_with("dtolnay/rust-toolchain@")))
    })?;
    let setup = field(pin, "with")?.map()?;
    let components = if job.matrix {
        MATRIX_COMPONENT
    } else {
        "llvm-tools-preview"
    };
    if scalar(pin, "uses")? != Some(RUST_ACTION)
        || scalar(setup, "toolchain")? != Some(PIN)
        || scalar(setup, "components")? != Some(components)
        || pin.contains_key("if")
        || pin.contains_key("continue-on-error")
    {
        return Err("must provision pinned llvm-tools-preview on macOS before building".into());
    }

    let (source_at, source) = unique_step(steps, "immutable strip probe source", |step| {
        let Some(setup) = step.get("with").map(Node::map).transpose()? else {
            return Ok(false);
        };
        Ok(scalar(setup, "path")? == Some(job.immutable_source))
    })?;
    let source_setup = field(source, "with")?.map()?;
    if scalar(source, "uses")? != Some(CHECKOUT_ACTION)
        || scalar(source_setup, "ref")? != Some("${{ github.workflow_sha }}")
        || scalar(source_setup, "persist-credentials")? != Some("false")
        || source.contains_key("if")
        || source.contains_key("continue-on-error")
    {
        return Err("strip probe source must come from the immutable workflow revision".into());
    }

    let (compile_at, compile) = unique_step(steps, "pinned strip probe compilation", |step| {
        Ok(scalar(step, "id")? == Some("mac_release_strip_compile"))
    })?;
    let (probe_at, probe) = unique_step(steps, "pinned strip probe", |step| {
        Ok(scalar(step, "id")? == Some("mac_release_strip_tools"))
    })?;
    let (build_at, _) = unique_step(steps, "first stripped release build", |step| {
        Ok(scalar(step, "run")? == Some(job.first_build))
    })?;
    let compile_command = format!(
        r#"rustc --edition=2024 -D warnings "$GITHUB_WORKSPACE/{}/tests/ci/workflow-tools.rs" -o "$RUNNER_TEMP/ci-workflow-tools""#,
        job.immutable_source,
    );
    for (step, run) in [
        (compile, compile_command.as_str()),
        (probe, r#""$RUNNER_TEMP/ci-workflow-tools" mac-strip"#),
    ] {
        if scalar(step, "run")? != Some(run)
            || scalar(step, "shell")? != Some("bash")
            || scalar(step, "timeout-minutes")? != Some("5")
            || scalar(step, "if")? != job.matrix.then_some(MAC_ONLY)
            || step.contains_key("continue-on-error")
        {
            return Err(
                "must run the exact pinned strip probe before the first release build".into(),
            );
        }
    }
    if !(pin_at < source_at
        && source_at < compile_at
        && compile_at < probe_at
        && probe_at < build_at)
    {
        return Err("must run the exact pinned strip probe before the first release build".into());
    }
    Ok(())
}

pub fn validate_macos_release_strip_tooling(workflow: &str) -> Result<(), String> {
    let parsed = parse(workflow)?;
    let jobs = field(parsed.map()?, "jobs")?.map()?;
    for job in &JOBS {
        let result = field(jobs, job.id)
            .and_then(Node::map)
            .and_then(|nodes| verify_job(job, nodes));
        result.map_err(|error| format!("macOS Release {}: {error}", job.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");

    #[test]
    fn keeps_native_mac_strip_provisioning_before_all_stripped_builds() {
        assert_eq!(validate_macos_release_strip_tooling(RELEASE), Ok(()));
        for (old, new, reason) in [
            (
                MATRIX_COMPONENT,
                "llvm-tools-preview",
                "must provision pinned",
            ),
            (
                "components: llvm-tools-preview",
                "components: clippy",
                "must provision pinned",
            ),
            (
                "id: mac_release_strip_tools",
                "id: dormant_strip_probe",
                "missing pinned strip probe",
            ),
            (
                r#""$RUNNER_TEMP/ci-workflow-tools" mac-strip"#,
                r#""$RUNNER_TEMP/ci-workflow-tools" --help"#,
                "must run the exact pinned strip probe",
            ),
            (
                "id: mac_release_strip_tools",
                "id: mac_release_strip_tools\n        continue-on-error: true",
                "must run the exact pinned strip probe",
            ),
        ] {
            assert!(RELEASE.contains(old), "missing test anchor: {old}");
            let altered = RELEASE.replacen(old, new, 1);
            assert!(
                validate_macos_release_strip_tooling(&altered)
                    .unwrap_err()
                    .contains(reason)
            );
        }
    }
}
