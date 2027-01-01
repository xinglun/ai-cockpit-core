use vstd::prelude::*;

#[path = "../../src/guardrail/required_test_rows_rule.rs"]
mod rule;
use rule::judge_row;

verus! {
    #[derive(Clone, Copy)]
    struct RowChange {
        present: bool,
        platforms_kept: bool,
        inputs_kept: bool,
        named_in_accepted_correction: bool,
    }

    enum RowVerdict {
        Kept,
        Corrected,
        Violation,
    }

    fn judge(change: RowChange) -> (verdict: RowVerdict)
        ensures
            verdict is Kept <==> change.present && change.platforms_kept && change.inputs_kept,
            verdict is Corrected <==> (!(change.present && change.platforms_kept && change.inputs_kept)
                && change.named_in_accepted_correction),
            verdict is Violation <==> (!(change.present && change.platforms_kept && change.inputs_kept)
                && !change.named_in_accepted_correction),
    {
        judge_row!(change)
    }

    fn preserved_row_is_kept(change: RowChange) {
        let v = judge(change);
        if change.present && change.platforms_kept && change.inputs_kept {
            assert(v is Kept);
        } else if change.named_in_accepted_correction {
            assert(v is Corrected);
        } else {
            assert(v is Violation);
        }
        let kept = RowChange { present: true, platforms_kept: true, inputs_kept: true,
            named_in_accepted_correction: false };
        let unchanged = judge(kept);
        assert(unchanged is Kept);
        let original = (true, false);
        let expanded = (true, true);
        let extended = judge(RowChange { platforms_kept: (!original.0 || expanded.0) && (!original.1 || expanded.1), ..kept });
        assert(extended is Kept);
        let missing = judge(RowChange { present: false, ..kept });
        let host = judge(RowChange { platforms_kept: false, ..kept });
        let input = judge(RowChange { inputs_kept: false, ..kept });
        assert(missing is Violation);
        assert(host is Violation);
        assert(input is Violation);
        let corrected = judge(RowChange { present: false, named_in_accepted_correction: true, ..kept });
        assert(corrected is Corrected);
    }

    #[cfg(cockpit_verus_negative)]
    fn lost_or_narrowed_row_is_violation_unless_corrected() {
        let verdict = judge(RowChange { present: false, platforms_kept: true, inputs_kept: true,
            named_in_accepted_correction: false });
        assert(verdict is Kept);
    }
}
