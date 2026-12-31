use super::{FileRecord, ReleaseError, ReleaseManifest, validate_commit, validate_digest};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceProjection<'a> {
    pub commit: &'a str,
    pub tree: &'a str,
    pub members: &'a [FileRecord],
    pub engineering_documents: &'a [FileRecord],
    pub structural_evidence: &'a [FileRecord],
}

pub struct SourceExpectation<'a> {
    pub release: &'a ReleaseManifest,
    pub projection: SourceProjection<'a>,
    pub archive_bytes: u64,
    pub archive_sha256: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceScope<'a> {
    tree: &'a str,
    archive_bytes: u64,
    archive_sha256: &'a str,
    members_sha256: String,
    engineering_documents: &'a [FileRecord],
    structural_evidence: &'a [FileRecord],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScopedManifest<'a> {
    #[serde(flatten)]
    release: ReleaseManifest,
    source_scope: SourceScope<'a>,
}

fn invalid(message: &str) -> ReleaseError {
    ReleaseError::Invalid(message.to_owned())
}

fn validate_members(members: &[FileRecord]) -> Result<(), ReleaseError> {
    let mut spelling = BTreeSet::new();
    let mut total = 0u64;
    for member in members {
        let path = &member.filename;
        if path.contains(['\\', ':'])
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            || !spelling.insert(path.to_lowercase())
        {
            return Err(invalid("ambiguous source member name"));
        }
        validate_digest(&member.sha256, "source member")?;
        total = total
            .checked_add(member.bytes)
            .ok_or_else(|| invalid("source size overflow"))?;
    }
    for path in &spelling {
        if path
            .match_indices('/')
            .any(|(i, _)| spelling.contains(&path[..i]))
        {
            return Err(invalid("source member also names a directory"));
        }
    }
    if !members.is_sorted_by(|a, b| a.filename < b.filename) {
        return Err(invalid("source members must be strictly ordered"));
    }
    Ok(())
}

fn check_subset(members: &[FileRecord], subset: &[FileRecord]) -> Result<(), ReleaseError> {
    if subset.is_empty() || !subset.is_sorted_by(|a, b| a.filename < b.filename) {
        return Err(invalid("missing or unordered source role members"));
    }
    for entry in subset {
        let index = members
            .binary_search_by(|member| member.filename.cmp(&entry.filename))
            .map_err(|_| invalid("required source member missing"))?;
        if members[index] != *entry {
            return Err(invalid("required source member differs"));
        }
    }
    Ok(())
}

impl SourceExpectation<'_> {
    fn comparison_bytes(&self) -> Result<Vec<u8>, ReleaseError> {
        self.release.validate()?;
        let projection = self.projection;
        if self.release.schema_version != 2 || self.release.commit != projection.commit {
            return Err(invalid("full release and source revision required"));
        }
        validate_commit(projection.tree)?;
        validate_digest(self.archive_sha256, "source archive")?;
        if self.archive_bytes == 0 {
            return Err(invalid("empty source archive"));
        }
        let members = projection.members;
        validate_members(members)?;
        if !members
            .iter()
            .any(|f| f.filename == "Cargo.lock" && f.sha256 == self.release.cargo_lock_sha256)
        {
            return Err(invalid("source lock does not match release"));
        }
        check_subset(members, projection.engineering_documents)?;
        check_subset(members, projection.structural_evidence)?;
        let mut release = self.release.clone();
        release.schema_version = 4;
        let source_scope = SourceScope {
            tree: projection.tree,
            archive_bytes: self.archive_bytes,
            archive_sha256: self.archive_sha256,
            members_sha256: hex::encode(Sha256::digest(serde_json::to_vec(members)?)),
            engineering_documents: projection.engineering_documents,
            structural_evidence: projection.structural_evidence,
        };
        let mut bytes = serde_json::to_vec(&ScopedManifest {
            release,
            source_scope,
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn compare_source_scope(
        &self,
        manifest_bytes: &[u8],
        archive: &[u8],
        observed: SourceProjection<'_>,
    ) -> Result<(), ReleaseError> {
        if self.projection != observed {
            return Err(invalid("source projection differs from expectation"));
        }
        if u64::try_from(archive.len()).ok() != Some(self.archive_bytes)
            || hex::encode(Sha256::digest(archive)) != self.archive_sha256
        {
            return Err(invalid("source archive differs from expectation"));
        }
        if self.comparison_bytes()? != manifest_bytes {
            return Err(invalid(
                "source manifest differs from canonical expectation",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{ArtifactRecord, HISTORICAL_PLATFORMS, versioned_platforms};
    fn record(name: &str, bytes: &[u8]) -> FileRecord {
        FileRecord {
            filename: name.to_owned(),
            bytes: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(bytes)),
        }
    }

    fn release(schema_version: u32, commit: &str, lock: &str) -> ReleaseManifest {
        let version = if schema_version == 1 {
            "0.1.0"
        } else {
            "2.0.1"
        };
        let tag = format!("v{version}");
        let platforms = match schema_version {
            1 => &HISTORICAL_PLATFORMS[..],
            3 => &versioned_platforms(version)[..1],
            _ => &versioned_platforms(version)[..],
        };
        let mut artifacts: Vec<_> = platforms
            .iter()
            .map(|p| {
                let base = format!("ai-cockpit-{tag}-{}", p.target);
                let archive = record(&format!("{base}.{}", p.extension), b"platform");
                ArtifactRecord {
                    target: p.target.into(),
                    os: p.os.into(),
                    architecture: p.architecture.into(),
                    runner_image: p.runner_image.into(),
                    provenance_subject: archive.filename.clone(),
                    archive,
                    sbom: record(&format!("{base}.spdx.json"), b"sbom"),
                }
            })
            .collect();
        artifacts.sort_by(|a, b| a.target.cmp(&b.target));
        ReleaseManifest {
            schema_version,
            product: "ai-cockpit".into(),
            package: "cockpit-cli".into(),
            version: version.into(),
            tag,
            commit: commit.into(),
            cargo_lock_sha256: lock.into(),
            artifacts,
        }
    }

    const COMMIT: &str = "0123456789012345678901234567890123456789";
    const TREE: &str = "1111111111111111111111111111111111111111";
    const TAR: &[u8] = b"synthetic source bytes";

    fn sample(test: impl FnOnce(SourceExpectation<'_>, &[u8])) {
        let members = [
            record("Cargo.lock", b"lock"),
            record("Guide.md", b"guide"),
            record("Mixed.md", b"mixed"),
            record("Other.md", b"unknown"),
            record("Record.md", b"review"),
        ];
        let evidence = [members[2].clone(), members[4].clone()];
        let release = release(2, COMMIT, &members[0].sha256);
        let expected = SourceExpectation {
            release: &release,
            projection: SourceProjection {
                commit: COMMIT,
                tree: TREE,
                members: &members,
                engineering_documents: &members[1..3],
                structural_evidence: &evidence,
            },
            archive_bytes: TAR.len() as u64,
            archive_sha256: &record("source", TAR).sha256,
        };
        let canonical = expected.comparison_bytes().unwrap();
        test(expected, &canonical);
    }

    #[test]
    fn legacy_manifests_preserve_bytes_and_refuse_scoped_input() {
        sample(|expected, bytes| {
            for schema in 1..=3 {
                let original = release(schema, COMMIT, &expected.release.cargo_lock_sha256);
                let wire = original.canonical_bytes().unwrap();
                let parsed =
                    ReleaseManifest::parse_str(std::str::from_utf8(&wire).unwrap()).unwrap();
                assert_eq!(parsed, original);
                assert_eq!(parsed.canonical_bytes().unwrap(), wire);
                assert_eq!(parsed.is_selected_target(), schema == 3);
                if schema != 2 {
                    assert!(
                        SourceExpectation {
                            release: &parsed,
                            ..expected
                        }
                        .comparison_bytes()
                        .is_err()
                    );
                }
            }
            assert!(ReleaseManifest::parse_str(std::str::from_utf8(bytes).unwrap()).is_err());
            let mut malformed = expected.release.clone();
            malformed.artifacts.pop();
            assert!(
                SourceExpectation {
                    release: &malformed,
                    ..expected
                }
                .comparison_bytes()
                .is_err()
            );
        });
    }

    #[test]
    fn full_scope_preserves_overlapping_and_unclassified_members() {
        sample(|expected, bytes| {
            expected
                .compare_source_scope(bytes, TAR, expected.projection)
                .unwrap();
            let wire: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(wire["schemaVersion"], 4);
            let scope = &wire["sourceScope"];
            assert_eq!(scope["engineeringDocuments"][1]["filename"], "Mixed.md");
            assert_eq!(scope["structuralEvidence"][0]["filename"], "Mixed.md");
            let mut changed = expected.projection.members.to_vec();
            changed[3] = record("Other.md", b"different");
            let other = SourceExpectation {
                projection: SourceProjection {
                    members: &changed,
                    ..expected.projection
                },
                ..expected
            };
            assert_ne!(other.comparison_bytes().unwrap(), bytes);
            assert!(
                expected
                    .compare_source_scope(bytes, TAR, other.projection)
                    .is_err()
            );
        });
    }

    #[test]
    fn identity_canonical_bytes_and_role_sets_must_match() {
        sample(|expected, bytes| {
            let p = expected.projection;
            for other in [
                SourceProjection { commit: TREE, ..p },
                SourceProjection { tree: COMMIT, ..p },
                SourceProjection {
                    members: &p.members[..4],
                    ..p
                },
                SourceProjection {
                    engineering_documents: &p.engineering_documents[..1],
                    ..p
                },
                SourceProjection {
                    structural_evidence: &p.structural_evidence[1..],
                    ..p
                },
            ] {
                assert!(expected.compare_source_scope(bytes, TAR, other).is_err());
            }
            assert!(
                expected
                    .compare_source_scope(&bytes[..bytes.len() - 1], TAR, p)
                    .is_err()
            );
            let mut archive = TAR.to_vec();
            archive[0] = b'x';
            assert!(expected.compare_source_scope(bytes, &archive, p).is_err());
            assert!(expected.compare_source_scope(bytes, &TAR[1..], p).is_err());
        });
    }

    #[test]
    fn source_records_require_exact_members_order_and_bounds() {
        sample(|expected, _| {
            let p = expected.projection;
            let mut changed = p.members.to_vec();
            changed.swap(1, 2);
            assert!(validate_members(&changed).is_err());
            changed[2] = changed[1].clone();
            assert!(validate_members(&changed).is_err());
            changed = p.members.to_vec();
            changed[1].bytes = u64::MAX;
            assert!(validate_members(&changed).is_err());
            assert!(check_subset(p.members, &[]).is_err());
            assert!(check_subset(p.members, &[record("Guide.md", b"changed")]).is_err());
            assert!(check_subset(p.members, &[record("Nonexistent.md", b"guide")]).is_err());
            assert!(
                SourceExpectation {
                    projection: SourceProjection {
                        members: &p.members[1..],
                        ..p
                    },
                    ..expected
                }
                .comparison_bytes()
                .is_err()
            );
        });
    }
}
