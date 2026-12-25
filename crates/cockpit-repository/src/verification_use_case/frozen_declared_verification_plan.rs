use super::ordinary_route_metadata_rule::{
    ordinary_base_context_exact, ordinary_local_route_context_exact,
};
use super::{
    DeclaredVerificationCommandSet, DeclaredVerificationPreflightInput,
    DeclaredVerificationPurpose, ObserverError, RepositoryVerificationRequest,
    read_contract_document, snapshot_digest, state,
};
use crate::{RepositoryVerificationPlan, plan_repository_verification};
use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[path = "declared_verification_binding_rule.rs"]
mod declared_verification_binding_rule;
pub(super) use declared_verification_binding_rule::declared_inventory_admitted;
use declared_verification_binding_rule::{
    frozen_caller_exact, frozen_context_exact, frozen_contract_exact, frozen_node_matches,
    frozen_request_exact, frozen_runtime_exact,
};

macro_rules! native_frozen_equal {
    ($left:expr, $right:expr) => {
        ($left) == ($right)
    };
}

#[derive(Clone)]
struct DeclaredPlanBinding {
    root: PathBuf,
    work_item_id: String,
    contract_digest: Digest,
    contract_file_digest: Digest,
    snapshot_digest: Digest,
    route: crate::VerificationRoute,
    purpose: DeclaredVerificationPurpose,
    runtime: RuntimeContext,
    caller: Option<TaskAuthorizationCaller>,
    scope: Vec<String>,
    out_of_scope: Vec<String>,
}

impl DeclaredPlanBinding {
    fn contract_path(&self) -> PathBuf {
        self.root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", self.work_item_id))
    }

    fn require_contract_current(&self, root: &Path) -> Result<(), ObserverError> {
        let current_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        if current_root != self.root {
            return Err(state(
                &self.contract_path(),
                "verification_contract_binding_changed: repository identity changed",
            ));
        }
        let document = read_contract_document(&self.contract_path())?;
        if !frozen_contract_exact!(
            native_frozen_equal,
            &self.contract_digest,
            &document.digest,
            &self.contract_file_digest,
            &document.file_digest
        ) {
            return Err(state(
                &self.contract_path(),
                "verification_contract_binding_changed: exact Contract bytes changed",
            ));
        }
        Ok(())
    }

    fn require_workspace_source_current(&self) -> Result<(), ObserverError> {
        let observed = cockpit_git::GitRepository::discover(&self.root)
            .and_then(|git| git.snapshot())
            .map_err(|error| state(&self.root, error.to_string()))?;
        if snapshot_digest(&observed)? != self.snapshot_digest {
            return Err(state(
                &self.contract_path(),
                "verification_workspace_plan_stale: source identity changed",
            ));
        }
        Ok(())
    }
}

pub struct ActiveDeclaredPreflight {
    binding: DeclaredPlanBinding,
    raw_requests: Vec<RepositoryVerificationRequest>,
}

impl ActiveDeclaredPreflight {
    pub(super) fn mint(
        input: &DeclaredVerificationPreflightInput<'_>,
        declared: DeclaredVerificationCommandSet,
        accepted_contract_digest: &Digest,
        accepted_contract_file_digest: &Digest,
        requests: &[RepositoryVerificationRequest],
        scope: &[String],
        out_of_scope: &[String],
    ) -> Result<Self, ObserverError> {
        let root = fs::canonicalize(input.root).map_err(|source| ObserverError::Read {
            path: input.root.into(),
            source,
        })?;
        if !frozen_contract_exact!(
            native_frozen_equal,
            accepted_contract_digest,
            &declared.contract_digest,
            accepted_contract_file_digest,
            &declared.contract_file_digest
        ) {
            return Err(state(
                &declared.contract_path,
                "verification_contract_binding_changed: Contract changed during preflight",
            ));
        }
        let first = requests.first().ok_or_else(|| {
            state(
                &declared.contract_path,
                "empty ordinary verification inventory",
            )
        })?;
        let stage = cockpit_protocol::VerificationStage::parse(&first.stage)
            .map_err(|message| state(&declared.contract_path, message))?;
        let runtime_digest = input.runtime.runtime_digest.to_string();
        if requests.iter().any(|request| {
            !ordinary_local_route_context_exact!(
                request,
                &first.stage,
                "local",
                &runtime_digest,
                PartialEq::eq
            )
        }) {
            return Err(state(
                &declared.contract_path,
                "ordinary verification route or runtime identity differs from local execution",
            ));
        }
        let route = crate::resolve_verification_route(
            &root,
            input.work_item_id,
            stage,
            "local",
            input.snapshot,
        )?;
        if requests.iter().any(|request| {
            !ordinary_base_context_exact!(request, &route.base_revision, PartialEq::eq)
        }) {
            return Err(state(
                &declared.contract_path,
                "ordinary verification base revision differs from the authorized route",
            ));
        }
        let binding = DeclaredPlanBinding {
            root,
            work_item_id: input.work_item_id.into(),
            contract_digest: declared.contract_digest,
            contract_file_digest: declared.contract_file_digest,
            snapshot_digest: snapshot_digest(input.snapshot)?,
            route,
            purpose: input.purpose,
            runtime: input.runtime.clone(),
            caller: input.caller.cloned(),
            scope: scope.to_vec(),
            out_of_scope: out_of_scope.to_vec(),
        };
        binding.require_contract_current(&binding.root)?;
        Ok(Self {
            binding,
            raw_requests: requests.to_vec(),
        })
    }

    pub fn freeze(self) -> Result<FrozenDeclaredVerificationPlan, ObserverError> {
        self.binding.require_contract_current(&self.binding.root)?;
        let mut by_node = BTreeMap::new();
        let mut plans = Vec::with_capacity(self.raw_requests.len());
        let mut uses_workspace = false;
        for raw in &self.raw_requests {
            let plan = plan_repository_verification(&self.binding.root, raw)?;
            if plan.requests.is_empty() {
                return Err(state(
                    &self.binding.contract_path(),
                    "verification_command_not_declared: empty derived execution plan",
                ));
            }
            uses_workspace |= plan.coverage_manifest.is_some();
            for child in &plan.requests {
                let mut expected = raw.clone();
                expected.node_id = child.node_id.clone();
                expected.args = child.args.clone();
                if !frozen_node_matches!(
                    native_frozen_equal,
                    Some(&expected),
                    child,
                    child.work_item_id.as_deref(),
                    self.binding.work_item_id.as_str()
                ) || by_node
                    .insert(child.node_id.clone(), child.clone())
                    .is_some()
                {
                    return Err(state(
                        &self.binding.contract_path(),
                        "verification_command_not_declared: inconsistent or duplicate derived execution node",
                    ));
                }
            }
            plans.push(plan);
        }
        self.binding.require_contract_current(&self.binding.root)?;
        if uses_workspace {
            self.binding.require_workspace_source_current()?;
        }
        let mut executables = BTreeMap::new();
        if self.binding.purpose == DeclaredVerificationPurpose::Execute {
            for request in by_node.values() {
                if !executables.contains_key(&request.program) {
                    let identity = crate::execution_context::resolved_executable_identity(
                        &self.binding.root,
                        &request.program,
                    )
                    .ok_or_else(|| {
                        state(
                            &self.binding.contract_path(),
                            "verification_executable_identity_unavailable",
                        )
                    })?;
                    executables.insert(request.program.clone(), std::sync::Arc::new(identity));
                }
                if executables
                    .get(&request.program)
                    .and_then(|identity| identity.execution(&request.args))
                    .is_none()
                {
                    return Err(state(
                        &self.binding.contract_path(),
                        "verification_executable_execution_tuple_unavailable",
                    ));
                }
            }
        }
        Ok(FrozenDeclaredVerificationPlan {
            binding: self.binding,
            plans,
            by_node,
            executables,
            uses_workspace,
        })
    }
}

pub struct FrozenDeclaredVerificationPlan {
    binding: DeclaredPlanBinding,
    plans: Vec<RepositoryVerificationPlan>,
    by_node: BTreeMap<String, RepositoryVerificationRequest>,
    executables:
        BTreeMap<String, std::sync::Arc<crate::execution_context::ResolvedExecutableIdentity>>,
    uses_workspace: bool,
}

impl FrozenDeclaredVerificationPlan {
    pub(crate) fn require_initial_snapshot(
        &self,
        root: &Path,
        snapshot: &cockpit_git::RepositorySnapshot,
    ) -> Result<(), ObserverError> {
        self.binding.require_contract_current(root)?;
        if snapshot_digest(snapshot)? != self.binding.snapshot_digest {
            return Err(state(root, "ordinary initial source binding changed"));
        }
        Ok(())
    }

    pub(crate) fn require_route_current(
        &self,
        root: &Path,
        initial: &cockpit_git::RepositorySnapshot,
    ) -> Result<(), ObserverError> {
        self.require_initial_snapshot(root, initial)?;
        let current = crate::resolve_verification_route(
            root,
            &self.binding.work_item_id,
            self.binding.route.stage,
            "local",
            initial,
        )?;
        if current != self.binding.route {
            return Err(state(root, "ordinary verification route changed"));
        }
        Ok(())
    }

    pub fn project_ordinary_plan_receipt(
        &self,
        receipt: &cockpit_verification::VerificationReceipt,
        final_snapshot: &cockpit_git::RepositorySnapshot,
    ) -> Result<cockpit_verification::VerificationPlanReceipt, ObserverError> {
        let route = &self.binding.route;
        let mut projected = cockpit_verification::VerificationPlanReceipt::new(
            route.stage,
            route.actual_tier,
            route.actual_tier,
            route.actual_assurance,
            route
                .policy_plan
                .as_ref()
                .map(|plan| plan.escalation_reasons.clone())
                .unwrap_or_else(|| vec!["cli_route_stage_explicit".into()]),
            Vec::new(),
        )
        .map_err(|message| state(&self.binding.root, message))?;
        projected.work_item_id = Some(route.work_item_id.clone());
        projected.repository_id = Some(crate::repository_id(&self.binding.root).to_string());
        projected.repository_snapshot_digest = Some(snapshot_digest(final_snapshot)?.to_string());
        projected.base_revision = route.base_revision.clone();
        projected.affected_paths = route.affected_paths.clone();
        projected.dependency_confidence = Some(route.dependency_confidence);
        if let Some(plan) = &route.policy_plan {
            projected.required_tier = Some(plan.requirement.required_tier);
            projected.required_assurance = Some(plan.requirement.required_assurance);
            projected.policy_refs = plan.requirement.policy_refs.clone();
        }
        let manifests = self
            .plans
            .iter()
            .filter_map(|plan| plan.coverage_manifest.as_ref())
            .collect::<Vec<_>>();
        let workspace_test = manifests
            .iter()
            .copied()
            .filter(|manifest| {
                manifest.source_program == "cargo"
                    && manifest
                        .source_args
                        .first()
                        .is_some_and(|arg| arg == "test")
                    && manifest.source_args.iter().any(|arg| arg == "--workspace")
                    && manifest.source_args[1..].iter().all(|arg| {
                        matches!(
                            arg.as_str(),
                            "--workspace"
                                | "--locked"
                                | "--all-features"
                                | "--all-targets"
                                | "--quiet"
                        )
                    })
            })
            .collect::<Vec<_>>();
        projected.coverage_manifest = if let [unique] = workspace_test.as_slice() {
            Some((*unique).clone())
        } else {
            manifests.first().map(|first| (*first).clone())
        };
        projected.executed_nodes = receipt
            .results
            .iter()
            .filter(|result| !result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        projected.reused_nodes = receipt
            .results
            .iter()
            .filter(|result| result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        projected.execution_elapsed_ms = receipt.execution_elapsed_ms;
        projected.planning_elapsed_ms = receipt.planning_elapsed_ms;
        projected.saved_executions = receipt.nodes_reused;
        projected.timeout_seconds = receipt.timeout_seconds;
        Ok(projected)
    }

    pub fn plans(&self) -> &[RepositoryVerificationPlan] {
        &self.plans
    }

    pub fn require_current_node(
        &self,
        root: &Path,
        request: &RepositoryVerificationRequest,
        runtime: &RuntimeContext,
        caller: Option<&TaskAuthorizationCaller>,
    ) -> Result<(), ObserverError> {
        if !frozen_context_exact!(
            native_frozen_equal,
            self.binding.purpose,
            DeclaredVerificationPurpose::Execute,
            &self.binding.runtime,
            runtime,
            self.binding.caller.as_ref(),
            caller
        ) || !frozen_node_matches!(
            native_frozen_equal,
            self.by_node.get(&request.node_id),
            request,
            request.work_item_id.as_deref(),
            self.binding.work_item_id.as_str()
        ) {
            return Err(state(
                &self.binding.contract_path(),
                "verification_command_not_declared: request does not match frozen execution inventory",
            ));
        }
        self.binding.require_contract_current(root)?;
        if self.uses_workspace {
            self.binding.require_workspace_source_current()?;
        }
        Ok(())
    }

    pub(crate) fn node_permit(
        &self,
        root: &Path,
        request: &RepositoryVerificationRequest,
        runtime: &RuntimeContext,
        caller: Option<&TaskAuthorizationCaller>,
    ) -> Result<FrozenDeclaredExecutionNode, ObserverError> {
        self.require_current_node(root, request, runtime, caller)?;
        let executable = self
            .executables
            .get(&request.program)
            .cloned()
            .ok_or_else(|| {
                state(
                    &self.binding.contract_path(),
                    "verification_executable_identity_unavailable",
                )
            })?;
        Ok(FrozenDeclaredExecutionNode {
            binding: self.binding.clone(),
            request: request.clone(),
            executable,
            uses_workspace: self.uses_workspace,
        })
    }
}

#[derive(Clone)]
pub(crate) struct FrozenDeclaredExecutionNode {
    binding: DeclaredPlanBinding,
    request: RepositoryVerificationRequest,
    executable: std::sync::Arc<crate::execution_context::ResolvedExecutableIdentity>,
    uses_workspace: bool,
}

impl FrozenDeclaredExecutionNode {
    pub(crate) fn executable_identity(
        &self,
    ) -> &std::sync::Arc<crate::execution_context::ResolvedExecutableIdentity> {
        &self.executable
    }
    pub(crate) fn allows_observed_path(&self, path: &str) -> bool {
        crate::declared_scope_allows_path(&self.binding.scope, &self.binding.out_of_scope, path)
    }
    pub(crate) fn require_current(
        &self,
        root: &Path,
        request: &RepositoryVerificationRequest,
    ) -> Result<(), ObserverError> {
        if !frozen_node_matches!(
            native_frozen_equal,
            Some(&self.request),
            request,
            request.work_item_id.as_deref(),
            self.binding.work_item_id.as_str()
        ) {
            return Err(state(
                &self.binding.contract_path(),
                "verification_command_not_declared: execution node identity changed",
            ));
        }
        self.binding.require_contract_current(root)?;
        if self.uses_workspace {
            self.binding.require_workspace_source_current()?;
        }
        Ok(())
    }
}
