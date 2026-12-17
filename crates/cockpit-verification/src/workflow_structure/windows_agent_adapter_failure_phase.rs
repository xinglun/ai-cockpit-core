pub const COMPILE_INNER_CODE: i32 = 0x5901_0065;
pub const TEST_INNER_CODE: i32 = 0x5902_0065;
pub const TARGET_INNER_CODE_BASE: i32 = 0x5a00_0065;
pub const CASE_INNER_CODE_BASE: i32 = 0x5b00_0065;
pub const C7_CASE_COUNT: usize = 22;
pub const C7_CASE_SET_DIGEST: &str =
    "6756bdc5cdfbd33b5ed6a18e306af41fcb0c7e8b4cc1d36026ceb87f0c13a1d9";
pub const TARGET_ORDINAL_SHIFT: u32 = 16;

pub const ARGV: &str = "test --locked -p cockpit-agent --all-targets";
pub const WARNING_MODE: &str = "check-owned-windows-agent-adapter";

pub const C6_ROSTER: &[(&str, &str)] = &[
    (
        "lib:cockpit_agent",
        "cf2ab59d2ec9ae12e76604a4df59029dfaefe180",
    ),
    (
        "test:cleanup_resume",
        "7643d6302a5c5f58f90d7db5bab14dd9cffe2598",
    ),
    ("test:context", "aeaf5beaac9779e7d08447ed2fe2df2b5121c49a"),
    ("test:detection", "6fc336f3db71ca35206ab8dfdd7d768c40796636"),
    ("test:doctor", "89c180c1eab0a5ecfa1497f135bf58c1656bed12"),
    (
        "test:gitlab_observation",
        "bfa24338a9c637434d1565d4de1f846156c341d1",
    ),
    ("test:install", "4a8b95c489388bdeb8af032db4c4f3fcf83925e4"),
    ("test:isolation", "79f5d0d1d461a95ee484cd177d8fe91056a6fe73"),
    (
        "test:outcome_delivery",
        "79cbcaeb64b74ebc085467e8251ed62a502c7c0f",
    ),
    (
        "test:outcome_host_command",
        "c427d191ff5f9ce0ecbc43ca40cbb6501ff420f4",
    ),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TargetOrdinal(u8);

impl TargetOrdinal {
    pub fn new(value: u8) -> Option<Self> {
        (value > 0 && usize::from(value) <= C6_ROSTER.len()).then_some(Self(value))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Compile,
    Test,
    TestTarget(TargetOrdinal),
    LibraryCase(CaseOrdinal),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CaseOrdinal(u8);

impl CaseOrdinal {
    pub fn new(value: u8) -> Option<Self> {
        (value > 0 && usize::from(value) <= C7_CASE_COUNT).then_some(Self(value))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Phase {
    pub fn decode_inner(code: i32) -> Option<Self> {
        match code {
            COMPILE_INNER_CODE => Some(Self::Compile),
            TEST_INNER_CODE => Some(Self::Test),
            value if value & 0x7f00_ffff == TARGET_INNER_CODE_BASE && value >= 0 => {
                TargetOrdinal::new(u8::try_from((value >> TARGET_ORDINAL_SHIFT) & 0xff).ok()?)
                    .map(Self::TestTarget)
            }
            value if value & 0x7f00_ffff == CASE_INNER_CODE_BASE && value >= 0 => {
                CaseOrdinal::new(u8::try_from((value >> TARGET_ORDINAL_SHIFT) & 0xff).ok()?)
                    .map(Self::LibraryCase)
            }
            _ => None,
        }
    }
}
