use super::*;

#[path = "../audit_file_export_rule.rs"]
mod audit_file_export_rule;
use audit_file_export_rule::audit_report_may_use_stdout;

pub(super) fn run_with_hosts(
    gitlab_host: Option<&cockpit_agent::gitlab_observation::GitlabObservationHost<'_>>,
    finalization: Option<&dyn cockpit_protocol::gitlab_finalization::GitlabFinalizationObserver>,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
) -> Result<()> {
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("__verification-supervisor"))
    {
        return cockpit_verification::run_verification_supervisor_stdio()
            .map_err(anyhow::Error::msg);
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("__composition-supervisor"))
    {
        return cockpit_repository::run_composition_supervisor_stdio().map_err(anyhow::Error::msg);
    }
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() == Some(std::ffi::OsStr::new("help")) {
        let help_arguments = arguments.collect::<Vec<_>>();
        if public_help::is_json_request(&help_arguments) {
            std::process::exit(public_help::print_json(&help_arguments));
        }
    }
    if std::env::args_os().skip(1).eq(["-h"]) {
        public_help::root().print_help()?;
        return Ok(());
    }
    if std::env::args_os().skip(1).eq(["help"]) || std::env::args_os().skip(1).eq(["--help"]) {
        let command = public_help::root();
        let index = public_help::render_index(&command);
        command.after_long_help(index).print_long_help()?;
        return Ok(());
    }
    let cli = Cli::parse_from(
        std::iter::once(std::ffi::OsString::from("ai-cockpit")).chain(std::env::args_os().skip(1)),
    );
    if let CommandKind::Audit {
        command: AuditCommand::Export { output, .. },
    } = &cli.command
        && !audit_report_may_use_stdout!(output)
    {
        let message = match super::output_language(None) {
            "ja" => {
                "監査ファイルは出力していません。検証済みの出力先がありません。閲覧だけなら audit query を使用してください。"
            }
            "zh" => "未写入审计文件：没有可验证的接收位置。仅查看时请用 audit query。",
            _ => {
                "No audit file was written: no verified file destination is available. Use audit query for read-only inspection."
            }
        };
        anyhow::bail!("enforcement_unavailable: {message}");
    }
    let task_caller: Option<cockpit_protocol::TaskAuthorizationCaller> = cli
        .task_caller
        .as_ref()
        .map(|path| read_json_file(path, "explicit task caller"))
        .transpose()?;

    if let CommandKind::IsolationManifest {
        root,
        output,
        paths_file,
        mask_ancestors_of,
        source_checkout_output,
        check_containment_of,
    } = &cli.command
    {
        if let Some(manifest) = check_containment_of {
            let records: Vec<cockpit_isolation::ManifestRecord> = fs::read_to_string(manifest)?
                .lines()
                .map(serde_json::from_str)
                .collect::<std::result::Result<_, _>>()?;
            cockpit_isolation::validate_symlink_containment(root, &records)?;
            return Ok(());
        }
        return run_isolation_manifest(
            root,
            output.as_ref(),
            paths_file.as_ref(),
            mask_ancestors_of.as_deref(),
            source_checkout_output.as_deref(),
        );
    }
    if let CommandKind::GatePlan {
        repo,
        manifest,
        base,
        head,
        stage,
        risk,
        contract,
        receipt,
        validate_receipt,
        hosted_verification_repository,
        hosted_verification_orchestration,
        run_hosted_workspace_packages,
    } = &cli.command
    {
        return run_gate_plan(GatePlanOptions {
            repo,
            manifest,
            base,
            head,
            stage,
            risk,
            contract: contract.as_ref(),
            receipt,
            validate_receipt: *validate_receipt,
            hosted_verification_repository: hosted_verification_repository.as_deref(),
            hosted_verification_orchestration: hosted_verification_orchestration.as_deref(),
            run_hosted_workspace_packages: *run_hosted_workspace_packages,
        })
        .map_err(|error| anyhow::Error::new(GatePlanCliFailure::from_error(error)));
    }
    if let CommandKind::ImpactPlan {
        repo,
        manifest,
        route_receipt,
        receipt,
        validate_receipt,
        final_candidate,
    } = &cli.command
    {
        return run_impact_plan(
            repo,
            manifest,
            route_receipt,
            receipt,
            *validate_receipt,
            *final_candidate,
        );
    }
    if let CommandKind::LocalGates {
        repo,
        manifest,
        base,
        stage,
        risk,
        contract,
        route_receipt,
        impact_receipt,
        contract_gate_report,
        expected_head,
        final_candidate,
        report,
        result,
        timeout_seconds,
    } = &cli.command
    {
        if stage != "merge" && route_receipt.is_some() && impact_receipt.is_none() {
            <Cli as clap::CommandFactory>::command()
                .error(
                    clap::error::ErrorKind::MissingRequiredArgument,
                    "--impact-receipt is required with --route-receipt for task and pre_ci",
                )
                .exit();
        }
        let code = local_repository_gates::run(local_repository_gates::Options {
            repository: repo.clone(),
            manifest: manifest.clone(),
            base: base.clone(),
            stage: stage.clone(),
            risk: risk.clone(),
            contract: contract.clone(),
            route_receipt: route_receipt.clone(),
            impact_receipt: impact_receipt.clone(),
            contract_gate_report: contract_gate_report.clone(),
            expected_head: expected_head.clone(),
            final_candidate: *final_candidate,
            report: report.clone(),
            result: result.clone(),
            timeout: *timeout_seconds,
        })?;
        std::process::exit(code);
    }
    if let CommandKind::ReleasePlan { input, output } = &cli.command {
        return run_release_plan(input, output.as_deref());
    }
    let runtime_context = runtime_identity::load_current().context("load runtime identity")?;
    match cli.command {
        CommandKind::Inspect { repo, json: _ } => {
            let git = GitRepository::discover(&repo).context("discover repository")?;
            let snapshot = git.snapshot().context("create repository snapshot")?;
            let output = json!({
                "runtimeVersion": &runtime_context.runtime_version,
                "runtimeDigest": &runtime_context.runtime_digest,
                "protocolVersion": runtime_context.protocol_version,
                "repositoryRoot": snapshot.root,
                "gitRoot": snapshot.git_root,
                "head": snapshot.head,
                "changedPaths": snapshot.changed_paths,
                "gitCalls": snapshot.git_calls,
                "treeDigest": snapshot.tree_digest,
                "diffDigest": snapshot.diff_digest,
                "dependencyFingerprint": snapshot.dependency_fingerprint,
                "filesRead": snapshot.files_read,
                "filesHashed": snapshot.files_hashed,
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Preflight { repo, contract, id } => {
            require_compatible(&repo, &runtime_context)?;
            let result = if let Some(id) = id {
                cockpit_repository::preflight_activation_recovery_with_caller(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
            } else {
                let contract = contract.context("preflight requires --contract or --id")?;
                preflight_work_item_with_caller(
                    &repo,
                    &contract,
                    &runtime_context,
                    task_caller.as_ref(),
                )
            }
            .context("evaluate and record preflight decision")?;
            if result
                .decision
                .safe_actions
                .iter()
                .any(|action| action == "collect_required_evidence")
            {
                eprintln!(
                    "Collect the required evidence listed by preflight, then repeat the same preflight invocation to recheck admission."
                );
            }
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        CommandKind::SubmitProjectRule { repo, work_item } => {
            project_rule_submission::submit(
                &repo,
                &work_item,
                &runtime_context,
                task_caller.is_some(),
            )?;
        }
        CommandKind::Observe { repo } => {
            if let Some(compatibility) =
                cockpit_repository::pending_repository_migration(&repo, &runtime_context)
                    .context("read repository migration state")?
            {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"compatibility": compatibility})
                    )?
                );
                return Ok(());
            }
            let (root, observation, changed_paths) =
                cockpit_repository::observe_project_profile(&repo)
                    .context("observe repository profile inventory")?;
            let (evolution, profile_update_proposal) =
                cockpit_repository::observe_attached_profile(&root)
                    .ok()
                    .flatten()
                    .map(|profile| cockpit_protocol::ProjectProfile {
                        profile_version: profile.profile_version,
                        repository_id: profile.repository_id,
                        tests: profile.tests,
                        build_systems: profile.build_systems,
                    })
                    .map(|profile| {
                        let evolution = cockpit_repository::classify_profile_evolution(
                            &profile,
                            &observation,
                            &changed_paths,
                        );
                        let proposal =
                            cockpit_repository::profile_update_proposal(&profile, &evolution);
                        (evolution, proposal)
                    })
                    .unwrap_or_default();
            let mut output = serde_json::to_value(observation)?;
            output["evolution"] = serde_json::to_value(evolution)?;
            output["profileUpdateProposal"] = serde_json::to_value(profile_update_proposal)?;
            output["governanceAssurance"] = serde_json::to_value(
                cockpit_repository::governance::assurance_projection::observed_governance_assurance(
                ),
            )?;
            output["operationAssurance"] = serde_json::to_value(
                cockpit_repository::governance::assurance_projection::observed_operation_assurance(
                ),
            )?;
            output["managedEntries"] = serde_json::to_value(
                cockpit_repository::governance::assurance_projection::managed_entry_assurance(),
            )?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::IsolationManifest { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::GatePlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::ImpactPlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::LocalGates { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::ReleasePlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::Attach {
            repo,
            development_base,
            list_development_bases,
            non_interactive,
        } => {
            if !list_development_bases {
                cockpit_repository::resume_pending_migration(&repo, &runtime_context)
                    .context("prepare repository attachment")?;
            }
            repository_setup::attach(
                &repo,
                development_base.as_deref(),
                list_development_bases,
                non_interactive,
            )?;
        }
        CommandKind::Status { repo, json: _ } => {
            if let Some(compatibility) =
                cockpit_repository::pending_repository_migration(&repo, &runtime_context)
                    .context("read repository migration state")?
            {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"compatibility": compatibility})
                    )?
                );
                return Ok(());
            }
            let repository_status =
                cockpit_repository::status_with_runtime(&repo, Some(&runtime_context))
                    .context("read repository status")?;
            let compatibility = cockpit_repository::compatibility_report(&repo, &runtime_context)
                .context("read repository compatibility")?;
            let mut output = serde_json::to_value(repository_status)?;
            output["compatibility"] = serde_json::to_value(compatibility)?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Compatibility { repo } => {
            let compatibility = cockpit_repository::compatibility_report(&repo, &runtime_context)
                .context("read repository compatibility")?;
            println!("{}", serde_json::to_string_pretty(&compatibility)?);
        }
        CommandKind::Migrate { command } => match command {
            MigrateCommand::Plan { repo } => {
                let plan =
                    cockpit_repository::migration_plan_with_runtime(&repo, Some(&runtime_context))
                        .context("plan repository migration")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            MigrateCommand::Apply { repo, approved } => {
                let receipt = if approved {
                    cockpit_repository::apply_migration(&repo, &runtime_context)
                        .context("apply repository migration")?
                } else {
                    cockpit_repository::resume_pending_migration(&repo, &runtime_context)
                        .context("reconcile recorded repository migration")?
                        .ok_or_else(|| anyhow::anyhow!("migration changes repository state; rerun with --approved after reviewing migrate plan"))?
                };
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
        },
        CommandKind::Start {
            repo,
            id,
            deliverable,
            intent,
            goal,
            scope,
            out_of_scope,
            risk,
            authority,
            acceptance,
            required_evidence,
            verification,
            scenario_coverage,
            development_review,
            task_authorization,
            prepare,
            source,
        } => {
            let deliverable = deliverable
                .as_deref()
                .map(str::parse::<cockpit_protocol::WorkItemDeliverable>)
                .transpose()
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            let options = WorkItemStartOptions {
                deliverable,
                task_authorization: task_authorization
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(&fs::read(&path)?)?)
                    })
                    .transpose()?,
                out_of_scope,
                risk,
                authority,
                acceptance_criteria: acceptance,
                required_evidence_classes: required_evidence,
                verification_commands: verification,
                development_review: development_review
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(
                            &std::fs::read(&path).with_context(|| {
                                format!("read development review policy {}", path.display())
                            })?,
                        )?)
                    })
                    .transpose()?,
                scenario_coverage: scenario_coverage
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(
                            &std::fs::read(&path).with_context(|| {
                                format!("read initial scenario plan {}", path.display())
                            })?,
                        )?)
                    })
                    .transpose()?
                    .unwrap_or_default(),
            };
            let report = cockpit_repository::start_work_item_with_preparation_and_hosted_handoff(
                &repo,
                &cockpit_repository::WorkItemStartDeclaration {
                    work_item_id: &id,
                    intent: &intent,
                    goal: &goal,
                    scope: &scope,
                    options: &options,
                    sources: &source,
                    prepare,
                },
                &runtime_context,
                task_caller.as_ref(),
                &|repo| schedule_prepared_cleanup(repo, &id, task_caller.as_ref()),
                None,
            )
            .context("start work item with complete declaration")?;
            let mut output = if prepare {
                report.clone()
            } else {
                report["start"].clone()
            };
            if !prepare {
                output["usageTracking"] = report["usageTracking"].clone();
                if !source.is_empty() {
                    output["sourceAmendment"] = report["sourceAmendment"].clone();
                }
            }
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Checkpoint { repo, id } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = cockpit_repository::checkpoint_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            )
            .context("checkpoint work item")?;
            schedule_local_cleanup_discovery(&repo);
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        CommandKind::Finish {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = match cockpit_repository::finish_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            ) {
                Ok(receipt) => receipt,
                Err(error) => {
                    let guidance = match (json, output_language(language.as_deref())) {
                        (true, _) => {
                            "finish work item; recheck the same Work Item with work-item status --repo <REPO> --id <ID> --json and follow its admitted action"
                        }
                        (false, "zh") => {
                            "🔴 当前完工未通过。用 work-item status --repo <REPO> --id <ID> --json 查看同一工作项可执行的下一步"
                        }
                        (false, "ja") => {
                            "🔴 完了処理が拒否されました。work-item status --repo <REPO> --id <ID> --json で同じ作業項目の次の操作を確認してください"
                        }
                        (false, _) => {
                            "🔴 Finish blocked. Recheck the same Work Item with work-item status --repo <REPO> --id <ID> --json and follow its admitted action"
                        }
                    };
                    return Err(error).context(guidance);
                }
            };
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                false,
                language.as_deref(),
            )?;
        }
        CommandKind::Archive {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = cockpit_repository::archive_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            )
            .context("archive work item")?;
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                true,
                language.as_deref(),
            )?;
        }
        CommandKind::ArchiveHistorical {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = archive_historical_work_item_with_runtime(&repo, &id, &runtime_context)
                .context("archive historical Work Item")?;
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                true,
                language.as_deref(),
            )?;
        }
        CommandKind::Close {
            repo,
            id,
            human_decision,
            actor,
            authority_source,
            reason,
            evidence_ref,
            policy_ref,
            decided_at,
            resume_condition,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = if actor.is_some()
                || authority_source.is_some()
                || reason.is_some()
                || !evidence_ref.is_empty()
                || !policy_ref.is_empty()
                || decided_at.is_some()
                || resume_condition.is_some()
            {
                let decision = HumanDecision {
                    decision: human_decision,
                    actor: actor.ok_or_else(|| {
                        anyhow::anyhow!("--actor is required with structured close fields")
                    })?,
                    authority_source: authority_source.ok_or_else(|| {
                        anyhow::anyhow!(
                            "--authority-source is required with structured close fields"
                        )
                    })?,
                    reason: reason.ok_or_else(|| {
                        anyhow::anyhow!("--reason is required with structured close fields")
                    })?,
                    evidence_refs: evidence_ref,
                    policy_refs: policy_ref,
                    decided_at: decided_at.ok_or_else(|| {
                        anyhow::anyhow!("--decided-at is required with structured close fields")
                    })?,
                    resume_condition,
                };
                close_work_item_with_structured_decision_and_runtime(
                    &repo,
                    &id,
                    &decision,
                    &runtime_context,
                )
                .context("close work item with structured decision")?
            } else {
                close_work_item_with_decision_and_runtime(
                    &repo,
                    &id,
                    &human_decision,
                    &runtime_context,
                )
                .context("close work item")?
            };
            print_committed_close_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                language.as_deref(),
            )?;
        }
        command @ CommandKind::Verify { .. } => {
            run_verification_command(command, runtime_context, task_caller)?;
        }
        CommandKind::Gate {
            repo,
            contract,
            stage,
            runner,
            base_revision,
            report,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let stage = match stage.as_str() {
                "pull_request" => VerificationStage::PullRequest,
                other => VerificationStage::parse(other).map_err(|error| anyhow::anyhow!(error))?,
            };
            let quality = cockpit_repository::evaluate_contract_quality_gate(
                &repo,
                &contract,
                stage,
                &runner,
                base_revision.as_deref(),
                &runtime_context,
            )
            .context("evaluate read-only Contract quality gate")?;
            let serialized = serde_json::to_string_pretty(&quality)?;
            if let Some(report) = report {
                let report = if report.is_absolute() {
                    report
                } else {
                    repo.join(report)
                };
                if report
                    .components()
                    .any(|component| component == std::path::Component::Normal(".ai".as_ref()))
                {
                    anyhow::bail!("CI gate report must not be written under .ai");
                }
                if let Some(parent) = report.parent() {
                    std::fs::create_dir_all(parent).context("create CI gate report parent")?;
                }
                std::fs::write(&report, format!("{serialized}\n"))
                    .context("write CI gate report")?;
            }
            println!("{serialized}");
            if quality.state != "passed" {
                anyhow::bail!(
                    "read-only Contract quality gate is {} (decisionState={})",
                    quality.state,
                    quality.decision_state
                );
            }
        }
        CommandKind::GateReport {
            repo,
            report,
            route_receipt,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let (report, digest) =
                cockpit_repository::validate_contract_quality_gate_report_with_digest(
                    &repo,
                    &report,
                    &route_receipt,
                )
                .context("validate Contract quality-gate report")?;
            if std::env::var("AI_COCKPIT_RETURN_CONTRACT_GATE_REPORT_DIGEST").as_deref() == Ok("1")
            {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"report": report, "reportFileDigest": digest})
                    )?
                );
            } else {
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
        }
        CommandKind::Evidence { command } => match command {
            EvidenceCommand::Bundle {
                command:
                    PortableEvidenceCommand::Plan {
                        repo,
                        input,
                        work_item,
                    },
            } => {
                require_compatible(&repo, &runtime_context)?;
                let plan = cockpit_repository::plan_portable_evidence(
                    &repo,
                    work_item.as_deref(),
                    &input,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("inspect portable evidence without execution or writes")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            EvidenceCommand::Import {
                repo,
                work_item,
                metadata,
                raw,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let evidence: DelegatedEvidence = serde_json::from_slice(
                    &std::fs::read(&metadata).context("read delegated evidence metadata")?,
                )
                .context("parse delegated evidence metadata")?;
                let raw_bytes = std::fs::read(&raw).context("read delegated raw evidence")?;
                let receipt = cockpit_repository::import_delegated_evidence(
                    &repo,
                    &work_item,
                    &evidence,
                    &raw_bytes,
                    &runtime_context,
                )
                .context("import delegated evidence")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            EvidenceCommand::Observe {
                repo,
                work_item,
                metadata,
                raw,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let evidence: DelegatedEvidence = serde_json::from_slice(
                    &std::fs::read(&metadata).context("read delegated evidence metadata")?,
                )
                .context("parse delegated evidence metadata")?;
                let raw_bytes = std::fs::read(&raw).context("read delegated raw evidence")?;
                let observation = cockpit_repository::import_delegated_evidence_observation(
                    &repo,
                    &work_item,
                    &evidence,
                    &raw_bytes,
                    &runtime_context,
                )
                .context("record delegated evidence observation")?;
                println!("{}", serde_json::to_string_pretty(&observation)?);
            }
            EvidenceCommand::List { repo, work_item } => {
                require_compatible(&repo, &runtime_context)?;
                let receipts = cockpit_repository::list_delegated_evidence(&repo, &work_item)
                    .context("list delegated evidence")?;
                println!("{}", serde_json::to_string_pretty(&receipts)?);
            }
            EvidenceCommand::ListObservations { repo, work_item } => {
                require_compatible(&repo, &runtime_context)?;
                let observations =
                    cockpit_repository::list_delegated_evidence_observations(&repo, &work_item)
                        .context("list delegated evidence observations")?;
                println!("{}", serde_json::to_string_pretty(&observations)?);
            }
            EvidenceCommand::Policy {
                repo,
                work_item,
                classification,
                persistence,
                retention_days,
                expires_at,
                disposal_action,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let retention = EvidenceRetention {
                    classification: parse_classification(&classification)?,
                    persistence: parse_persistence(&persistence)?,
                    retention_days,
                    expires_at,
                    disposal_action,
                };
                let policy = cockpit_repository::set_evidence_retention_policy(
                    &repo,
                    &work_item,
                    retention,
                    &runtime_context,
                )
                .context("set evidence retention policy")?;
                println!("{}", serde_json::to_string_pretty(&policy)?);
            }
            EvidenceCommand::PurgePlan {
                repo,
                now_epoch_seconds,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let now_epoch_seconds = now_epoch_seconds.unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_secs())
                        .unwrap_or_default()
                });
                let plan = cockpit_repository::evidence_purge_plan(&repo, now_epoch_seconds)
                    .context("create deterministic evidence purge plan")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
        },
        CommandKind::Audit { command } => match command {
            AuditCommand::CognitiveBenefit {
                repo,
                binary,
                check,
            } => cognitive_benefit::run(&repo, binary.as_deref(), check)?,
            AuditCommand::Query { repo, filters } => {
                require_compatible(&repo, &runtime_context)?;
                let page = cockpit_repository::query_audit_events(
                    &repo,
                    &runtime_context,
                    &filters.into(),
                )
                .context("query audit events")?;
                println!("{}", serde_json::to_string_pretty(&page)?);
            }
            AuditCommand::Export {
                repo,
                output: _,
                filters,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let filters: cockpit_protocol::AuditQueryFilters = filters.into();
                let bytes = if filters == cockpit_protocol::AuditQueryFilters::default() {
                    serde_json::to_vec_pretty(
                        &cockpit_repository::export_audit_events(&repo, &runtime_context)
                            .context("export audit events")?,
                    )?
                } else {
                    serde_json::to_vec_pretty(
                        &cockpit_repository::export_audit_events_filtered(
                            &repo,
                            &runtime_context,
                            &filters,
                        )
                        .context("export filtered audit events")?,
                    )?
                };
                println!("{}", String::from_utf8(bytes)?);
            }
        },
        CommandKind::WorkItem { command } => match command {
            WorkItemCommand::PublishBranch { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                anyhow::ensure!(
                    task_caller.is_none(),
                    "delegated branch publication is not offered by this command"
                );
                let outcome =
                    cockpit_repository::governance::branch_publication::publish_work_item_branch(
                        &repo, &id,
                    );
                let report = outcome.report();
                println!("{}", serde_json::to_string_pretty(&report)?);
                anyhow::ensure!(
                    report["state"] == "published",
                    "branch publication stopped: {}",
                    report["reason"].as_str().unwrap_or("see the report")
                );
            }
            WorkItemCommand::BranchPublicationDecision {
                repo,
                id,
                request,
                human_decision,
                actor,
                authority_source,
                reason,
            } => {
                require_compatible(&repo, &runtime_context)?;
                anyhow::ensure!(
                    task_caller.is_none(),
                    "a delegated caller cannot record the responsible person's decision"
                );
                let record = cockpit_repository::governance::branch_publication::record_branch_publication_decision(
                    &repo,
                    &id,
                    &request,
                    HumanDecision {
                        decision: human_decision,
                        actor,
                        authority_source,
                        reason,
                        evidence_refs: Vec::new(),
                        policy_refs: Vec::new(),
                        decided_at: String::new(),
                        resume_condition: None,
                    },
                )
                .context("record branch publication decision")?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::RuleChangeDecision {
                repo,
                id,
                request,
                human_decision,
                actor,
                authority_source,
                reason,
            } => {
                require_compatible(&repo, &runtime_context)?;
                anyhow::ensure!(
                    task_caller.is_none(),
                    "a delegated caller cannot record the responsible person's decision"
                );
                let record = cockpit_repository::governance::rule_approval::decide_rule_change(
                    &repo,
                    &id,
                    &request,
                    HumanDecision {
                        decision: human_decision,
                        actor,
                        authority_source,
                        reason,
                        evidence_refs: Vec::new(),
                        policy_refs: Vec::new(),
                        decided_at: String::new(),
                        resume_condition: None,
                    },
                )
                .context("record rule change decision")?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::New { repo, id, mode } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt =
                    scaffold_work_item(&repo, &id, &mode).context("create Work Item scaffold")?;
                use cockpit_repository::WorkItemScaffoldDisposition;
                println!(
                    "{}",
                    match receipt.disposition {
                        WorkItemScaffoldDisposition::Created => "Work Item scaffold created.",
                        WorkItemScaffoldDisposition::Recovered => "Work Item scaffold recovered.",
                        WorkItemScaffoldDisposition::AlreadyComplete => {
                            "Work Item scaffold already complete; no new Work Item was created."
                        }
                    }
                );
                println!("\nKnown facts:");
                println!(
                    "  repositoryId              resolved\n  baseRevision              resolved\n  projectProfileDigest      resolved\n  repositorySnapshotDigest resolved"
                );
                println!("\nHuman input required:");
                for field in &receipt.human_input_required {
                    println!("  {field}");
                }
                if let Some(advisory) = receipt.start_advisory.as_ref() {
                    println!("\nStart cleanup advisory: {}", advisory.classification);
                    for warning in &advisory.warnings {
                        println!("  warning: {warning}");
                    }
                    for conflict in &advisory.conflicts {
                        println!("  conflict: {conflict}");
                    }
                    for branch in &advisory.remote_branches {
                        println!("  remote branch: {} ({})", branch.name, branch.head);
                    }
                    for unknown in &advisory.unknowns {
                        println!("  unknown: {unknown}");
                    }
                    println!("\nNext actions:");
                    for action in &advisory.next_actions {
                        println!("  {action}");
                    }
                }
                println!("\nState: {}", receipt.state);
                println!("\n{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ActivationRecovery { command } => match command {
                WorkItemActivationRecoveryCommand::Plan { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request =
                        cockpit_repository::plan_activation_recovery(&repo, &id, &runtime_context)
                            .context("plan activation present-baseline recovery")?;
                    eprintln!(
                        "{}",
                        cockpit_repository::render_activation_recovery_prompt(
                            &request,
                            output_language(None),
                        )
                    );
                    println!("{}", serde_json::to_string_pretty(&request)?);
                }
                WorkItemActivationRecoveryCommand::Record { repo, id, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let input =
                        serde_json::from_slice(&fs::read(&input).with_context(|| {
                            format!("read recovery decision {}", input.display())
                        })?)
                        .context("decode strict activation recovery decision")?;
                    let record = cockpit_repository::record_activation_recovery_from_input(
                        &repo,
                        &id,
                        input,
                        &runtime_context,
                    )
                    .context("record activation present-baseline recovery")?;
                    println!("{}", serde_json::to_string_pretty(&record)?);
                }
            },
            WorkItemCommand::RevalidateAmendment { repo, id, reason } => {
                require_compatible(&repo, &runtime_context)?;
                let mut record =
                    cockpit_repository::revalidate_contract_amendment(&repo, &id, &reason)
                        .context("revalidate amended Contract")?;
                record["nextAction"] =
                    next_admitted_work_item_action(&repo, &id, &runtime_context)?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Amend {
                repo,
                id,
                input,
                reason,
                request,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let mut record = match (input, reason, request) {
                    (Some(input), Some(reason), None) => {
                        let input: serde_json::Value = serde_json::from_slice(
                            &std::fs::read(&input).context("read Contract amendment input")?,
                        )
                        .context("parse Contract amendment input")?;
                        cockpit_repository::amend_work_item_contract_with_runtime(
                            &repo,
                            &id,
                            &input,
                            &reason,
                            &runtime_context,
                        )
                        .context("apply legacy additive Contract amendment")?
                    }
                    (None, None, Some(request)) => {
                        let request: cockpit_protocol::ContractAmendmentRequest =
                            read_json_file(&request, "typed Contract amendment request")?;
                        serde_json::to_value(
                            cockpit_repository::apply_work_item_contract_amendment(
                                &repo,
                                &id,
                                &request,
                                &runtime_context,
                            )
                            .context("apply typed Contract amendment")?,
                        )?
                    }
                    _ => anyhow::bail!(
                        "select exactly one amendment form: --request, or both --input and --reason"
                    ),
                };
                record["nextAction"] =
                    next_admitted_work_item_action(&repo, &id, &runtime_context)?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Amendments { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let history = cockpit_repository::read_work_item_contract_amendments(&repo, &id)
                    .context("read Contract amendment history")?;
                println!("{}", serde_json::to_string_pretty(&history)?);
            }
            WorkItemCommand::RevalidateArchived {
                repo,
                id,
                successor,
                reason,
                actor,
                authority_source,
                resume_condition,
                evidence_ref,
                policy_ref,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let request = cockpit_repository::ArchivedContractRevalidationRequest {
                    successor_work_item_id: successor,
                    reason,
                    actor,
                    authority_source,
                    resume_condition,
                    evidence_refs: evidence_ref,
                    policy_refs: policy_ref,
                };
                let record = cockpit_repository::revalidate_archived_work_item_with_caller(
                    &repo,
                    &id,
                    &request,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("record archived Contract revalidation")?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Approach { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let approach = cockpit_repository::implementation_approach(&repo, &id)
                    .context("derive implementation approach")?;
                println!("{}", serde_json::to_string_pretty(&approach)?);
            }
            WorkItemCommand::Outcome { repo, query } => {
                require_compatible(&repo, &runtime_context)?;
                if query.delivery && query.display_timezone.is_some() {
                    anyhow::bail!("displayTimezone is unavailable for immutable archive delivery");
                }
                let language = query.language.map(|language| language.as_str().to_owned());
                if query.delivery {
                    let prepared = prepare_archive_outcome_transport(
                        &repo,
                        &query.id,
                        &runtime_context,
                        output_language(language.as_deref()),
                    )
                    .context("prepare archived Outcome delivery")?;
                    let origin = cockpit_agent::OutcomeDispatchOrigin::verified_archive_origin(
                        prepared.allows_initial_host_dispatch(),
                    );
                    let result = cockpit_agent::deliver_prepared_outcome_with_origin(
                        cockpit_agent::OutcomeDeliveryApplicationRequest {
                            repository: &repo,
                            work_item_id: &query.id,
                            delivery: prepared.delivery,
                            supplied_progress: None,
                        },
                        origin,
                    )
                    .map_err(|error| anyhow::anyhow!(error))?;
                    let collaboration = cockpit_repository::collaboration_outcome_projection(
                        &repo,
                        &query.id,
                        &runtime_context,
                    );
                    let mut output = serde_json::to_value(&result.delivery)?;
                    output["collaboration"] = serde_json::to_value(&collaboration)?;
                    output["assistantMessageEvents"] = serde_json::to_value(
                        cockpit_agent::assistant_message_events(&result.delivery),
                    )?;
                    output["deliveryReport"] = result.delivery_report_json()?;
                    output["hostDeliveryMode"] = json!(result.host_delivery_mode);
                    output["hostDisplayConfirmation"] = json!(result.host_display_confirmation);
                    if let Some(count) = result.returned_segment_events {
                        output["returnedSegmentEvents"] = json!(count);
                    }
                    if query.json {
                        println!("{}", serde_json::to_string_pretty(&output)?);
                    } else {
                        println!("{}", result.handoff);
                    }
                } else {
                    let language = output_language(language.as_deref());
                    let snapshot = cockpit_repository::observe_work_item_outcome(
                        &repo,
                        &query.id,
                        &runtime_context,
                        language,
                        outcome_repository_view(query.view.as_str()),
                        query.display_timezone.as_deref(),
                    )
                    .context("read Work Item outcome")?;
                    if query.json {
                        let mut output = serde_json::to_value(&snapshot.input.outcome)?;
                        output["collaboration"] = serde_json::to_value(&snapshot.collaboration)?;
                        if let Some(zone) = query.display_timezone.as_deref() {
                            output["humanHandoff"] = snapshot.human_handoff.into();
                            output["displayTimezone"] = zone.into();
                        }
                        println!("{}", serde_json::to_string_pretty(&output)?);
                    } else {
                        print!(
                            "{}\n{}",
                            snapshot.human_handoff,
                            cockpit_repository::render_collaboration_outcome(
                                &snapshot.collaboration,
                                language
                            )
                        );
                    }
                }
            }
            WorkItemCommand::Usage { command } => match command {
                WorkItemUsageCommand::Import { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::UsageImportRequest = serde_json::from_slice(
                        &std::fs::read(&input)
                            .with_context(|| format!("read usage import {}", input.display()))?,
                    )
                    .context("parse strict UsageImportRequest")?;
                    let receipt = cockpit_repository::import_work_item_usage(
                        &repo,
                        &request,
                        &runtime_context,
                    )?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemUsageCommand::Record { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::UsageRecordRequest = serde_json::from_slice(
                        &std::fs::read(&input).context("read usage request")?,
                    )
                    .context("parse strict UsageRecordRequest")?;
                    let receipt = cockpit_repository::record_work_item_usage(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("record Work Item usage")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
            },
            WorkItemCommand::MaterialReview { command } => match command {
                WorkItemMaterialReviewCommand::Preserve { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let receipt = cockpit_repository::preserve_local_material_recovery(
                        &repo,
                        &id,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("preserve local material candidate")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemMaterialReviewCommand::Plan { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request = cockpit_repository::plan_work_item_material_review(&repo, &id)
                        .context("plan Work Item material review")?;
                    println!("{}", serde_json::to_string_pretty(&request)?);
                }
                WorkItemMaterialReviewCommand::Freeze {
                    repo,
                    id,
                    message,
                    apply,
                } => {
                    require_compatible(&repo, &runtime_context)?;
                    let result = if let Some(path) = apply {
                        let file =
                            std::fs::File::open(path).context("read exact candidate plan")?;
                        let plan: cockpit_protocol::LocalMaterialCandidatePlan =
                            serde_json::from_reader(std::io::Read::take(file, 256 * 1024))
                                .context("parse exact candidate plan")?;
                        serde_json::to_value(
                            cockpit_repository::freeze_local_material_candidate(
                                &repo,
                                &id,
                                &runtime_context,
                                task_caller.as_ref(),
                                &plan,
                            )
                            .context("freeze local material candidate")?,
                        )?
                    } else {
                        let message = message
                            .as_deref()
                            .context("missing candidate commit message")?;
                        serde_json::to_value(
                            cockpit_repository::plan_local_material_candidate(
                                &repo,
                                &id,
                                &runtime_context,
                                task_caller.as_ref(),
                                message,
                            )
                            .context("plan local material candidate")?,
                        )?
                    };
                    println!("{}", serde_json::to_string_pretty(&result)?);
                }
                WorkItemMaterialReviewCommand::Record { repo, id, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::MaterialInspectionReviewDecisionInput =
                        serde_json::from_slice(
                            &fs::read(&input).context("read material review decision input")?,
                        )
                        .context("parse strict MaterialInspectionReviewDecisionInput")?;
                    let receipt = cockpit_repository::record_work_item_material_review_with_caller(
                        &repo,
                        &id,
                        &request,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record Work Item material review decision")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
            },
            WorkItemCommand::AuthorizationManifest { command } => match command {
                WorkItemAuthorizationManifestCommand::InitialPlan { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request = read_json_file(&input, "initial owner batch plan request")?;
                    let plan = cockpit_repository::plan_initial_owner_batch(
                        &repo,
                        &request,
                        &runtime_context,
                    )?;
                    println!("{}", serde_json::to_string_pretty(&plan)?);
                }
                WorkItemAuthorizationManifestCommand::InitialReview { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    if task_caller.is_some() {
                        anyhow::bail!(
                            "local initial owner review must be recorded separately from task caller context"
                        );
                    }
                    let request = read_json_file(&input, "initial owner batch review request")?;
                    let receipt = cockpit_repository::record_initial_owner_batch(
                        &repo,
                        &request,
                        &runtime_context,
                    )?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemAuthorizationManifestCommand::Plan { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchRequest =
                        read_json_file(&input, "authorization batch request")?;
                    request
                        .validate()
                        .map_err(anyhow::Error::msg)
                        .context("validate authorization batch request")?;
                    let manifest = cockpit_repository::prepare_task_authorization_batch_manifest(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("prepare read-only authorization batch manifest")?;
                    println!("{}", serde_json::to_string_pretty(&manifest)?);
                }
                WorkItemAuthorizationManifestCommand::Review {
                    repo,
                    manifest,
                    review,
                } => {
                    require_compatible(&repo, &runtime_context)?;
                    let manifest: cockpit_protocol::TaskAuthorizationBatchManifest =
                        read_json_file(&manifest, "authorization batch manifest")?;
                    manifest
                        .validate()
                        .map_err(anyhow::Error::msg)
                        .context("validate authorization batch manifest")?;
                    let review: cockpit_protocol::TaskAuthorizationBatchReview =
                        read_json_file(&review, "authorization batch review")?;
                    let receipt = cockpit_repository::record_task_authorization_batch_review(
                        &repo,
                        &manifest,
                        &review,
                        &runtime_context,
                    )
                    .context("record exact authorization batch review")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemAuthorizationManifestCommand::Start { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchStartRequest =
                        read_json_file(&input, "authorization batch start request")?;
                    let event = cockpit_repository::reserve_task_authorization_batch_start(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("reserve authorization batch member start")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Check { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchCheckRequest =
                        read_json_file(&input, "authorization batch check request")?;
                    let event = cockpit_repository::reserve_task_authorization_batch_check_attempt(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("reserve authorization batch check attempt")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Outcome { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchOutcomeRequest =
                        read_json_file(&input, "authorization batch outcome request")?;
                    let event = cockpit_repository::record_task_authorization_batch_check_outcome(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("record authorization batch check outcome")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Inspect { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchInspectionRequest =
                        read_json_file(&input, "authorization batch inspection request")?;
                    let event = cockpit_repository::inspect_task_authorization_batch_check_outcome(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("inspect authorization batch check outcome")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Terminate { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchTerminationRequest =
                        read_json_file(&input, "authorization batch termination request")?;
                    let event = cockpit_repository::terminate_task_authorization_batch_member(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("terminate authorization batch member")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Ledger {
                    repo,
                    manifest_digest,
                    work_item_id,
                } => {
                    require_compatible(&repo, &runtime_context)?;
                    let manifest_digest: cockpit_core::Digest =
                        serde_json::from_value(json!(manifest_digest))
                            .context("parse authorization batch manifest digest")?;
                    let ledger = cockpit_repository::inspect_task_authorization_batch_member(
                        &repo,
                        &manifest_digest,
                        &work_item_id,
                        &runtime_context,
                    )
                    .context("inspect authorization batch member ledger")?;
                    println!("{}", serde_json::to_string_pretty(&ledger)?);
                }
            },
            WorkItemCommand::SettleArchive {
                repo,
                id,
                apply,
                settlement_binding_digest,
            } => {
                require_compatible(&repo, &runtime_context)?;
                if apply != settlement_binding_digest.is_some() {
                    anyhow::bail!(
                        "archive settlement requires --apply and the exact plan digest together"
                    );
                }
                let result = cockpit_repository::settle_protected_archive_journal(
                    &repo,
                    &id,
                    settlement_binding_digest.as_ref(),
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("settle authorized archive journal")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::ReconcileArtifacts { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = cockpit_repository::reconcile_active_artifacts(&repo, &id)
                    .context("reconcile active Work Item artifacts")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::FinalizePlan { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let bytes = std::fs::read(&input).context("read resource finalization context")?;
                let context: cockpit_protocol::ResourceFinalizationContext =
                    serde_json::from_slice(&bytes)
                        .context("parse resource finalization context")?;
                let plan = cockpit_repository::plan_resource_finalization_with_caller(
                    &repo,
                    &id,
                    &context,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("plan resource finalization")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            WorkItemCommand::Finalize { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt =
                    cockpit_repository::record_resource_finalization_with_gitlab_observer(
                        &repo,
                        &id,
                        &input,
                        &runtime_context,
                        task_caller.as_ref(),
                        finalization,
                    )
                    .context("record resource finalization")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::FinalizeVerify {
                repo,
                id,
                observe_remote,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let mut result = cockpit_repository::verify_resource_finalization_with_caller(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("verify resource finalization")?;
                if observe_remote {
                    result["liveRemoteObservation"] =
                        hosted_cleanup_observation::observe_verified_finalization(&repo, &result);
                }
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::OrdinaryCleanup {
                repo,
                id,
                apply_binding,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let applying = apply_binding.is_some();
                let result = if let Some(binding) = apply_binding {
                    cockpit_repository::resume_ordinary_cleanup_with_caller(
                        &repo,
                        &id,
                        &binding,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                } else {
                    cockpit_repository::record_ordinary_cleanup_with_caller(
                        &repo,
                        &id,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                }
                .context("reconcile ordinary cleanup")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
                if applying && result.result.state != "verified" {
                    anyhow::bail!("ordinary cleanup remains incomplete; see the recorded receipt");
                }
            }
            command @ WorkItemCommand::ProcessCleanup { .. } => {
                let WorkItemWorkflowIntake::RecoveryMutation {
                    workflow: &cockpit_interface::recovery_workflow::PROCESS_CLEANUP,
                    repo,
                    id,
                } = command.workflow_intake()
                else {
                    anyhow::bail!(
                        "Work Item process cleanup has no approved workflow intake binding"
                    );
                };
                require_compatible(repo, &runtime_context)?;
                let report = cockpit_repository::work_item_process_cleanup_with_caller(
                    repo,
                    id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("request Work Item process cleanup")?;
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
            WorkItemCommand::FinalizeRecovery { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let result =
                    cockpit_repository::record_historical_finalization_recovery_with_caller(
                        &repo,
                        &id,
                        &input,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record historical finalization recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::FinalizeRecoveryPlan {
                repo,
                id,
                merge_commit,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let result = cockpit_repository::historical_finalization_recovery_plan(
                    &repo,
                    &id,
                    &runtime_context,
                    merge_commit.as_deref(),
                )
                .context("plan historical finalization recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::LegacyCloseoutSourcePlan {
                repo,
                source_repo,
                id,
                input,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let value = cockpit_repository::read_legacy_closeout_source_input(&input)
                    .context("read bounded legacy source request")?;
                let request: cockpit_protocol::LegacyCloseoutSourceRequest =
                    serde_json::from_value(value).context("parse strict legacy source request")?;
                let result = cockpit_repository::plan_legacy_closeout_source(
                    &repo,
                    source_repo.as_deref(),
                    &id,
                    &request,
                    &runtime_context,
                )
                .context("plan legacy closeout source")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::LegacyCloseoutSourceRecord { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let value = cockpit_repository::read_legacy_closeout_source_input(&input)
                    .context("read bounded original legacy source plan")?;
                let plan: cockpit_protocol::LegacyCloseoutSourcePlan =
                    serde_json::from_value(value).context("parse strict legacy source plan")?;
                let result = cockpit_repository::record_legacy_closeout_source(
                    &repo,
                    &id,
                    &plan,
                    &runtime_context,
                )
                .context("record legacy closeout source")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::CloseoutRecoveryPlan {
                repo,
                source_repo,
                id,
            } => {
                require_compatible(&repo, &runtime_context)?;
                require_compatible(&source_repo, &runtime_context)?;
                let result = cockpit_repository::plan_cross_checkout_closeout_recovery(
                    &repo,
                    &source_repo,
                    &id,
                    &runtime_context,
                )
                .context("plan cross-checkout Work Item closeout recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::CloseoutRecover {
                repo,
                source_repo,
                id,
            } => {
                require_compatible(&repo, &runtime_context)?;
                require_compatible(&source_repo, &runtime_context)?;
                let result = cockpit_repository::recover_cross_checkout_closeout(
                    &repo,
                    &source_repo,
                    &id,
                    &runtime_context,
                )
                .context("recover cross-checkout Work Item closeout")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::Status {
                repo,
                id,
                all,
                json,
                authorization_request,
            } => {
                require_compatible(&repo, &runtime_context)?;
                if all {
                    let index = cockpit_repository::work_item_status_index_with_runtime(
                        &repo,
                        &runtime_context,
                    )
                    .context("read all Work Item statuses")?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&index)?);
                    } else {
                        println!("Status: all Work Items");
                        println!("Repository: {}", index.repository_id);
                        println!("Snapshot: {}", index.snapshot_digest);
                        println!("Index digest: {}", index.index_digest);
                        println!("Items: {}", index.items.len());
                        println!(
                            "Counts: green={}, yellow={}, red={}, unknown={}",
                            index.counts["green"],
                            index.counts["yellow"],
                            index.counts["red"],
                            index.counts["unknown"]
                        );
                        for row in human_status_index_rows(&index.items) {
                            println!("{row}");
                        }
                    }
                    return Ok(());
                }
                let id = id.context("--id is required unless --all is present")?;
                let snapshot = cockpit_repository::work_item_status_snapshot_with_runtime(
                    &repo,
                    &id,
                    &runtime_context,
                )
                .map_err(|error| {
                    let hint = cockpit_repository::verification_pending_attempt_hint(
                        &repo, &id, &runtime_context, task_caller.as_ref(), &error,
                    );
                    let error = anyhow::Error::from(error);
                    match hint {
                        Some(attempt) => error.context(format!(
                            "Retained original verification attempt: {attempt}. To check and record it without rerunning verification, use verify --work-item {id} --record-existing-attempt {attempt} with the same repository and current caller"
                        )),
                        None => error,
                    }
                })
                .context("read Work Item status")?;
                let closeout =
                    cockpit_repository::superseded_review::visible_superseded_review_plan(
                        &repo, &id,
                    )?;
                let mut status = serde_json::to_value(&snapshot)?;
                if let Some(continuation) =
                    cockpit_repository::ordinary_cleanup_continuation_with_caller(
                        &repo,
                        &snapshot,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                {
                    status["ordinaryCleanupContinuation"] = serde_json::to_value(continuation)?;
                }
                if let Some(plan) = &closeout {
                    status["supersededReviewCloseout"] = serde_json::to_value(plan)?;
                }
                if let Some(handoff) = cockpit_repository::hosted_handoff_status(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                ) {
                    status["hostedHandoff"] = serde_json::to_value(handoff)?;
                }
                if let Some(path) = authorization_request {
                    let request: cockpit_protocol::TaskAuthorizationRequest =
                        read_json_file(&path, "task authorization request")?;
                    let assessment = cockpit_repository::assess_task_authorization(
                        &repo,
                        &id,
                        &request,
                        &runtime_context,
                    )?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(
                            &json!({"status":status, "authorizationAssessment":assessment})
                        )?
                    );
                    return Ok(());
                }
                if json {
                    println!("{}", serde_json::to_string_pretty(&status)?);
                } else {
                    if closeout.is_some() {
                        println!(
                            "Hosted review closeout: work-item superseded-review-plan --id {}",
                            id
                        );
                    }
                    let language = output_language(None);
                    let (label, phase, governance, activity, unknowns, next) = match language {
                        "zh" => ("状态", "生命周期", "治理", "活动健康", "未知项", "下一步"),
                        "ja" => (
                            "Status",
                            "Lifecycle",
                            "Governance",
                            "Activity health",
                            "不明点",
                            "次のアクション",
                        ),
                        _ => (
                            "Status",
                            "Lifecycle",
                            "Governance",
                            "Activity health",
                            "Unknowns",
                            "Next action",
                        ),
                    };
                    println!("{label}: {}", snapshot.work_item_id);
                    println!("{phase}: {}", snapshot.lifecycle_phase);
                    println!("{governance}: {}", snapshot.governance_state);
                    println!("{activity}: {}", snapshot.activity_health);
                    let (summary, freshness) = human_status_evidence_lines(
                        language,
                        snapshot.source_digests.get("summary"),
                        &snapshot.evidence_freshness.state,
                    );
                    if let Some(summary) = summary {
                        println!("{summary}");
                    }
                    println!("{freshness}");
                    if let Some(observation) = snapshot
                        .completion_domains
                        .get("lastRemoteCleanupObservation")
                    {
                        let label = match language {
                            "zh" => "上次远端清理观测",
                            "ja" => "前回のリモート後片付け観測",
                            _ => "Last remote cleanup observation",
                        };
                        println!("{label}: {observation}");
                    }

                    println!(
                        "{unknowns}: {}",
                        if snapshot.unknowns.is_empty() {
                            "None".into()
                        } else {
                            snapshot.unknowns.join(", ")
                        }
                    );
                    if let Some(explanation) = &snapshot.action_explanation
                        && explanation.admission_state
                            == cockpit_protocol::WorkItemAdmissionState::Blocked
                        && (explanation.recommended_action.as_deref()
                            == Some("preserve_local_candidate")
                            || (explanation.recommended_action.as_deref()
                                == Some("resolve_blockers")
                                && snapshot.blockers.iter().any(|blocker| {
                                    blocker == "material_review_projection_unavailable"
                                })))
                    {
                        println!("{next}: {}", explanation.recommendation_reason);
                    } else {
                        println!(
                            "{next}: read `work-item outcome --repo <path> --id {}`",
                            snapshot.work_item_id
                        );
                    }
                }
            }
            WorkItemCommand::Inspect { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let compatibility = cockpit_repository::work_item_compatibility(&repo, &id)
                    .context("inspect Work Item compatibility")?;
                let approach = cockpit_repository::implementation_approach_read_only(&repo, &id)
                    .context("derive Work Item implementation approach")?;
                let parallel_slots = cockpit_repository::observe_parallel_slots(&repo)
                    .context("inspect repository-local parallel slots")?;
                let output = json!({
                    "repositoryId": compatibility.repository_id,
                    "workItemId": id,
                    "compatibility": compatibility,
                    "implementationApproach": approach,
                    "parallelSlots": parallel_slots.observed_leases,
                    "parallelSlotInventory": parallel_slots.status,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::Declare {
                repo,
                id,
                depends_on,
                conflicts_with,
                parallelizable,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let intelligence = cockpit_repository::set_work_item_intelligence(
                    &repo,
                    &id,
                    depends_on,
                    conflicts_with,
                    parallelizable,
                )
                .context("declare Work Item intelligence")?;
                println!("{}", serde_json::to_string_pretty(&intelligence)?);
            }
            WorkItemCommand::Validate { repo, id, json } => {
                require_compatible(&repo, &runtime_context)?;
                let report =
                    cockpit_repository::validate_work_item_governance_controls_with_runtime(
                        &repo,
                        &id,
                        &runtime_context,
                    )
                    .context("validate Work Item Contract/Summary controls")?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!("Governance controls: {}", report.state);
                    println!("  scenario coverage: {}", report.scenario_coverage);
                    println!("  acceptance evidence: {}", report.acceptance_evidence);
                    println!("  intent alignment: {}", report.intent_alignment);
                    println!("  final dimensions: {}", report.final_dimensions);
                    if !report.unknowns.is_empty() {
                        println!("  unknowns: {}", report.unknowns.join(", "));
                    }
                    for item in report.findings {
                        println!("  [{}] {}: {}", item.severity, item.code, item.message);
                    }
                }
            }
            WorkItemCommand::Controls { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let controls: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read governance controls input")?,
                )
                .context("parse governance controls input")?;
                let summary = cockpit_repository::record_work_item_governance_controls_with_caller(
                    &repo,
                    &id,
                    &controls,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("record Work Item governance controls")?;
                println!("{}", serde_json::to_string_pretty(&summary)?);
            }
            WorkItemCommand::Retire { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let request: cockpit_protocol::ActiveWorkItemRetirementRequest =
                    serde_json::from_slice(
                        &std::fs::read(&input).context("read Work Item retirement input")?,
                    )
                    .context("parse Work Item retirement input")?;
                let receipt =
                    retire_active_work_item_with_runtime(&repo, &id, &request, &runtime_context)
                        .context("retire active Work Item")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::WithdrawnReview {
                repo,
                id,
                apply,
                confirm_url,
                expected_head,
                reason,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let output = superseded_review::withdraw(
                    &repo,
                    &id,
                    apply,
                    confirm_url.as_deref(),
                    expected_head.as_deref(),
                    reason.as_deref(),
                )?;
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::HostedHandoffRegister { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = cockpit_repository::register_hosted_handoff(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                    &cockpit_agent::hosted_review_api::observe_registered_hosted_handoff,
                )?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::SupersededReviewPlan {
                repo,
                id,
                observe,
                close,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let output = superseded_review::run(
                    &repo,
                    &id,
                    observe,
                    close,
                    &runtime_context,
                    task_caller.as_ref(),
                )?;
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::Recover { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read recovery decision receipt")?,
                )
                .context("parse recovery decision receipt")?;
                let receipt = cockpit_repository::record_recovery_decision_with_caller(
                    &repo,
                    &id,
                    &receipt,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("record Work Item recovery decision; recheck the same Work Item with work-item outcome --repo <REPO> --id <ID> --json")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ScopeReview { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = cockpit_repository::review_scope_amendment_delegated(
                    &repo,
                    &id,
                    &runtime_context,
                )
                .context("record delegated scope review")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ReopenDelegate { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read reopen delegation")?,
                )
                .context("parse reopen delegation")?;
                let receipt = cockpit_repository::record_reopen_delegation(
                    &repo,
                    &id,
                    &receipt,
                    &runtime_context,
                )
                .context("record reopen delegation")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            reopen @ WorkItemCommand::Reopen { .. } => {
                let (receipt, reopened) = execute_reopen_cli(
                    reopen,
                    &runtime_context,
                    task_caller.as_ref(),
                    reopen_observer,
                )?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
                if reopened && receipt["lifecycle"] != "checkpointed" {
                    anyhow::bail!(
                        "Work Item reopened but not yet checkpointed; see retryError and nextAction"
                    );
                }
            }
            WorkItemCommand::RecoverSelectedSuccessorLineage { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read selected successor lineage receipt")?,
                )
                .context("parse selected successor lineage receipt")?;
                let receipt =
                    cockpit_repository::record_selected_successor_lineage_recovery_with_caller(
                        &repo,
                        &id,
                        &receipt,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record selected successor lineage recovery")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::Boundary { repo, id, file } => {
                require_compatible(&repo, &runtime_context)?;
                let bytes = std::fs::read(&file).context("read concurrency boundary JSON")?;
                let boundary: ConcurrencyBoundary =
                    serde_json::from_slice(&bytes).context("parse concurrency boundary JSON")?;
                let boundary =
                    cockpit_repository::set_work_item_concurrency_boundary(&repo, &id, boundary)
                        .context("bind Contract concurrency boundary")?;
                println!("{}", serde_json::to_string_pretty(&boundary)?);
            }
            WorkItemCommand::Coordination { command } => {
                run_coordination_command(command, &runtime_context)?;
            }
            WorkItemCommand::Composition {
                repo,
                id,
                generation,
                input,
                retry_attempt,
            } => {
                run_composition_command(
                    repo,
                    id,
                    generation,
                    input,
                    retry_attempt.as_deref(),
                    &runtime_context,
                )?;
            }
            WorkItemCommand::Slot { command } => match command {
                WorkItemSlotCommand::Acquire { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let lease = cockpit_repository::acquire_parallel_slot_with_caller(
                        &repo,
                        &id,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("acquire repository-local parallel slot")?;
                    println!("{}", serde_json::to_string_pretty(&lease)?);
                }
                WorkItemSlotCommand::Release { repo, id, lease_id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let lease = cockpit_repository::release_parallel_slot(&repo, &id, &lease_id)
                        .context("release repository-local parallel slot")?;
                    println!("{}", serde_json::to_string_pretty(&lease)?);
                }
                WorkItemSlotCommand::List { repo } => {
                    require_compatible(&repo, &runtime_context)?;
                    let leases = cockpit_repository::list_parallel_slots(&repo)
                        .context("list repository-local parallel slots")?;
                    println!("{}", serde_json::to_string_pretty(&leases)?);
                }
            },
        },
        CommandKind::Capability { command } => match command {
            CapabilityCommand::Show {
                repo,
                surface,
                format,
                language,
            } => {
                if let Some(surface) = surface {
                    let description = cockpit_interface::interface_description::interface_description_for_surface(&surface)
                        .ok_or_else(|| anyhow::anyhow!(
                            "unknown capability description surface `{surface}`; supported surfaces: {}",
                            cockpit_interface::interface_description::CAPABILITY_SHOW_SURFACE_VALUES.join(", ")
                        ))?;
                    match format.as_str() {
                        cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_JSON => {
                            println!("{}", serde_json::to_string_pretty(&description)?);
                        }
                        cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_MARKDOWN => {
                            print!(
                                "{}",
                                cockpit_interface::interface_description::render_interface_description_markdown(
                                    &description,
                                    &language,
                                )
                            );
                        }
                        _ => unreachable!("capability format is validated by clap"),
                    }
                } else {
                    require_compatible(&repo, &runtime_context)?;
                    let registry = cockpit_repository::capability_truth_registry_with_runtime(
                        &repo,
                        &runtime_context,
                    )
                    .context("derive capability truth registry")?;
                    println!("{}", serde_json::to_string_pretty(&registry)?);
                }
            }
        },
        CommandKind::Diagnose { repo, work_item } => {
            require_compatible(&repo, &runtime_context)?;
            let diagnosis = cockpit_repository::performance_diagnosis(&repo, work_item.as_deref())
                .context("diagnose governance cost and performance")?;
            println!("{}", serde_json::to_string_pretty(&diagnosis)?);
        }
        CommandKind::Knowledge { command } => match command {
            KnowledgeCommand::Query {
                repo,
                topic,
                component,
                state,
                work_item_id,
                v2,
                experience,
                context_work_item,
            } => {
                require_compatible(&repo, &runtime_context)?;
                if experience {
                    let result = cockpit_repository::query_archive_experience(
                        &repo,
                        &cockpit_knowledge::experience::ArchiveExperienceQuery {
                            work_item_id,
                            context_work_item_id: context_work_item,
                            limit: cockpit_knowledge::experience::DEFAULT_EXPERIENCE_LIMIT,
                        },
                        &runtime_context,
                    )?;
                    println!("{}", serde_json::to_string_pretty(&result)?);
                    return Ok(());
                }
                if v2 {
                    let projection_path = repo.join(".ai/knowledge/index.v2.json");
                    let before = fs::read(&projection_path).ok();
                    let records = cockpit_repository::generate_knowledge_v2(&repo)
                        .context("project knowledge v2")?;
                    let after = fs::read(&projection_path).ok();
                    let materialization = if before.is_none() {
                        "created"
                    } else if before != after {
                        "rebuilt"
                    } else {
                        "reused"
                    };
                    let records = records
                        .into_iter()
                        .filter(|record| {
                            topic.as_ref().is_none_or(|value| &record.topic == value)
                                && component
                                    .as_ref()
                                    .is_none_or(|value| &record.component == value)
                                && state.as_ref().is_none_or(|value| &record.state == value)
                                && work_item_id
                                    .as_ref()
                                    .is_none_or(|value| &record.work_item_id == value)
                        })
                        .collect::<Vec<_>>();
                    let output = json!({
                        "schemaVersion": 2,
                        "projection": {
                            "path": ".ai/knowledge/index.v2.json",
                            "materialization": materialization,
                            "writeBoundary": "repository-local-derived",
                            "authority": "none"
                        },
                        "matchCount": records.len(),
                        "results": records
                    });
                    println!("{}", serde_json::to_string_pretty(&output)?);
                    return Ok(());
                }
                let projection_path = repo.join(".ai/knowledge/index.json");
                let before = fs::read(&projection_path).ok();
                let projection_started = std::time::Instant::now();
                let index = generate_knowledge(&repo).context("project knowledge")?;
                let projection_ms = projection_started.elapsed().as_secs_f64() * 1_000.0;
                let after = fs::read(&projection_path).ok();
                let materialization = if before.is_none() {
                    "created"
                } else if before != after {
                    "rebuilt"
                } else {
                    "reused"
                };
                let query_started = std::time::Instant::now();
                let (results, candidate_record_access_count) = query_with_metrics(
                    &index,
                    &Query {
                        topic,
                        component,
                        state,
                        work_item_id,
                    },
                );
                let query_ms = query_started.elapsed().as_secs_f64() * 1_000.0;
                let output = json!({
                    "schemaVersion": 1,
                    "projection": {
                        "path": ".ai/knowledge/index.json",
                        "materialization": materialization,
                        "writeBoundary": "repository-local-derived",
                        "authority": "none",
                        "sourceDigest": index.source_digest
                    },
                    "metrics": {
                        "knowledgeQuery": {
                            "projectionMs": projection_ms,
                            "queryMs": query_ms,
                            "candidateRecordAccessCount": candidate_record_access_count
                        }
                    },
                    "matchCount": results.len(),
                    "results": results,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
        },
        CommandKind::Profile { command } => match command {
            ProfileCommand::Confirm {
                repo,
                program,
                args,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let profile = cockpit_repository::confirm_profile_update(&repo, &program, &args)
                    .context("confirm project profile update")?;
                println!("{}", serde_json::to_string_pretty(&profile)?);
            }
            ProfileCommand::Propose { repo } => {
                require_compatible(&repo, &runtime_context)?;
                let (root, observation, changed_paths) =
                    cockpit_repository::observe_project_profile(&repo)
                        .context("observe repository profile inventory")?;
                let profile = cockpit_repository::observe_attached_profile(&root)
                    .context("read attached profile")?
                    .context("attached profile is missing")?;
                let projected = cockpit_protocol::ProjectProfile {
                    profile_version: profile.profile_version,
                    repository_id: profile.repository_id.clone(),
                    tests: profile.tests.clone(),
                    build_systems: profile.build_systems.clone(),
                };
                let evolution = cockpit_repository::classify_profile_evolution(
                    &projected,
                    &observation,
                    &changed_paths,
                );
                let proposal = cockpit_repository::profile_update_proposal(&projected, &evolution);
                let output = json!({
                    "kind": "project_profile_amendment",
                    "state": "candidate",
                    "status": "proposed",
                    "repositoryId": profile.repository_id,
                    "baseProfileDigest": profile.profile_digest,
                    "profileInventoryDigest": observation.snapshot_digest,
                    "evolution": evolution,
                    "proposal": proposal,
                    "formalBaselineChanged": false,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
        },
        CommandKind::Mcp { repo } => {
            require_compatible(&repo, &runtime_context)?;
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            cockpit_mcp::serve_with_repo_and_cleanup_worker(
                std::io::BufReader::new(stdin.lock()),
                stdout.lock(),
                &repo,
                &runtime_context,
                gitlab_host,
                reopen_observer,
                schedule_prepared_cleanup,
            )
            .context("serve MCP")?;
        }
        CommandKind::Agent { command } => match command {
            AgentCommand::FirstStart { repo: _ } => {
                println!("{}", cockpit_agent::first_start_procedure());
            }
            AgentCommand::GitlabObserve {
                repo,
                merge_request_iid,
            } => {
                let observation = cli_gitlab_observation(
                    &repo,
                    merge_request_iid,
                    &runtime_context,
                    gitlab_host,
                )?;
                println!("{}", serde_json::to_string_pretty(&observation)?);
            }
            AgentCommand::List { repo } => {
                require_compatible(&repo, &runtime_context)?;
                let detected =
                    cockpit_agent::detect_providers(&repo).context("list agent surfaces")?;
                println!("{}", serde_json::to_string_pretty(&detected)?);
            }
            AgentCommand::Install { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = match provider.provider() {
                    Some(provider) => provider,
                    None => select_auto_provider(&repo)?,
                };
                let receipt = cockpit_agent::install_adapter(&repo, provider)
                    .context("install repository-owned agent adapter")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            AgentCommand::Doctor { repo, json } => {
                require_compatible(&repo, &runtime_context)?;
                let report = cockpit_agent::doctor(&repo).context("inspect agent state")?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!("State: {}", report.state);
                    if let Some(repository_id) = &report.repository_id {
                        println!("Repository: {repository_id}");
                    }
                    println!("CLI: {}", report.interfaces.cli);
                    println!("MCP: {}", report.interfaces.mcp);
                    for problem in &report.problems {
                        println!("Problem: {problem}");
                    }
                    for action in &report.safe_actions {
                        println!("Safe action: {action}");
                    }
                }
                let code = agent_exit_code(&report.state);
                if code != AgentExitCode::Ready.code() {
                    std::process::exit(code);
                }
            }
            AgentCommand::Repair { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = select_single_provider(&repo, provider)?;
                let receipt = cockpit_agent::repair_adapter(&repo, provider)
                    .context("repair repository-owned agent adapter")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            AgentCommand::Detach { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = provider
                    .provider()
                    .ok_or_else(|| anyhow::anyhow!("detach requires an explicit provider"))?;
                cockpit_agent::detach_adapter(&repo, provider)
                    .context("detach repository-owned agent adapter")?;
                println!("Agent adapter detached.");
            }
        },
        CommandKind::Doctor { repo, json: _ } => {
            let root = std::fs::canonicalize(&repo).context("canonicalize repository")?;
            let config_path = root.join(".ai/cockpit.toml");
            if !config_path.is_file() {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "state": "unattached",
                        "protocolVersion": null,
                        "repositoryId": null,
                        "runtimeCodeInRepository": false,
                        "runtimeVersion": &runtime_context.runtime_version,
                        "runtimeDigest": &runtime_context.runtime_digest,
                    }))?
                );
                return Ok(());
            }
            let config_text =
                std::fs::read_to_string(&config_path).context("read protocol configuration")?;
            let runtime_code_in_repository = contains_runtime_code(&root.join(".ai"));
            let config: RepositoryConfig = match toml::from_str(&config_text) {
                Ok(config) => config,
                Err(error) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "state": "red",
                            "protocolVersion": null,
                            "repositorySchemaVersion": null,
                            "repositoryId": null,
                            "runtimeCodeInRepository": runtime_code_in_repository,
                            "runtimeVersion": &runtime_context.runtime_version,
                            "runtimeDigest": &runtime_context.runtime_digest,
                            "error": error.to_string(),
                        }))?
                    );
                    return Ok(());
                }
            };
            let runtime_code_in_repository = contains_runtime_code(&root.join(".ai"));
            let compatibility =
                cockpit_repository::compatibility_report(&root, &runtime_context).ok();
            let state = if validate_protocol_version(config.protocol_version).is_ok()
                && !runtime_code_in_repository
                && config.repository_id == cockpit_repository::repository_id(&root).to_string()
                && compatibility
                    .as_ref()
                    .is_some_and(|value| value.state == "COMPATIBLE")
            {
                "ok"
            } else {
                "red"
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "state": state,
                    "protocolVersion": config.protocol_version,
                    "repositorySchemaVersion": config.repository_schema_version,
                    "repositoryId": config.repository_id,
                    "runtimeCodeInRepository": runtime_code_in_repository,
                    "runtimeVersion": &runtime_context.runtime_version,
                    "runtimeDigest": &runtime_context.runtime_digest,
                    "compatibility": compatibility,
                }))?
            );
        }
    }
    Ok(())
}

fn human_status_index_rows(
    items: &[cockpit_protocol::WorkItemStatusIndexEntry],
) -> impl Iterator<Item = String> + '_ {
    items.iter().map(|item| {
        format!(
            "  - {}: {}",
            item.work_item_id.escape_debug(),
            item.governance_state.escape_debug()
        )
    })
}

fn human_status_evidence_lines(
    language: &str,
    summary: Option<&cockpit_core::Digest>,
    freshness: &str,
) -> (Option<String>, String) {
    let (summary_label, freshness_label) = match language {
        "zh" => ("状态报告的 Summary 摘要", "验证证据新鲜度"),
        "ja" => ("状態が報告した Summary ダイジェスト", "検証証拠の鮮度"),
        _ => (
            "Summary digest reported by status",
            "Verification evidence freshness",
        ),
    };
    (
        summary.map(|digest| format!("{summary_label}: {digest}")),
        format!("{freshness_label}: {freshness}"),
    )
}

#[cfg(test)]
mod human_status_display_tests {
    use super::{human_status_evidence_lines, human_status_index_rows};
    use cockpit_core::Digest;
    use cockpit_protocol::WorkItemStatusIndexEntry;

    #[test]
    fn status_index_rows_use_report_order_and_escape_each_field() {
        let item = |id: &str, state: &str| WorkItemStatusIndexEntry {
            work_item_id: id.into(),
            governance_state: state.into(),
            status_digest: Digest::sha256_bytes(b"status display fixture"),
            status: None,
            unknowns: Vec::new(),
            diagnostics: Vec::new(),
        };
        let items = [
            item("WI-Z", "yellow"),
            item("WI-A\nexample", "unknown\tstate"),
        ];
        assert_eq!(
            human_status_index_rows(&items).collect::<Vec<_>>(),
            ["  - WI-Z: yellow", r"  - WI-A\nexample: unknown\tstate"]
        );
        assert!(human_status_index_rows(&[]).next().is_none());
    }

    #[test]
    fn status_evidence_lines_use_reported_values_and_localized_labels() {
        let digest = Digest::sha256_bytes(b"displayed Summary fixture");
        for (language, summary_label, freshness_label) in [
            (
                "en",
                "Summary digest reported by status",
                "Verification evidence freshness",
            ),
            ("zh", "状态报告的 Summary 摘要", "验证证据新鲜度"),
            (
                "ja",
                "状態が報告した Summary ダイジェスト",
                "検証証拠の鮮度",
            ),
        ] {
            assert_eq!(
                human_status_evidence_lines(language, Some(&digest), "stale"),
                (
                    Some(format!("{summary_label}: {digest}")),
                    format!("{freshness_label}: stale"),
                )
            );
            assert_eq!(
                human_status_evidence_lines(language, None, "unknown"),
                (None, format!("{freshness_label}: unknown"))
            );
        }
    }
}
