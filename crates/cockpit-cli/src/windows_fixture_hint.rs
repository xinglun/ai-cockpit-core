use std::fmt;
const PREFIX: &str = "windows_library_fixture_v1 ";
const CASES: &[&str] = &[
    "contract_amendment::tests::resource_binding_after_checkpointed_amendment_keeps_chain_continuous",
    "contract_amendment::tests::resource_preflight_proof_reuses_committed_bytes_in_another_checkout",
    "contract_amendment::tests::resource_binding_requires_committed_owner_review",
    "contract_amendment::tests::resource_preflight_new_source_gets_new_proof",
    "lifecycle::cross_checkout_closeout_tests::abrupt_exit_before_close_is_pending_and_retry_completes",
    "lifecycle::cross_checkout_closeout_tests::closeout_projection_only_ignores_exact_local_archive_observation",
    "lifecycle::cross_checkout_closeout_tests::closeout_recovery_preflight_preserves_all_receipt_binding_checks",
    "lifecycle::cross_checkout_closeout_tests::closeout_recovery_preflight_rejects_invalid_sidecars_without_payload_writes",
    "lifecycle::cross_checkout_closeout_tests::closeout_recovery_receipt_race_after_preflight_still_preserves_pending_evidence",
    "lifecycle::cross_checkout_closeout_tests::detected_destination_addition_preserves_partial_recovery_and_user_file",
    "lifecycle::cross_checkout_closeout_tests::failed_recovery_preserves_installed_payload_for_safe_retry",
    "lifecycle::cross_checkout_closeout_tests::modified_racing_target_and_other_payloads_are_never_unlinked",
    "lifecycle::cross_checkout_closeout_tests::ordinary_close_and_existing_v1_recovery_keep_legacy_semantics_and_bytes",
    "lifecycle::cross_checkout_closeout_tests::postcommit_reporting_error_preserves_close_marker_for_read_only_recheck",
    "lifecycle::cross_checkout_closeout_tests::postcommit_status_read_failure_reports_commit_without_unlinking_marker",
    "lifecycle::cross_checkout_closeout_tests::preexisting_payload_deleted_before_commit_cannot_leave_close_marker",
    "lifecycle::cross_checkout_closeout_tests::recovered_close_is_not_projected_closed_after_only_receipt_disappears",
    "lifecycle::cross_checkout_closeout_tests::recovered_close_is_not_projected_closed_after_payload_disappears",
    "lifecycle::cross_checkout_closeout_tests::required_origin_and_receipt_reject_invalid_bindings_without_fallback",
    "lifecycle::cross_checkout_closeout_tests::required_proof_loss_before_close_preserves_partial_recovery_and_retry",
    "lifecycle::cross_checkout_closeout_tests::runtime_error_before_commit_preserves_partial_files_and_retry_completes",
    "lifecycle::cross_checkout_closeout_tests::source_change_during_recovery_preserves_pending_destination_writes",
    "lifecycle::cross_checkout_closeout_tests::supported_retry_restores_each_required_proof_and_accepts_a_recovered_source",
    "lifecycle::cross_checkout_closeout_tests::tampered_recovery_receipt_cannot_omit_missing_archived_payload",
    "resource_lifecycle::input_capture_tests::captured_direct_receipt_survives_input_path_deletion",
    "resource_lifecycle::input_capture_tests::captured_input_still_requires_current_identity_and_git_bindings",
    "resource_lifecycle::input_capture_tests::first_direct_recovery_preserves_classified_input_when_path_is_replaced",
    "resource_lifecycle::input_capture_tests::first_input_read_preserves_the_eight_mib_budget_and_specific_error",
    "resource_lifecycle::input_capture_tests::invalid_captured_input_cannot_be_replaced_with_a_valid_receipt",
    "resource_lifecycle::input_capture_tests::missing_and_directory_inputs_preserve_reader_errors",
    "resource_lifecycle::input_capture_tests::ordinary_finalize_replay_preserves_the_first_canonical_bytes",
    "resource_lifecycle::input_capture_tests::strict_classification_rejects_duplicate_keys_unknown_fields_and_malformed_json",
    "resource_lifecycle::post_merge_sync_tests::archive_manifest_origin_tests::native_ordinary_archive_manifest_preserves_legacy_and_rejects_metadata_drift",
    "resource_lifecycle::post_merge_sync_tests::cleanup_recheck_binds_only_the_exact_current_retained_remote",
    "resource_lifecycle::post_merge_sync_tests::cleanup_recheck_checkpoint_reopens_the_bound_item_and_never_completes_from_advertisement",
    "resource_lifecycle::post_merge_sync_tests::cleanup_recheck_separates_missing_first_retained_receipt_from_blocked_local_binding",
    "resource_lifecycle::post_merge_sync_tests::archive_manifest_origin_tests::native_protected_archive_cannot_be_relabelled_as_origin_only",
    "resource_lifecycle::post_merge_sync_tests::github_v4_writer_binds_configured_project_and_exact_development_ref",
    "resource_lifecycle::post_merge_sync_tests::gitlab_finalization_recomputes_post_merge_signed_verification",
    "resource_lifecycle::post_merge_sync_tests::gitlab_finalization_requires_authorized_durable_evidence_at_the_work_item_writer",
    "resource_lifecycle::post_merge_sync_tests::gitlab_v4_writer_uses_configured_upstream_develop_without_widening_authority",
    "resource_lifecycle::post_merge_sync_tests::record_resource_finalization_accepts_tempdir_bound_schema_v3_history",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_absent_docs_rejects_page_at_actual_m1_first_parent",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_combined_absent_accepts_self_contained_lifecycle",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_combined_finish_semantics_rejects_resealed_artifacts",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_delegated_provider_base_mismatch_is_rejected_from_raw_bytes",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_layout_rejects_resealed_archive_tamper_foreign_paths_and_attempt_loss",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_layout_rejects_wrong_m1_parent_bindings_and_tampered_tree",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_same_green_finish_requires_valid_material",
    "resource_lifecycle::post_merge_sync_tests::schema_v3_separate_projected_accepts_complete_lifecycle",
    "resource_lifecycle::post_merge_sync_tests::schema_v4_deleted_head_revalidates_retained_remote_observation",
    "resource_lifecycle::post_merge_sync_tests::schema_v4_rejects_source_sync_observation_selector_role_swap",
    "resource_lifecycle::post_merge_sync_tests::synthetic_archive_manifest_rejects_identity_paths_and_close_boundary_tampering",
    "resource_lifecycle::post_merge_sync_tests::terminal_evidence::historical_first_projection_rejects_retry_or_non_admitted_preflight_without_writes",
    "resource_lifecycle::post_merge_sync_tests::terminal_evidence::signed_dispatch_stage_accepts_only_the_natively_attested_finish_artifact",
];

#[derive(Default)]
struct Case {
    failed: bool,
    block: bool,
    invalid: bool,
    records: u16,
    stack: Vec<u8>,
    last_ms: u32,
    unmatched: Option<u8>,
    last_closed: Option<u8>,
    site: Option<(u8, u32, u16)>,
    repeated_site: bool,
    fact: Option<(char, u8, Option<i32>)>,
    fact_record: Option<u16>,
    git_began: Option<u8>,
    complete: bool,
}

pub(crate) struct Observer {
    cases: [Case; 55],
    section: u8,
    current: Option<usize>,
    footer: bool,
}

impl Default for Observer {
    fn default() -> Self {
        Self {
            cases: std::array::from_fn(|_| Case::default()),
            section: 0,
            current: None,
            footer: false,
        }
    }
}

impl Observer {
    pub(crate) fn observe(&mut self, row: &str) {
        let row = row.trim_end_matches(['\r', '\n']);
        if row == "failures:" {
            self.section = self.section.saturating_add(1);
            self.current = None;
        } else if let Some(name) = row
            .strip_prefix("test ")
            .and_then(|x| x.strip_suffix(" ... FAILED"))
            .filter(|_| self.section == 0)
        {
            if let Some(index) = index(name) {
                let case = &mut self.cases[index];
                case.invalid |= case.failed;
                case.failed = true;
            }
        } else if row.starts_with("test result: ") {
            if self.footer || self.section != 2 || !row.starts_with("test result: FAILED.") {
                self.section = u8::MAX;
            }
            self.footer = true;
            self.current = None;
        } else if let Some(name) = row
            .strip_prefix("---- ")
            .and_then(|x| x.strip_suffix(" stdout ----"))
        {
            self.current = if self.section == 1 { index(name) } else { None };
            if let Some(index) = self.current {
                let case = &mut self.cases[index];
                case.invalid |= case.block || !case.failed;
                case.block = true;
            }
        } else if let Some(index) = self.current {
            let case = &mut self.cases[index];
            if let Some(fields) = row.strip_prefix(PREFIX) {
                case.record(index, fields);
            } else if let Some(fields) = row.strip_prefix("windows_library_fixture_fact_v2 ") {
                let Some((id, value)) = fields.split_once(' ') else {
                    case.invalid = true;
                    return;
                };
                let Some(fact) = parse_fact(value) else {
                    case.invalid = true;
                    return;
                };
                if id.parse::<usize>() != Ok(index + 1)
                    || case.complete
                    || case.fact_record == Some(case.records)
                    || !case.observe_fact(index, fact)
                {
                    case.invalid = true;
                    return;
                }
                case.fact_record = Some(case.records);
            } else if let Some(site) = panic_site(row, CASES[index]) {
                case.repeated_site |= case.site.replace(site).is_some();
            }
        }
    }

    pub(crate) fn complete(&self) -> impl Iterator<Item = Hint> + '_ {
        self.cases.iter().enumerate().filter_map(|(index, case)| {
            if !self.footer
                || self.section != 2
                || case.invalid
                || !case.failed
                || !case.complete
                || !case.stack.is_empty()
            {
                return None;
            }
            Some(Hint {
                case: u8::try_from(index + 1).ok()?,
                step: case.unmatched?,
                ms: case.last_ms,
                last: case.last_closed,
                site: if case.repeated_site { None } else { case.site },
                fact: case.fact,
            })
        })
    }
}

fn index(name: &str) -> Option<usize> {
    CASES.iter().position(|item| *item == name)
}

fn valid_step(value: u8) -> bool {
    matches!(value, 0..=4 | 13 | 15 | 25..=28 | 37..=46 | 60..=62 | 70..=91 | 110..=141 | 150..=177 | 179..=186 | 188..=202 | 204..=226 | 228..=234)
}

impl Case {
    fn observe_fact(&mut self, index: usize, (kind, id, exit): (char, u8, Option<i32>)) -> bool {
        match (index, kind) {
            (0..=3, 'g')
                if exit.is_none() && self.stack.last() == Some(&3) && self.git_began.is_none() =>
            {
                self.git_began = Some(id);
                self.fact = Some(('g', id, None));
            }
            (0..=3, 'G')
                if self.stack.last() == Some(&3)
                    && self.last_closed == Some(60)
                    && self.git_began == Some(id) =>
            {
                self.git_began = None;
                self.fact = Some(('g', id, exit));
            }
            (4..=23, 'v') if self.last_closed == Some(82) => self.fact = Some(('v', id, exit)),
            (24..=31, 'v') if self.last_closed == Some(135) => self.fact = Some(('v', id, exit)),
            (32..=54, 'v') if self.last_closed == Some(185) => self.fact = Some(('v', id, exit)),
            _ => return false,
        }
        true
    }

    fn record(&mut self, index: usize, row: &str) {
        let mut fields = row.split_ascii_whitespace();
        let (Some(case), Some(step), Some(edge), Some(ms), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            self.invalid = true;
            return;
        };
        let (Ok(case), Ok(step), Ok(ms)) =
            (case.parse::<usize>(), step.parse::<u8>(), ms.parse::<u32>())
        else {
            self.invalid = true;
            return;
        };
        if case != index + 1
            || !valid_step(step)
            || ms > 9_999_999
            || ms < self.last_ms
            || self.records == 512
            || self.complete
        {
            self.invalid = true;
            return;
        }
        self.records += 1;
        self.last_ms = ms;
        match edge {
            "in" if self.unmatched.is_none()
                && self.stack.len() < 16
                && (self.stack.is_empty() && self.records == 1 && step == 0
                    || !self.stack.is_empty() && step != 0) =>
            {
                self.stack.push(step)
            }
            "out" | "unwind" if self.stack.pop() == Some(step) => {
                if edge == "unwind" {
                    self.unmatched.get_or_insert(step);
                } else if self.unmatched.is_some() {
                    self.invalid = true;
                } else {
                    self.last_closed = Some(step);
                }
                self.complete = step == 0;
            }
            _ => self.invalid = true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hint {
    pub(crate) case: u8,
    pub(crate) step: u8,
    pub(crate) ms: u32,
    pub(crate) last: Option<u8>,
    pub(crate) site: Option<(u8, u32, u16)>,
    pub(crate) fact: Option<(char, u8, Option<i32>)>,
}

impl fmt::Display for Hint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = self
            .last
            .map_or_else(|| "-".to_owned(), |id| id.to_string());
        let site = self.site.map_or_else(
            || "-".to_owned(),
            |(file, line, col)| format!("{file}:{line}:{col}"),
        );
        let fact = self.fact.map_or_else(
            || "-".to_owned(),
            |(kind, id, rc)| {
                let rc = rc.map_or_else(|| "n".to_owned(), |code| code.to_string());
                format!("{kind}{id}:{rc}")
            },
        );
        write!(
            f,
            "{} {} {} {last} {site} {fact}",
            self.case, self.step, self.ms
        )
    }
}

fn panic_site(row: &str, expected: &str) -> Option<(u8, u32, u16)> {
    if row.len() > 512 {
        return None;
    }
    let (thread, tail) = row.strip_prefix("thread '")?.split_once("' (")?;
    if thread != expected {
        return None;
    }
    let (tid, tail) = tail.split_once(") panicked at ")?;
    if tid.parse::<u64>().is_err() {
        return None;
    }
    let mut parts = tail.strip_suffix(':')?.rsplitn(3, ':');
    let col: u16 = parts.next()?.parse().ok()?;
    let line: u32 = parts.next()?.parse().ok()?;
    let normalized = parts.next()?.replace('\\', "/");
    let path = normalized.strip_prefix("crates/cockpit-repository/src/")?;
    let file = match path {
        "contract_amendment/tests.rs" => 1,
        "lifecycle/cross_checkout_closeout_tests.rs" => 2,
        "resource_lifecycle/input_capture_tests.rs" => 3,
        "resource_lifecycle/tests/post_merge_sync_tests.rs" => 4,
        "resource_lifecycle/tests/post_merge_sync_tests/archive_manifest_origin_tests.rs" => 5,
        "resource_lifecycle/tests/post_merge_sync_tests/terminal_evidence.rs" => 6,
        _ => return None,
    };
    (line > 0 && line <= 99_999 && col > 0 && col <= 1000).then_some((file, line, col))
}

fn parse_fact(value: &str) -> Option<(char, u8, Option<i32>)> {
    let (command, exit) = value.split_once(':')?;
    let (kind, id) = command.split_at_checked(1)?;
    let id: u8 = id.parse().ok()?;
    let kind = match kind {
        "g" if id <= 11 => 'g',
        "G" if id <= 11 => 'G',
        "v" if id <= 2 => 'v',
        _ => return None,
    };
    let exit = if exit == "n" {
        None
    } else {
        Some(exit.parse().ok()?)
    };
    Some((kind, id, exit))
}
