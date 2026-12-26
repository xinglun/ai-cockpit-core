// Which repository gates may exist. Only a physical fact or the structure of a
// trusted boundary justifies one, and a frozen legacy gate lasts only until its
// replacement is accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Territory {
    PhysicalWitness,
    TcbStructure,
}

/// Where the judged input really comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputEvidence {
    ConstructedDomainState,
    CallRouteType,
    ObservedPhysicalEnvironment,
    ObservedTcbSourceStructure,
}

/// The six questions: pure rule, call route, already proven, physical
/// fact, trusted boundary structure, neither of the last two.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Assessment {
    pub pure_rule: Answer,
    pub call_route: Answer,
    pub already_proven: Answer,
    pub physical_fact: Answer,
    pub trusted_structure: Answer,
    pub neither: Answer,
}

macro_rules! is_no {
    ($answer:expr) => {
        match $answer {
            Answer::No => true,
            _ => false,
        }
    };
}

macro_rules! new_gate_admitted {
    ($assessment:expr, $territory:expr, $evidence:expr, $unique:expr, $accepted:expr $(,)?) => {
        is_no!($assessment.pure_rule)
            && is_no!($assessment.call_route)
            && is_no!($assessment.already_proven)
            && is_no!($assessment.neither)
            && match $territory {
                Territory::PhysicalWitness => match (
                    $assessment.physical_fact,
                    $assessment.trusted_structure,
                    $evidence,
                ) {
                    (Answer::Yes, Answer::No, InputEvidence::ObservedPhysicalEnvironment) => true,
                    _ => false,
                },
                Territory::TcbStructure => match (
                    $assessment.physical_fact,
                    $assessment.trusted_structure,
                    $evidence,
                ) {
                    (Answer::No, Answer::Yes, InputEvidence::ObservedTcbSourceStructure) => true,
                    _ => false,
                },
            }
            && $unique
            && $accepted
    };
}

macro_rules! legacy_gate_kept {
    ($frozen_identity:expr, $unexpired:expr, $replaced:expr $(,)?) => {
        $frozen_identity && $unexpired && !$replaced
    };
}

macro_rules! gate_removal_admitted {
    ($replacement_accepted:expr, $requirement_withdrawn:expr $(,)?) => {
        $replacement_accepted || $requirement_withdrawn
    };
}

pub(crate) use gate_removal_admitted;
pub(crate) use is_no;
pub(crate) use legacy_gate_kept;
pub(crate) use new_gate_admitted;
