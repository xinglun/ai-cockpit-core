pub const ARGV: &str = "test --locked -p cockpit-agent --all-targets";
pub const WARNING_MODE: &str = "check-owned-windows-agent-adapter";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Compile,
    Test,
}

impl Phase {
    pub fn encode_inner(self, child_rc: i32) -> Option<i32> {
        let code = match self {
            Self::Compile => 0x5901_0065,
            Self::Test => 0x5902_0065,
        };
        (child_rc == 101).then_some(code)
    }

    pub fn decode_inner(code: i32) -> Option<Self> {
        [Self::Compile, Self::Test]
            .into_iter()
            .find(|phase| phase.encode_inner(101) == Some(code))
    }
}
