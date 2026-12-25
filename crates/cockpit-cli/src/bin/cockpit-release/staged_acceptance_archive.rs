use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use zip::ZipArchive;

pub(crate) fn extract(
    archive_path: &Path,
    destination: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    if !fs::symlink_metadata(archive_path)?.is_file() {
        return Err("staged artifact archive must be a regular file".into());
    }
    if !fs::symlink_metadata(destination)?.is_dir() || fs::read_dir(destination)?.next().is_some() {
        return Err("staged artifact destination must be an empty regular directory".into());
    }
    let mut archive = ZipArchive::new(File::open(archive_path)?)?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut names = BTreeMap::new();
    for index in 0..archive.len() {
        let member = archive.by_index(index)?;
        let directory = member.is_dir();
        let path = member_path(member.name()?.as_ref(), directory)?;
        if names.insert(path.clone(), directory).is_some() {
            return Err("duplicate artifact archive path".into());
        }
        let expected_mode = if directory { 0o040000 } else { 0o100000 };
        if member.unix_mode().is_some_and(|mode| {
            let kind = mode & 0o170000;
            kind != 0 && kind != expected_mode
        }) {
            return Err("unsupported artifact archive file type".into());
        }
        entries.push((path, directory));
    }
    for (path, _) in &entries {
        if path
            .ancestors()
            .skip(1)
            .any(|parent| names.get(parent) == Some(&false))
        {
            return Err("artifact archive entry has a file as its parent".into());
        }
    }
    for (index, (path, directory)) in entries.into_iter().enumerate() {
        let path = destination.join(path);
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        if directory {
            builder.create(path)?;
        } else {
            builder.create(path.parent().ok_or("artifact entry has no parent")?)?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut output = options.open(path)?;
            io::copy(&mut archive.by_index(index)?, &mut output)?;
        }
    }
    Ok(())
}

pub(crate) fn verify_attempt_binding(
    directory: &Path,
    stage: &str,
    prior_attempt: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;
    const MAX_BINDING_BYTES: u64 = 1024 * 1024;
    let path = directory.join("phase-binding.json");
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err("artifact phase binding is missing or symlinked".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BINDING_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BINDING_BYTES {
        return Err("artifact phase binding exceeds its size limit".into());
    }
    let binding: serde_json::Value = serde_json::from_slice(&bytes)?;
    let current_run: u64 = std::env::var("GITHUB_RUN_ID")?.parse()?;
    let current_attempt: u64 = std::env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    if current_attempt.checked_sub(1) != Some(prior_attempt)
        || prior_attempt == 0
        || current_run == 0
        || !matches!(
            stage,
            "staged_adopter_acceptance" | "staged_adopter_upgrade_acceptance"
        )
        || binding["schemaVersion"].as_u64() != Some(1)
        || binding["kind"] != "staged_release_attempt_artifact"
        || !matches!(binding["state"].as_str(), Some("ready" | "not_applicable"))
        || binding["run"]["id"].as_u64() != Some(current_run)
        || binding["run"]["attempt"].as_u64() != Some(prior_attempt)
        || binding["stage"] != stage
        || binding["workflowHead"] != std::env::var("GITHUB_SHA")?
        || binding["planDigest"] != std::env::var("RELEASE_PLAN_DIGEST")?
        || binding["releaseSourceRevision"] != std::env::var("RELEASE_SOURCE_REVISION")?
    {
        return Err("artifact phase binding does not match this run, stage, workflow head, plan, source, or prior attempt".into());
    }
    Ok(())
}

fn member_path(name: &str, directory: bool) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let trimmed = if directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if trimmed.contains(['\0', '\\', ':', '\r', '\n']) {
        return Err("unsafe artifact archive path".into());
    }
    let mut path = PathBuf::new();
    for component in trimmed.split('/') {
        if matches!(component, "" | "." | "..") {
            return Err("unsafe artifact archive path".into());
        }
        path.push(component);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn extracts_acceptance_evidence_and_cache_into_a_private_empty_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let archive_path = fixture.path().join("attempt.zip");
        let destination = fixture.path().join("evidence");
        fs::create_dir(&destination).unwrap();
        let mut zip = ZipWriter::new(File::create(&archive_path).unwrap());
        zip.add_directory(".resume-cache/", SimpleFileOptions::default())
            .unwrap();
        zip.start_file(".resume-cache/to-SHA256SUMS", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"candidate checksums").unwrap();
        zip.start_file("phase-binding.json", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"bound").unwrap();
        zip.finish().unwrap();

        extract(&archive_path, &destination).unwrap();
        assert_eq!(
            fs::read(destination.join("phase-binding.json")).unwrap(),
            b"bound"
        );
        assert_eq!(
            fs::read(destination.join(".resume-cache/to-SHA256SUMS")).unwrap(),
            b"candidate checksums"
        );
        assert!(extract(&archive_path, &destination).is_err());
    }

    #[test]
    fn conflicting_inventory_is_rejected_before_writing() {
        let fixture = tempfile::tempdir().unwrap();
        let archive_path = fixture.path().join("attempt.zip");
        let destination = fixture.path().join("evidence");
        fs::create_dir(&destination).unwrap();
        let mut zip = ZipWriter::new(File::create(&archive_path).unwrap());
        zip.start_file("phase-binding.json", SimpleFileOptions::default())
            .unwrap();
        zip.start_file("phase-binding.json/child", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();

        assert!(extract(&archive_path, &destination).is_err());
        assert!(fs::read_dir(destination).unwrap().next().is_none());
    }
}
