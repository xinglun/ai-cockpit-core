macro_rules! evidence_class_record_uses_verification {
    ($declared:expr, $implementation:expr, $no_terminal:expr) => {
        $declared && $implementation && $no_terminal
    };
}

macro_rules! evidence_class_record_allows {
    ($state:expr, $complete:pat) => {
        matches!($state, $complete)
    };
}

pub(super) use {evidence_class_record_allows, evidence_class_record_uses_verification};
