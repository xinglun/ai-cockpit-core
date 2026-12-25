macro_rules! validate_gate_plan_receipt_digest {
    (
        compare: $eq:ident, schema: $schema:expr => $impact_schema:expr,
        requested_profile: $requested:expr, automatic_profile_len: $automatic:expr,
        path_decisions_len: $decisions:expr, selected_profile_len: $selected:expr, zero: $zero:expr,
        supplied: $supplied:expr, recomputed: $recomputed:expr, mismatch: $mismatch:expr $(,)?
    ) => {
        if $schema == $impact_schema
            && ($requested.is_some()
                || $automatic != $zero
                || $decisions != $zero
                || $selected != $zero)
        {
            Err($mismatch)
        } else {
            match $recomputed {
                Ok(digest) if $eq!($supplied, digest) => Ok(()),
                Ok(_) => Err($mismatch),
                Err(error) => Err(error),
            }
        }
    };
}

pub(crate) use validate_gate_plan_receipt_digest;

macro_rules! gate_plan_exact_eq {
    ($left:expr, $right:expr) => {
        $left == $right
    };
}

pub(crate) use gate_plan_exact_eq;
