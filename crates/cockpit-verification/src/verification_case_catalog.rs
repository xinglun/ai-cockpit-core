#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationPlatform {
    Linux,
    Windows,
    Macos,
}

impl VerificationPlatform {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "linux" => Some(Self::Linux),
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::Macos),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Macos => "macos",
        }
    }
}

pub const VERIFY_CASE_GUARD: &str = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && github.actor == github.repository_owner && github.triggering_actor == github.repository_owner && contains(fromJSON('[\"linux\",\"windows\",\"macos\"]'), inputs.platform)";
pub const VERIFY_CASE_RUNNER: &str = "${{ inputs.platform == 'linux' && 'ubuntu-24.04' || inputs.platform == 'windows' && 'windows-2025' || inputs.platform == 'macos' && 'macos-15' || 'invalid-verification-platform' }}";
