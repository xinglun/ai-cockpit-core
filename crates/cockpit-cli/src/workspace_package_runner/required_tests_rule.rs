// The only definition of the name verdict. A proof passes `verus` so that the
// same item is declared inside the verifier; other callers pass nothing.
macro_rules! name_verdict {
    (@declare [] $($item:tt)*) => {
        $($item)*
    };
    (@declare [$wrapper:ident] $($item:tt)*) => {
        $wrapper! { $($item)* }
    };
    ($($wrapper:ident)?) => {
        name_verdict!(@declare [$($wrapper)?]
            #[derive(Clone, Copy, Debug, Eq, PartialEq)]
            enum NameVerdict {
                Passed,
                Failed,
                NotRun,
                Unproven,
                NotApplicable,
            }
        );
    };
}

macro_rules! judge_name {
    (
        $obligated:expr,
        $unique:expr,
        $state:expr,
        $binding_matches:expr,
        $record_complete:expr,
        $ok_lines:expr,
        $other_lines:expr
    ) => {
        if !$unique {
            NameVerdict::Failed
        } else {
            match $state {
                TargetState::Absent => NameVerdict::Failed,
                TargetState::NotStarted => {
                    if $obligated {
                        NameVerdict::NotRun
                    } else {
                        NameVerdict::NotApplicable
                    }
                }
                TargetState::Unlaunched => NameVerdict::Unproven,
                TargetState::Started => {
                    if $ok_lines != 1 || $other_lines != 0 {
                        NameVerdict::Failed
                    } else if !$binding_matches || !$record_complete {
                        NameVerdict::Unproven
                    } else if $obligated {
                        NameVerdict::Passed
                    } else {
                        NameVerdict::NotApplicable
                    }
                }
            }
        }
    };
}

macro_rules! obligation_met {
    ($verdict:expr, $attribution:expr, $required:expr) => {
        matches!($verdict, NameVerdict::Passed)
            && matches!(
                ($attribution, $required),
                (Attribution::Release, Context::Release) | (Attribution::Formal, Context::Formal)
            )
    };
}

pub(super) use {judge_name, name_verdict, obligation_met};
