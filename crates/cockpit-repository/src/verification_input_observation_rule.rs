macro_rules! observation_origin_bit {
    ($origin:expr) => {
        match $origin {
            ReferenceOrigin::DeclaredInput => 1u8,
            ReferenceOrigin::DirectScriptArgument => 2u8,
            ReferenceOrigin::ExplicitPathArgument => 4u8,
        }
    };
}
macro_rules! observation_origin_union {
    ($mask:expr, $bit:expr) => {
        $mask | $bit
    };
}
pub(crate) use {observation_origin_bit, observation_origin_union};

macro_rules! observation_bytes_equal {
    ($wrapper:ident, $a:ident, $b:ident, $i:ident, [$($inv:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            if $a.len() != $b.len() { return false; }
            let mut $i = 0;
            while $i < $a.len() $($inv)* {
                if $a[$i] != $b[$i] { return false; }
                $i += 1;
            }
            $($finish)*
            true
        }}
    };
}
macro_rules! observation_first_match {
    ($wrapper:ident, $references:ident, $key:ident, $i:ident, [$($inv:tt)*]) => {
        $wrapper! {{
            let mut $i = 0;
            while $i < $references.len() $($inv)* {
                if observation_bytes_equal_fn(reference_bytes(&$references[$i]), $key) {
                    return Some($i);
                }
                $i += 1;
            }
            None
        }}
    };
}
macro_rules! observation_payload_change {
    ($left:ident, $right:ident) => {
        match ($left, $right) {
            (
                FileObservation::Observed {
                    content_digest: a,
                    byte_count: al,
                },
                FileObservation::Observed {
                    content_digest: b,
                    byte_count: bl,
                },
            ) => !observation_bytes_equal_fn(digest_bytes(a), digest_bytes(b)) || al != bl,
            _ => false,
        }
    };
}
macro_rules! observation_known_reference_change {
    ($wrapper:ident, $left:ident, $right:ident, $i:ident, $j:ident, [$($inv:tt)*], [$($found:tt)*]) => {
        $wrapper! {{
            let mut $i = 0;
            while $i < $left.len() $($inv)* {
                if let Some($j) = observation_first_match_fn($right, reference_bytes(&$left[$i])) {
                    if observation_payload_changed(&$left[$i].observation, &$right[$j].observation) {
                        $($found)*
                        return true;
                    }
                }
                $i += 1;
            }
            false
        }}
    };
}
macro_rules! observation_same_entry {
    ($left:ident, $right:ident) => {
        observation_bytes_equal_fn(reference_bytes($left), reference_bytes($right))
            && origin_equal($left, $right)
            && match (&$left.observation, &$right.observation) {
                (
                    FileObservation::Observed {
                        content_digest: a,
                        byte_count: al,
                    },
                    FileObservation::Observed {
                        content_digest: b,
                        byte_count: bl,
                    },
                ) => observation_bytes_equal_fn(digest_bytes(a), digest_bytes(b)) && al == bl,
                _ => false,
            }
    };
}
macro_rules! observation_same_sequence {
    ($wrapper:ident, $left:ident, $right:ident, $i:ident, [$($inv:tt)*]) => {
        $wrapper! {{
            if $left.len() != $right.len() { return false; }
            let mut $i=0;
            while $i<$left.len() $($inv)* {
                if !observation_same_entry_fn(&$left[$i], &$right[$i]) { return false; }
                $i+=1;
            }
            true
        }}
    };
}
macro_rules! observation_compare {
    ($recorded:ident,$current:ident) => {{
        if $recorded.schema_version != 1 || $current.schema_version != 1 {
            return ObservationComparison::Unknown;
        }
        if observation_known_reference_change_fn(references($recorded), references($current)) {
            return ObservationComparison::Changed;
        }
        if $recorded.unsupported_cwd
            || $current.unsupported_cwd
            || $recorded.invalid_declared_reference
            || $current.invalid_declared_reference
            || $recorded.truncated
            || $current.truncated
            || references($recorded).is_empty()
            || !observation_same_sequence_fn(references($recorded), references($current))
        {
            ObservationComparison::Unknown
        } else {
            ObservationComparison::SameObservedBytes
        }
    }};
}
macro_rules! observation_explicit_obligation {
    ($candidate:ident) => {
        !references($candidate).is_empty()
            || $candidate.truncated
            || $candidate.invalid_declared_reference
            || $candidate.unsupported_cwd
    };
}
pub(crate) use {
    observation_bytes_equal, observation_compare, observation_explicit_obligation,
    observation_first_match, observation_known_reference_change, observation_payload_change,
    observation_same_entry, observation_same_sequence,
};

macro_rules! observation_known_string_change {
    ($left:ident,$right:ident) => {
        match ($left, $right) {
            (Some(a), Some(b)) => !observation_bytes_equal_fn(a, b),
            _ => false,
        }
    };
}
macro_rules! observation_partial_classify {
    ($wrapper:ident,$observed:ident,$inputs:ident,$executable:ident,$effects:ident,$i:ident,$bound:ident,$effect:ident,$current:ident,
      [$($inv:tt)*],[$($found:tt)*]) => {
        $wrapper! {{
            let Some($bound) = $observed else { return EvidenceState::Unknown; };
            if $bound.schema_version != 1 { return EvidenceState::Unknown; }
            if matches!(compare_observations(partial_before($bound),partial_after($bound)),ObservationComparison::Changed)
                || matches!(compare_observations(partial_after($bound),$inputs),ObservationComparison::Changed)
                || known_string_change(executable_before($bound),executable_after($bound))
                || known_string_change(executable_after($bound),$executable)
                || known_string_change(executable_before($bound),$executable)
            { return EvidenceState::Stale; }
            let mut $i=0;
            while $i<effect_entries($bound).len() $($inv)* {
                let $effect=&effect_entries($bound)[$i];
                if $effect.current_required {
                    if let Some($current)=lookup_current_effect($effects,effect_reference($effect)) {
                        if observation_payload_changed(&$effect.after,$current) {
                            $($found)*
                            return EvidenceState::Stale;
                        }
                    }
                }
                $i+=1;
            }
            EvidenceState::Unknown
        }}
    };
}
pub(crate) use {observation_known_string_change, observation_partial_classify};

macro_rules! observation_first_argument {
    ($args:expr) => {{
        let args = $args;
        if args.is_empty() {
            None
        } else {
            Some(&args[0])
        }
    }};
}
pub(crate) use observation_first_argument;
