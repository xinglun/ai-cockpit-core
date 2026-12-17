use super::*;
use std::ffi::OsStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Effect {
    DisplayOnly,
    BlockedReadOnly,
    MayExecuteOrWrite,
    RecoveryOrWrite,
    SupervisedExecution,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GateDisposition {
    NoWorkflowMutation,
    BoundaryEvidencePending,
    RelatedGate(&'static str),
}

use Effect::*;
use GateDisposition::*;

macro_rules! entries {
    ($($variant:ident => $name:pat, $effect:ident, $gate:expr;)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(super) enum Entry {
            $($variant,)*
        }

        fn registered(name: &str) -> Option<(Entry, Effect, GateDisposition)> {
            match name {
                $($name => Some((Entry::$variant, $effect, $gate)),)*
                _ => None,
            }
        }
    };
}

entries! {
    PublicCliReference => cockpit_cli::PUBLIC_CLI_REFERENCE_COMMAND, DisplayOnly, NoWorkflowMutation;
    RefreshLocalCleanupDiscovery => LOCAL_CLEANUP_DISCOVERY, RecoveryOrWrite, RelatedGate("ci_hci_start_cleanup_cli_checkpoint");
    NoWarnings => "__no-warnings", MayExecuteOrWrite, BoundaryEvidencePending;
    WorkspacePackageSelection => "__workspace-package-selection", MayExecuteOrWrite, BoundaryEvidencePending;
    WorkspacePackageTests => "__workspace-package-tests", SupervisedExecution, BoundaryEvidencePending;
    WindowsSuiteAggregate => "__windows-suite-aggregate", MayExecuteOrWrite, BoundaryEvidencePending;
    ParityStatusRegression => parity_fixture_documents::RUN_FIXED_REGRESSION, MayExecuteOrWrite, BoundaryEvidencePending;
    PendingParityRegistrySchema => pending_parity_registry::COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    PendingParityFixtureRows => "__pending-parity-fixture-rows", MayExecuteOrWrite, BoundaryEvidencePending;
    HistoricalCognitiveBenefit => historical_applicability::COGNITIVE_COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    VerifyHistoricalUnavailable => historical_gate_receipt::VERIFY_COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    ReferenceInventory => reference_inventory_gate::COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    HostedWorktreeCleanup => "__hosted-worktree-cleanup", RecoveryOrWrite, BoundaryEvidencePending;
    HostedWorktreePrepare => "__hosted-worktree-prepare", RecoveryOrWrite, BoundaryEvidencePending;
    HostedRuntimeCommand => hosted_runtime_command::COMMAND, SupervisedExecution, BoundaryEvidencePending;
    HostedRuntimeArtifacts => hosted_runtime_artifacts::COMMAND, RecoveryOrWrite, BoundaryEvidencePending;
    HostedTaskAuthorizationBootstrap => hosted_runtime_orchestrator::BOOTSTRAP_COMMAND, BlockedReadOnly, NoWorkflowMutation;
    HostedRuntimeVerification => hosted_runtime_orchestrator::COMMAND, SupervisedExecution, BoundaryEvidencePending;
    RepositoryGateExecute => "__repository-gate-execute", SupervisedExecution, BoundaryEvidencePending;
    GovernanceIntegritySourceOnly => "__governance-integrity-source-only", MayExecuteOrWrite, BoundaryEvidencePending;
    DevelopmentImpact => "__development-impact", MayExecuteOrWrite, BoundaryEvidencePending;
    PreviewSelectedReleaseBinding => "__preview-selected-release-binding", MayExecuteOrWrite, BoundaryEvidencePending;
    StagePlatformRelease => "__stage-platform-release", RecoveryOrWrite, BoundaryEvidencePending;
    ResolveWorkItem => "__resolve-work-item", MayExecuteOrWrite, BoundaryEvidencePending;
    ReleaseSourceQualityPreflight => "__release-source-quality-preflight", MayExecuteOrWrite, BoundaryEvidencePending;
    ReleaseTestsSourceDiagnostic => "__release-tests-source-diagnostic", SupervisedExecution, BoundaryEvidencePending;
    ExportWorkflowReleasePlan => "__export-workflow-release-plan", MayExecuteOrWrite, BoundaryEvidencePending;
    WriteReleaseLifecycleHandoff => "__write-release-lifecycle-handoff", RecoveryOrWrite, BoundaryEvidencePending;
    SelectHistoricalGateRunner => "__select-historical-gate-runner", MayExecuteOrWrite, BoundaryEvidencePending;
    ReleaseSourceProviderPreflight => "__release-source-provider-preflight", MayExecuteOrWrite, BoundaryEvidencePending;
    ResolveReleasePlan => "__resolve-release-plan", MayExecuteOrWrite, BoundaryEvidencePending;
    VerifyReleaseTransition => release_transition::COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    ReleasePlanFromFields => "__release-plan-from-fields", MayExecuteOrWrite, BoundaryEvidencePending;
    ProvisionDependencyAudit => "__provision-dependency-audit", RecoveryOrWrite, BoundaryEvidencePending;
    DependencyAudit => "__dependency-audit", SupervisedExecution, BoundaryEvidencePending;
    CandidateArchiveTransition => "__candidate-archive-transition", MayExecuteOrWrite, BoundaryEvidencePending;
    RuntimeShadowPolicyCommand => "__runtime-shadow-policy-command", MayExecuteOrWrite, BoundaryEvidencePending;
    CandidatePreflight => "__candidate-preflight", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryGateInventory => "__repository-gate-inventory", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryGateReport => "__repository-gate-report", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryPrechecks => "__repository-prechecks", MayExecuteOrWrite, BoundaryEvidencePending;
    SourceRepositoryPrechecks => "__source-repository-prechecks", MayExecuteOrWrite, BoundaryEvidencePending;
    VerifyManaged => managed_verification::COMMAND_NAME, SupervisedExecution, BoundaryEvidencePending;
    ManagedWorkItemVerification => "__managed-work-item-verification", SupervisedExecution, BoundaryEvidencePending;
    RepositoryPrecheckVersionConsistency => "__repository-precheck-version-consistency", MayExecuteOrWrite, BoundaryEvidencePending;
    CiQualityRoute => "__ci-quality-route", MayExecuteOrWrite, BoundaryEvidencePending;
    FirstPartyScriptPolicy => "__first-party-script-policy", MayExecuteOrWrite, BoundaryEvidencePending;
    ReferenceSourcePolicy => "__reference-source-policy", MayExecuteOrWrite, BoundaryEvidencePending;
    ReferenceSourcePolicyRegression => "__reference-source-policy-regression", MayExecuteOrWrite, BoundaryEvidencePending;
    DocumentationStatus => "__documentation-status", MayExecuteOrWrite, BoundaryEvidencePending;
    DocumentationAcceptance => "__documentation-acceptance", MayExecuteOrWrite, BoundaryEvidencePending;
    DocumentationAcceptanceRuntime => "__documentation-acceptance-runtime", MayExecuteOrWrite, BoundaryEvidencePending;
    DocumentationReader => "__documentation-reader", MayExecuteOrWrite, BoundaryEvidencePending;
    CoordinationCliHelpAcceptance => public_help::COORDINATION_ACCEPTANCE_COMMAND, MayExecuteOrWrite, BoundaryEvidencePending;
    GettingStartedSemantic => "__getting-started-semantic", MayExecuteOrWrite, BoundaryEvidencePending;
    ReferenceExampleCommands => "__reference-example-commands", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryPrecheckDocBudget => "__repository-precheck-doc-budget", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryPrecheckActionRuntime => "__repository-precheck-action-runtime", MayExecuteOrWrite, BoundaryEvidencePending;
    RepositoryPrecheckActionRuntimeRegression => "__repository-precheck-action-runtime-regression", MayExecuteOrWrite, BoundaryEvidencePending;
    WorkflowSourceFacts => "__workflow-source-facts", MayExecuteOrWrite, BoundaryEvidencePending;
    WorkflowStaticPolicy => "__workflow-static-policy", MayExecuteOrWrite, BoundaryEvidencePending;
    ProcessObserverTestRunner => "__process-observer-test-runner", SupervisedExecution, BoundaryEvidencePending;
    VerificationSupervisor => "__verification-supervisor", SupervisedExecution, BoundaryEvidencePending;
    CompositionSupervisor => "__composition-supervisor", SupervisedExecution, BoundaryEvidencePending;
}

pub(super) fn admit(first: Option<&OsStr>) -> Result<Option<Entry>, ()> {
    let Some(first) = first else { return Ok(None) };
    if let Some((entry, effect, gate)) = first.to_str().and_then(registered) {
        return match (effect, gate) {
            (DisplayOnly | BlockedReadOnly, NoWorkflowMutation)
            | (
                MayExecuteOrWrite | RecoveryOrWrite | SupervisedExecution,
                BoundaryEvidencePending | RelatedGate(_),
            ) => Ok(Some(entry)),
            _ => Err(()),
        };
    }
    if first.as_encoded_bytes().starts_with(b"__") {
        return Err(());
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_clap_admission_separates_native_supervision_and_unregistered_names() {
        assert_eq!(
            registered("__verification-supervisor"),
            Some((
                Entry::VerificationSupervisor,
                SupervisedExecution,
                BoundaryEvidencePending
            ))
        );
        assert_eq!(
            registered("__composition-supervisor"),
            Some((
                Entry::CompositionSupervisor,
                SupervisedExecution,
                BoundaryEvidencePending
            ))
        );
        assert_eq!(
            registered(LOCAL_CLEANUP_DISCOVERY),
            Some((
                Entry::RefreshLocalCleanupDiscovery,
                RecoveryOrWrite,
                RelatedGate("ci_hci_start_cleanup_cli_checkpoint")
            ))
        );
        assert_eq!(admit(Some(OsStr::new("__not-enrolled"))), Err(()));
        assert_eq!(admit(Some(OsStr::new("work-item"))), Ok(None));
        assert_eq!(admit(None), Ok(None));
    }
}
