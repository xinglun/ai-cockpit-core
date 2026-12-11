#[path = "verification_recording_resume_rule.rs"]
mod verification_recording_resume_rule;
use super::*;
use serde::{Deserialize, Serialize};
use verification_recording_resume_rule::{RecordingResume, decide_recording_resume};
#[path = "verification_generation_retention_rule.rs"]
mod verification_generation_retention_rule;

const FILES: [&str; 5] = [
    "verification.json",
    "summary.json",
    "outcome.json",
    "task-report.json",
    "task-report.md",
];

#[derive(Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Binding {
    bytes: u64,
    digest: Digest,
}

impl Binding {
    fn of(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            digest: Digest::sha256_bytes(bytes),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OriginalVerificationRecording {
    pub(crate) attempt_id: Digest,
    pub(crate) receipt_digest: Digest,
}

#[derive(Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Generation {
    schema_version: u32,
    repository: String,
    work_item: String,
    lock: [u64; 2],
    directories: [[u64; 2]; 2],
    token: [u64; 2],
    contract: Binding,
    events: Option<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retention: Option<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording: Option<OriginalVerificationRecording>,
    files: [Option<Binding>; 5],
}

#[derive(Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Projection {
    token: [u64; 2],
    bytes: Binding,
}

struct Area {
    dir: Dir,
    path: PathBuf,
}

impl Area {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ObserverError> {
        let path = self.path.join(name);
        let mut file = match read_lock_file(&self.dir, name, &path) {
            Ok(file) => file,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes)
            .map_err(|source| ObserverError::Read { path, source })?;
        Ok(Some(bytes))
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), ObserverError> {
        evidence_store::atomic_replace_cap_strict(&self.dir, name, &self.path.join(name), bytes)
    }

    fn remove(&self, name: &str) -> Result<(), ObserverError> {
        match self.dir.remove_file(name) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(ObserverError::Read {
                path: self.path.join(name),
                source,
            }),
        }
    }
}

pub(super) struct RecordStore<'a> {
    subject: &'a LockedSubject,
    active: Area,
    evidence: Area,
    active_files: Area,
    evidence_files: Area,
    legacy: bool,
}

impl<'a> RecordStore<'a> {
    pub(super) fn open(subject: &'a LockedSubject) -> Result<Self, ObserverError> {
        Self::open_storage(subject, false, true)
    }

    pub(super) fn open_existing(subject: &'a LockedSubject) -> Result<Self, ObserverError> {
        Self::open_storage(subject, false, false)
    }

    fn open_storage(
        subject: &'a LockedSubject,
        legacy: bool,
        create: bool,
    ) -> Result<Self, ObserverError> {
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        let root = subject.pinned_root.directory()?;
        let ai_path = subject.root.join(".ai");
        let ai = open_cap_directory_nofollow_strict(&root, ".ai", &ai_path)?;
        let items =
            open_cap_directory_nofollow_strict(&ai, "work-items", &ai_path.join("work-items"))?;
        let active = ai_path.join("work-items/active");
        let evidence = ai_path.join("evidence");
        let active_files = Area {
            dir: open_cap_directory_nofollow_strict(&items, "active", &active)?,
            path: active,
        };
        let evidence_files = Area {
            dir: open_cap_directory_nofollow_strict(&ai, "evidence", &evidence)?,
            path: evidence,
        };
        let journal = |files: &Area| -> Result<Area, ObserverError> {
            let (dir, path) = if legacy {
                (
                    files
                        .dir
                        .try_clone()
                        .map_err(|source| ObserverError::Read {
                            path: files.path.clone(),
                            source,
                        })?,
                    files.path.clone(),
                )
            } else if create {
                private_records(&subject.root, &files.dir, &files.path)?
            } else {
                let path = files.path.join(PRIVATE_RECORDS);
                let dir = open_cap_directory_nofollow_strict(&files.dir, PRIVATE_RECORDS, &path)?;
                (dir, path)
            };
            Ok(Area { dir, path })
        };
        Ok(Self {
            subject,
            active: journal(&active_files)?,
            evidence: journal(&evidence_files)?,
            active_files,
            evidence_files,
            legacy,
        })
    }

    fn directory_ids(&self) -> Result<[[u64; 2]; 2], ObserverError> {
        Ok([
            legacy_closeout_source::directory_identity(
                &self.active_files.path,
                &self.active_files.dir,
            )?,
            legacy_closeout_source::directory_identity(
                &self.evidence_files.path,
                &self.evidence_files.dir,
            )?,
        ])
    }

    fn require_current(&self) -> Result<(), ObserverError> {
        let current = Self::open_storage(self.subject, self.legacy, false)?;
        if self.directory_ids()? != current.directory_ids()?
            || legacy_closeout_source::directory_identity(&self.active.path, &self.active.dir)?
                != legacy_closeout_source::directory_identity(
                    &current.active.path,
                    &current.active.dir,
                )?
            || legacy_closeout_source::directory_identity(&self.evidence.path, &self.evidence.dir)?
                != legacy_closeout_source::directory_identity(
                    &current.evidence.path,
                    &current.evidence.dir,
                )?
        {
            return Err(self.incomplete());
        }
        Ok(())
    }

    fn incomplete(&self) -> ObserverError {
        ObserverError::State {
            path: self.subject.verification.path.clone(),
            message: "verification_publication_incomplete".into(),
        }
    }

    fn name(&self, suffix: &str) -> String {
        format!(".{}.verification-{suffix}", self.subject.work_item_id)
    }

    fn backup(&self, index: usize) -> &Area {
        if index == 0 {
            &self.evidence
        } else {
            &self.active
        }
    }

    fn file(&self, index: usize) -> (&Area, String) {
        let area = if index == 0 {
            &self.evidence_files
        } else {
            &self.active_files
        };
        (
            area,
            format!("{}.{}", self.subject.work_item_id, FILES[index]),
        )
    }

    fn token(&self, name: &str) -> Result<Option<[u64; 2]>, ObserverError> {
        let path = self.evidence.path.join(name);
        match read_lock_file(&self.evidence.dir, name, &path) {
            Ok(file) => file_identity(&path, &file).map(Some),
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn retention_bytes(&self) -> Result<Option<Vec<u8>>, ObserverError> {
        let name = format!("{}.retention.json", self.subject.work_item_id);
        let path = self.evidence_files.path.join(&name);
        match legacy_closeout_source::read_regular_cap_bounded(
            &self.evidence_files.dir,
            &name,
            &path,
            8192,
        ) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn generation(
        &self,
        token: [u64; 2],
        retain: bool,
        recording: Option<OriginalVerificationRecording>,
    ) -> Result<Generation, ObserverError> {
        let context = |suffix: &str| -> Result<Option<Binding>, ObserverError> {
            Ok(self
                .active_files
                .read(&format!("{}.{suffix}", self.subject.work_item_id))?
                .as_deref()
                .map(Binding::of))
        };
        let mut files = std::array::from_fn(|_| None);
        for (i, binding) in files.iter_mut().enumerate() {
            let (area, name) = self.file(i);
            let bytes = area.read(&name)?;
            *binding = bytes.as_deref().map(Binding::of);
            if retain && let Some(bytes) = bytes {
                self.backup(i)
                    .put(&self.name(&format!("previous-{i}")), &bytes)?;
            }
        }
        Ok(Generation {
            schema_version: 1,
            repository: self.subject.repository_id.clone(),
            work_item: self.subject.work_item_id.clone(),
            lock: self.subject.lock_identity,
            directories: self.directory_ids()?,
            token,
            contract: context("contract.json")?.ok_or_else(|| self.incomplete())?,
            events: context("events.jsonl")?,
            retention: self.retention_bytes()?.as_deref().map(Binding::of),
            recording,
            files,
        })
    }

    fn describe(&self, name: &str, generation: &impl Serialize) -> Result<(), ObserverError> {
        let bytes = serde_json::to_vec(generation).map_err(|_| self.incomplete())?;
        self.active.put(name, &bytes)?;
        self.evidence.put(name, &bytes)
    }

    fn description<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, ObserverError> {
        let read = |area: &Area| {
            legacy_closeout_source::read_regular_cap_bounded(
                &area.dir,
                name,
                &area.path.join(name),
                8192,
            )
        };
        let bytes = read(&self.active)?;
        if bytes != read(&self.evidence)? {
            return Err(self.incomplete());
        }
        reject_duplicate_json_keys(&bytes).map_err(|_| self.incomplete())?;
        serde_json::from_slice(&bytes).map_err(|_| self.incomplete())
    }

    pub(super) fn retained_cleanup_record(
        &self,
        contract: &[u8],
        evidence: &[u8],
    ) -> Result<Option<[Vec<u8>; 3]>, ObserverError> {
        self.require_current()?;
        self.subject.verification.require_committed()?;
        let selected = self.name("selected");
        let Some(token) = self.token(&selected)? else {
            return Ok(None);
        };
        let result = self.name("result");
        let record: Generation = self.description(&result)?;
        let read = |area: &Area, name: &str| {
            legacy_closeout_source::read_regular_cap_bounded(
                &area.dir,
                name,
                &area.path.join(name),
                8192,
            )
        };
        let evidence_value = parse_governance_json(&self.evidence_files.path, evidence)?;
        if record.schema_version != 1
            || record.repository != self.subject.repository_id
            || record.work_item != self.subject.work_item_id
            || record.lock != self.subject.lock_identity
            || record.directories != self.directory_ids()?
            || record.token != token
            || record.contract != Binding::of(contract)
            || record.files[0].as_ref() != Some(&Binding::of(evidence))
            || record.recording.as_ref().is_none_or(|recording| {
                evidence_value["receiptDigest"].as_str()
                    != Some(recording.receipt_digest.to_string().as_str())
            })
        {
            return Err(self.incomplete());
        }
        let records = [
            read(&self.evidence, &selected)?,
            read(&self.evidence, &result)?,
            read(&self.active, &result)?,
        ];
        if records[1] != records[2]
            || serde_json::from_slice::<Generation>(&records[1])
                .ok()
                .as_ref()
                != Some(&record)
            || self.token(&selected)? != Some(token)
        {
            return Err(self.incomplete());
        }
        self.require_current()?;
        Ok(Some(records))
    }

    pub(super) fn begin(
        &self,
        recording: Option<OriginalVerificationRecording>,
    ) -> Result<(), ObserverError> {
        let boundary = &self.subject.verification;
        boundary.require_committed()?;
        protect_compatibility_fence(self.subject)?;
        let token = self.name("open");
        self.evidence.put(&token, b"verification-record-v1")?;
        let id = self.token(&token)?.ok_or_else(|| self.incomplete())?;
        let before = self.generation(id, true, recording)?;
        self.describe(&self.name("previous"), &before)?;
        self.require_current()?;
        #[cfg(test)]
        lifecycle::verification_before_fence();
        self.evidence
            .dir
            .hard_link(&token, &boundary.directory, &boundary.name)
            .map_err(|source| boundary.io(source))
    }

    fn marker(&self) -> Result<[u64; 2], ObserverError> {
        let b = &self.subject.verification;
        let f = read_lock_file(&b.directory, &b.name, &b.path)?;
        file_identity(&b.path, &f)
    }

    pub(super) fn project(&self, path: &Path, bytes: &[u8]) -> Result<(), ObserverError> {
        let (index, area, name) = (0..FILES.len())
            .find_map(|i| {
                let (area, name) = self.file(i);
                (area.path.join(&name) == path).then_some((i, area, name))
            })
            .ok_or_else(|| self.incomplete())?;
        let token = self.marker()?;
        if self.token(&self.name("open"))? != Some(token) {
            return Err(self.incomplete());
        }
        let before: Generation = self.description(&self.name("previous"))?;
        if before.token != token
            || before.directories != self.directory_ids()?
            || area.read(&name)?.as_deref().map(Binding::of) != before.files[index]
        {
            return Err(self.incomplete());
        }
        if index == 0 {
            let retention = self.retention_bytes()?;
            let evidence = parse_governance_json(path, bytes)?;
            let policy = retention
                .as_deref()
                .map(|policy| {
                    let path = self
                        .evidence_files
                        .path
                        .join(format!("{}.retention.json", self.subject.work_item_id));
                    parse_governance_json(&path, policy)
                })
                .transpose()?;
            if !verification_generation_retention_rule::retained_generation_binding!(
                evidence.get("retention") == policy.as_ref(),
                before.retention == retention.as_deref().map(Binding::of)
            ) {
                return Err(self.incomplete());
            }
        }
        let proposed = Projection {
            token,
            bytes: Binding::of(bytes),
        };
        self.describe(&self.name(&format!("write-{index}")), &proposed)?;
        self.require_current()?;
        self.put_file(area, &name, bytes)?;
        #[cfg(test)]
        if index == 3 {
            lifecycle::verification_report_projected();
        }
        Ok(())
    }

    fn put_file(&self, area: &Area, name: &str, bytes: &[u8]) -> Result<(), ObserverError> {
        let journal = if area.path == self.active_files.path {
            &self.active
        } else {
            &self.evidence
        };
        let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
        let stage = format!(".{name}.tmp-{}-{sequence}", std::process::id());
        evidence_store::replace_cap_staged(
            &area.dir,
            name,
            &area.path.join(name),
            bytes,
            (&journal.dir, &stage),
            |_| self.require_current(),
        )
    }

    fn check_transition(
        &self,
        before: &Generation,
        current: &Generation,
    ) -> Result<(), ObserverError> {
        let subject_and_predecessor_match = before.schema_version == current.schema_version
            && before.repository == current.repository
            && before.work_item == current.work_item
            && before.directories == current.directories
            && before.lock == current.lock
            && before.token == current.token
            && before.contract == current.contract
            && before.events == current.events
            && before.recording == current.recording
            && before.files[1].is_some();
        if !verification_generation_retention_rule::retained_generation_binding!(
            subject_and_predecessor_match,
            before.retention == current.retention
        ) {
            return Err(self.incomplete());
        }
        for (i, (old, current_file)) in before.files.iter().zip(&current.files).enumerate() {
            if old != current_file {
                let projected: Projection = self.description(&self.name(&format!("write-{i}")))?;
                if projected.token != current.token
                    || Some(&projected.bytes) != current_file.as_ref()
                {
                    return Err(self.incomplete());
                }
            }
        }
        Ok(())
    }

    fn select(&self, generation: &Generation) -> Result<(), ObserverError> {
        let open = self.name("open");
        let committed = self.name("selected");
        if self.token(&open)? != Some(generation.token) || self.marker()? != generation.token {
            return Err(self.incomplete());
        }
        self.describe(&self.name("result"), generation)?;
        self.require_current()?;
        self.evidence
            .dir
            .rename(&open, &self.evidence.dir, &committed)
            .map_err(|source| ObserverError::Read {
                path: self.evidence.path.join(committed),
                source,
            })?;
        #[cfg(test)]
        lifecycle::verification_generation_selected();
        self.release(generation.token)
    }

    fn release(&self, token: [u64; 2]) -> Result<(), ObserverError> {
        self.require_current()?;
        if self.marker()? != token || self.token(&self.name("selected"))? != Some(token) {
            return Err(self.incomplete());
        }
        let result: Generation = self.description(&self.name("result"))?;
        let retain_original = result.recording.is_some();
        self.subject.verification.finish()?;
        #[cfg(test)]
        lifecycle::verification_after_fence();
        let discard = || -> Result<(), ObserverError> {
            for i in 0..FILES.len() {
                let write = self.name(&format!("write-{i}"));
                self.active.remove(&write)?;
                self.evidence.remove(&write)?;
                self.backup(i)
                    .remove(&self.name(&format!("previous-{i}")))?;
            }
            let previous = self.name("previous");
            self.active.remove(&previous)?;
            self.evidence.remove(&previous)?;
            if !retain_original {
                let result = self.name("result");
                self.active.remove(&result)?;
                self.evidence.remove(&result)?;
                self.evidence.remove(&self.name("selected"))?;
            }
            Ok(())
        };
        let _ = discard();
        Ok(())
    }

    pub(super) fn commit(&self) -> Result<(), ObserverError> {
        let previous: Generation = self.description(&self.name("previous"))?;
        let after = self.generation(self.marker()?, false, previous.recording.clone())?;
        self.check_transition(&previous, &after)?;
        self.select(&after)
    }

    pub(super) fn has_committed_recording(
        &self,
        recording: &OriginalVerificationRecording,
    ) -> Result<bool, ObserverError> {
        self.subject.verification.require_committed()?;
        let Some(token) = self.token(&self.name("selected"))? else {
            return Ok(false);
        };
        let result: Generation = self.description(&self.name("result"))?;
        Ok(result.recording.as_ref() == Some(recording)
            && result == self.generation(token, false, result.recording.clone())?)
    }

    pub(super) fn bound_pending_recording(
        &self,
    ) -> Result<Option<OriginalVerificationRecording>, ObserverError> {
        let id = self.marker()?;
        let committed = self.token(&self.name("selected"))? == Some(id);
        if !committed && self.token(&self.name("open"))? != Some(id) {
            return Err(self.incomplete());
        }
        let record: Generation =
            self.description(&self.name(if committed { "result" } else { "previous" }))?;
        let Some(recording) = record.recording.clone() else {
            return Ok(None);
        };
        let current = self.generation(id, false, Some(recording.clone()))?;
        if committed {
            if record != current {
                return Err(self.incomplete());
            }
        } else {
            self.check_transition(&record, &current)?;
        }
        Ok(Some(recording))
    }

    pub(super) fn continue_existing_recording(
        &self,
        recording: &OriginalVerificationRecording,
    ) -> Result<bool, ObserverError> {
        let id = self.marker()?;
        let committed = self.token(&self.name("selected"))? == Some(id);
        if !committed && self.token(&self.name("open"))? != Some(id) {
            return Err(self.incomplete());
        }
        let record: Generation =
            self.description(&self.name(if committed { "result" } else { "previous" }))?;
        match decide_recording_resume!(record.recording.as_ref() == Some(recording), committed) {
            RecordingResume::Refuse => Err(self.incomplete()),
            RecordingResume::ReleaseSelected => {
                if record != self.generation(id, false, record.recording.clone())? {
                    return Err(self.incomplete());
                }
                self.release(id)?;
                Ok(true)
            }
            RecordingResume::RestoreSameGeneration => {
                let current = self.generation(id, false, record.recording.clone())?;
                self.restore_previous(id, &record, &current)?;
                Ok(false)
            }
        }
    }

    pub(super) fn recover(&self) -> Result<(), ObserverError> {
        let id = self.marker()?;
        let committed = self.token(&self.name("selected"))? == Some(id);
        if !committed && self.token(&self.name("open"))? != Some(id) {
            if !self.legacy {
                return Self::open_storage(self.subject, true, false)?.recover();
            }
            return Err(self.incomplete());
        }
        let record: Generation =
            self.description(&self.name(if committed { "result" } else { "previous" }))?;
        if record.recording.is_some() {
            return Err(ObserverError::State {
                path: self.subject.verification.path.clone(),
                message: "verification_publication_pending: preserve the bound attempt and use exact verification recording recovery; do not rerun verification".into(),
            });
        }
        let current = self.generation(id, false, record.recording.clone())?;
        if committed {
            if record != current {
                return Err(self.incomplete());
            }
            return self.release(id);
        }
        self.restore_previous(id, &record, &current)?;
        self.select(&record)
    }

    fn restore_previous(
        &self,
        id: [u64; 2],
        record: &Generation,
        current: &Generation,
    ) -> Result<(), ObserverError> {
        self.check_transition(record, current)?;
        let mut restore = Vec::new();
        for (i, binding) in record.files.iter().enumerate() {
            if *binding == current.files[i] {
                continue;
            }
            let (area, name) = self.file(i);
            let bytes = match binding {
                Some(binding) => {
                    let area = self.backup(i);
                    let saved = self.name(&format!("previous-{i}"));
                    let bytes = legacy_closeout_source::read_regular_cap_bounded(
                        &area.dir,
                        &saved,
                        &area.path.join(&saved),
                        binding.bytes,
                    )?;
                    if Binding::of(&bytes) != *binding {
                        return Err(self.incomplete());
                    }
                    Some(bytes)
                }
                None => None,
            };
            restore.push((area, name, bytes));
        }
        self.require_current()?;
        for (area, name, bytes) in restore {
            match bytes {
                Some(bytes) => self.put_file(area, &name, &bytes)?,
                None => area.remove(&name)?,
            }
        }
        if &self.generation(id, false, record.recording.clone())? != record {
            return Err(self.incomplete());
        }
        Ok(())
    }
}
