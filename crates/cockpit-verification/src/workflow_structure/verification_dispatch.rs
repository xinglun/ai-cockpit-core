use super::*;
use crate::verification_case_catalog::{VERIFICATION_CASES, VERIFY_CASE_GUARD, VERIFY_CASE_RUNNER};

type Map<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

fn shape(map: &Map<'_>, scalars: &[(&str, &str)], collections: &[&str]) -> Result<(), String> {
    if map.len() != scalars.len() + collections.len()
        || collections.iter().any(|key| !map.contains_key(*key))
    {
        return Err("unexpected verification workflow keys".into());
    }
    for (key, value) in scalars {
        if field(map, key)?.scalar()? != *value {
            return Err(format!("verification workflow field does not match: {key}"));
        }
    }
    Ok(())
}

fn field<'n, 's>(map: &'n Map<'s>, key: &str) -> Result<&'n Node<'s>, String> {
    map.get(key)
        .ok_or_else(|| format!("missing verification workflow field: {key}"))
}

fn action(step: &Node<'_>, name: &str, action: &str, args: &[(&str, &str)]) -> Result<(), String> {
    let step = step.map()?;
    shape(step, &[("name", name), ("uses", action)], &["with"])?;
    shape(field(step, "with")?.map()?, args, &[])
}

fn dispatch(step: &Node<'_>, execute: bool) -> Result<(), String> {
    let step = step.map()?;
    let mut exact = vec![("shell", "bash")];
    if execute {
        exact.extend([
            ("name", "Execute only the selected diagnostic case"),
            ("id", "diagnostic"),
            ("run", "\"$DISPATCHER\" execute"),
        ]);
    } else {
        exact.extend([
            ("name", "Admit exact diagnostic request"),
            ("run", "\"$DISPATCHER\" admit"),
        ]);
    }
    shape(step, &exact, &["env"])?;
    let mut env = vec![
        (
            "DISPATCHER",
            "${{ runner.temp }}/verification-controller/debug/${{ runner.os == 'Windows' && 'cockpit-verification-dispatch.exe' || 'cockpit-verification-dispatch' }}",
        ),
        ("CONTROLLER_ROOT", "${{ github.workspace }}/controller"),
        ("EXPECTED_WORKFLOW_SHA", "${{ github.workflow_sha }}"),
        ("REQUEST_SOURCE_SHA", "${{ inputs.source_sha }}"),
        ("REQUEST_PLATFORM", "${{ inputs.platform }}"),
        ("REQUEST_CASE", "${{ inputs.case }}"),
    ];
    if execute {
        env.push(("CANDIDATE_ROOT", "${{ github.workspace }}/candidate"));
    }
    shape(field(step, "env")?.map()?, &env, &[])
}

pub fn validate_verification_dispatch_workflow(source: &str) -> Result<(), String> {
    let document = parse(source)?;
    let workflow = document.map()?;
    shape(
        workflow,
        &[("name", "Single-case verification (diagnostic only)")],
        &["on", "permissions", "jobs"],
    )?;
    shape(
        field(workflow, "permissions")?.map()?,
        &[("contents", "read")],
        &[],
    )?;
    let on = field(workflow, "on")?.map()?;
    shape(on, &[], &["workflow_dispatch"])?;
    let dispatch_event = field(on, "workflow_dispatch")?.map()?;
    shape(dispatch_event, &[], &["inputs"])?;
    let inputs = field(dispatch_event, "inputs")?.map()?;
    shape(inputs, &[], &["source_sha", "platform", "case"])?;
    shape(
        field(inputs, "source_sha")?.map()?,
        &[("type", "string"), ("required", "true")],
        &["description"],
    )?;
    for (key, expected) in [
        ("platform", vec!["linux", "windows", "macos"]),
        (
            "case",
            VERIFICATION_CASES.iter().map(|case| case.id).collect(),
        ),
    ] {
        let item = field(inputs, key)?.map()?;
        shape(
            item,
            &[("type", "choice"), ("required", "true")],
            &["description", "options"],
        )?;
        let actual = field(item, "options")?
            .seq()?
            .iter()
            .map(Node::scalar)
            .collect::<Result<Vec<_>, _>>()?;
        if actual != expected {
            return Err("verification options differ from the trusted catalog".into());
        }
    }
    let jobs = field(workflow, "jobs")?.map()?;
    shape(jobs, &[], &["verify"])?;
    let verify = field(jobs, "verify")?.map()?;
    shape(
        verify,
        &[
            ("if", VERIFY_CASE_GUARD),
            ("runs-on", VERIFY_CASE_RUNNER),
            ("timeout-minutes", "35"),
        ],
        &["steps"],
    )?;
    let [control, rust, build, admit, candidate, execute, upload] =
        field(verify, "steps")?.seq()?
    else {
        return Err("verification workflow must have its seven bound ordered steps".into());
    };
    const CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
    action(
        control,
        "Checkout trusted main controller",
        CHECKOUT,
        &[
            ("ref", "${{ github.workflow_sha }}"),
            ("path", "controller"),
            ("persist-credentials", "false"),
            ("lfs", "false"),
            ("submodules", "false"),
        ],
    )?;
    action(
        rust,
        "Install pinned Rust",
        "dtolnay/rust-toolchain@6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772",
        &[("toolchain", "1.100.1")],
    )?;
    let build = build.map()?;
    shape(
        build,
        &[
            ("name", "Build trusted verification dispatcher"),
            ("shell", "bash"),
            ("working-directory", "controller"),
            (
                "run",
                "cargo fetch --locked\ncargo build --locked --offline -p cockpit-verification --bin cockpit-verification-dispatch\n",
            ),
        ],
        &["env"],
    )?;
    shape(
        field(build, "env")?.map()?,
        &[
            (
                "CARGO_TARGET_DIR",
                "${{ runner.temp }}/verification-controller",
            ),
            ("RUSTFLAGS", "-D warnings"),
        ],
        &[],
    )?;
    dispatch(admit, false)?;
    action(
        candidate,
        "Checkout exact same-repository candidate",
        CHECKOUT,
        &[
            ("repository", "${{ github.repository }}"),
            ("ref", "${{ inputs.source_sha }}"),
            ("path", "candidate"),
            ("fetch-depth", "0"),
            ("persist-credentials", "false"),
            ("lfs", "false"),
            ("submodules", "false"),
        ],
    )?;
    dispatch(execute, true)?;
    let upload = upload.map()?;
    shape(
        upload,
        &[
            ("name", "Retain diagnostic evidence only"),
            (
                "if",
                "always() && steps.diagnostic.outputs.diagnostic_available == 'true'",
            ),
            (
                "uses",
                "actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a",
            ),
        ],
        &["with"],
    )?;
    shape(
        field(upload, "with")?.map()?,
        &[
            (
                "name",
                "verification-ci-diagnostic-${{ github.run_id }}-${{ github.run_attempt }}",
            ),
            ("path", "${{ runner.temp }}/verification-ci-diagnostic.json"),
            ("if-no-files-found", "warn"),
            ("retention-days", "7"),
        ],
        &[],
    )
}
