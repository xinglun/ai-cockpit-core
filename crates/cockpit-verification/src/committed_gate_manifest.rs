pub const REGISTERED_GATE_PATH: &str = "tests/ci/repository_gate_manifest.json";
const MANIFEST_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommittedGateManifestEntry {
    oid: String,
    size: usize,
}

impl CommittedGateManifestEntry {
    pub fn parse_ls_tree(output: &str) -> Result<Self, &'static str> {
        let record = output
            .strip_suffix('\0')
            .ok_or("missing_committed_manifest")?;
        let (metadata, path) = record
            .split_once('\t')
            .ok_or("invalid_committed_manifest_entry")?;
        let mut fields = metadata.split_ascii_whitespace();
        if path != REGISTERED_GATE_PATH
            || !matches!(fields.next(), Some("100644" | "100755"))
            || fields.next() != Some("blob")
        {
            return Err("nonregular_committed_manifest_entry");
        }
        let oid = fields
            .next()
            .filter(|id| {
                id.len() == 40
                    && id.bytes().any(|b| b != b'0')
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            .ok_or("invalid_committed_manifest_oid")?;
        let size = fields
            .next()
            .and_then(|size| size.parse::<usize>().ok())
            .filter(|size| (1..=MANIFEST_LIMIT).contains(size))
            .ok_or("invalid_committed_manifest_size")?;
        if fields.next().is_some() {
            return Err("invalid_committed_manifest_entry");
        }
        Ok(Self {
            oid: oid.into(),
            size,
        })
    }

    pub fn oid(&self) -> &str {
        &self.oid
    }
    pub fn size(&self) -> usize {
        self.size
    }

    pub fn read_bytes(
        &self,
        owned_object_by_oid: impl FnOnce(&str, usize) -> Result<Vec<u8>, &'static str>,
    ) -> Result<CommittedGateManifest, &'static str> {
        let bytes = owned_object_by_oid(self.oid(), self.size())?;
        if bytes.len() != self.size() {
            return Err("committed_manifest_capture_incomplete");
        }
        Ok(CommittedGateManifest {
            entry: self.clone(),
            bytes,
        })
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct CommittedGateManifest {
    entry: CommittedGateManifestEntry,
    bytes: Vec<u8>,
}

impl CommittedGateManifest {
    pub fn entry(&self) -> &CommittedGateManifestEntry {
        &self.entry
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_manifest_entry_rejects_duplicate_symlink_truncated_or_outsize_observation() {
        let valid = format!("100644 blob {} 6\t{REGISTERED_GATE_PATH}\0", "1".repeat(40));
        let entry = CommittedGateManifestEntry::parse_ls_tree(&valid).unwrap();
        assert_eq!(
            entry
                .read_bytes(|id, size| {
                    assert_eq!(id, "1".repeat(40));
                    assert_eq!(size, 6);
                    Ok(b"test\n\n".to_vec())
                })
                .unwrap()
                .bytes(),
            b"test\n\n"
        );
        assert_eq!(
            entry.read_bytes(|_, _| Ok(b"test\n".to_vec())),
            Err("committed_manifest_capture_incomplete")
        );
        assert_eq!(
            entry.read_bytes(|_, _| Err("owned_transport_failed")),
            Err("owned_transport_failed")
        );
        for invalid in [
            format!("{valid}{valid}"),
            valid.replace("100644", "120000"),
            valid.replace(" 6\t", " 1048577\t"),
            valid.replace(".json", ".yml"),
            valid.trim_end_matches('\0').to_owned(),
            valid.replace(&"1".repeat(40), &"0".repeat(40)),
        ] {
            assert!(CommittedGateManifestEntry::parse_ls_tree(&invalid).is_err());
        }
    }
}
