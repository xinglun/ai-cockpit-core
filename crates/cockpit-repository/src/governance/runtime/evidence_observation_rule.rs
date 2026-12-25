macro_rules! observe_evidence_record {
    ($relative:expr, $namespace:expr, $starts_with:expr, $canonical:expr) => {
        evidence_reference_namespace_matches!($relative, $namespace, $starts_with)
            && ($canonical)($relative)
    };
}

pub(crate) use observe_evidence_record;

macro_rules! evidence_reference_kind {
    ($requested:expr, $has_slash:expr, $has_suffix:expr) => {
        if ($has_slash)($requested) {
            EvidenceReferenceKind::Relative
        } else if ($has_suffix)($requested) {
            EvidenceReferenceKind::BasenameWithSuffix
        } else {
            EvidenceReferenceKind::BasenameWithoutSuffix
        }
    };
}

macro_rules! evidence_component_is_safe {
    ($part:expr, $empty:expr, $terminal_dot:expr, $trim_equal:expr, $separator:expr, $control:expr) => {
        !($empty)($part)
            && !($terminal_dot)($part)
            && ($trim_equal)($part)
            && !($separator)($part)
            && !($control)($part)
    };
}

pub(crate) use {evidence_component_is_safe, evidence_reference_kind};

macro_rules! evidence_reference_namespace_matches {
    ($relative:expr, $namespace:expr, $starts_with:expr) => {
        ($starts_with)($relative, $namespace)
    };
}

macro_rules! evidence_component_fold {
    ($valid:expr, $component:expr, $safe:expr) => {
        $valid && ($safe)($component)
    };
}

pub(crate) use {evidence_component_fold, evidence_reference_namespace_matches};

macro_rules! evidence_scalar_whitespace {
    ($codepoint:expr) => {{
        let codepoint = $codepoint;
        matches!(codepoint, 9..=13)
            || codepoint == 32
            || codepoint == 133
            || codepoint == 160
            || codepoint == 5760
            || matches!(codepoint, 8192..=8202)
            || codepoint == 8232
            || codepoint == 8233
            || codepoint == 8239
            || codepoint == 8287
            || codepoint == 12288
    }};
}

macro_rules! evidence_scalar_control {
    ($codepoint:expr) => {{
        let codepoint = $codepoint;
        codepoint <= 31 || matches!(codepoint, 127..=159)
    }};
}

pub(crate) use {evidence_scalar_control, evidence_scalar_whitespace};
