use super::{Node, parse, validate_defaults};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const JOB: &str = "release_input_preflight";
const PRODUCER: &str = "archived_provider";
const CONSUMER: &str = "resolve";
const BINDING: &str = "ARCHIVED_DESTINATION_BINDING";
const BINDING_EXPRESSION: &str =
    "${{ steps.archived_provider.outputs.archived_destination_binding }}";
const CANDIDATE_IF: &str = "github.event.inputs.source_only_pull_request == '' && github.event.inputs.source_only_ci_run == '' && github.event.inputs.source_only_preview != 'true'";
const TAG_EXPRESSION: &str = "${{ github.event.inputs.to_tag || github.ref_name }}";
const PROVIDER_COMMAND: &str = "cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --target-dir \"$RUNNER_TEMP/release-preflight-driver\" --bin cockpit-ci-verify-release-helper -- verify-release-provider";
const PLAN_COMMAND: &str = "cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --target-dir \"$RUNNER_TEMP/release-preflight-driver\" --bin cockpit-ci-verify-release-helper -- resolve-release-plan";

fn env<'tree, 'source>(
    fields: &'tree Fields<'source>,
) -> Result<Option<&'tree Fields<'source>>, String> {
    fields.get("env").map(Node::map).transpose()
}

fn scalar<'tree>(fields: &'tree Fields<'_>, key: &str) -> Result<Option<&'tree str>, String> {
    fields.get(key).map(Node::scalar).transpose()
}

pub fn validate_archived_release_binding(source: &str) -> Result<(), String> {
    let parsed = parse(source)?;
    let root = parsed.map()?;
    let job = root
        .get("jobs")
        .ok_or("missing jobs")?
        .map()?
        .get(JOB)
        .ok_or("missing release input preflight")?
        .map()?;
    validate_defaults(root)?;
    validate_defaults(job)?;
    for fields in [root, job] {
        if env(fields)?.is_some_and(|vars| vars.contains_key(BINDING)) {
            return Err(
                "archived release binding cannot come from ambient workflow variables".into(),
            );
        }
    }
    let steps = job
        .get("steps")
        .ok_or("missing release input steps")?
        .seq()?;
    let mut producer = None;
    let mut consumer = None;
    for (index, step) in steps.iter().enumerate() {
        let step = step.map()?;
        let vars = env(step)?;
        let id = scalar(step, "id")?;
        let run = scalar(step, "run")?;
        if id != Some(CONSUMER) && vars.is_some_and(|vars| vars.contains_key(BINDING)) {
            return Err(
                "archived release binding may only be set on the registered consumer".into(),
            );
        }
        if id == Some(PRODUCER) || run == Some(PROVIDER_COMMAND) {
            if producer.replace(index).is_some()
                || id != Some(PRODUCER)
                || run != Some(PROVIDER_COMMAND)
                || scalar(step, "if")? != Some(CANDIDATE_IF)
                || vars
                    .map(|vars| scalar(vars, "INPUT_TO_TAG"))
                    .transpose()?
                    .flatten()
                    != Some(TAG_EXPRESSION)
            {
                return Err(
                    "archived release binding must use one exact authorized producer".into(),
                );
            }
        } else if id == Some(CONSUMER) || run == Some(PLAN_COMMAND) {
            if consumer.replace(index).is_some()
                || id != Some(CONSUMER)
                || run != Some(PLAN_COMMAND)
                || vars
                    .map(|vars| scalar(vars, BINDING))
                    .transpose()?
                    .flatten()
                    != Some(BINDING_EXPRESSION)
                || step.contains_key("if")
            {
                return Err(
                    "release plan must consume the exact archived provider step output".into(),
                );
            }
        } else {
            continue;
        }
        validate_defaults(step)?;
        if step.contains_key("continue-on-error")
            || step.contains_key("working-directory")
            || step.contains_key("uses")
            || scalar(step, "shell")? != Some("bash")
        {
            return Err(
                "archived release binding must keep the registered transport and failures".into(),
            );
        }
    }
    if !matches!((producer, consumer), (Some(first), Some(second)) if first + 1 == second) {
        return Err(
            "archived provider binding must be handed directly to release plan resolution".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archived_release_producer_and_consumer_are_structurally_bound() {
        let source = include_str!("../../../../.github/workflows/release.yml");
        assert_eq!(validate_archived_release_binding(source), Ok(()));
        for modified in [
            source.replace(BINDING_EXPRESSION, "${{ env.ARCHIVED_DESTINATION_BINDING }}"),
            source.replace("id: archived_provider", "id: substituted_provider"),
            source.replace("id: archived_provider", "id: archived_provider\n        continue-on-error: true"),
            source.replace("  CARGO_TERM_COLOR: never", "  CARGO_TERM_COLOR: never\n  ARCHIVED_DESTINATION_BINDING: ambient"),
            source.replace("          ARCHIVED_DESTINATION_BINDING:", "          ARCHIVED_DESTINATION_BINDING: substituted\n          ARCHIVED_DESTINATION_BINDING:"),
            source.replace(PLAN_COMMAND, &format!("{PLAN_COMMAND} || true")),
        ] {
            assert_ne!(modified, source);
            assert!(validate_archived_release_binding(&modified).is_err());
        }
    }
}
