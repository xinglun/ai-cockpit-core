use cockpit_core::{
    ActiveWorkItemSummaryState, AuthorityState, Blocker, DecisionState, EvidenceState,
    EvolutionClass, HumanDecisionRequirement, SafeAction,
};

#[test]
fn domain_types_expose_governance_vocabulary_without_io() {
    let blocker = Blocker {
        code: "scope_exceeded".into(),
        message: "scope is exceeded".into(),
    };
    let action = SafeAction {
        code: "stop".into(),
        description: "stop and request a new contract".into(),
    };
    let human = HumanDecisionRequirement {
        question: "May this scope change?".into(),
        options: vec!["approve".into(), "reject".into()],
    };
    assert_eq!(blocker.code, "scope_exceeded");
    assert_eq!(action.code, "stop");
    assert_eq!(human.options.len(), 2);
    assert_eq!(EvolutionClass::L2, EvolutionClass::L2);
}

#[test]
fn lifecycle_and_governance_dimensions_keep_compatible_wire_values() {
    use ActiveWorkItemSummaryState::*;

    for (state, wire) in [
        (NotReady, "not_ready"),
        (ImplementationActive, "implementation_active"),
        (Checkpointed, "checkpointed"),
        (FinishReady, "finish_ready"),
    ] {
        assert_eq!(state.as_str(), wire);
        assert_eq!(ActiveWorkItemSummaryState::from_wire(wire), Some(state));
    }
    for old_or_other in ["verification_pending", "closed", "future_state", ""] {
        assert_eq!(ActiveWorkItemSummaryState::from_wire(old_or_other), None);
    }

    assert_eq!(DecisionState::Yellow, DecisionState::Yellow);
    assert_eq!(AuthorityState::Missing, AuthorityState::Missing);
    assert_eq!(EvidenceState::Stale, EvidenceState::Stale);
}

#[test]
fn digest_wire_predicate_preserves_exact_prefixed_lower_hex_grammar() {
    use cockpit_core::Digest;
    for (wire, accepted) in [
        (format!("sha256:{}", "a0".repeat(32)), true),
        (format!("sha256:{}", "A0".repeat(32)), false),
        (format!("sha256:{}", "g".repeat(64)), false),
        (format!("sha256:{}", "0".repeat(63)), false),
        ("0".repeat(64), false),
        (format!("sha256:{}", "0".repeat(65)), false),
        (format!("sha256:{}", "0".repeat(64)), true),
    ] {
        assert_eq!(Digest::is_valid(&wire), accepted, "{wire}");
        assert_eq!(wire.parse::<Digest>().is_ok(), accepted, "{wire}");
    }
}

#[test]
fn lower_hex_wire_widths_do_not_relax_case_or_domain_length() {
    use cockpit_core::lower_hex::has_width;
    for (widths, allowed) in [(&[40][..], 40), (&[64][..], 64)] {
        assert!(has_width(&"0".repeat(allowed), widths));
        assert!(!has_width(&"0".repeat(allowed - 1), widths));
        assert!(!has_width(&"0".repeat(allowed + 1), widths));
        assert!(!has_width(&"A".repeat(allowed), widths));
        assert!(!has_width(&"g".repeat(allowed), widths));
    }
    assert!(has_width(&"f".repeat(40), &[40, 64]));
    assert!(has_width(&"f".repeat(64), &[40, 64]));
    assert!(!has_width(&"f".repeat(41), &[40, 64]));
}

#[test]
fn digest_and_lower_hex_native_adapters_match_previous_byte_grammar() {
    use cockpit_core::{Digest, DigestError, lower_hex::has_width};

    let old = |value: &str, widths: &[usize]| {
        widths.contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    let check = |value: &str| {
        let expected = value
            .strip_prefix("sha256:")
            .is_some_and(|hex| old(hex, &[64]));
        assert_eq!(Digest::is_valid(value), expected, "{value:?}");
        match value.parse::<Digest>() {
            Ok(parsed) => {
                assert!(expected, "{value:?}");
                assert_eq!(parsed.as_str(), value);
            }
            Err(error) => {
                assert!(!expected, "{value:?}");
                assert_eq!(error, DigestError::InvalidFormat);
            }
        }
        for widths in [
            &[][..],
            &[0],
            &[40],
            &[64],
            &[40, 64],
            &[64, 64],
            &[usize::MAX],
        ] {
            assert_eq!(
                has_width(value, widths),
                old(value, widths),
                "{value:?} {widths:?}"
            );
        }
    };
    let good = format!("sha256:{}", "f0".repeat(32));
    check(&good);
    for index in 0..good.len() {
        for byte in u8::MIN..=u8::MAX {
            let mut changed = good.as_bytes().to_vec();
            changed[index] = byte;
            if let Ok(value) = std::str::from_utf8(&changed) {
                check(value);
                if let Some(hex) = value.strip_prefix("sha256:") {
                    check(hex);
                }
            }
        }
    }
    for len in [0, 1, 39, 40, 41, 63, 64, 65, 70, 71, 72] {
        for fragment in ["0", "A", "g", "\r", "\n", "é", "０"] {
            let payload = fragment.repeat(len);
            check(&payload);
            check(&format!("sha256:{payload}"));
        }
    }
}
