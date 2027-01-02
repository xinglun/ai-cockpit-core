---
author: Ray
title: "Collaboration invariant coverage"
description: "Maps the ten collaboration-language semantic invariants to existing automated test coverage, citing exact test files and functions and stating remaining boundaries precisely."
audience: [maintainer, reviewer, contributor]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Collaboration invariant coverage

The ten semantic invariants in the [collaboration language contract](collaboration-language-contract.md) are mapped below to the automated tests that exercise them.

## Coverage table

| # | Invariant | Automated today? | Test(s) | What it asserts |
| --- | --- | --- | --- | --- |
| 1 | Verification pass != full acceptance/merge authorization | **Yes (bounded)** | `crates/cockpit-cli/tests/outcome_handoff.rs::default_lifecycle_commands_emit_localized_handoffs_without_changing_stdout_json` | Drives one Work Item through `finish`, `archive` and `close`, asserting that the localized handoff at each of the three steps opens with the green declared-verification result and lists unknowns, human decisions, and the next action. A recorded `Deleted` finalization between `archive` and `close` is a fixture step, not a separately asserted handoff. `close` is given an explicit `--human-decision` and shows the recorded decision. It does not assert that a missing decision is refused or that a merge is authorized. |
| 2 | Empty record != no risk | **Yes** | `crates/cockpit-repository/tests/outcome_report.rs::human_renderer_does_not_infer_risk_absence_or_test_strength_from_empty_fields` | Renders an Outcome with empty risk/test-weakening sections and asserts the human text never states "no risk found" or an equivalent positive claim from the absence of data. |
| 3 | Unknown fact not completed by presentation layer | **Yes (partial)** | `crates/cockpit-core/tests/adversarial_v2.rs::multilingual_adversarial_corpus_binds_wording_as_data` | Runs `tests/adversarial/manifest.json`'s semantic cases through `evaluate()` and asserts the evaluated fact is bound to case data, not to phrasing. Covers unknown-handling only for the specific adversarial phrasings already present in the manifest, not exhaustively. |
| 4 | Historical record cannot become current pass/fail without basis | **Yes** | `crates/cockpit-repository/tests/outcome_report.rs::human_renderer_preserves_historical_and_superseded_distinctions`, `::archived_report_tamper_is_red_and_not_reprojected_as_verified` | Asserts a `runtime_historical` record keeps its historical wording (never "Repair the missing evidence" phrasing meant for a current failure) and that a tampered archived report renders red rather than being silently reprojected as verified. |
| 5 | Same fact consistent across CLI/MCP/summary/report | **Yes** | `crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs::cli_subprocess_and_mcp_handler_agree_on_the_same_outcome` | Spawns the real `ai-cockpit` CLI binary as a subprocess for the CLI side and calls `cockpit_mcp::handle_request_for_repo()` in-process for the MCP side against the identical repository fixture and Work Item. It asserts exact equality for machine `OutcomeV2` and semantic equality for human reason, unknown, authorization, and consequence lines in English, Simplified Chinese, and Japanese handoffs. |
| 6 | Language change does not alter facts/authorization/consequences | **Yes (bounded)** | `crates/cockpit-cli/tests/outcome_handoff.rs::default_lifecycle_commands_emit_localized_handoffs_without_changing_stdout_json`; `crates/cockpit-core/tests/adversarial_v2.rs::multilingual_adversarial_corpus_binds_wording_as_data` | The CLI test gives each language (`en`/`zh-CN`/`ja`) its own Work Item fixture, passes `--language` to the lifecycle commands of the real binary with `AI_COCKPIT_LANGUAGE` set to a different fallback value, and asserts fields of each stdout JSON result and the localized stderr handoff. It does not compare stdout across languages. The adversarial corpus test additionally checks declared wording variants in each language per semantic case evaluate identically. |
| 7 | Displayed next step matches current Runtime state/policy | **Yes (bounded)** |`crates/cockpit-repository/tests/scenario_matrix_next_action.rs` ; `crates/cockpit-cli/tests/collaboration_consistency.rs::displayed_option_state_and_runtime_transition_stay_consistent_through_resume`; `::interrupted_verification_holds_unconfirmed_owned_custody_without_redispatch` | The repository test binds displayed next actions to observed scenarios. The CLI tests cover two distinct paths: an offered human decision admits checkpoint and fresh verification; interruption with unconfirmed ownership of the prior process holds verification without redispatch or a pass receipt. Coverage is intentionally bounded. |
| 8 | Authorization applicability is rule-and-record based across session switches | **Yes (bounded)** | `crates/cockpit-repository/tests/preflight_review.rs::bounded_human_review_survives_snapshot_refresh_but_not_contract_change`; `::exact_local_review_correction_requires_a_fresh_receipt`; `crates/cockpit-cli/tests/collaboration_handoff.rs::new_agent_reconstructs_handoff_from_runtime_records_without_conversation_history` | The preflight tests distinguish authorization from verification freshness: an in-scope snapshot refresh preserves bounded authorization but requires fresh verification, a Contract change requires a new decision, and a corrected receipt cannot authorize a checkpoint. The handoff reconstruction derives `applicable` from declared authority plus preflight, fresh evidence, and governance-control records, so reading an authority field alone cannot prove applicability. Coverage does not simulate every possible caller-identity transition. |
| 9 | Every human-decision question names subject/impact/recovery condition | **Yes** | `crates/cockpit-repository/tests/contract_preflight.rs::assert_human_decision_request_is_complete`, exercised by `::scaffold_preflight_is_not_ready_and_records_human_review_requirements` and `::high_risk_scenario_coverage_stops_at_preflight_for_human_review` | Asserts `what_happened`, `why_it_matters`, `question`, `resume_condition`, `options`, `recommended_option`, and `recommendation_reason` are all non-empty, that `recommended_option` names one of the offered options, and that every option's `id`/`label`/`effect` are non-empty — checked against two independently-triggered real `needs_human_confirmation` scenarios. |
| 10 | Summary may omit detail but not a blocker/key-unknown/required decision | **Yes** | `crates/cockpit-repository/src/outcome_render/render_tests.rs::human_renderer_preserves_blockers_and_unknowns_in_summary`; `crates/cockpit-repository/tests/outcome_report.rs::default_summary_is_four_part_and_full_view_retains_audit_sections` | Directly asserts that populated acceptance/intent blockers, failed gate, recovery condition, and unknown benefit remain in the summary; the integration test asserts the human next step on the summary's second line, the summary section headings, and that the full view contains Problems found and Evidence. |

## Reading this table

- **Yes** means an existing, passing test in this repository's own suite
  already enforces the invariant as stated, and this page cites the exact
  function.
- **Partial** means real coverage exists but does not reach every case the
  invariant states (see the note in that row).
- **Yes (bounded)** (invariants 1, 6, 7 and 8) means the cited tests exercise
  specific named paths of the invariant; they do not cover every state, option,
  or caller identity.

## Remaining boundaries

Invariant 7 no longer has a named zero-coverage gap: The repository and CLI tests provide
bounded executable checks tied to observed Runtime states. The registry binds the
scenario IDs to an executable check registry, adds human-semantic parity,
finalization-action classification, bounded Outcome assembly checks, and staged
Runtime diagnostics. Unsupported child-process counts remain unavailable, not
estimated. None of these checks is a universal oracle for every state, option,
or caller identity combination.
