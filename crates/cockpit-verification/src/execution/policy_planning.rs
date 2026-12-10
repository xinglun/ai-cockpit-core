use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationNodeKind {
    Protected,
    Reusable,
    External,
    ProjectCommand,
    Governance,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationNode {
    pub id: String,
    pub kind: VerificationNodeKind,
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationPlan {
    pub node_ids: Vec<String>,
    pub max_workers: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyPlannerInput {
    pub operation: String,
    pub stage: String,
    pub protected_gate: Option<String>,
    pub policies: Vec<cockpit_protocol::GovernancePolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyVerificationPlan {
    pub schema_version: u32,
    pub operation: String,
    pub stage: String,
    pub requirement: cockpit_protocol::VerificationRequirement,
    pub source_policy_ids: Vec<String>,
    pub escalation_reasons: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyPlannerError {
    #[error("policy planner requires at least one ordered policy layer")]
    NoPolicies,
    #[error("policy layer {0} has an empty policy id")]
    EmptyPolicyId(String),
    #[error("policy layer {0} is missing a rule for operation {1}")]
    OperationRuleMissing(String, String),
    #[error("policy {0} has no verification requirement for operation {1}")]
    VerificationRequirementMissing(String, String),
    #[error("policy {0} verification requirement is not traceable to its policy id")]
    PolicyReferenceMissing(String),
    #[error("policy {0} verification requirement does not reference stage {1}")]
    StageReferenceMissing(String, String),
    #[error("policy {0} verification requirement does not reference protected gate {1}")]
    GateReferenceMissing(String, String),
    #[error("invalid verification requirement in policy {0}: {1}")]
    InvalidRequirement(String, String),
    #[error("policy merge failed: {0}")]
    PolicyMerge(String),
}

pub const POLICY_PLANNER_SCHEMA_VERSION: u32 = 1;

pub fn plan_policy_requirement(
    input: &PolicyPlannerInput,
) -> Result<PolicyVerificationPlan, PolicyPlannerError> {
    if input.policies.is_empty() {
        return Err(PolicyPlannerError::NoPolicies);
    }
    cockpit_protocol::VerificationStage::parse(&input.stage)
        .map_err(|error| PolicyPlannerError::InvalidRequirement("route".into(), error))?;
    let policy_refs = input.policies.iter().collect::<Vec<_>>();
    for policy in &input.policies {
        if policy.policy_id.trim().is_empty() {
            return Err(PolicyPlannerError::EmptyPolicyId(format!(
                "{:?}",
                policy.layer
            )));
        }
        let rule = policy
            .rules
            .iter()
            .find(|rule| rule.operation == input.operation)
            .ok_or_else(|| {
                PolicyPlannerError::OperationRuleMissing(
                    policy.policy_id.clone(),
                    input.operation.clone(),
                )
            })?;
        let requirement = rule.verification_requirement.as_ref().ok_or_else(|| {
            PolicyPlannerError::VerificationRequirementMissing(
                policy.policy_id.clone(),
                input.operation.clone(),
            )
        })?;
        requirement.validate().map_err(|error| {
            PolicyPlannerError::InvalidRequirement(policy.policy_id.clone(), error)
        })?;
        let policy_id_is_referenced = requirement.policy_refs.iter().any(|reference| {
            reference == &policy.policy_id
                || reference == &format!("policy:{}", policy.policy_id)
                || policy
                    .policy_id
                    .strip_prefix("effective:")
                    .is_some_and(|ids| ids.split(':').any(|id| reference == id))
        });
        if !policy_id_is_referenced {
            return Err(PolicyPlannerError::PolicyReferenceMissing(
                policy.policy_id.clone(),
            ));
        }
        if !requirement
            .stage_refs
            .iter()
            .any(|reference| reference == &input.stage)
        {
            return Err(PolicyPlannerError::StageReferenceMissing(
                policy.policy_id.clone(),
                input.stage.clone(),
            ));
        }
        if let Some(gate) = &input.protected_gate
            && !requirement
                .gate_refs
                .iter()
                .any(|reference| reference == gate)
        {
            return Err(PolicyPlannerError::GateReferenceMissing(
                policy.policy_id.clone(),
                gate.clone(),
            ));
        }
    }
    let effective = cockpit_protocol::merge_policy_layers(&policy_refs)
        .map_err(|error| PolicyPlannerError::PolicyMerge(error.to_string()))?;
    let requirement = effective
        .rules
        .iter()
        .find(|rule| rule.operation == input.operation)
        .and_then(|rule| rule.verification_requirement.clone())
        .ok_or_else(|| {
            PolicyPlannerError::VerificationRequirementMissing(
                effective.policy_id.clone(),
                input.operation.clone(),
            )
        })?;
    let escalation_reasons = input
        .policies
        .iter()
        .filter_map(|policy| {
            policy
                .rules
                .iter()
                .find(|rule| rule.operation == input.operation)
                .and_then(|rule| rule.verification_requirement.as_ref())
                .map(|requirement| format!("{}: {}", policy.policy_id, requirement.reason))
        })
        .collect();
    Ok(PolicyVerificationPlan {
        schema_version: POLICY_PLANNER_SCHEMA_VERSION,
        operation: input.operation.clone(),
        stage: input.stage.clone(),
        requirement,
        source_policy_ids: input
            .policies
            .iter()
            .map(|policy| policy.policy_id.clone())
            .collect(),
        escalation_reasons,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentScenarioRouteInput {
    pub intent: String,
    pub scenarios: Vec<String>,
    pub required_scenarios: Vec<String>,
    pub operation: String,
    pub stage: String,
    pub high_risk: bool,
    pub policy_plan: PolicyVerificationPlan,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IntentScenarioRoute {
    pub schema_version: u32,
    pub operation: String,
    pub stage: String,
    pub intent_present: bool,
    pub scenario_ids: Vec<String>,
    pub high_risk: bool,
    pub requirement: cockpit_protocol::VerificationRequirement,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IntentScenarioRouteError {
    #[error("contract intent is missing")]
    IntentMissing,
    #[error("required scenario is missing: {0}")]
    RequiredScenarioMissing(String),
    #[error("policy planner operation does not match route operation")]
    OperationMismatch,
    #[error("policy planner stage does not match route stage")]
    StageMismatch,
    #[error("policy requirement is not bound to route stage")]
    RequirementStageUnbound,
}

pub fn bind_intent_scenario_route(
    input: &IntentScenarioRouteInput,
) -> Result<IntentScenarioRoute, IntentScenarioRouteError> {
    if input.intent.trim().is_empty() {
        return Err(IntentScenarioRouteError::IntentMissing);
    }
    for required in &input.required_scenarios {
        if !input.scenarios.iter().any(|scenario| scenario == required) {
            return Err(IntentScenarioRouteError::RequiredScenarioMissing(
                required.clone(),
            ));
        }
    }
    if input.operation != input.policy_plan.operation {
        return Err(IntentScenarioRouteError::OperationMismatch);
    }
    if input.stage != input.policy_plan.stage {
        return Err(IntentScenarioRouteError::StageMismatch);
    }
    if !input
        .policy_plan
        .requirement
        .stage_refs
        .iter()
        .any(|stage| stage == &input.stage)
    {
        return Err(IntentScenarioRouteError::RequirementStageUnbound);
    }
    Ok(IntentScenarioRoute {
        schema_version: 1,
        operation: input.operation.clone(),
        stage: input.stage.clone(),
        intent_present: true,
        scenario_ids: input.scenarios.clone(),
        high_risk: input.high_risk,
        requirement: input.policy_plan.requirement.clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationResult {
    pub node_id: String,
    pub passed: bool,
    pub reused: bool,
    pub protected: bool,
    pub action: PlannedAction,
    pub state: PlannedState,
    pub reason: String,
    pub receipt_id: Option<String>,
    pub output_digest: Option<String>,
    pub output_truncated: bool,
    pub timed_out: bool,
    pub satisfied_by: PlannedSatisfaction,
}

impl VerificationNode {
    pub fn new(id: &str, kind: VerificationNodeKind, dependencies: Vec<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            dependencies,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct VerificationGraph {
    pub(super) nodes: BTreeMap<String, VerificationNode>,
    pub(super) dependency_confidence: DependencyConfidence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyConfidence {
    #[default]
    Complete,
    Partial,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AffectedVerificationPlan {
    pub schema_version: u32,
    pub confidence: DependencyConfidence,
    pub candidate_tier: cockpit_protocol::VerificationTier,
    pub affected_node_ids: Vec<String>,
    pub escalated_node_ids: Vec<String>,
    pub escalated_tier: Option<cockpit_protocol::VerificationTier>,
    pub unknowns: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AffectedVerificationError {
    #[error(transparent)]
    InvalidGraph(#[from] GraphError),
    #[error("changed verification node is not present in the dependency graph: {0}")]
    ChangedNodeMissing(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("duplicate verification node {0}")]
    Duplicate(String),
    #[error("unknown verification dependency {0}")]
    UnknownDependency(String),
    #[error("verification graph contains a cycle")]
    Cycle,
}

impl VerificationGraph {
    pub fn set_dependency_confidence(&mut self, confidence: DependencyConfidence) {
        self.dependency_confidence = confidence;
    }

    pub fn dependency_confidence(&self) -> DependencyConfidence {
        self.dependency_confidence
    }

    pub fn add(&mut self, node: VerificationNode) -> Result<(), GraphError> {
        if self.nodes.contains_key(&node.id) {
            return Err(GraphError::Duplicate(node.id));
        }
        self.nodes.insert(node.id.clone(), node);
        Ok(())
    }

    pub fn plan(&self) -> Result<Vec<String>, GraphError> {
        let mut indegree = self
            .nodes
            .iter()
            .map(|(id, node)| (id.clone(), node.dependencies.len()))
            .collect::<BTreeMap<_, _>>();
        let mut reverse: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for node in self.nodes.values() {
            for dependency in &node.dependencies {
                if !self.nodes.contains_key(dependency) {
                    return Err(GraphError::UnknownDependency(dependency.clone()));
                }
                reverse
                    .entry(dependency.clone())
                    .or_default()
                    .push(node.id.clone());
            }
        }
        let mut queue = indegree
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(id.clone()))
            .collect::<VecDeque<_>>();
        let mut order = Vec::new();
        while let Some(id) = queue.pop_front() {
            order.push(id.clone());
            if let Some(dependents) = reverse.get(&id) {
                for dependent in dependents {
                    let count = indegree.get_mut(dependent).expect("dependent exists");
                    *count -= 1;
                    if *count == 0 {
                        queue.push_back(dependent.clone());
                    }
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(GraphError::Cycle);
        }
        Ok(order)
    }

    pub fn protected_ids(&self) -> BTreeSet<String> {
        self.nodes
            .values()
            .filter(|node| node.kind == VerificationNodeKind::Protected)
            .map(|node| node.id.clone())
            .collect()
    }

    pub fn affected_verification_plan(
        &self,
        changed_node_ids: &[String],
        candidate_tier: cockpit_protocol::VerificationTier,
    ) -> Result<AffectedVerificationPlan, AffectedVerificationError> {
        let order = self.plan()?;
        let mut reverse: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for node in self.nodes.values() {
            for dependency in &node.dependencies {
                reverse
                    .entry(dependency.clone())
                    .or_default()
                    .push(node.id.clone());
            }
        }
        for changed in changed_node_ids {
            if !self.nodes.contains_key(changed) {
                return Err(AffectedVerificationError::ChangedNodeMissing(
                    changed.clone(),
                ));
            }
        }
        let mut affected = BTreeSet::new();
        let mut queue = VecDeque::from(changed_node_ids.to_vec());
        while let Some(node_id) = queue.pop_front() {
            if !affected.insert(node_id.clone()) {
                continue;
            }
            if let Some(dependents) = reverse.get(&node_id) {
                queue.extend(dependents.iter().cloned());
            }
        }
        let (affected_node_ids, escalated_node_ids, escalated_tier, unknowns) =
            match self.dependency_confidence {
                DependencyConfidence::Complete => (
                    order
                        .iter()
                        .filter(|id| affected.contains(*id))
                        .cloned()
                        .collect(),
                    Vec::new(),
                    None,
                    Vec::new(),
                ),
                DependencyConfidence::Partial => {
                    let ids = order
                        .iter()
                        .filter(|id| affected.contains(*id))
                        .cloned()
                        .collect::<Vec<_>>();
                    (
                        ids.clone(),
                        ids,
                        Some(stronger_candidate_tier(candidate_tier)),
                        vec!["dependency_graph_partial".into()],
                    )
                }
                DependencyConfidence::Unknown => (
                    order.clone(),
                    order,
                    Some(stronger_candidate_tier(candidate_tier)),
                    vec!["dependency_graph_unknown".into()],
                ),
            };
        Ok(AffectedVerificationPlan {
            schema_version: 1,
            confidence: self.dependency_confidence,
            candidate_tier,
            affected_node_ids,
            escalated_node_ids,
            escalated_tier,
            unknowns,
        })
    }
}

pub(super) fn stronger_candidate_tier(
    candidate: cockpit_protocol::VerificationTier,
) -> cockpit_protocol::VerificationTier {
    if candidate.rank() >= cockpit_protocol::VerificationTier::T2.rank() {
        candidate
    } else {
        cockpit_protocol::VerificationTier::T2
    }
}
