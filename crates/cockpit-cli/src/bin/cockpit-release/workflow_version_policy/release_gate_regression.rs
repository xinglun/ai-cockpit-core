use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use super::{VersionCheck, contains};

const POLICY_PREFIX: &str = "release gate policy failure: ";
const POLICY_STEP: &str = "name: Enforce Rust-only source policy on selected release source";
const RELEASE_SOURCE_FAILURE_STEP: &str = "Persist source quality failure evidence";
const RELEASE_SOURCE_RECEIPTS_STEP: &str = "Upload source gate receipts";

enum Fault {
    Scoped(String),
    LegacyStructure(u8, &'static str),
    Io(io::Error),
}

impl From<io::Error> for Fault {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

fn logical_failure(message: &str) -> Fault {
    Fault::Scoped(message.to_owned())
}

fn subsection<'a>(source: &'a str, start: &str, end: &str, line: u8) -> Result<&'a str, Fault> {
    source
        .split_once(start)
        .map(|(_, body)| body.split_once(end).map_or(body, |(body, _)| body))
        .ok_or(Fault::LegacyStructure(
            line,
            "IndexError: list index out of range",
        ))
}

fn first_index(source: &str, marker: &str, line: u8) -> Result<usize, Fault> {
    source.find(marker).ok_or(Fault::LegacyStructure(
        line,
        "ValueError: substring not found",
    ))
}

fn missing_items(source: &str, required: &[&str], message: &str) -> Result<(), Fault> {
    let missing = required
        .iter()
        .copied()
        .filter(|item| !source.contains(item))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Fault::Scoped(format!("{message}{}", missing.join(", "))))
    }
}

fn preview_job_body<'a>(workflow: &'a str, job: &str) -> Result<&'a str, Fault> {
    let marker = format!("\n  {job}:\n");
    workflow
        .split_once(&marker)
        .map(|(_, body)| body)
        .ok_or_else(|| logical_failure(&format!("release job missing: {job}")))
}

const FRESH_RELEASE_IF: &str = "if: needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release'";

fn check_fresh_release_route(workflow: &str) -> Result<(), Fault> {
    for job in [
        "release_preflight",
        "build",
        "native_release_quality",
        "aggregate",
    ] {
        if preview_job_body(workflow, job)?
            .lines()
            .next()
            .map(str::trim)
            != Some(FRESH_RELEASE_IF)
        {
            return Err(logical_failure(&format!(
                "{job} must require an authorized full-platform release"
            )));
        }
    }
    cockpit_verification::workflow_structure::check_release_timeouts(workflow)
        .map_err(|error| logical_failure(&error))?;
    cockpit_verification::workflow_structure::RepositoryGateDispatch::Release
        .check_workflow(workflow)
        .map_err(|error| logical_failure(&error))
}

fn check_source_quality_failure_receipt(quality: &str) -> Result<(), Fault> {
    let step = subsection(
        quality,
        &format!("      - name: {RELEASE_SOURCE_FAILURE_STEP}\n"),
        &format!("      - name: {RELEASE_SOURCE_RECEIPTS_STEP}\n"),
        8,
    )?;
    let failure_condition = format!(
        "        if: always() && (failure() || steps.{}.outcome == 'cancelled') && steps.release_source_stager.outputs.commit == github.workflow_sha",
        cockpit_verification::workflow_structure::RELEASE_SOURCE_QUALITY_DISPATCH_ID,
    );
    let required = [
        failure_condition.as_str(),
        "        env:",
        "          EXPECTED_RELEASE_SOURCE: ${{ needs.release_preflight.outputs.source_revision }}",
        "          EXPECTED_RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}",
        "          SOURCE_QUALITY_OUTCOME: ${{ steps.native_release_join.outcome }}",
        "        working-directory: ${{ runner.temp }}",
        r#"        run: cargo run --quiet --locked --manifest-path "$GITHUB_WORKSPACE/target/release-source-stager/tests/ci/gate-plan-artifact/Cargo.toml" --target-dir "$RUNNER_TEMP/release-source-stager" --bin cockpit-ci-stage-release-source -- record-source-quality-failure"#,
    ];
    if !step.lines().eq(required)
        || quality
            .find("id: release_source_stager")
            .zip(quality.find("path: release-source"))
            .is_none_or(|(trusted, candidate)| trusted >= candidate)
    {
        return Err(logical_failure(
            "source-quality failure evidence must use the independently checked-out Rust helper before uploading",
        ));
    }
    Ok(())
}

fn check_predecessor_and_source(workflow: &str) -> Result<(), Fault> {
    let workflow = cockpit_verification::text_normalization::normalize_text_line_endings(workflow);
    let preflight = subsection(&workflow, "  release_preflight:\n", "  build:\n", 7)?;
    let quality = subsection(&workflow, "  source_quality:\n", "  aggregate:\n", 8)?;
    check_fresh_release_route(&workflow)?;
    cockpit_verification::workflow_structure::check_release_dispatch_budget_and_failure_order(
        &workflow,
        RELEASE_SOURCE_FAILURE_STEP,
        RELEASE_SOURCE_RECEIPTS_STEP,
    )
    .map_err(|error| logical_failure(&error))?;
    check_source_quality_failure_receipt(quality)?;
    if [
        "legacy_runtime_revision=",
        "STAGE_PREDECESSOR_COMMIT:",
        "__evidence-stage-predecessor",
    ]
    .iter()
    .any(|marker| quality.contains(marker))
    {
        return Err(logical_failure(
            "source quality must not provision retired historical runtimes",
        ));
    }
    let (_, step) = preflight.split_once(POLICY_STEP).ok_or_else(|| {
        logical_failure(
            "release preflight must enforce the Rust-only policy on the immutable source",
        )
    })?;
    let step = step
        .split_once("      - uses:")
        .map_or(step, |(step, _)| step);
    missing_items(
        step,
        &[
            "SOURCE_REVISION",
            "target/release/ai-cockpit __release-source-quality-preflight enforce-source-policy",
        ],
        "release source policy is missing fail-closed bindings: ",
    )?;
    let plan = "name: Plan the full release quality route";
    if first_index(preflight, "name: Build the shared Rust route tool once", 42)?
        > first_index(preflight, plan, 42)?
    {
        return Err(logical_failure(
            "Rust route tool must be built before the immutable source route",
        ));
    }
    if first_index(preflight, plan, 44)? > first_index(preflight, POLICY_STEP, 44)? {
        return Err(logical_failure(
            "Rust-only source policy must run after the strict route is planned",
        ));
    }
    if !preflight.contains(FRESH_RELEASE_IF) {
        return Err(logical_failure(
            "pre-release source policy must retain the explicit post-release-only exclusion",
        ));
    }
    let helper = subsection(
        &workflow,
        "  post_release_helper:\n",
        "  release_preflight:\n",
        48,
    )?;
    if helper.contains(POLICY_STEP) {
        return Err(logical_failure(
            "post-release acceptance must remain on its reusable-evidence route",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Input {
    Workflow,
    Manifest,
    PlanAdapter,
    WorkItemResolver,
    ReceiptValidator,
    HelperVerifier,
    HandoffDriver,
    ReleaseValidation,
    ReleasePreflight,
    SourceRoute,
    NativeSession,
    NativeAdmission,
    NativeGateExecutor,
    CloseWriter,
}

impl Input {
    fn path(self, repo: &Path) -> PathBuf {
        repo.join(match self {
            Self::Workflow => ".github/workflows/release.yml",
            Self::Manifest => "tests/ci/repository_gate_manifest.json",
            Self::PlanAdapter => "crates/cockpit-cli/src/release_plan_resolution.rs",
            Self::WorkItemResolver => "crates/cockpit-cli/src/work_item_selection/release.rs",
            Self::ReceiptValidator => {
                "crates/cockpit-cli/src/bin/cockpit-release/adopter_receipt.rs"
            }
            Self::HelperVerifier => "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
            Self::ReleasePreflight => "tests/ci/gate-plan-artifact/src/release_preflight.rs",
            Self::SourceRoute => "crates/cockpit-cli/src/release_plan_resolution/preflight.rs",
            Self::NativeSession => {
                "crates/cockpit-cli/src/local_repository_gates/release_session.rs"
            }
            Self::NativeAdmission => {
                "crates/cockpit-cli/src/local_repository_gates/release_session/admission.rs"
            }
            Self::NativeGateExecutor => "crates/cockpit-cli/src/native_gate_execution.rs",
            Self::ReleaseValidation => "tests/ci/repository-prechecks/src/release_input.rs",
            Self::HandoffDriver => "tests/ci/gate-plan-artifact/src/release_handoff.rs",
            Self::CloseWriter => "tests/ci/gate-plan-artifact/src/release_close.rs",
        })
    }
}

enum Rule {
    Require(&'static str, &'static str),
    RequireIn(Input, &'static str, &'static str),
    Forbid(&'static [&'static str], &'static str),
    Matrix,
    CheapPreflightOrder,
    TrustedTransition,
    SourceContractBinding,
    StagedCandidateBinding,
    NativeManifestBinding,
    ManifestGates,
    TestScheduling,
}

fn source_has_marker(path: &Path, marker: &str) -> bool {
    match fs::read(path) {
        Ok(source) => contains(&source, marker),
        Err(error) => {
            eprintln!(
                "cannot read source policy input {}: {error}",
                path.display()
            );
            false
        }
    }
}

const CANONICAL_MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

fn expression_name(expression: &syn::Expr, name: &str) -> bool {
    matches!(expression, syn::Expr::Path(path) if path.qself.is_none() && path.path.is_ident(name))
}

fn string_literal(expression: &syn::Expr, expected: &str) -> bool {
    matches!(expression, syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(value), .. }) if value.value() == expected)
}

fn named_call(expression: &syn::Expr, names: &[&str]) -> bool {
    matches!(expression, syn::Expr::Path(path) if path.qself.is_none()
        && path.path.leading_colon.is_none()
        && path.path.segments.iter().map(|part| &part.ident).eq(names.iter().copied()))
}

fn native_function<'a>(file: &'a syn::File, name: &str) -> Option<&'a syn::ItemFn> {
    let mut functions = file.items.iter().filter_map(|item| match item {
        syn::Item::Fn(function) if function.sig.ident == name => Some(function),
        _ => None,
    });
    let first = functions.next()?;
    functions.next().is_none().then_some(first)
}

fn local_input<'a>(function: &'a syn::ItemFn, name: &str) -> Option<&'a syn::Expr> {
    let mut locals = function.block.stmts.iter().filter_map(|statement| match statement {
        syn::Stmt::Local(local)
            if matches!(&local.pat, syn::Pat::Ident(ident) if ident.ident == name) =>
        {
            local.init.as_ref().map(|init| init.expr.as_ref())
        }
        _ => None,
    });
    let first = locals.next()?;
    locals.next().is_none().then_some(first)
}

fn single_arg(call: &syn::ExprMethodCall) -> Option<&syn::Expr> {
    (call.method == "arg" && call.args.len() == 1)
        .then(|| call.args.first())
        .flatten()
}

fn binds_command_manifest(
    function: &syn::ItemFn,
    selected_operation: &str,
    expected: impl Fn(&syn::Expr) -> bool,
) -> bool {
    let Some(syn::Expr::Call(initializer)) = local_input(function, "command") else {
        return false;
    };
    if !named_call(&initializer.func, &["Command", "new"]) {
        return false;
    }

    let mut bindings = Vec::new();
    for statement in &function.block.stmts {
        let syn::Stmt::Expr(expression, Some(_)) = statement else {
            continue;
        };
        let mut expression = expression;
        let mut calls = Vec::new();
        while let syn::Expr::MethodCall(call) = expression {
            calls.push(call);
            expression = &call.receiver;
        }
        if !expression_name(expression, "command") {
            continue;
        }
        for (index, call) in calls.iter().enumerate() {
            if single_arg(call).is_some_and(|arg| string_literal(arg, "--manifest")) {
                let Some(repo) = calls.get(index + 1).and_then(|call| single_arg(call)) else {
                    return false;
                };
                if !expression_name(repo, "source") {
                    return false;
                }
                let Some(selector) = calls.get(index + 2) else {
                    return false;
                };
                let same_operation = match selected_operation {
                    "gate-plan" => {
                        single_arg(selector).is_some_and(|arg| string_literal(arg, "--repo"))
                            && calls
                                .get(index + 3)
                                .and_then(|call| single_arg(call))
                                .is_some_and(|arg| string_literal(arg, "gate-plan"))
                    }
                    operation => {
                        selector.method == "args"
                            && selector.args.len() == 1
                            && matches!(selector.args.first(), Some(syn::Expr::Array(array))
                            if array.elems.len() == 3 && array.elems.iter()
                                .zip([operation, "--hosted-session", "--repo"])
                                .all(|(arg, label)| string_literal(arg, label)))
                    }
                };
                if !same_operation {
                    return false;
                }
                bindings.push(
                    index
                        .checked_sub(1)
                        .and_then(|next| single_arg(calls[next])),
                );
            } else if call.method == "args"
                && call.args.iter().any(|argument| {
                    matches!(argument, syn::Expr::Array(array)
                    if array.elems.iter().any(|item| string_literal(item, "--manifest")))
                })
            {
                return false;
            }
        }
    }
    matches!(bindings.as_slice(), [Some(argument)] if expected(argument))
}

fn native_manifest_binding(
    route_source: &str,
    session_source: &str,
    admission_source: &str,
) -> bool {
    let (Ok(route), Ok(session), Ok(admission)) = (
        syn::parse_file(route_source),
        syn::parse_file(session_source),
        syn::parse_file(admission_source),
    ) else {
        return false;
    };
    let (Some(planner), Some(executor), Some(admitter)) = (
        native_function(&route, "gate_plan"),
        native_function(&session, "execute_release"),
        native_function(&admission, "validate_admission"),
    ) else {
        return false;
    };
    let mut manifest_constants = route.items.iter().filter_map(|item| match item {
        syn::Item::Const(value) if value.ident == "MANIFEST" => Some(&value.expr),
        _ => None,
    });
    if !manifest_constants
        .next()
        .is_some_and(|path| string_literal(path, CANONICAL_MANIFEST))
        || manifest_constants.next().is_some()
        || !matches!(planner.block.stmts.last(),
            Some(syn::Stmt::Expr(syn::Expr::Call(tail), None))
                if named_call(&tail.func, &["Ok"])
                    && tail.args.len() == 1
                    && tail.args.first().is_some_and(|arg| expression_name(arg, "command")))
        || !binds_command_manifest(planner, "gate-plan", |value| {
            matches!(value,
            syn::Expr::MethodCall(join)
                if join.method == "join" && expression_name(&join.receiver, "source")
                    && join.args.len() == 1
                    && join.args.first().is_some_and(|arg| expression_name(arg, "MANIFEST")))
        })
    {
        return false;
    }

    let source_manifest_is_canonical = |function: &syn::ItemFn, local: &str, borrowed: bool| {
        let Some(syn::Expr::Try(checked)) = local_input(function, local) else {
            return false;
        };
        let syn::Expr::Call(resolve) = checked.expr.as_ref() else {
            return false;
        };
        named_call(&resolve.func, &["resolve_repo_file"])
            && resolve.args.len() == 3
            && (if borrowed {
                matches!(&resolve.args[0], syn::Expr::Reference(reference) if expression_name(&reference.expr, "repository"))
            } else {
                expression_name(&resolve.args[0], "repository")
            })
            && matches!(&resolve.args[1], syn::Expr::Call(path)
                if named_call(&path.func, &["Path", "new"]) && path.args.len() == 1
                    && expression_name(&path.args[0], "MANIFEST"))
    };
    let mut constants = session.items.iter().filter_map(|item| match item {
        syn::Item::Const(value) if value.ident == "MANIFEST" => Some(&value.expr),
        _ => None,
    });
    let exact_manifest_guard = admitter.block.stmts.iter().any(|statement| {
        let syn::Stmt::Macro(value) = statement else {
            return false;
        };
        if !value.mac.path.is_ident("ensure") {
            return false;
        }
        use syn::parse::Parser;
        let Ok(args) = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated
            .parse2(value.mac.tokens.clone())
        else {
            return false;
        };
        matches!(args.first(), Some(syn::Expr::Binary(binary))
            if matches!(binary.op, syn::BinOp::Eq(_))
                && expression_name(&binary.left, "manifest_path")
                && expression_name(&binary.right, "actual_manifest"))
    });
    constants.next().is_some_and(|path| string_literal(path, CANONICAL_MANIFEST))
        && constants.next().is_none()
        && source_manifest_is_canonical(executor, "manifest_path", true)
        && source_manifest_is_canonical(admitter, "actual_manifest", false)
        && exact_manifest_guard
        && executor.block.stmts.iter().any(|statement| {
            let syn::Stmt::Local(local) = statement else { return false; };
            let Some(init) = &local.init else { return false; };
            let syn::Expr::Try(checked) = init.expr.as_ref() else { return false; };
            matches!(checked.expr.as_ref(), syn::Expr::Call(call)
                if named_call(&call.func, &["validate_admission"])
                    && call.args.len() == 3
                    && matches!(&call.args[1], syn::Expr::Reference(reference) if expression_name(&reference.expr, "manifest_path")))
        })
}

fn check_native_manifest_binding(repo: &Path) -> Option<String> {
    let read = |input: Input| {
        let path = input.path(repo);
        fs::read_to_string(&path).map_err(|error| {
            eprintln!(
                "cannot read source policy input {}: {error}",
                path.display()
            );
        })
    };
    let valid = match (
        read(Input::SourceRoute),
        read(Input::NativeSession),
        read(Input::NativeAdmission),
    ) {
        (Ok(route), Ok(session), Ok(admission)) => {
            native_manifest_binding(&route, &session, &admission)
        }
        _ => false,
    };
    (!valid).then(|| "release must bind the canonical repository gate manifest".to_owned())
}

fn external_status(status: std::process::ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
    };
    #[cfg(not(unix))]
    let code = status.code();
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn prebuilt_fact(repo: &Path, mode: &str) -> io::Result<Option<ExitCode>> {
    let Some(binary) =
        env::var_os("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN").filter(|path| !path.is_empty())
    else {
        return Ok(None);
    };
    match Command::new(&binary)
        .args(["__workflow-source-facts", "--repo"])
        .arg(repo)
        .arg(mode)
        .status()
    {
        Ok(status) => Ok(Some(external_status(status))),
        Err(error) => {
            let code = match error.kind() {
                io::ErrorKind::NotFound => 127,
                io::ErrorKind::PermissionDenied
                | io::ErrorKind::IsADirectory
                | io::ErrorKind::NotADirectory => 126,
                _ => return Err(error),
            };
            let binary = Path::new(&binary);
            eprintln!(
                "{POLICY_PREFIX}cannot launch prebuilt source fact checker for {mode} ({}): {error}",
                binary.display(),
            );
            Ok(Some(ExitCode::from(code)))
        }
    }
}

fn fallback_matrix(source: &[u8]) -> Option<String> {
    VersionCheck::OfficialTargets.first_failure(source)
}

fn fallback_manifest(repo: &Path) -> Option<String> {
    let manifest = Input::Manifest.path(repo);
    for (required, message) in [
        (
            "__workspace-package-tests",
            "canonical manifest must derive workspace packages from cargo metadata",
        ),
        (
            r#""workspace_clippy""#,
            "canonical manifest must retain Clippy",
        ),
        (
            r#""workspace_format""#,
            "canonical manifest must retain rustfmt",
        ),
    ] {
        if !source_has_marker(&manifest, required) {
            return Some(message.to_owned());
        }
    }
    None
}

fn fallback_schedule(source: &[u8]) -> Option<String> {
    fn after_indent(line: &[u8]) -> &[u8] {
        let first = line
            .iter()
            .position(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
            .unwrap_or(line.len());
        &line[first..]
    }

    let mut lines = source.split(|byte| *byte == b'\n');
    if lines.clone().any(|line| {
        let trimmed = after_indent(line);
        trimmed.len() != line.len() && trimmed.starts_with(b"for package in")
    }) {
        return Some("hard-coded package loop is forbidden".to_owned());
    }
    lines
        .any(|line| {
            !after_indent(line).starts_with(b"#")
                && contains(
                    line,
                    "cargo test --workspace --all-targets --all-features --quiet",
                )
        })
        .then(|| "one-shot workspace tests are not deterministic".to_owned())
}

fn rejected(message: &str) -> ExitCode {
    eprintln!("{POLICY_PREFIX}{message}");
    ExitCode::FAILURE
}

pub(crate) fn run(repo: &Path) -> io::Result<ExitCode> {
    let repo = fs::canonicalize(repo)?;
    let workflow = Input::Workflow.path(&repo);
    for (input, message) in [
        (Input::Workflow, "release workflow is missing"),
        (
            Input::ReceiptValidator,
            "acceptance receipt validator is missing",
        ),
    ] {
        if !input.path(&repo).is_file() {
            eprintln!("{message}");
            return Ok(ExitCode::FAILURE);
        }
    }
    let source = fs::read_to_string(&workflow)?;
    if let Err(message) = cockpit_verification::workflow_structure::check_release_timeouts(&source)
    {
        return Ok(rejected(&message));
    }
    if let Err(message) =
        cockpit_verification::workflow_structure::validate_archived_release_binding(&source)
    {
        return Ok(rejected(&message));
    }
    if let Err(message) =
        cockpit_verification::workflow_structure::validate_release_dispatch_routing(&source)
    {
        return Ok(rejected(&message));
    }
    match check_predecessor_and_source(&source) {
        Ok(()) => {}
        Err(Fault::Scoped(message)) => {
            eprintln!("{message}");
            return Ok(ExitCode::FAILURE);
        }
        Err(Fault::LegacyStructure(line, message)) => {
            eprintln!(
                "Traceback (most recent call last):\n  File \"<stdin>\", line {line}, in <module>\n{message}"
            );
            return Ok(ExitCode::FAILURE);
        }
        Err(Fault::Io(error)) => return Err(error),
    }
    for rule in RULES {
        let failure = match *rule {
            Rule::Require(text, message) => {
                (!contains(source.as_bytes(), text)).then(|| message.to_owned())
            }
            Rule::RequireIn(input, text, message) => {
                (!source_has_marker(&input.path(&repo), text)).then(|| message.to_owned())
            }
            Rule::Forbid(markers, message) => markers
                .iter()
                .any(|marker| contains(source.as_bytes(), marker))
                .then(|| message.to_owned()),
            Rule::SourceContractBinding => {
                super::job_sources::source_contract_binding_failure(source.as_bytes())
            }
            Rule::StagedCandidateBinding => {
                super::job_sources::staged_candidate_binding_failure(source.as_bytes())
            }
            Rule::TrustedTransition => {
                VersionCheck::TrustedTransition.first_failure(source.as_bytes())
            }
            Rule::CheapPreflightOrder => {
                VersionCheck::CheapPreflightOrder.first_failure(source.as_bytes())
            }
            Rule::NativeManifestBinding => check_native_manifest_binding(&repo),
            Rule::Matrix | Rule::ManifestGates | Rule::TestScheduling => {
                type ClosureEvidence = fn(&Path, &[u8]) -> Option<String>;
                let (phase, fallback): (&str, ClosureEvidence) = match rule {
                    Rule::Matrix => ("release-matrix", |_, bytes| fallback_matrix(bytes)),
                    Rule::ManifestGates => {
                        ("release-workspace-gates", |repo, _| fallback_manifest(repo))
                    }
                    Rule::TestScheduling => ("release-test-scheduling", |_, bytes| {
                        fallback_schedule(bytes)
                    }),
                    _ => unreachable!(),
                };
                if let Some(status) = prebuilt_fact(&repo, phase)? {
                    if status != ExitCode::SUCCESS {
                        return Ok(status);
                    }
                    None
                } else {
                    fallback(&repo, source.as_bytes())
                }
            }
        };
        if let Some(message) = failure {
            return Ok(rejected(&message));
        }
    }
    if let Err(message) =
        cockpit_verification::workflow_structure::validate_macos_release_strip_tooling(&source)
    {
        return Ok(rejected(&message));
    }
    if let Err(message) =
        cockpit_verification::workflow_structure::validate_release_close_writer(&source)
    {
        return Ok(rejected(&message));
    }
    println!("release gate policy passed");
    Ok(ExitCode::SUCCESS)
}

const RULES: &[Rule] = &[
    Rule::Require(
        "name: Verify the shared runtime shadow policy tool",
        "source quality must verify the same-run checker",
    ),
    Rule::Require(
        "target/release/cockpit-runtime-shadow-policy.sha256",
        "release preflight must carry the producer checksum",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "release source requires the registered workflow manifest",
        "normal release must use the registered gate manifest",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "validate_historical_source(&root, &envelope, &route_path)",
        "historical evidence inspection requires the validated ReleasePlan and immutable source",
    ),
    Rule::RequireIn(
        Input::NativeAdmission,
        "retired or acceptance-only release mode cannot execute native release gates",
        "retired historical execution must not launch new release gates",
    ),
    Rule::NativeManifestBinding,
    Rule::Require(
        "__release-source-quality-preflight plan-route",
        "release must derive a typed route in the shared Rust application",
    ),
    Rule::Matrix,
    Rule::Forbid(
        &["python3 tests/ci/quality_route.py"],
        "compatibility Python route must not be a production release path",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        r#""--stage", "release""#,
        "release routing must use the explicit release stage",
    ),
    Rule::RequireIn(
        Input::NativeAdmission,
        "validate_release_execution_receipt",
        "release must bind execution to the complete registered gate inventory",
    ),
    Rule::Require(
        "target/release-quality-route.json",
        "release route receipt must be retained as evidence",
    ),
    Rule::Require(
        "--bin cockpit-ci-stage-release-source -- prepare",
        "source validation must copy the route receipt inside the immutable source repository",
    ),
    Rule::RequireIn(
        Input::NativeGateExecutor,
        ".args([\"--route-receipt\"])",
        "the Rust release executor must receive its verified route",
    ),
    Rule::RequireIn(
        Input::NativeSession,
        "target/repository-gates.json",
        "the Rust release executor must write source-local reports",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "target/rust-contract-quality-gate.json",
        "the Rust release executor must receive its Contract report",
    ),
    Rule::RequireIn(
        Input::NativeSession,
        "file_digest(&prepared.binary)",
        "each native release executor must bind its own actual binary digest",
    ),
    Rule::RequireIn(
        Input::NativeSession,
        "AI_COCKPIT_ISOLATION_BIN",
        "source gates must receive the verified workflow Runtime",
    ),
    Rule::Require(
        "release-source/target/repository-gates.json",
        "source gate reports must be uploaded from their repository-local path",
    ),
    Rule::Require(
        "hashFiles('release-source/target/rust-contract-quality-gate.json')",
        "Contract gate receipts must remain uploadable after a later source gate failure",
    ),
    Rule::Require(
        "release_input_preflight:",
        "cheap release input preflight must run before Runtime compilation",
    ),
    Rule::Require(
        "name: Validate cheap release input and resource identity",
        "cheap release input and resource checks must be explicit",
    ),
    Rule::Require(
        "name: Verify archived release provider binding",
        "archived release must verify the actual merged provider identity",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "/pulls/",
        "provider binding must come from the GitHub API",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--provider-pr-json",
        "provider response must be checked against source and merge identity",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--observe-current-destination",
        "current deployment identity and default ref must come from independently verified provider facts",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--provider-default-head",
        "provider main ancestry must be checked against the merge",
    ),
    Rule::Require(
        "--manifest-path tests/ci/repository-prechecks/Cargo.toml -- release-input",
        "manual release dispatch must reject missing required tags before compilation",
    ),
    Rule::CheapPreflightOrder,
    Rule::TrustedTransition,
    Rule::Require(
        "work_item_id:",
        "recovery must expose an explicit Work Item identity input",
    ),
    Rule::Require(
        "source_work_item_id:",
        "recovery must expose a separate source-verification Work Item identity input",
    ),
    Rule::Require(
        "source_contract_path:",
        "recovery must expose a separate source-verification Contract path",
    ),
    Rule::Require(
        "--bin cockpit-ci-verify-release-helper -- resolve-release-plan",
        "release selection must use the typed ReleasePlan adapter",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "ReleasePlan::resolve_input",
        "adapter must invoke the shared Rust ReleasePlan implementation",
    ),
    Rule::Require(
        "plan_digest: ${{ steps.resolve.outputs.plan_digest }}",
        "release must persist the canonical ReleasePlan digest",
    ),
    Rule::Require(
        "plan_mode",
        "release stages must consume the resolved ReleasePlan mode",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--work-item-id",
        "optional Work Item input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--contract-path",
        "optional Contract input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--source-work-item-id",
        "optional source Work Item input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--source-contract-path",
        "optional source Contract input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--handoff-run-id",
        "optional handoff input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "if !value.is_empty()",
        "the native resolver driver must omit empty optional arguments",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        r#"resolver_digest(root)? == required("RESOLVER_SHA256")?"#,
        "the native resolver driver must verify the built Runtime digest",
    ),
    Rule::Forbid(
        &["--release-source-revision ''"],
        "empty optional resolver arguments are forbidden",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "work_item_id_required",
        "recovery without an explicit Work Item identity must fail early",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "contract_not_regular",
        "the typed adapter must reject non-regular Contracts",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_contract_repository_mismatch",
        "source identity must remain repository-bound",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_work_item_id",
        "the resolver must support an explicit source-verification identity",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_work_item_id_mismatch",
        "mismatched source identity must fail closed",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_contract_not_regular",
        "publication and post-release acceptance must bind a regular source Contract",
    ),
    Rule::RequireIn(
        Input::WorkItemResolver,
        "release_resource_context_missing",
        "publication must reject a Work Item without a bound resource context before build",
    ),
    Rule::RequireIn(
        Input::WorkItemResolver,
        "release_resource_context_provisional",
        "provisional resource bindings must not enter publication",
    ),
    Rule::Require(
        "steps.bind_source_identity.outputs.source_base_revision",
        "release route must bind the source-verification baseline",
    ),
    Rule::Require(
        "steps.bind_source_identity.outputs.source_contract_path",
        "release route must bind the source-verification Contract path",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "--validate-receipt",
        "source policy must validate the route receipt",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "__first-party-script-policy",
        "source policy must scan the selected release source",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "--require-green-file-sizes",
        "release source preflight must reject yellow and red Core size budgets",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "rust_only_source_policy_failed",
        "source policy must retain failure evidence",
    ),
    Rule::Require(
        "release-governance-binding.json",
        "release must retain the governance identity binding",
    ),
    Rule::Require(
        "release-lifecycle-handoff",
        "release must persist one identity-bound lifecycle handoff",
    ),
    Rule::Require(
        "__write-release-lifecycle-handoff",
        "the native lifecycle handoff must persist the exact candidate Runtime digest",
    ),
    Rule::Require(
        "close-inputs/preflight",
        "release close must consume the preflight lifecycle handoff",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "governance_binding_failed",
        "release close must fail when lifecycle binding is absent or mismatched",
    ),
    Rule::Require(
        "Checkout immutable release source",
        "release must checkout the immutable source before route planning",
    ),
    Rule::Require("source_quality", "release must have a source-quality phase"),
    Rule::Require(
        "needs.release_preflight.outputs.source_revision",
        "source-quality must consume the immutable source identity from preflight",
    ),
    Rule::SourceContractBinding,
    Rule::Require(
        "staged_adopter_acceptance:",
        "release must gate publication on staged adopter acceptance",
    ),
    Rule::Require(
        "dispatch-staged upgrade seal",
        "release must gate publication on staged N-1 acceptance",
    ),
    Rule::StagedCandidateBinding,
    Rule::Require(
        r#""$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" write"#,
        "release close must write evidence with the independent Rust writer",
    ),
    Rule::Require(
        r#""$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" require-passed"#,
        "release close must require the persisted Rust evidence to pass",
    ),
    Rule::Require(
        r#""$RUNNER_TEMP/release-public-driver/release/cockpit-ci-release-close" select-public-pair"#,
        "public upgrade must select its Release pair with the Rust driver",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#"value["adopterAcceptance"] == "not_applicable""#,
        "release close must validate the first-release N-1 not-applicable receipt",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "public_release_binding_invalid",
        "release close must refuse staged or unbound public acceptance evidence",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "validate-adopter-acceptance-receipt",
        "release close must use the shared acceptance receipt validator",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#"["--tag", close.tag, "--kind", kind]"#,
        "release close must validate install and N-1 receipt schemas separately",
    ),
    Rule::RequireIn(
        Input::ReceiptValidator,
        "record[\"releasePublished\"] == true",
        "receipt validator must bind not-applicable N-1 results to the published Release",
    ),
    Rule::Require(
        "needs.publish.result == 'success'",
        "recovery public acceptance must wait for publication success",
    ),
    Rule::Require(
        "needs.publish_handoff.result == 'success'",
        "recovery public acceptance must wait for the publication handoff",
    ),
    Rule::Require(
        "if: always() && needs.publish_handoff.result == 'success'",
        "close must download the handoff receipt only after a successful handoff job",
    ),
    Rule::Require(
        "if: always() && needs.post_release_version_consistency.result == 'success'",
        "close must download the version receipt only after a successful consistency job",
    ),
    Rule::Require(
        "Check the persisted release close evidence with Rust",
        "close must fail the job when the persisted close receipt is failed",
    ),
    Rule::Require(
        "cockpit-ci-release-close\" require-passed",
        "close must distinguish a passed receipt from a green summary step",
    ),
    Rule::Require(
        "post_release_acceptance",
        "release must expose an explicit post-release-only acceptance mode",
    ),
    Rule::Require(
        "close_only",
        "release must expose an explicit close-only recovery mode",
    ),
    Rule::Require(
        "reuse_run_id",
        "post-release-only acceptance must identify reusable prior-run evidence",
    ),
    Rule::Require(
        "reuse_acceptance_run_id",
        "close-only recovery must identify the prior acceptance run",
    ),
    Rule::Require(
        "plan_mode == 'close_only'",
        "close-only recovery must explicitly enable the close barrier",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "reusedAcceptanceRunId",
        "close-only close evidence must record its source acceptance run",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "reused_acceptance_run_invalid",
        "invalid close-only evidence must fail closed with a structured reason",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "reduce-close-state",
        "close state must use the shared fail-closed reducer",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        "acceptance_close_reducer_failed",
        "close must record reducer failures",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#""failureRoots": reasons"#,
        "close must retain failure roots when downstream validation is unavailable",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#"let mut state = "failed""#,
        "close receipt failures must set the final state to failed",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#"value["state"] == expected && value["failureRoots"] == json!(reasons)"#,
        "close receipt must read the Rust reducer state",
    ),
    Rule::Require(
        "post_release_helper",
        "post-release-only acceptance must resolve its helper separately from publication",
    ),
    Rule::Require(
        "restore-post-release",
        "post-release-only acceptance must use the native prior-run helper check",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "&run_id",
        "post-release-only acceptance must inspect the selected prior run",
    ),
    Rule::RequireIn(
        Input::CloseWriter,
        r#""run", "download", run, "--repo", repository"#,
        "close-only recovery must download prior acceptance evidence instead of rerunning it",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "helper_producer_identity_unavailable",
        "post-release-only acceptance must distinguish missing older producer proof",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "workflowName",
        "post-release-only acceptance must bind prior helper evidence to the release workflow identity",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "headSha",
        "post-release-only acceptance must retain the prior workflow run head",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "releaseToolJob",
        "post-release-only acceptance must bind the prior helper observation to its successful build job",
    ),
    Rule::Require(
        "Preflight helper handoff protocol compatibility",
        "the source-bound helper protocol must be checked before public acceptance",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#".args(["handoff", "--output"])"#,
        "helper compatibility must exercise the actual rebuilt helper",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "fn probe_matches(",
        "helper compatibility must use a distinct synthetic release commit",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "post-release-helper-compatibility.json",
        "helper compatibility result must be persisted",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "helper_handoff_protocol_incompatible",
        "helper protocol failures must have a structured failure code",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#""remoteWrites": false"#,
        "helper compatibility probe must declare that it performs no remote writes",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#".args(["--package", "cockpit-cli", "--bin", "cockpit-release"])"#,
        "helper recovery may rebuild only the release helper",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "post-release-helper-repair.json",
        "helper-only repair result must be persisted",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "buildCount",
        "helper-only repair result must record its build count",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#""productPackagesRebuilt": false"#,
        "helper-only repair must not rebuild product packages",
    ),
    Rule::Require(
        "recheck-provider-identity",
        "publication must recheck the immutable tag and provider identity with the Rust driver",
    ),
    Rule::Require(
        "recover-public-handoff",
        "post-release-only acceptance must use the Rust public handoff recovery",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "https://github.com/{repository}/releases/download/{tag}/",
        "post-release-only acceptance must download immutable public Release assets",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "verify-provider-release",
        "post-release-only acceptance must validate the recovered public Release",
    ),
    Rule::Require(
        "plan_mode == 'post_release_acceptance'",
        "post-release-only acceptance must be explicit in the resolved plan",
    ),
    Rule::Require(
        "plan_mode != 'post_release_acceptance'",
        "publication jobs must be skipped for post-release-only acceptance",
    ),
    Rule::Require(
        "needs: [publish, release_input_preflight]",
        "version consistency must run without publish in post-release-only mode",
    ),
    Rule::Require(
        "needs: [public_acceptance_driver, publish_handoff, build, post_release_helper, release_input_preflight]",
        "install must use the mode-specific helper dependency",
    ),
    Rule::Require(
        "needs: [public_acceptance_driver, publish_handoff, build, post_release_helper, release_input_preflight]",
        "upgrade must use the mode-specific helper dependency",
    ),
    Rule::Require(
        "needs.post_release_helper.result",
        "public acceptance must wait for helper restoration",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"input("EVENT_NAME")? != "workflow_dispatch""#,
        "release input validation must be limited to explicit dispatches",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        "let scoped_selections = [stage_intel, stage_apple_silicon, publish_intel]",
        "publication tag guard must include all scoped macOS routes",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"if !(scoped_selections != 0 || publish_candidate == "true")"#,
        "publication must use the explicit tag identity guard",
    ),
    Rule::Require(
        "publish_candidate",
        "normal publication must have a distinct typed dispatch input",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"["cat-file", "-t", &tag]"#,
        "publication must require an annotated tag",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"["ls-remote", "origin", &reference]"#,
        "legacy publication must bind the local tag to the remote immutable tag identity before compilation",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        "return validate_independent_release_branch(root, &tag);",
        "independent publication must validate the exact release branch rather than skipping identity",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "pending tag requires the exact independent release branch and source",
        "a pending tag must be restricted to the exact independent typed release branch source",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "provider Release state differs from the immutable candidate",
        "final publication must recheck the same staged candidate provider receipt",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        r#"manifest["commit"] == peeled"#,
        "publication must bind the manifest to the remote tag commit",
    ),
    Rule::Forbid(
        &[
            "publish_existing_tag:",
            "github.event.inputs.publish_existing_tag",
        ],
        "historical release recovery cannot be selected by the workflow",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        "historical release recovery is retired",
        "the input gate must reject retired historical recovery requests",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "historical_release_recovery_retired",
        "the release plan resolver must reject retired historical recovery requests",
    ),
    Rule::Require(
        "plan_mode == 'normal_release'",
        "normal publication must be selected by the resolved plan",
    ),
    Rule::Forbid(
        &["temporary_release_exception", "temporaryReleaseException"],
        "version-specific temporary release exception remains in workflow",
    ),
    Rule::Forbid(
        &[
            "github.event_name == 'push'",
            "startsWith(github.ref, 'refs/tags/')",
        ],
        "implicit tag-triggered publication route must be absent",
    ),
    Rule::ManifestGates,
    Rule::Forbid(
        &["--command"],
        "arbitrary command substitution is forbidden",
    ),
    Rule::TestScheduling,
];

#[cfg(test)]
mod tests {
    use super::{Fault, check_predecessor_and_source, missing_items};

    #[test]
    fn release_manifest_binding_requires_the_argument_used_by_native_planner_and_executor() {
        let route = include_str!("../../../release_plan_resolution/preflight.rs");
        let session = include_str!("../../../local_repository_gates/release_session.rs");
        let admission =
            include_str!("../../../local_repository_gates/release_session/admission.rs");
        assert!(super::native_manifest_binding(route, session, admission));
        for (original, replacement) in [
            (".arg(source.join(MANIFEST))", ".arg(source.join(ROUTE))"),
            (
                ".arg(source.join(MANIFEST))",
                "/* .arg(source.join(MANIFEST)) */",
            ),
            (".arg(\"--manifest\")", ".arg(\"--different\")"),
            (".arg(source)", ".arg(workflow)"),
        ] {
            let changed = route.replacen(original, replacement, 1);
            assert_ne!(changed, route);
            assert!(!super::native_manifest_binding(
                &changed, session, admission
            ));
        }
        for (original, replacement) in [
            (
                "let actual_manifest = resolve_repo_file(repository, Path::new(MANIFEST)",
                "let actual_manifest = resolve_repo_file(repository, Path::new(ROUTE)",
            ),
            ("manifest_path == actual_manifest", "true"),
        ] {
            let changed = admission.replacen(original, replacement, 1);
            assert_ne!(changed, admission);
            assert!(!super::native_manifest_binding(route, session, &changed));
        }
        let changed = session.replacen(
            "validate_admission(&repository, &manifest_path, &route)",
            "validate_admission(&repository, &route_path, &route)",
            1,
        );
        assert_ne!(changed, session);
        assert!(!super::native_manifest_binding(route, &changed, admission));
    }

    #[test]
    fn source_quality_failure_reporting_is_independent_and_cannot_hide_errors() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        let (_, rest) = workflow.split_once("  source_quality:\n").unwrap();
        let (quality, _) = rest.split_once("  aggregate:\n").unwrap();
        assert!(super::check_source_quality_failure_receipt(quality).is_ok());
        for (original, replacement) in [
            (
                " && steps.release_source_stager.outputs.commit == github.workflow_sha",
                "",
            ),
            (
                "EXPECTED_RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}",
                "EXPECTED_RELEASE_PLAN_DIGEST: unbound",
            ),
            (
                "SOURCE_QUALITY_OUTCOME: ${{ steps.native_release_join.outcome }}",
                "SOURCE_QUALITY_OUTCOME: failure",
            ),
            ("-- record-source-quality-failure", "-- prepare"),
            (
                "        working-directory: ${{ runner.temp }}\n        run: cargo run --quiet --locked --manifest-path ",
                "        working-directory: .\n        run: cargo run --quiet --locked --manifest-path ",
            ),
        ] {
            let marker = "      - name: Persist source quality failure evidence\n";
            let (before, after) = quality.split_once(marker).unwrap();
            let changed = after.replacen(original, replacement, 1);
            assert_ne!(changed, after);
            assert!(
                super::check_source_quality_failure_receipt(&format!("{before}{marker}{changed}"))
                    .is_err()
            );
        }
    }

    #[test]
    fn release_source_policy_keeps_lf_and_crlf_workflows_equivalent() {
        let lf = crate::workflow_version_policy::release_workflow_fixture();
        let crlf = lf.replace('\n', "\r\n");
        assert!(check_predecessor_and_source(lf).is_ok());
        assert!(check_predecessor_and_source(&crlf).is_ok());
    }

    #[test]
    fn predecessor_lists_every_missing_marker_in_policy_order() {
        let Err(Fault::Scoped(message)) =
            missing_items("third", &["second", "first", "third"], "missing: ")
        else {
            panic!("missing markers must be reported");
        };
        assert_eq!(message, "missing: second, first");
    }

    #[test]
    fn malformed_source_reports_the_first_missing_structure() {
        assert!(matches!(
            check_predecessor_and_source("  build:\n"),
            Err(Fault::LegacyStructure(7, _))
        ));
        assert!(matches!(
            check_predecessor_and_source("  release_preflight:\r\n  build:\r\n"),
            Err(Fault::LegacyStructure(8, _))
        ));
    }
}

#[cfg(test)]
mod fresh_route_tests {
    use super::{FRESH_RELEASE_IF, check_fresh_release_route};

    #[test]
    fn committed_fresh_route_refuses_preview_and_scoped_reentry() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        assert!(check_fresh_release_route(workflow).is_ok());
        for job in [
            "release_preflight",
            "build",
            "native_release_quality",
            "aggregate",
        ] {
            let anchor = format!("  {job}:\n    {FRESH_RELEASE_IF}");
            let changed = workflow.replacen(&anchor, &format!("  {job}:\n    if: always()"), 1);
            assert_ne!(changed, workflow);
            assert!(check_fresh_release_route(&changed).is_err());
        }
        let changed = format!(
            "{workflow}\n  publish_intel_release:\n    runs-on: ubuntu-24.04\n    timeout-minutes: 10\n    steps:\n      - run: echo retired\n"
        );
        assert!(check_fresh_release_route(&changed).is_err());
    }
}
