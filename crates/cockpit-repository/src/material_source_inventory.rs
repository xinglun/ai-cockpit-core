pub(crate) const SOURCE_TREES: &[&str] = &[
    "crates/cockpit-core/src",
    "crates/cockpit-git/src",
    "crates/cockpit-protocol/src",
    "crates/cockpit-repository/src/repository_facade",
];

pub(crate) const SOURCE_FILES: &[&str] = &[
    "Cargo.lock",
    "crates/cockpit-repository/Cargo.toml",
    "crates/cockpit-repository/build.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/material_review.rs",
    "crates/cockpit-repository/src/material_source_inventory.rs",
    "crates/cockpit-repository/src/rust_material.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/test_finding_review.rs",
];

pub(crate) fn selects(path: &str) -> bool {
    SOURCE_FILES.contains(&path)
        || (path.ends_with(".rs")
            && SOURCE_TREES.iter().any(|prefix| {
                path.strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
            }))
}
