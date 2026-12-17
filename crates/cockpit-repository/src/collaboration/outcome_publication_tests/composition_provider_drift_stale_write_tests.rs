use super::*;

#[test]
fn composition_drift_never_appends_against_a_replaced_provider_registration() {
    let _fixture = exclusive_composition_git_fixture();
    use std::cell::RefCell;
    use std::path::PathBuf;

    type RegistrationChange = Option<(PathBuf, Vec<u8>)>;
    thread_local! {
        static CHANGE: RefCell<RegistrationChange> = const { RefCell::new(None) };
    }
    fn replace_registration_after_first_read(id: &str) {
        if id == "WI-PROVIDER"
            && let Some((path, bytes)) = CHANGE.with_borrow_mut(Option::take)
        {
            fs::write(path, bytes).unwrap();
        }
    }

    let root = repository();
    let git = GitRepository::discover(root.path()).unwrap();
    let mut provider = registration_with_checks(
        root.path(),
        "WI-PROVIDER",
        true,
        false,
        vec!["true provider".into()],
    );
    provider.runtime.capability = cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into();
    let store = CoordinationStore::open(&git, provider.runtime.clone()).unwrap();
    let original = store.register(provider).unwrap();
    let path = store.registration_path("WI-PROVIDER");
    let saved = fs::read(&path).unwrap();
    let mut changed = original.clone();
    changed.environment.as_mut().unwrap().environment_digest =
        Digest::sha256_bytes(b"alternate synthetic registration digest");
    let replacement = serde_json::to_vec(&changed).unwrap();
    assert_ne!(saved, replacement);
    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname = \"drift-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let request = EnvironmentDriftRequest {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        work_item_id: original.work_item_id.clone(),
        expected_generation: original.generation,
    };

    CHANGE.set(Some((path.clone(), replacement.clone())));
    crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER
        .set(Some(replace_registration_after_first_read));
    let observed =
        store.with_locked_coordination(|locked| locked.record_composition_provider_drift(&request));
    crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER.set(None);
    assert!(CHANGE.with_borrow(Option::is_none));
    assert!(
        matches!(
            &observed,
            Err(CoordinationError::RecoveryRequired(message))
                if message.contains("composition provider registration changed during drift inspection")
        ),
        "{observed:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), replacement);
    assert!(store.inspect().unwrap().events.is_empty());

    fs::write(&path, saved).unwrap();
    let stable = store
        .with_locked_coordination(|locked| locked.record_composition_provider_drift(&request))
        .unwrap()
        .unwrap();
    assert_eq!(stable.environment_change.unwrap().sequence, 1);
}
