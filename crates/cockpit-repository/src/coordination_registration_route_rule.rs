macro_rules! registration_update_route {
    ($stored:expr => $requested:expr, $left:ident, $right:ident => $exact:expr) => {{
        let $left = $stored;
        let $right = $requested;
        registration_update_route!($exact, $left.generation, $right.generation)
    }};
    ($stored:expr => $requested:expr) => {
        registration_update_route!($stored => $requested, stored, requested => stored == requested)
    };
    ($same_registration:expr, $stored_generation:expr, $requested_generation:expr) => {{
        let same = $same_registration;
        (same, !same && $requested_generation > $stored_generation)
    }};
}

macro_rules! registration_reader_matches_requested_identity {
    ($stored:expr => $requested:expr, $equal:expr) => {
        ($equal)($stored, $requested)
    };
}

pub(super) use {registration_reader_matches_requested_identity, registration_update_route};

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{
        CollaborationDeclaration, EnvironmentObservation, RuntimeCapabilityBinding,
        WorktreeRegistration,
    };

    #[test]
    fn registration_replay_requires_full_record_and_advance_requires_new_generation() {
        let stored = WorktreeRegistration {
            schema_version: 1,
            repository_id: Digest::sha256_bytes(b"repository"),
            work_item_id: "WI-A".into(),
            contract_digest: Digest::sha256_bytes(b"contract"),
            worktree_path: "worktree".into(),
            branch: "branch".into(),
            head: "head".into(),
            generation: 2,
            declaration: CollaborationDeclaration::default(),
            runtime: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "1".into(),
                runtime_digest: Digest::sha256_bytes(b"runtime"),
                capability: "capability".into(),
            },
            environment: None,
        };
        assert_eq!(
            super::registration_update_route!(&stored => &stored),
            (true, false)
        );
        let changes: [fn(&mut WorktreeRegistration); 10] = [
            |value| value.schema_version = 2,
            |value| value.repository_id = Digest::sha256_bytes(b"other repository"),
            |value| value.work_item_id = "WI-B".into(),
            |value| value.contract_digest = Digest::sha256_bytes(b"other contract"),
            |value| value.worktree_path = "other worktree".into(),
            |value| value.branch = "other branch".into(),
            |value| value.head = "other head".into(),
            |value| {
                value.declaration.integration_responsibility.target_branch = "other target".into()
            },
            |value| value.runtime.runtime_digest = Digest::sha256_bytes(b"other runtime"),
            |value| {
                value.environment = Some(EnvironmentObservation {
                    schema_version: 1,
                    environment_digest: Digest::sha256_bytes(b"observed environment"),
                    observed_inputs: Vec::new(),
                })
            },
        ];
        for change in changes {
            let mut requested = stored.clone();
            change(&mut requested);
            assert_eq!(
                super::registration_update_route!(&stored => &requested),
                (false, false)
            );
        }
        let mut requested = stored.clone();
        requested.generation = 1;
        assert_eq!(
            super::registration_update_route!(&stored => &requested),
            (false, false)
        );
        requested.generation = 3;
        assert_eq!(
            super::registration_update_route!(&stored => &requested),
            (false, true)
        );
    }
}
