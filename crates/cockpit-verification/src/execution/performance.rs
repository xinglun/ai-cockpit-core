use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceSample {
    pub name: String,
    pub elapsed_ms: u128,
    pub iterations: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceBudget {
    pub name: String,
    pub max_elapsed_ms: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceBaseline {
    pub schema_version: u32,
    pub runtime_version: String,
    pub runtime_digest: String,
    pub repository_id: String,
    pub captured_at: String,
    pub samples: Vec<PerformanceSample>,
    pub budgets: Vec<PerformanceBudget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceAssessment {
    pub state: String,
    pub measured: usize,
    pub passed: usize,
    pub failures: Vec<String>,
}

impl PerformanceBaseline {
    pub fn assess(&self) -> PerformanceAssessment {
        let mut failures = Vec::new();
        if self.schema_version != 1 {
            failures.push("unsupported_baseline_schema".into());
        }
        if self.runtime_version.trim().is_empty()
            || !valid_hex_digest(&self.runtime_digest)
            || !valid_hex_digest(&self.repository_id)
            || self.captured_at.trim().is_empty()
        {
            failures.push("runtime_or_repository_identity_missing".into());
        }
        let mut sample_names = BTreeSet::new();
        for sample in &self.samples {
            if !sample_names.insert(sample.name.as_str()) {
                failures.push(format!("duplicate_sample:{}", sample.name));
            }
        }
        let mut budget_names = BTreeSet::new();
        for budget in &self.budgets {
            if !budget_names.insert(budget.name.as_str()) {
                failures.push(format!("duplicate_budget:{}", budget.name));
            }
        }
        let mut measured = 0;
        let mut passed = 0;
        for budget in &self.budgets {
            let Some(sample) = self
                .samples
                .iter()
                .find(|sample| sample.name == budget.name)
            else {
                failures.push(format!("sample_missing:{}", budget.name));
                continue;
            };
            measured += 1;
            if sample.iterations == 0 {
                failures.push(format!("iterations_zero:{}", budget.name));
            } else if sample.elapsed_ms <= budget.max_elapsed_ms {
                passed += 1;
            } else {
                failures.push(format!(
                    "budget_exceeded:{}:{}>{}",
                    budget.name, sample.elapsed_ms, budget.max_elapsed_ms
                ));
            }
        }
        let state = if failures.is_empty() && measured == self.budgets.len() {
            "passed"
        } else {
            "failed"
        };
        PerformanceAssessment {
            state: state.into(),
            measured,
            passed,
            failures,
        }
    }
}

pub(super) fn valid_hex_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
