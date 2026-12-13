use vstd::prelude::*;

#[path = "../../src/audit_file_export_rule.rs"]
mod rule;
use rule::audit_report_may_use_stdout;

verus! {
    proof fn only_explicit_console_inspection_may_emit_the_report(file_requested: bool)
        ensures audit_report_may_use_stdout!(file_requested) <==> !file_requested
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn refused_file_export_cannot_fall_back_to_stdout() {
        let emitted = audit_report_may_use_stdout!(true);
        assert(emitted);
    }
}
