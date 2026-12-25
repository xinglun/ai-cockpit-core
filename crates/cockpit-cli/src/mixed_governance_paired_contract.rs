pub(crate) const ID: &str = "ci_hci_mixed_governance_native_paired";
pub(crate) const ARCHIVE_OUTPUT_ID: &str = "ci_hci_archive_native_output_paired";
pub(crate) const TARGET: &str = "mixed_governance_dispatch_fault";
pub(crate) const TESTS: [&str; 2] = [
    "mixed_governance_native_dispatch_resumes_real_repository_child_cut",
    "mixed_governance_native_terminal_receipt_loss_reports_safe_exit_without_writing",
];
pub(crate) const ARCHIVE_TEST: &str = "lifecycle_lock_guard::archive_transaction::tests::protected_settlement::native_protected_archive_settlement_recovers_only_from_its_visible_plan";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Profile {
    Mixed,
    ArchiveOutput,
}

impl Profile {
    pub(crate) const ALL: [Self; 2] = [Self::Mixed, Self::ArchiveOutput];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Mixed => ID,
            Self::ArchiveOutput => ARCHIVE_OUTPUT_ID,
        }
    }

    pub(crate) const fn tests(self) -> &'static [&'static str] {
        match self {
            Self::Mixed => &TESTS,
            Self::ArchiveOutput => &[ARCHIVE_TEST],
        }
    }

    pub(crate) fn test_arguments(self) -> impl Iterator<Item = &'static str> {
        self.tests().iter().copied().chain(["--exact", "--ignored"])
    }

    pub(crate) fn command(self) -> impl Iterator<Item = &'static str> {
        let cargo_target: &[&str] = match self {
            Self::Mixed => &["cockpit-cli", "--test", TARGET, "--"],
            Self::ArchiveOutput => &["cockpit-repository", "--lib", "--"],
        };
        ["cargo", "test", "--locked", "--offline", "-p"]
            .into_iter()
            .chain(cargo_target.iter().copied())
            .chain(self.test_arguments())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RegistrationMismatch;

impl std::fmt::Display for RegistrationMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("paired native gate requires the same enrolled ID and exact test tuple")
    }
}

impl std::error::Error for RegistrationMismatch {}

pub(crate) fn registration(
    id: &str,
    argv: &[String],
) -> Result<Option<Profile>, RegistrationMismatch> {
    let declared = Profile::ALL.into_iter().find(|profile| profile.id() == id);
    let exact = Profile::ALL
        .into_iter()
        .find(|profile| argv.iter().map(String::as_str).eq(profile.command()));
    if declared != exact {
        return Err(RegistrationMismatch);
    }
    Ok(declared)
}
