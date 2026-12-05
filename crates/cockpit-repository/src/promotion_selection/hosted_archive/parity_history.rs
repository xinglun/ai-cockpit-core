use super::{git_revision, revision_id, tree_entry};
use cockpit_git::GitRepository;
use cockpit_verification::parity_inputs::{
    cells, governance_short_work_item_id, work_item_id_from_cell,
};
use std::{cell::OnceCell, path::Path};

const MAX_LEDGER_BYTES: usize = 4 * 1024 * 1024;
const MAX_MATCHING_COMMITS: usize = 128;

#[cfg_attr(test, derive(Debug, Eq, PartialEq))]
pub(in crate::promotion_selection) enum RegistrationEvidence {
    Confirmed,
    Late,
    Unverified,
}

pub(in crate::promotion_selection) struct PrearchiveParityHistory<'a> {
    git: GitRepository,
    tested: String,
    evidence: &'a str,
    introduction: OnceCell<Option<String>>,
}

impl<'a> PrearchiveParityHistory<'a> {
    pub(super) fn new(root: &Path, tested: &str, evidence: &'a str) -> Option<Self> {
        let git = GitRepository::discover(root).ok()?;
        git.matches_worktree_root(root).then_some(Self {
            git,
            tested: tested.to_owned(),
            evidence,
            introduction: OnceCell::new(),
        })
    }

    pub(in crate::promotion_selection) fn at_checkout(
        root: &Path,
        evidence: &'a str,
    ) -> Option<Self> {
        cockpit_git::with_read_only_observation(|| {
            let tested = git_revision(root, "HEAD^{commit}")?;
            let history = Self::new(root, &tested, evidence)?;
            history
                .git
                .require_observation_without_project_helpers()
                .ok()?;
            let path = root.join(evidence);
            let metadata = std::fs::symlink_metadata(&path).ok()?;
            if !metadata.is_file()
                || metadata.len() > MAX_LEDGER_BYTES as u64
                || !path.canonicalize().ok()?.starts_with(root)
            {
                return None;
            }
            let committed = history.bytes_at(&tested, evidence)?;
            let current = crate::read_governance_bytes(path).ok()?;
            (committed == current
                && git_revision(root, "HEAD^{commit}").as_deref() == Some(tested.as_str()))
            .then_some(history)
        })
    }

    pub(in crate::promotion_selection) fn prove(
        &self,
        id: &str,
        page: &str,
        row: &str,
        conditional: bool,
    ) -> RegistrationEvidence {
        cockpit_git::with_read_only_observation(|| {
            self.observe_evidence(id, page, row, conditional)
        })
        .unwrap_or(RegistrationEvidence::Unverified)
    }

    fn observe_evidence(
        &self,
        id: &str,
        page: &str,
        row: &str,
        conditional: bool,
    ) -> Option<RegistrationEvidence> {
        let observed = cells(row).into_iter().next()?;
        let row_id = work_item_id_from_cell(observed.first()?)?;
        if row_id != id && governance_short_work_item_id(id).as_deref() != Some(row_id.as_str()) {
            return None;
        }
        let text = self.ledger_at(&self.tested, page)?;
        let current = unique_row(&text, &row_id)?;
        if row_id != id && row_count(&text, id) != 0 {
            return None;
        }
        if current != observed {
            return None;
        }
        if !conditional {
            return Some(RegistrationEvidence::Confirmed);
        }
        let [identity, status, ..] = current.as_slice() else {
            return None;
        };
        let introduction = self
            .introduction
            .get_or_init(|| {
                self.git
                    .first_path_introduction_bounded(&self.tested, self.evidence)
                    .ok()
                    .map(|record| record.revision)
            })
            .as_deref()?;
        let own_contract = format!("`.ai/work-items/archive/{id}.contract.json`");
        let pattern = format!(
            r"^\|[[:space:]]*{}[[:space:]]*\|[[:space:]]*{}[[:space:]]*\|",
            literal_ere(identity),
            literal_ere(status),
        );
        let history = self
            .git
            .path_patch_history_bounded(&self.tested, page, &pattern, MAX_MATCHING_COMMITS)
            .ok()?;
        if !history.success {
            return None;
        }
        for (revision, path) in parse_history(&history.stdout)? {
            let Some(path) = path else {
                continue;
            };
            if revision == introduction
                || !self
                    .git
                    .is_ancestor_bounded(revision, introduction, 4096)
                    .ok()?
            {
                continue;
            }
            let candidate = self.ledger_at(revision, path)?;
            if unique_row(&candidate, &row_id).is_some_and(|row| {
                matches!(row.as_slice(), [candidate_id, candidate_status, references @ ..]
                    if candidate_id == identity && candidate_status == status
                        && (row_id == id
                            || (row_count(&candidate, id) == 0
                                && references.iter().any(|cell| cell.contains(&own_contract)))))
            }) {
                return Some(RegistrationEvidence::Confirmed);
            }
        }
        Some(RegistrationEvidence::Late)
    }

    fn ledger_at(&self, revision: &str, path: &str) -> Option<String> {
        String::from_utf8(self.bytes_at(revision, path)?).ok()
    }

    fn bytes_at(&self, revision: &str, path: &str) -> Option<Vec<u8>> {
        let entry = tree_entry(self.git.root(), revision, path)?;
        let record = std::str::from_utf8(&entry).ok()?;
        let (metadata, _) = record.split_once('\t')?;
        let object = metadata.split_ascii_whitespace().nth(2)?;
        let blob = self.git.blob_bounded(object, MAX_LEDGER_BYTES).ok()?;
        blob.success.then_some(blob.stdout)
    }
}

fn unique_row<'a>(text: &'a str, id: &str) -> Option<Vec<&'a str>> {
    let mut rows = cells(text).into_iter().filter(|row| {
        row.first()
            .and_then(|cell| work_item_id_from_cell(cell))
            .as_deref()
            == Some(id)
    });
    let row = rows.next()?;
    if row.len() < 3 || rows.next().is_some() {
        return None;
    }
    Some(row)
}

fn row_count(text: &str, id: &str) -> usize {
    cells(text)
        .into_iter()
        .filter(|row| {
            row.first()
                .and_then(|cell| work_item_id_from_cell(cell))
                .as_deref()
                == Some(id)
        })
        .count()
}

fn literal_ere(value: &str) -> String {
    let mut escaped = String::new();
    for character in value.chars() {
        if ".^$*+?()[]{}|\\".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn parse_history(bytes: &[u8]) -> Option<Vec<(&str, Option<&str>)>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let mut fields = std::str::from_utf8(bytes).ok()?.split('\0');
    let mut commits = Vec::new();
    while fields.next()?.is_empty() {
        let Some(revision) = fields.next() else {
            return Some(commits);
        };
        if commits.len() >= MAX_MATCHING_COMMITS || !revision_id(revision) {
            return None;
        }
        let status = fields.next()?.strip_prefix('\n')?;
        let path = fields.next()?;
        let observed = match status {
            "A" | "M" => Some(path),
            "D" => None,
            rename if rename.starts_with('R') && rename[1..].parse::<u8>().is_ok() => {
                Some(fields.next()?)
            }
            _ => return None,
        };
        commits.push((revision, observed));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .expect("fixture Git");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).expect("fixture Git output")
    }

    #[test]
    fn conditional_registration_requires_committed_earlier_work_item_identity() {
        let differential = [
            (
                "registered before verification",
                true,
                true,
                false,
                RegistrationEvidence::Confirmed,
            ),
            (
                "registered under a short ID with the exact archived Contract",
                true,
                true,
                true,
                RegistrationEvidence::Confirmed,
            ),
            (
                "registered with verification",
                false,
                true,
                false,
                RegistrationEvidence::Late,
            ),
            (
                "verification not committed",
                true,
                false,
                false,
                RegistrationEvidence::Unverified,
            ),
        ];
        let id = "WI-960-ledger-history";
        let current = "docs/reference/reference-parity.md";
        let former = "docs/reference/parity-before-rename.md";
        let evidence = ".ai/evidence/WI-960-ledger-history.verification.json";
        let status = "In progress → Implemented after verified close";
        for (label, prior, verified, short, expected) in differential {
            let shown_id = if short { "WI-960" } else { id };
            let early =
                format!("| {shown_id} | {status} | `.ai/work-items/archive/{id}.contract.json` |");
            let enriched = format!(
                "| {shown_id} | {status} | `.ai/work-items/archive/{id}.contract.json` `{evidence}` `.ai/decisions/{id}.finalize.json` `.ai/decisions/{id}.close.json` |"
            );
            let fixture = tempfile::tempdir().expect("fixture checkout");
            let root = fixture.path().canonicalize().expect("canonical checkout");
            git(&root, &["init", "-q"]);
            git(&root, &["config", "user.name", "Parity Fixture"]);
            git(
                &root,
                &["config", "user.email", "parity-fixture@example.invalid"],
            );
            fs::create_dir_all(root.join("docs/reference")).expect("ledger directory");
            fs::create_dir_all(root.join(".ai/evidence")).expect("verification directory");
            fs::write(root.join(former), "# Parity\n").expect("initial ledger");
            git(&root, &["config", "core.autocrlf", "false"]);
            git(&root, &["add", "."]);
            git(&root, &["commit", "-qm", "initial ledger"]);
            if prior {
                fs::write(root.join(former), format!("# Parity\n{early}\n"))
                    .expect("prearchive registration");
                git(&root, &["commit", "-qam", "register parity"]);
            }
            git(&root, &["mv", former, current]);
            git(&root, &["commit", "-qm", "rename parity ledger"]);
            if verified {
                fs::write(root.join(evidence), "{}\n").expect("verification artifact");
            }
            if !prior {
                fs::write(root.join(current), format!("# Parity\n{early}\n"))
                    .expect("register with verification");
            }
            git(&root, &["add", "."]);
            git(
                &root,
                &["commit", "--allow-empty", "-qm", "verification stage"],
            );
            fs::write(root.join(current), format!("# Parity\n{enriched}\n"))
                .expect("add receipt links");
            git(&root, &["commit", "-qam", "record evidence links"]);
            let head = git(&root, &["rev-parse", "HEAD"]);
            cockpit_git::with_read_only_observation(|| {
                let history = PrearchiveParityHistory::new(&root, head.trim(), evidence)
                    .expect("observe selected checkout");
                let actual = history.prove(id, current, &enriched, true);
                assert_eq!(actual, expected, "{label}");
            });
        }
    }
}
