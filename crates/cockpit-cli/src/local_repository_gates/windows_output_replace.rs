use anyhow::{Context, Result};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::Storage::FileSystem::{
        FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
    },
    Win32::{
        Foundation::{GENERIC_WRITE, RtlNtStatusToDosError},
        Storage::FileSystem::DELETE,
        System::IO::IO_STATUS_BLOCK,
    },
};

pub(super) fn prepare_options(options: &mut OpenOptions) {
    options.access_mode(GENERIC_WRITE | DELETE);
}

fn rename_open_file(file: &File, leaf: &OsStr) -> io::Result<()> {
    let name = leaf.encode_wide().collect::<Vec<_>>();
    let header = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let name_bytes = name
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "rename name is too long"))?;
    let len = header
        .checked_add(name_bytes as usize)
        .and_then(|n| n.checked_add(std::mem::size_of::<u16>()))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "rename buffer is too long"))?;
    let mut storage = vec![0_usize; (len as usize).div_ceil(std::mem::size_of::<usize>())];
    let information = storage.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status_block = IO_STATUS_BLOCK::default();
    let status = unsafe {
        (*information).Anonymous.ReplaceIfExists = true;
        (*information).RootDirectory = std::ptr::null_mut();
        (*information).FileNameLength = name_bytes;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            (*information).FileName.as_mut_ptr(),
            name.len(),
        );
        NtSetInformationFile(
            file.as_raw_handle().cast(),
            &mut status_block,
            information.cast(),
            len,
            FileRenameInformation,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    }
}

fn destination_delete_probe(path: &Path) -> Option<i32> {
    OpenOptions::new()
        .access_mode(DELETE)
        .open(path)
        .err()
        .and_then(|error| error.raw_os_error())
}

pub(super) fn replace(file: &File, temporary: &Path, path: &Path) -> Result<()> {
    let path = std::path::absolute(path).context("resolve absolute Windows output path")?;
    let temporary = std::path::absolute(temporary).context("resolve Windows staging path")?;
    anyhow::ensure!(
        temporary.parent() == path.parent(),
        "Windows atomic output must rename within its staging directory"
    );
    let leaf = path
        .file_name()
        .context("Windows output has no file name")?;
    let started = Instant::now();
    let deadline = started + Duration::from_millis(250);
    let mut attempts = 0;
    loop {
        attempts += 1;
        match rename_open_file(file, leaf) {
            Ok(()) => return Ok(()),
            Err(error)
                if matches!(error.raw_os_error(), Some(32 | 33)) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                let source_present = fs::symlink_metadata(&temporary).is_ok();
                let destination_present = fs::symlink_metadata(&path).is_ok();
                let destination_delete_error = destination_delete_probe(&path);
                return Err(error).with_context(|| format!(
                    "replace local output by original Windows handle within its original parent: destination={:?} attempts={attempts} elapsedMs={} sourcePresent={source_present} destinationPresent={destination_present} destinationDeleteProbeError={destination_delete_error:?}",
                    path.file_name(), started.elapsed().as_millis()
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

    #[test]
    fn hosted_output_can_publish_under_pinned_ancestors_without_releasing_directory_custody() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let parent = root.join("target");
        fs::create_dir(&parent).unwrap();
        let _root_pin = cockpit_repository::open_windows_output_directory(&root).unwrap();
        let _parent_pin = cockpit_repository::open_windows_output_directory(&parent).unwrap();
        let report = parent.join("provider-gate-report.json");
        super::super::write_output_atomically(&report, b"first report").unwrap();
        super::super::write_output_atomically(&report, b"replacement report").unwrap();
        assert_eq!(fs::read(&report).unwrap(), b"replacement report");
        assert!(fs::rename(&parent, root.join("renamed")).is_err());
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
    }

    #[test]
    fn source_delete_custody_prevents_incompatible_reader_and_publishes_exact_bytes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let source = root.join("stage.tmp");
        let destination = root.join("report.json");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        prepare_options(&mut options);
        let mut writer = options.open(&source).unwrap();
        writer.write_all(b"fixture").unwrap();
        writer.sync_all().unwrap();
        let error = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&source)
            .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(32));
        replace(&writer, &source, &destination).unwrap();
        drop(writer);
        assert!(!source.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"fixture");
    }
}
