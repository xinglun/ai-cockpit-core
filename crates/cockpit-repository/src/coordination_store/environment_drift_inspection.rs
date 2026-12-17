use super::*;

pub(super) struct EnvironmentDriftInspection {
    pub(super) registration: Option<WorktreeRegistration>,
    pub(super) events: Vec<CoordinationEvent>,
}

#[derive(Clone, Copy)]
pub(super) enum EnvironmentDriftInspectionScope {
    Complete,
    LockedCompositionProvider,
}

impl CoordinationStore {
    pub(super) fn inspect_environment_drift(
        &self,
        request: &EnvironmentDriftRequest,
        scope: EnvironmentDriftInspectionScope,
    ) -> Result<EnvironmentDriftInspection, CoordinationError> {
        match scope {
            EnvironmentDriftInspectionScope::Complete => {
                let inspection = self.inspect()?;
                Ok(EnvironmentDriftInspection {
                    registration: inspection
                        .registrations
                        .into_iter()
                        .find(|registration| registration.work_item_id == request.work_item_id),
                    events: inspection.events,
                })
            }
            EnvironmentDriftInspectionScope::LockedCompositionProvider => {
                self.inspect_locked_provider_environment_drift(request)
            }
        }
    }

    fn inspect_locked_provider_environment_drift(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<EnvironmentDriftInspection, CoordinationError> {
        self.runtime.validate_candidate()?;
        let mut result = EnvironmentDriftInspection {
            registration: None,
            events: Vec::new(),
        };
        let mut unused_record_unknowns = Vec::new();
        let requested_path = self.registration_path(&request.work_item_id);
        self.read_directory("registrations", &mut unused_record_unknowns, |path| {
            if path != requested_path {
                return Ok(());
            }
            let registration = self.read_inspected_registration(path)?;
            self.validate_registration_facts(&registration)?;
            result.registration = Some(registration);
            Ok(())
        })?;
        let no_scoped_head_exceptions = BTreeMap::new();
        self.read_directory("events", &mut unused_record_unknowns, |path| {
            let event: CoordinationEvent = self.read_json(path)?;
            let relevant = event.environment_change.as_ref().is_some_and(|binding| {
                environment_drift_history_matches!(
                    binding.repository_id == event.repository_id,
                    binding.provider_generation == request.expected_generation,
                    event.work_item_id == request.work_item_id
                )
            });
            if relevant {
                self.validate_inspected_event(&event, &no_scoped_head_exceptions)?;
                result.events.push(event);
            }
            Ok(())
        })?;
        for directory in ["reservations", "requests", "recoveries"] {
            self.read_directory(directory, &mut unused_record_unknowns, |_| Ok(()))?;
        }
        result.events.sort_by(|a, b| a.event_id.cmp(&b.event_id));
        Ok(result)
    }
}
