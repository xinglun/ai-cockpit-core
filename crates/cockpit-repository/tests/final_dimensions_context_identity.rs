#[path = "../src/final_dimensions_context_rule.rs"]
mod rule;

use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use cockpit_repository::FinalDimensionsReceipt;
use rule::final_dimensions_context_drift;
use std::collections::BTreeMap;

fn receipt(
    repository: &str,
    work_item: &str,
    version: &str,
    digest: &Digest,
) -> FinalDimensionsReceipt {
    FinalDimensionsReceipt {
        schema_version: 1,
        repository_id: repository.into(),
        work_item_id: work_item.into(),
        contract_digest: Digest::sha256_bytes(b"unused-contract-fixture"),
        summary_digest: Digest::sha256_bytes(b"unused-summary-fixture"),
        runtime_version: version.into(),
        runtime_digest: digest.clone(),
        decision: String::new(),
        dimensions: BTreeMap::new(),
        limitations: Vec::new(),
        four_pillar_projection: None,
    }
}

fn actual_mismatches(
    value: &FinalDimensionsReceipt,
    expected_repository_id: Option<&str>,
    expected_work_item_id: Option<&str>,
    expected_runtime: Option<&RuntimeContext>,
) -> (bool, bool, bool, bool) {
    final_dimensions_context_drift!(
        expected_repository_id,
        value.repository_id.as_str(),
        expected_work_item_id,
        value.work_item_id.as_str(),
        expected_runtime.map(|runtime| (runtime.runtime_version.as_str(), &runtime.runtime_digest)),
        value.runtime_version.as_str(),
        &value.runtime_digest
    )
}

fn string_model_mismatches(
    value: &FinalDimensionsReceipt,
    expected_repository: Option<&str>,
    expected_work_item: Option<&str>,
    expected_runtime: Option<&RuntimeContext>,
) -> (bool, bool, bool, bool) {
    (
        expected_repository.is_some_and(|expected| expected != value.repository_id.as_str()),
        expected_work_item.is_some_and(|expected| expected != value.work_item_id.as_str()),
        expected_runtime.is_some_and(|runtime| {
            runtime.runtime_version.as_str() != value.runtime_version.as_str()
        }),
        expected_runtime.is_some_and(|runtime| {
            runtime.runtime_digest.as_str() != value.runtime_digest.as_str()
        }),
    )
}

#[test]
fn exact_context_mismatches_match_actual_digest_and_runtime_types() {
    let repositories = ["repo", "repo ", "répo"];
    let items = ["WI-1", "WI-2", "ＷＩ"];
    let versions = ["2.0.1", "2.0.1 ", "2.0.2"];
    let digests = [
        Digest::sha256_bytes(b"one"),
        Digest::sha256_bytes(b"two"),
        Digest::sha256_bytes(b"three"),
    ];
    let mut runtime_contexts = Vec::new();
    for version in versions {
        for digest in &digests {
            for protocol_version in [1, 2] {
                runtime_contexts.push(RuntimeContext {
                    runtime_version: version.into(),
                    protocol_version,
                    runtime_digest: digest.clone(),
                });
            }
        }
    }
    let mut compared = 0usize;
    for repository in repositories {
        for item in items {
            for version in versions {
                for digest in &digests {
                    let value = receipt(repository, item, version, digest);
                    for expected_repository in [
                        None,
                        Some(repositories[0]),
                        Some(repositories[1]),
                        Some(repositories[2]),
                    ] {
                        for expected_item in [None, Some(items[0]), Some(items[1]), Some(items[2])]
                        {
                            for expected_runtime in
                                std::iter::once(None).chain(runtime_contexts.iter().map(Some))
                            {
                                assert_eq!(
                                    actual_mismatches(
                                        &value,
                                        expected_repository,
                                        expected_item,
                                        expected_runtime
                                    ),
                                    string_model_mismatches(
                                        &value,
                                        expected_repository,
                                        expected_item,
                                        expected_runtime
                                    )
                                );
                                compared += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(compared, 24624);
    println!("actual Digest/RuntimeContext context mismatch parity: {compared} comparisons");
}
