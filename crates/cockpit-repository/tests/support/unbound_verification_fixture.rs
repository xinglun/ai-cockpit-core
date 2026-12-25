use super::repository::{
    ObserverError, RepositoryVerificationRequest, RepositoryVerificationRun,
    UnboundVerificationExecutionInput, UnboundVerificationPermit, VerificationCommandExecutionMode,
    execute_unbound_verification_command,
};
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use std::path::Path;

pub fn run_unbound_verification(
    root: &Path,
    request: &RepositoryVerificationRequest,
) -> Result<RepositoryVerificationRun, ObserverError> {
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: request
            .runtime_digest
            .parse()
            .expect("fixture request names its Runtime digest"),
    };
    execute_unbound_verification_command(UnboundVerificationExecutionInput {
        root,
        permit: UnboundVerificationPermit::mint(root, request)?,
        runtime: &runtime,
        caller: None,
        mode: VerificationCommandExecutionMode::TaskAuthorized,
        process_observer: |_: &str, _: u32, _: bool| Ok(()),
    })
    .into_result()
}
