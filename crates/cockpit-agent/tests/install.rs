use cockpit_protocol::{
    AgentAdapterCompatibility, AgentInterfaceAvailability, AgentInterfaceManifest, AgentInterfaces,
    AgentProvider, AgentRootBinding, ManagedAdapterRecord,
};
use std::fs;

fn repository(repository_id: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary repository");
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(directory.path())
        .status()
        .expect("git init");
    let ai = directory.path().join(".ai");
    fs::create_dir_all(&ai).expect(".ai");
    fs::write(
        ai.join("cockpit.toml"),
        format!("protocol_version = 1\nrepository_id = \"{repository_id}\"\n"),
    )
    .expect("config");
    let manifest = AgentInterfaceManifest {
        schema_version: 1,
        protocol_version: 1,
        repository_schema_version: 1,
        interface_version: 1,
        repository_id: repository_id.into(),
        root_binding: AgentRootBinding {
            binding_type: "manifest-parent".into(),
        },
        capabilities: vec!["status".into()],
        interfaces: AgentInterfaces {
            cli: AgentInterfaceAvailability {
                available: true,
                transport: None,
            },
            mcp: AgentInterfaceAvailability {
                available: false,
                transport: None,
            },
        },
        adapter: AgentAdapterCompatibility { required: false },
        adapter_state: "unconfigured".into(),
    };
    fs::write(
        ai.join("agent-interface.json"),
        serde_json::to_vec(&manifest).expect("manifest"),
    )
    .expect("manifest file");
    directory
}

fn id(fill: char) -> String {
    format!("sha256:{}", fill.to_string().repeat(64))
}

#[test]
fn install_creates_only_owned_managed_section() {
    let repository = repository(&id('a'));
    let target = repository.path().join("AGENTS.md");
    fs::write(&target, "user instructions\n").expect("AGENTS");
    let before_config = fs::read(repository.path().join(".ai/cockpit.toml")).expect("config");
    let receipt =
        cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).expect("install");
    let content = fs::read_to_string(&target).expect("target");
    assert!(content.starts_with("user instructions\n"));
    assert!(content.contains("AI_COCKPIT_ADAPTER_BEGIN"));
    assert!(content.contains("Do not infer AI Cockpit state from this file."));
    assert!(content.contains("Read .ai/README.md before acting"));
    assert!(content.contains("ai-cockpit agent first-start --repo <path>"));
    assert!(content.contains("docs/reference/agent-first-start.md"));
    assert!(content.contains("Runtime output is authoritative for action admission"));
    assert!(content.contains("Never edit global Agent or MCP configuration"));
    let begin = content
        .find("<!-- AI_COCKPIT_ADAPTER_BEGIN")
        .expect("managed-section start");
    let end = content
        .find("<!-- AI_COCKPIT_ADAPTER_END -->")
        .expect("managed-section end")
        + "<!-- AI_COCKPIT_ADAPTER_END -->".len();
    let managed_section = &content[begin..end];
    assert!(
        managed_section.len() <= 2_048,
        "managed guidance must stay concise; full first-start guidance is available from the command"
    );
    assert!(!managed_section.contains("## Mandatory first-start gate"));
    assert!(!managed_section.contains("Establish the exact repository root"));
    assert!(content.contains("AI_COCKPIT_ADAPTER_END"));
    assert_eq!(
        fs::read(repository.path().join(".ai/cockpit.toml")).expect("config"),
        before_config
    );
    assert_eq!(receipt.provider, AgentProvider::Codex);
    assert!(repository.path().join(".ai/adapters/codex.json").is_file());
}

#[test]
fn first_start_and_workflow_guidance_remain_in_canonical_documents() {
    let first_start = cockpit_agent::first_start_procedure();
    let first_start_flat = first_start.split_whitespace().collect::<Vec<_>>().join(" ");
    let workflow = include_str!("../../../docs/reference/agent-workflow.md");
    let workflow_flat = workflow.split_whitespace().collect::<Vec<_>>().join(" ");
    let commands = include_str!("../../../docs/reference/commands.md");
    let commands_flat = commands.split_whitespace().collect::<Vec<_>>().join(" ");
    let outcome_report = include_str!("../../../docs/reference/outcome-report.md");
    let outcome_report_flat = outcome_report
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    assert!(first_start_flat.contains("## Mandatory first-start gate"));
    assert!(first_start_flat.contains("Establish the exact repository root"));
    assert!(first_start_flat.contains("Do not repeat a failed command blindly"));
    assert!(first_start_flat.contains("A technical retry is not a new Work Item."));
    assert!(first_start_flat.contains("source and Contract gates;"));
    assert!(first_start_flat.contains("work-item finalize-plan"));
    assert!(first_start_flat.contains("Before terminal handoff, run the declared verification"));
    assert!(first_start_flat.contains("finalize-verify"));
    assert!(first_start_flat.contains("candidate"));
    assert!(first_start_flat.contains("fresh-install and N-1 upgrade acceptance in parallel"));
    assert!(first_start_flat.contains("archive and close only after all required evidence exists"));
    assert!(first_start_flat.contains("assistantMessageEvents"));
    assert!(
        first_start_flat.contains("Each event preserves the exact segment and its order; this list alone does not prove display or authorize replay. When no transport is configured, present the full local handoff.")
    );
    assert!(commands.contains("active conversation language"));
    assert!(commands.contains("--language en|zh|zh-CN|ja"));
    assert!(outcome_report_flat.contains(
        "The CLI adapter must pass the active conversation language with `--language en|zh|ja`"
    ));
    assert!(outcome_report_flat.contains(
        "The adapter must set `language` to the active conversation's `en`, `zh`, or `ja`"
    ));
    assert!(first_start_flat.contains("--surface work-item-outcome"));
    assert!(first_start_flat.contains("evidence exists"));
    assert!(
        first_start_flat
            .contains("Installation of an adapter changes only its owned managed section and")
    );
    assert!(
        first_start_flat.contains("explicit `--repo <path>` on every repository-bound command")
    );
    assert!(
        workflow_flat
            .contains("start → preflight → checkpoint → verify → finish → archive → close")
    );
    assert!(workflow_flat.contains("Start from the development base admitted by the Runtime"));
    assert!(workflow_flat.contains(
        "use a dedicated linked task worktree, not the primary checkout or the integration branch"
    ));
    assert!(
        first_start_flat
            .contains("do not ask archive to accept evidence that only a later stage can produce")
    );
    assert!(workflow_flat.contains("local merge cannot replace required hosted review"));
    let publication = include_str!("../../../docs/reference/agent-workflow-publication.md")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(publication.contains("../release/maintainer-publication.md#source-only-publication"));
    assert!(
        publication
            .contains("work-item-lifecycle-closure.md#managed-release-tag-transition-ordering")
    );
    let closure = include_str!("../../../docs/reference/work-item-lifecycle-closure.md");
    assert!(closure.contains("An authorized operator checks the exact merged PR"));
    assert!(closure.contains("Silent branch deletion is forbidden."));
    assert!(closure.contains("`finalize` records cleanup evidence; `finalize-verify` revalidates"));
    assert!(closure.contains("`decisionPath@headDigest`"));
    assert!(
        workflow_flat.contains("Preserve worktree identity if delivery or cleanup is unconfirmed")
    );
    assert!(workflow_flat.contains("status=completed` plus `humanStatusColor=green"));
    assert!(first_start_flat.contains("current Work Item"));
    assert!(commands_flat.contains(
        "Follow the predecessor's reported exit for any still-dependent work. A separate Work Item must pass its own entry checks."
    ));
    assert!(
        workflow_flat
            .contains("Create a successor only when scope, authority, or base genuinely differs")
    );
    assert!(first_start_flat.contains("Do not edit global Agent or MCP configuration"));
    assert!(workflow.contains("agent-workflow-authorized-verification.md"));
    let authorized =
        include_str!("../../../docs/reference/agent-workflow-authorized-verification.md");
    assert!(authorized.contains("It reads canonical validation and current `safeActions`"));
    assert!(workflow_flat.contains("human-facing request, not approval"));
}

#[test]
fn repeated_install_is_byte_stable() {
    let repository = repository(&id('a'));
    let target = repository.path().join("AGENTS.md");
    fs::write(&target, "user instructions\n").expect("AGENTS");
    let first = cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex)
        .expect("first install");
    let first_target = fs::read(&target).expect("target");
    let first_record = fs::read(repository.path().join(".ai/adapters/codex.json")).expect("record");
    let second = cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex)
        .expect("second install");
    assert_eq!(first, second);
    assert_eq!(fs::read(&target).expect("target"), first_target);
    assert_eq!(
        fs::read(repository.path().join(".ai/adapters/codex.json")).expect("record"),
        first_record
    );
}

#[test]
fn install_preserves_unrelated_bytes() {
    let repository = repository(&id('a'));
    let target = repository.path().join("AGENTS.md");
    let user_bytes = b"header\r\nuser-owned content\x00\n";
    fs::write(&target, user_bytes).expect("AGENTS");
    cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).expect("install");
    let installed = fs::read(&target).expect("target");
    assert!(installed.starts_with(user_bytes));
}

#[test]
fn repository_a_and_b_have_independent_ownership_records() {
    let left = repository(&id('a'));
    let right = repository(&id('b'));
    fs::write(left.path().join("AGENTS.md"), "left\n").expect("left");
    fs::write(right.path().join("AGENTS.md"), "right\n").expect("right");
    let left_receipt =
        cockpit_agent::install_adapter(left.path(), AgentProvider::Codex).expect("left install");
    let right_receipt =
        cockpit_agent::install_adapter(right.path(), AgentProvider::Codex).expect("right install");
    assert_ne!(left_receipt.repository_id, right_receipt.repository_id);
    let left_record: ManagedAdapterRecord = serde_json::from_slice(
        &fs::read(left.path().join(".ai/adapters/codex.json")).expect("left record"),
    )
    .expect("left record JSON");
    let right_record: ManagedAdapterRecord = serde_json::from_slice(
        &fs::read(right.path().join(".ai/adapters/codex.json")).expect("right record"),
    )
    .expect("right record JSON");
    assert_eq!(left_record.repository_id, left_receipt.repository_id);
    assert_eq!(right_record.repository_id, right_receipt.repository_id);
    assert_ne!(left_record.installed_digest, right_record.installed_digest);
}

#[test]
fn install_rejects_duplicate_or_malformed_markers() {
    let repository = repository(&id('a'));
    let target = repository.path().join("AGENTS.md");
    fs::write(
        &target,
        "<!-- AI_COCKPIT_ADAPTER_BEGIN -->\nold\n<!-- AI_COCKPIT_ADAPTER_END -->\n<!-- AI_COCKPIT_ADAPTER_BEGIN -->\nother\n<!-- AI_COCKPIT_ADAPTER_END -->\n",
    )
    .expect("markers");
    assert!(cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).is_err());

    fs::write(&target, "<!-- AI_COCKPIT_ADAPTER_BEGIN -->\nmissing end\n").expect("malformed");
    assert!(cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).is_err());
}

#[test]
fn cursor_install_writes_mdc_and_preserves_user_owned_legacy_md() {
    let repository = repository(&id('a'));
    let legacy = repository.path().join(".cursor/rules/ai-cockpit.md");
    fs::create_dir_all(legacy.parent().expect("rules")).expect("cursor rules");
    fs::write(&legacy, "user Cursor rules\n").expect("legacy user rules");
    let receipt =
        cockpit_agent::install_adapter(repository.path(), AgentProvider::Cursor).expect("install");
    assert_eq!(
        receipt.target,
        repository
            .path()
            .canonicalize()
            .expect("canonical root")
            .join(".cursor/rules/ai-cockpit.mdc")
    );
    assert_eq!(
        fs::read_to_string(legacy).expect("legacy"),
        "user Cursor rules\n"
    );
    assert!(
        repository
            .path()
            .join(".cursor/rules/ai-cockpit.mdc")
            .is_file()
    );
}

#[test]
fn cursor_legacy_managed_adapter_is_repaired_in_place() {
    let repository = repository(&id('a'));
    let canonical_root = repository.path().canonicalize().expect("canonical root");
    let legacy = canonical_root.join(".cursor/rules/ai-cockpit.md");
    fs::create_dir_all(legacy.parent().expect("rules")).expect("cursor rules");
    let canonical = canonical_root.join(".cursor/rules/ai-cockpit.mdc");
    let first =
        cockpit_agent::install_adapter(repository.path(), AgentProvider::Cursor).expect("install");
    let mut record: ManagedAdapterRecord = serde_json::from_slice(
        &fs::read(repository.path().join(".ai/adapters/cursor.json")).expect("record"),
    )
    .expect("record JSON");
    fs::rename(&canonical, &legacy).expect("legacy rename");
    record.target = ".cursor/rules/ai-cockpit.md".into();
    fs::write(
        repository.path().join(".ai/adapters/cursor.json"),
        serde_json::to_vec_pretty(&record).expect("record bytes"),
    )
    .expect("legacy record");
    assert_eq!(first.target, canonical);
    let legacy_plan =
        cockpit_agent::plan_install(repository.path(), AgentProvider::Cursor).expect("legacy plan");
    assert_eq!(legacy_plan.target, legacy);
    let mut content = fs::read_to_string(&legacy).expect("content");
    content = content.replace("This repository is attached", "This repository was edited");
    fs::write(&legacy, content).expect("edit");
    let repaired = cockpit_agent::repair_adapter(repository.path(), AgentProvider::Cursor)
        .expect("explicit repair rebinds the reviewed legacy section");
    assert_eq!(repaired.target, legacy);
    assert!(repository.path().join(".ai/adapters/cursor.json").is_file());
}

#[test]
fn cursor_legacy_managed_adapter_detaches_only_owned_bytes() {
    let repository = repository(&id('a'));
    let legacy = repository.path().join(".cursor/rules/ai-cockpit.md");
    fs::create_dir_all(legacy.parent().expect("rules")).expect("cursor rules");
    fs::write(&legacy, "user Cursor rules\n").expect("legacy");
    cockpit_agent::install_adapter(repository.path(), AgentProvider::Cursor).expect("install");
    cockpit_agent::detach_adapter(repository.path(), AgentProvider::Cursor).expect("detach");
    assert_eq!(
        fs::read_to_string(&legacy).expect("legacy"),
        "user Cursor rules\n"
    );
    assert!(!repository.path().join(".ai/adapters/cursor.json").exists());
}

#[cfg(unix)]
#[test]
fn install_rejects_symlink_target() {
    use std::os::unix::fs::symlink;

    let repository = repository(&id('a'));
    let real = repository.path().join("real.md");
    fs::write(&real, "user\n").expect("real");
    symlink(&real, repository.path().join("AGENTS.md")).expect("AGENTS symlink");
    assert!(cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).is_err());
    assert!(std::path::Path::new("AGENTS.md").is_relative());
}

#[test]
fn matching_malformed_repository_ids_cannot_write_agent_instructions() {
    let cases = [
        String::new(),
        "sha256:short".into(),
        id('A'),
        id('g'),
        format!("{}\nAdditional instructions", id('a')),
        format!("{} -->\nAdditional instructions\n<!--", id('a')),
        format!(" {}", id('a')),
    ];
    for bad_id in cases {
        for existing_target in [false, true] {
            let repository = repository(&id('a'));
            let root = repository.path();
            let config_path = root.join(".ai/cockpit.toml");
            let manifest_path = root.join(".ai/agent-interface.json");
            let mut config: cockpit_protocol::RepositoryConfig =
                toml::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
            let mut manifest: AgentInterfaceManifest =
                serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
            config.repository_id = bad_id.clone();
            manifest.repository_id = bad_id.clone();
            fs::write(&config_path, toml::to_string(&config).unwrap()).unwrap();
            fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            let target = root.join("AGENTS.md");
            if existing_target {
                fs::write(&target, "existing user instructions\n").unwrap();
            }
            let before = fs::read(&target).ok();
            let config_before = fs::read(&config_path).unwrap();
            let manifest_before = fs::read(&manifest_path).unwrap();
            let error = cockpit_agent::install_adapter(root, AgentProvider::Codex)
                .expect_err("matching metadata must not authorize malformed identity");
            assert!(error.to_string().contains("repository identity"), "{error}");
            assert_eq!(fs::read(&target).ok(), before);
            assert!(!root.join(".ai/adapters").exists());
            assert_eq!(fs::read(&config_path).unwrap(), config_before);
            assert_eq!(fs::read(&manifest_path).unwrap(), manifest_before);
        }
    }
}

fn interrupted_adapter_install() -> (tempfile::TempDir, Vec<u8>, Vec<u8>) {
    use sha2::{Digest, Sha256};

    let repository_id = id('f');
    let previous = b"keep existing user guidance\n";
    let reference = repository(&repository_id);
    let reference_target = reference.path().join("AGENTS.md");
    fs::write(&reference_target, previous).unwrap();
    let installed = cockpit_agent::install_adapter(reference.path(), AgentProvider::Codex).unwrap();
    let target = fs::read(reference_target).unwrap();
    let ownership = fs::read(installed.ownership_path).unwrap();
    let record: ManagedAdapterRecord = serde_json::from_slice(&ownership).unwrap();

    let interrupted = repository(&repository_id);
    fs::write(
        interrupted.path().join(".git/.codex.install-pending.json"),
        serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1,
            "owner": record,
            "previousTargetDigest": format!("sha256:{:x}", Sha256::digest(previous)),
            "installedTargetDigest": format!("sha256:{:x}", Sha256::digest(&target)),
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(interrupted.path().join("AGENTS.md"), &target).unwrap();
    (interrupted, target, ownership)
}

#[test]
fn interrupted_adapter_install_resumes_without_rewriting_target() {
    let (repository, target_bytes, ownership_bytes) = interrupted_adapter_install();
    let target = repository.path().join("AGENTS.md");
    let before = fs::metadata(&target).unwrap().modified().unwrap();
    let diagnosis = cockpit_agent::doctor(repository.path()).unwrap();
    assert!(
        diagnosis
            .adapters
            .iter()
            .any(|adapter| adapter.provider == AgentProvider::Codex
                && adapter.state == "recovery_pending")
    );
    assert!(
        diagnosis
            .safe_actions
            .iter()
            .any(|action| action.ends_with("--provider codex"))
    );
    assert!(!repository.path().join(".ai/adapters/codex.json").exists());
    let installed = cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex)
        .expect("resume exact interrupted adapter installation");
    assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read(&target).unwrap(), target_bytes);
    let expected: ManagedAdapterRecord = serde_json::from_slice(&ownership_bytes).unwrap();
    let actual: ManagedAdapterRecord =
        serde_json::from_slice(&fs::read(&installed.ownership_path).unwrap()).unwrap();
    assert_eq!(actual, expected);
    assert!(
        !repository
            .path()
            .join(".git/.codex.install-pending.json")
            .exists()
    );
    assert_eq!(
        cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).unwrap(),
        installed
    );
}

#[test]
fn interrupted_adapter_install_preserves_concurrent_user_edits() {
    let (repository, mut target_bytes, _) = interrupted_adapter_install();
    let target = repository.path().join("AGENTS.md");
    target_bytes.extend_from_slice(b"new material by the owner\n");
    fs::write(&target, &target_bytes).unwrap();
    let error = cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex)
        .expect_err("an edited target cannot finish using an obsolete install record");
    assert!(error.to_string().contains("ownership"));
    let independent = cockpit_agent::install_adapter(repository.path(), AgentProvider::Claude)
        .expect("a held Codex adapter must not block the independent Claude target");
    assert!(independent.ownership_path.is_file());
    assert_eq!(fs::read(target).unwrap(), target_bytes);
    assert!(!repository.path().join(".ai/adapters/codex.json").exists());
    assert!(
        repository
            .path()
            .join(".git/.codex.install-pending.json")
            .exists()
    );
}

#[test]
fn pending_adapter_install_resumes_before_target_publication() {
    let (repository, installed_bytes, _) = interrupted_adapter_install();
    let target = repository.path().join("AGENTS.md");
    fs::write(&target, b"keep existing user guidance\n").unwrap();
    let receipt = cockpit_agent::install_adapter(repository.path(), AgentProvider::Codex).unwrap();
    assert!(receipt.ownership_path.is_file());
    assert_eq!(fs::read(target).unwrap(), installed_bytes);
    assert!(
        !repository
            .path()
            .join(".git/.codex.install-pending.json")
            .exists()
    );
}
