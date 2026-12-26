use super::reviewed_module_sources;
use proc_macro2::{Span, TokenStream};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use syn::{ImplItem, Item, Type, UseTree, spanned::Spanned};

#[path = "business_rule_source_binding/next_wave.rs"]
mod next_wave;

#[path = "business_rule_source_binding/ordinary_pure.rs"]
mod ordinary_pure;

struct Binding {
    path: &'static str,
    anchors: &'static [&'static str],
    digest: &'static str,
}

const BINDINGS: &[Binding] = &[
    Binding {
        path: "crates/cockpit-repository/src/collaboration.rs",
        anchors: &[
            "mod:dependency_cycle",
            "use:dependency_cycle",
            "fn:project_dependency_cycles",
        ],
        digest: "4805cf854e17652838c5bc06d718efd11aac33cf906d55d76b38ff920d29e4a7",
    },
    Binding {
        path: "crates/cockpit-repository/src/task_authorization/archived_recovery_decision_rule.rs",
        anchors: &["rule"],
        digest: "1607c7965aeda6cf885b0da46ee1b9921842d67bdb42df8e30c52e2ba0140046",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/selected_lineage_record_rule.rs",
        anchors: &["rule"],
        digest: "7c88cc447ff924174c5b2b15c26dd732e6767c27d453d0b1a2e2f0ed9f11720a",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
        anchors: &["rule"],
        digest: "ab17ecf1afb10c7b29b6c4426ea0888935bec98a580674d83b411305d9835eb2",
    },
    Binding {
        path: "crates/cockpit-repository/src/task_authorization/batch_outcome_payload_rule.rs",
        anchors: &["rule"],
        digest: "3c3bd17293c227ca4fa298a6af614e46e953634da9fb1dcdb1870b99ca939dd7",
    },
    Binding {
        path: "crates/cockpit-repository/src/task_authorization/batch_outcome_record_rule.rs",
        anchors: &["rule"],
        digest: "f826965fc5e34ec7977797240131e80a85b47d0bf562e5b0c52dd62e9927fbc7",
    },
    Binding {
        path: "crates/cockpit-repository/src/material_candidate_first_publication_rule.rs",
        anchors: &["rule"],
        digest: "6d323c0a8724bb7beb49ac11056f7079e3b9146dd211324f23c245aa348ee8e5",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_restart_rule.rs",
        anchors: &["rule"],
        digest: "fdc662294f323e37a8b12036b0812667b8e6395ad5f3e2ddca410245aa21b664",
    },
    Binding {
        path: "crates/cockpit-git/src/isolated_staged_tree/selection_rule.rs",
        anchors: &["rule"],
        digest: "319f1b4fc5bdb332d9e31cb0fa087b2dd5e4d5f1f0e593d4b192497ad6b20532",
    },
    Binding {
        path: "crates/cockpit-git/src/isolated_tree_snapshot/selection_rule.rs",
        anchors: &["rule"],
        digest: "f468209047d01d02ecb31d941f8d01faed2698816caf959b5409a51486a2c374",
    },
    Binding {
        path: "crates/cockpit-git/src/private_tested_revision/selection_rule.rs",
        anchors: &["rule"],
        digest: "d8033dbe343b8c119a914cc5c380e5cefa9b1f0726d750ddbd1fb427b25cde9c",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition/node_dispatch/launch_rule.rs",
        anchors: &["rule"],
        digest: "1e2eab212df9e37537c7340f296c0436569b3a8faa093657a6bcfd1c4c9af89c",
    },
    Binding {
        path: "crates/cockpit-verification/src/incremental_impact/skip_rule.rs",
        anchors: &["rule"],
        digest: "ed17bbb44abf0ae2b25427653fec9bc32237d3eb44e7c068a38e88f38607c8a1",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/src/hosted_active_advisory_rule.rs",
        anchors: &["rule"],
        digest: "a2937b83118a6eeb065d6e2c90f436b014d46f1bf6c72b01da2cdd27e9bb23e5",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted/linux_fanout_rule.rs",
        anchors: &["rule"],
        digest: "04f565921697571754e68087621f7f50190c7c05d2241b77b6840574bcf8e0e2",
    },
    Binding {
        path: "crates/cockpit-repository/src/lib.rs",
        anchors: &[
            "mod:task_authorization",
            "mod:lifecycle",
            "mod:lifecycle_lock_guard",
            "mod:material_candidate_freeze",
            "mod:verification_execution",
            "mod:verification_restart_rule",
            "mod:governance_controls",
        ],
        digest: "fbb9c294f7a1b1c11afc3d8dab2d6b39e8602dd459bc18c488cdd53817e82a9d",
    },
    Binding {
        path: "crates/cockpit-repository/src/task_authorization.rs",
        anchors: &[
            "mod:archived_recovery_decision_rule",
            "mod:batch_outcome_payload_rule",
            "mod:batch_outcome_record_rule",
            "use:batch_outcome_record_rule",
            "fn:archived_approval_content_is_valid",
            "fn:recorded_archived_reopen_approval",
            "fn:exact_archived_recovery_binding",
            "fn:record_exact_archived_recovery_decision",
            "fn:record_task_authorization_batch_check_outcome",
            "fn:inspect_task_authorization_batch_check_outcome",
            "fn:find_check_result",
            "fn:ensure_reserved_check_attempt",
        ],
        digest: "b5916cc75d1e2be8666e320fab1f036d648b39526f08253f0fdc8add78a10dd0",
    },
    Binding {
        path: "crates/cockpit-repository/src/governance_controls.rs",
        anchors: &["fn:record_work_item_governance_controls_with_caller"],
        digest: "dbda3b8c30d3ada504d21a0e40387c3a089b9cd3ec929ae3122482cf80aab0a7",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle.rs",
        anchors: &["mod:successor"],
        digest: "42fa671646c5b4047de02180d78ae2a076811db05188f234d5200ac3d6c83332",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/successor.rs",
        anchors: &[
            "mod:selected_lineage_record_rule",
            "use:selected_lineage_record_rule",
            "fn:record_selected_successor_lineage_recovery_with_caller",
            "fn:record_selected_successor_lineage_recovery",
        ],
        digest: "5e1db5f87dd6edef4d7c2b746837e236f69fbce6bf9b035a3e8a52bfda99b814",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
        anchors: &[
            "mod:batch_ledger_publication_rule",
            "use:batch_ledger_publication_rule",
            "fn:shared_subject",
            "fn:observe_committed_status",
            "fn:observe_committed_outcome",
            "fn:inspect_pending_verification_recording",
        ],
        digest: "45bff97390576571bd894c03a41e0be0d7b0ad3677a5bde7d3a646de06027916",
    },
    Binding {
        path: "crates/cockpit-repository/src/material_candidate_freeze.rs",
        anchors: &[
            "mod:first_publication_rule",
            "use:first_publication_rule",
            "method:PreparedLocalCandidate::observe_native_custody",
            "fn:freeze_local_material_candidate",
            "fn:checkpoint_digest",
        ],
        digest: "0a5d20f3cb355b419a11cb42b339a39ae2a434230cab1e00f24442fa8efe80cc",
    },
    Binding {
        path: "crates/cockpit-protocol/src/lib.rs",
        anchors: &[
            "struct:LocalMaterialCandidateBinding",
            "struct:LocalMaterialCandidatePlan",
        ],
        digest: "a33298411f4f70b9b26cee6d8ef782ba7f7f1fbafdf4303f8c216e49b90e28e9",
    },
    Binding {
        path: "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
        anchors: &[
            "fn:prior_restart_binding",
            "fn:bound_prior_verification_started_record",
            "fn:bound_prior_verification_terminal",
            "fn:require_prior_verification_terminal_for_restart",
        ],
        digest: "ae53b250ff825d33c613af751d1e78c18ce0cf1461a66aa524fb495e6ca26b2b",
    },
    Binding {
        path: "crates/cockpit-git/src/lib.rs",
        anchors: &[
            "mod:isolated_staged_tree",
            "mod:isolated_tree_snapshot",
            "mod:private_tested_revision",
            "mod:configured_ssh_target",
            "mod:remote_ref_observation",
        ],
        digest: "be9dba5561ecdba3d4b5666da9b916fb704c585caf43bfe8f46a6d711967846f",
    },
    Binding {
        path: "crates/cockpit-git/src/isolated_staged_tree.rs",
        anchors: &[
            "mod:selection_rule",
            "use:selection_rule",
            "fn:strip_final_nul",
            "fn:exact_value",
            "method:GitRepository::materialize_isolated_staged_regular_tree",
        ],
        digest: "620890e54b656580d74564baf100d98695307aad83ce8a9932b0fe439ad5573d",
    },
    Binding {
        path: "crates/cockpit-git/src/isolated_tree_snapshot.rs",
        anchors: &[
            "mod:selection_rule",
            "use:selection_rule",
            "fn:ordered_paths_equal",
            "fn:ordered_hashes_equal",
            "fn:verify_snapshot",
            "method:IsolatedStagedTree::verify_exact_execution_snapshot",
            "method:IsolatedStagedTree::materialize_execution_snapshot",
        ],
        digest: "cd97826dd856945175c865dd02f7cba9749d04de8865d4266b90a8120c78fd7a",
    },
    Binding {
        path: "crates/cockpit-git/src/private_tested_revision.rs",
        anchors: &[
            "mod:selection_rule",
            "use:selection_rule",
            "mod:final_commit",
            "mod:local_send",
            "fn:single_owned_parent",
            "fn:exact_value",
            "fn:verify_revision_identity",
            "method:PrivateTestedRevision::verify_current_checkout",
            "method:IsolatedStagedTree::materialize_private_tested_revision",
        ],
        digest: "4cc2ba571eb0e245695f95f70b3bad756addc490b7f61e0a25dc3cb461c277ce",
    },
    Binding {
        path: "crates/cockpit-git/src/private_tested_revision/final_commit.rs",
        anchors: &[
            "use:super",
            "fn:exact_head_identity",
            "method:PrivateTestedRevision::import_final_commit",
            "method:PrivateTestedRevision::observes_final_source",
        ],
        digest: "bbe02351a03f7e737d2533859cfb752e770e212d6c8bb4c5a6ee86c80359a5a0",
    },
    Binding {
        path: "crates/cockpit-git/src/private_tested_revision/local_send.rs",
        anchors: &[
            "use:super",
            "use:crate",
            "method:ImportedFinalCommit::send_bound_branch_once",
            "fn:private_send_config",
        ],
        digest: "9d3b15d472ff302a86b2488ad25718a3c503425e88bfc0f604b4d831d757b058",
    },
    Binding {
        path: "crates/cockpit-git/src/configured_ssh_target.rs",
        anchors: &[
            "method:GitRepository::configured_ssh_target_matches",
            "fn:explicit_local_value",
        ],
        digest: "4146dc45767774a77bacd079e9ec880f15785ba52a21cc7d2100e015dad4d8db",
    },
    Binding {
        path: "crates/cockpit-git/src/remote_ref_observation.rs",
        anchors: &[
            "method:GitRepository::observe_bound_remote_branch_using",
            "fn:interpret_remote_branch",
        ],
        digest: "a999b60b7f3ce342ca07448d8805caafdf5281e4800ea27ea342909829898c58",
    },
    Binding {
        path: "crates/cockpit-verification/src/lib.rs",
        anchors: &["mod:composition", "mod:incremental_impact"],
        digest: "882315b62959f6c5cda4a87b76de5fcc6e0d1afce8f93d7c017151309e722e9c",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition.rs",
        anchors: &["mod:node_dispatch"],
        digest: "d78745faa1964b644f2e66ce99fd325c7d067309f42109de362631050ddc521c",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition/node_dispatch.rs",
        anchors: &[
            "mod:launch_rule",
            "use:launch_rule",
            "fn:execute_node",
            "fn:read_active_process_attempt",
            "fn:update_active_process_record",
        ],
        digest: "b942563a6145df51a0b6752c331e14aa828216ed29544a8614e6369aa2a0dbce",
    },
    Binding {
        path: "crates/cockpit-verification/src/incremental_impact.rs",
        anchors: &[
            "mod:hosted_hci",
            "use:hosted_hci",
            "mod:skip_rule",
            "use:skip_rule",
            "fn:admits_hosted_workspace_subset",
            "fn:admits_observed_hosted_workspace_subset",
        ],
        digest: "b8c1c709dd9ecfb5873de6c3264467b6823ac5c3edd0df1609ecddfc1085c193",
    },
    Binding {
        path: "crates/cockpit-verification/src/incremental_impact/hosted_hci.rs",
        anchors: &[
            "use:super",
            "struct:HostedHciImpact",
            "fn:unchanged_hci_witness",
            "fn:hosted_hci_impact",
            "fn:supports_hosted_impact_stage",
        ],
        digest: "10092ae60b4babaed4858005bb16f3590dfd0b37898cb3788454bb5de523cb15",
    },
    Binding {
        path: "crates/cockpit-cli/src/main.rs",
        anchors: &["mod:local_repository_gates"],
        digest: "fca3e5ea8876ac355d9f1780ce0b3fe781c139678aaf97fd9040755bccb6c264",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates.rs",
        anchors: &["mod:hosted", "fn:prepare_hosted_workspace_impact"],
        digest: "086e73453d9922e8205d101cc9e12a56c2a990578bec29413891aca7cfa55060",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        anchors: &[
            "mod:ordinary_parent",
            "fn:verified_hosted_impact",
            "fn:verified_hosted_impact_until",
        ],
        digest: "a599a22cec73e48cae95903eff48695546984e0509449d9ed83fda44166e8b0b",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_parent.rs",
        anchors: &[
            "mod:linux_fanout_rule",
            "fn:consume_owned_capture",
            "fn:reconcile_owned_pair",
        ],
        digest: "f1ff301bddee0f49dfe5fed153d9d38c07a405e5bc8ce4496ec4e6fb41d585d8",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/src/select_route.rs",
        anchors: &[
            "mod:hosted_active_advisory_rule",
            "use:hosted_active_advisory_rule",
            "fn:write_hosted_active_advisory",
            "struct:Selection",
        ],
        digest: "b7060e068e2f355372c64e911ce31526c7320a399cc2d874adc8d9e5d75895fe",
    },
    Binding {
        path: "crates/cockpit-core/src/lower_hex.rs",
        anchors: &["rule"],
        digest: "623da36a1b3caeafa19b854c8712dd5e866efbb71dfb21653f45037ccedaeedc",
    },
    Binding {
        path: "crates/cockpit-core/src/lower_hex_rule.rs",
        anchors: &["rule"],
        digest: "3533cd37e5bdde4cac61e2f84bcd3fc76af8ba0c565fee4fa6003783c87d2ccd",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/platform-verifier/src/lib.rs",
        anchors: &["mod:shared_lower_hex"],
        digest: "d1eb52f6e84f9d42067068c7f287a14b079ae8effd8af7fa8fd62c902ca72ee5",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/src/revision_binding.rs",
        anchors: &["mod:tested_impact_revision_git", "fn:tested_impact_receipt"],
        digest: "3595fe2d7d8ccdfceea5f30a481353d0e5e3a90d728e21d38e969f5a2f181198",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/src/tested_impact_revision_git.rs",
        anchors: &["fn:verified_tested_changes"],
        digest: "98f4d10c7bb0ea6610dc5f46375cbd079b58b4d07dba9397a1bb5ee11a6ee2c4",
    },
    Binding {
        path: "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
        anchors: &[
            "fn:bounded_tested_changes",
            "mod:hosted_hci",
            "mod:skip_rule",
            "use:hosted_hci",
        ],
        digest: "e6bc9528af29f2e47591db0717adbc1b38560e4cdc40b8d135144f982096bcbd",
    },
    Binding {
        path: "crates/cockpit-core/src/lib.rs",
        anchors: &[
            "enum:ActiveWorkItemSummaryState",
            "method:ActiveWorkItemSummaryState::from_wire",
            "method:ActiveWorkItemSummaryState::as_str",
        ],
        digest: "06d3ffbe93e5d346fed81aa43f7f555b9ed48b388cadeecc62f83f7096c9ab62",
    },
];

fn tokens(source: &str, span: Span) -> Result<TokenStream, String> {
    let range = span.byte_range();
    let text = source.get(range).ok_or("invalid AST source span")?;
    if text.is_empty() {
        return Err("empty AST source span".into());
    }
    text.parse::<TokenStream>()
        .map_err(|error| error.to_string())
}

fn use_root(tree: &UseTree) -> Option<String> {
    match tree {
        UseTree::Path(path) => Some(path.ident.to_string()),
        UseTree::Name(name) => Some(name.ident.to_string()),
        UseTree::Rename(rename) => Some(rename.ident.to_string()),
        _ => None,
    }
}

fn named_item(item: &Item, key: &str) -> bool {
    let Some((kind, name)) = key.split_once(':') else {
        return false;
    };
    match (kind, item) {
        ("fn", Item::Fn(item)) => item.sig.ident == name,
        ("mod", Item::Mod(item)) => item.ident == name,
        ("struct", Item::Struct(item)) => item.ident == name,
        ("enum", Item::Enum(item)) => item.ident == name,
        ("const", Item::Const(item)) => item.ident == name,
        ("trait", Item::Trait(item)) => item.ident == name,
        ("use", Item::Use(item)) => use_root(&item.tree).as_deref() == Some(name),
        _ => false,
    }
}

fn method_tokens(
    source: &str,
    items: &[Item],
    name: &str,
    trait_name: Option<&str>,
) -> Result<Vec<TokenStream>, String> {
    let (owner, method) = name.split_once("::").ok_or("invalid method anchor")?;
    let mut found = Vec::new();
    for item in items {
        let Item::Impl(item) = item else { continue };
        let Type::Path(ty) = item.self_ty.as_ref() else {
            continue;
        };
        let owner_matches = match trait_name {
            None => {
                item.trait_.is_none()
                    && ty
                        .path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == owner)
            }
            Some(trait_name) => {
                ty.qself.is_none()
                    && ty.path.is_ident(owner)
                    && item.trait_.as_ref().is_some_and(|(negative, path, _)| {
                        negative.is_none() && path.is_ident(trait_name)
                    })
            }
        };
        if !owner_matches {
            continue;
        }
        for member in &item.items {
            if let ImplItem::Fn(member) = member
                && member.sig.ident == method
            {
                let header = source
                    .get(
                        item.span().byte_range().start
                            ..item.brace_token.span.open().byte_range().start,
                    )
                    .ok_or("invalid impl header source span")?;
                let mut stream = header
                    .parse::<TokenStream>()
                    .map_err(|error| error.to_string())?;
                stream.extend(tokens(source, member.span())?);
                found.push(stream);
            }
        }
    }
    Ok(found)
}

fn exact_native_test(item: &Item) -> bool {
    matches!(item, Item::Mod(module) if module.ident == "tests" && module.content.is_some()
        && matches!(module.attrs.as_slice(), [attribute] if attribute.path().is_ident("cfg")
            && attribute.parse_args::<syn::Ident>().is_ok_and(|name| name == "test")))
}

fn anchor_tokens(source: &str, items: &[Item], key: &str) -> Result<TokenStream, String> {
    if key == "rule" {
        let mut stream = TokenStream::new();
        for item in items.iter().filter(|item| !exact_native_test(item)) {
            stream.extend(tokens(source, item.span())?);
        }
        if stream.is_empty() {
            return Err("empty rule inventory".into());
        }
        return Ok(stream);
    }
    let found = if let Some(name) = key.strip_prefix("method:") {
        method_tokens(source, items, name, None)?
    } else if let Some(name) = key.strip_prefix("trait_method:") {
        let (trait_name, method) = name.split_once('@').ok_or("invalid trait method anchor")?;
        method_tokens(source, items, method, Some(trait_name))?
    } else {
        items
            .iter()
            .filter(|item| named_item(item, key))
            .map(|item| tokens(source, item.span()))
            .collect::<Result<Vec<_>, _>>()?
    };
    let [item] = found.as_slice() else {
        return Err(format!(
            "expected exactly one AST anchor {key}, found {}",
            found.len()
        ));
    };
    Ok(item.clone())
}

fn digest(source: &str, anchors: &[&str]) -> Result<String, String> {
    let parsed = syn::parse_file(source).map_err(|error| error.to_string())?;
    let mut hash = Sha256::new();
    let mut attributes = TokenStream::new();
    for attribute in &parsed.attrs {
        attributes.extend(tokens(source, attribute.span())?);
    }
    hash.update(reviewed_module_sources::canonical_source_digest(attributes).as_bytes());
    let mut seen = BTreeSet::new();
    for key in anchors {
        if !seen.insert(*key) {
            return Err(format!("duplicate configured anchor {key}"));
        }
        hash.update((key.len() as u64).to_le_bytes());
        hash.update(key.as_bytes());
        hash.update(
            reviewed_module_sources::canonical_source_digest(anchor_tokens(
                source,
                &parsed.items,
                key,
            )?)
            .as_bytes(),
        );
    }
    if seen.is_empty() {
        return Err("empty source anchor inventory".into());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn observed(repo: &Path, binding: &Binding) -> Result<String, String> {
    reviewed_module_sources::require_regular_module(repo, binding.path)?;
    let source = fs::read_to_string(repo.join(binding.path)).map_err(|error| error.to_string())?;
    digest(&source, binding.anchors).map_err(|error| format!("{}: {error}", binding.path))
}

fn validate_inventory(groups: &[&[Binding]]) -> Result<(), String> {
    let mut seen = BTreeMap::<&str, BTreeSet<&str>>::new();
    for group in groups {
        let mut paths = BTreeSet::new();
        for binding in *group {
            if !paths.insert(binding.path) {
                return Err(format!("duplicate exact business source {}", binding.path));
            }
            let existing = seen.entry(binding.path).or_default();
            for anchor in binding.anchors {
                if existing.contains("rule")
                    || (*anchor == "rule" && !existing.is_empty())
                    || !existing.insert(anchor)
                {
                    return Err(format!(
                        "{}: overlapping exact source anchor {anchor}",
                        binding.path
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    let groups = [BINDINGS, next_wave::BINDINGS, ordinary_pure::BINDINGS];
    validate_inventory(&groups)?;
    for binding in groups.into_iter().flatten() {
        if observed(repo, binding)? != binding.digest {
            return Err(format!(
                "{}: exact business rule/producer custody changed; independent source review required",
                binding.path
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lower_hex_source_custody_rejects_producer_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scopes = [
            ("lower_hex.rs", "value.as_bytes()", "b\"00\""),
            ("lower_hex.rs", "native_parser, bytes", "other_parser, byte"),
            ("lower_hex_rule.rs", "b'a'..=b'f'", "b'A'..=b'f'"),
            (
                "lower_hex_rule.rs",
                "$widths[$index] == $bytes.len()",
                "$widths[$index] >= $bytes.len()",
            ),
        ];
        for (suffix, before, after) in scopes {
            let binding = BINDINGS
                .iter()
                .find(|row| row.path.ends_with(suffix))
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            let actual = digest(&source, binding.anchors).unwrap();
            eprintln!("{suffix}: {actual}");
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed);
            assert_ne!(digest(&changed, binding.anchors).unwrap(), actual);
        }
        for suffix in ["lower_hex.rs", "lower_hex_rule.rs"] {
            let binding = BINDINGS
                .iter()
                .find(|row| row.path.ends_with(suffix))
                .unwrap();
            assert_eq!(observed(&repo, binding).unwrap(), binding.digest);
        }
    }

    #[test]
    fn exact_business_rule_sources_match_and_reject_independent_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (suffix, before, after) in [
            (
                "task_authorization.rs",
                "receipt[\"recordedBy\"].as_str()",
                "Some(\"substituted\")",
            ),
            (
                "isolated_tree_snapshot.rs",
                "actual.lines().eq",
                "actual.lines().ne",
            ),
            (
                "composition/node_dispatch.rs",
                "attempt.active_execution_node.as_deref()",
                "Some(node_id)",
            ),
            (
                "incremental_impact/hosted_hci.rs",
                "ids.contains(id)",
                "true",
            ),
            (
                "select_route.rs",
                "selection.head_revision.as_deref()",
                "Some(head)",
            ),
            (
                "material_candidate_freeze.rs",
                "mod first_publication_rule;",
                "mod substituted_rule;",
            ),
            (
                "lifecycle/successor.rs",
                "existing => existing == &value",
                "existing => existing[\"rootWorkItemId\"] == value[\"rootWorkItemId\"]",
            ),
            (
                "lifecycle_lock_guard.rs",
                "publication_read_startup_purpose!(mode)",
                "PendingPublication::Recover",
            ),
            (
                "task_authorization.rs",
                "event.operation_id.as_str() => operation_id",
                "event.operation_id.as_str() => event.operation_id.as_str()",
            ),
            (
                "material_candidate_freeze.rs",
                "directory_identity(&topology.common_dir),",
                "Some(proof.common_dir_identity),",
            ),
            (
                "repository_facade/verification_execution.rs",
                "runtime_digest: value[\"runtimeDigest\"]",
                "runtime_digest: value[\"contractDigest\"]",
            ),
            (
                "isolated_staged_tree.rs",
                "delta.strip_suffix(&[0])",
                "Some(delta)",
            ),
            (
                "private_tested_revision.rs",
                "[parent] => Some(parent.as_str())",
                "[parent, ..] => Some(parent.as_str())",
            ),
            (
                "private_tested_revision/final_commit.rs",
                "exact_optional_identity!(observed.as_deref(), expected, exact_value)",
                "exact_optional_identity!(Some(expected), expected, exact_value)",
            ),
            (
                "private_tested_revision/local_send.rs",
                "private_send_config(self.checkout().root(), remaining()),",
                "true,",
            ),
            (
                "local_repository_gates.rs",
                "hosted::verified_hosted_impact(prepared),",
                "Ok(verified.clone()),",
            ),
            (
                "local_repository_gates/hosted/ordinary_parent.rs",
                "record.timed_out,",
                "false,",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path.ends_with(suffix) && binding.anchors != ["rule"])
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{suffix}: {before}");
            assert_ne!(
                digest(&changed, binding.anchors).ok().as_deref(),
                Some(binding.digest),
                "{suffix}: {before}"
            );
        }
    }

    #[test]
    fn shared_rule_inventory_rejects_independent_semantic_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (suffix, before, after) in [
            (
                "archived_recovery_decision_rule.rs",
                "$expires > $lower",
                "$expires >= $lower",
            ),
            (
                "selected_lineage_record_rule.rs",
                "=> RecordRoute::Refuse",
                "=> RecordRoute::Install",
            ),
            (
                "batch_ledger_publication_rule.rs",
                "PendingPublication::Hold\n        } else",
                "PendingPublication::Recover\n        } else",
            ),
            (
                "batch_outcome_payload_rule.rs",
                "($equal)(&$evidence_digest, &$expected_evidence_digest)",
                "true",
            ),
            (
                "batch_outcome_record_rule.rs",
                "$attempt == Some($expected_attempt)",
                "$attempt.is_some()",
            ),
            (
                "material_candidate_first_publication_rule.rs",
                "($equal)(&$common, &Some($expected_common))",
                "true",
            ),
            (
                "verification_restart_rule.rs",
                "($equal)($prepared, claim)",
                "true",
            ),
            (
                "isolated_staged_tree/selection_rule.rs",
                "($equal)(index_digest, &expected.index_digest)",
                "true",
            ),
            (
                "isolated_tree_snapshot/selection_rule.rs",
                "$paths_match && $hashes_match",
                "$paths_match || $hashes_match",
            ),
            (
                "private_tested_revision/selection_rule.rs",
                "$now < $deadline",
                "$now <= $deadline",
            ),
            (
                "composition/node_dispatch/launch_rule.rs",
                "owner == $requested_owner",
                "owner == owner",
            ),
            (
                "incremental_impact/skip_rule.rs",
                "!($contains)(ids, $id)",
                "false",
            ),
            (
                "hosted_active_advisory_rule.rs",
                "$current_selection && $active_binding",
                "$current_selection || $active_binding",
            ),
            ("linux_fanout_rule.rs", "&& !$timed_out", "&& $timed_out"),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path.ends_with(suffix) && binding.anchors == ["rule"])
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{suffix}: {before}");
            assert_ne!(
                digest(&changed, binding.anchors).ok().as_deref(),
                Some(binding.digest),
                "{suffix}: {before}"
            );
        }
    }

    #[test]
    fn exact_ast_anchor_rejects_missing_duplicate_and_owner_drift_but_not_unrelated_body() {
        let source = "mod rule; fn unrelated() {} impl Owner { fn check() { read(); } }";
        let anchors = ["mod:rule", "method:Owner::check"];
        let pinned = digest(source, &anchors).unwrap();
        assert_eq!(
            digest(
                &source.replace("unrelated() {}", "unrelated() { other(); }"),
                &anchors
            )
            .unwrap(),
            pinned
        );
        for altered in [
            format!("#![cfg(false)] {source}"),
            source.replace("check()", "other()"),
            format!("{source} impl Owner {{ fn check() {{ other(); }} }}"),
            source.replace("impl Owner", "impl Foreign"),
            source.replace("mod rule;", "mod rule; mod rule;"),
            source.replace("read();", "expected();"),
            source.replace("mod rule;", "#[path = \"foreign.rs\"] mod rule;"),
        ] {
            assert_ne!(
                digest(&altered, &anchors).ok().as_deref(),
                Some(pinned.as_str())
            );
        }
    }
}
