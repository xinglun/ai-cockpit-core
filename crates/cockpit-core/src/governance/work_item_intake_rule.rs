#[macro_export]
macro_rules! work_item_intake_admission {
    (root_binding, $root:expr, $snapshot_root:expr) => {
        $root == $snapshot_root
    };
    (declaration_binding, $repository:expr, $snapshot:expr, $expected_repository:expr, $expected_snapshot:expr) => {
        match ($repository, $snapshot) {
            (Some(repository), Some(snapshot))
                if repository == $expected_repository && snapshot == $expected_snapshot =>
            {
                true
            }
            _ => false,
        }
    };
    (mapping_key, $operation:expr, $key:expr) => {
        $operation == $key
    };
    (typed, $deliverable:expr, $facts:expr, $repository:pat, $project:pat) => {
        match $deliverable {
            None => 0u8,
            Some($repository) => 1u8,
            Some($project) => match $facts {
                None => 3u8,
                Some((mapped, excluded, unproven)) => $crate::work_item_intake_admission!(
                    true, false, true, mapped, excluded, unproven
                ),
            },
        }
    };
    (capability_unmapped) => {
        (false, false, false)
    };
    (capability_initial, $operation:expr, $required:expr, $noncapabilities:expr) => {
        $crate::work_item_intake_admission!(
            capability_initial,
            $noncapabilities.iter().any(|item| item == $operation),
            $required.is_empty()
        )
    };
    (capability_initial_model, $operation:expr, $required:expr, $noncapabilities:expr, $contains:ident) => {
        $crate::work_item_intake_admission!(
            capability_initial,
            $contains($noncapabilities, $operation),
            $required.len() == 0
        )
    };
    (capability_initial, $operation_excluded:expr, $required_empty:expr) => {
        (true, $operation_excluded, $required_empty)
    };
    (capability_step, $current:expr, $item:expr, $capabilities:expr, $noncapabilities:expr) => {
        $crate::work_item_intake_admission!(
            capability_step,
            $current,
            $noncapabilities.contains($item),
            $capabilities.contains($item)
        )
    };
    (capability_step_model, $current:expr, $item:expr, $capabilities:expr, $noncapabilities:expr, $contains:ident) => {
        $crate::work_item_intake_admission!(
            capability_step,
            $current,
            $contains($noncapabilities, $item),
            $contains($capabilities, $item)
        )
    };
    (capability_step, $current:expr, $required_excluded:expr, $required_proven:expr) => {{
        let state = $current;
        (
            state.0,
            state.1 || $required_excluded,
            state.2 || !$required_proven,
        )
    }};

    ($typed:expr, $repository_work:expr, $facts_known:expr, $mapping_exists:expr, $excluded:expr, $unproven:expr) => {
        if !$typed {
            0u8
        } else if $repository_work {
            1u8
        } else if !$facts_known {
            3u8
        } else if !$mapping_exists || $excluded {
            2u8
        } else if $unproven {
            3u8
        } else {
            1u8
        }
    };
}
