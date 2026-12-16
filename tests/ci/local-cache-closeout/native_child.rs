use super::{O_NOFOLLOW_DARWIN, fail, owned, owned_dir, reject_checkout};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const MACHO_64_LE: u32 = 0xfeed_facf;
const MH_EXECUTE: u32 = 2;
#[cfg(target_arch = "x86_64")]
const CPU_TYPE: u32 = 0x0100_0007;
#[cfg(target_arch = "aarch64")]
const CPU_TYPE: u32 = 0x0100_000c;

type Identity = (u64, u64, u32, u64, i64, i64, i64, i64);

fn identity(m: &Metadata) -> Identity {
    (
        m.dev(),
        m.ino(),
        m.mode(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

pub(super) struct NativeChild<'a> {
    path: &'a Path,
    file: File,
    identity: Identity,
}

impl<'a> NativeChild<'a> {
    pub(super) fn admit(path: &'a Path) -> io::Result<Self> {
        if path.canonicalize()? != path {
            return Err(fail("use the canonical trusted native executable path"));
        }
        let parent = path
            .parent()
            .ok_or(fail("native child has no trusted parent"))?;
        owned_dir(parent)?;
        reject_checkout(parent)?;
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW_DARWIN | 0x0004)
            .open(path)?;
        let info = file.metadata()?;
        if !info.is_file() || !owned(&info) || info.mode() & 0o022 != 0 || info.mode() & 0o100 == 0
        {
            return Err(fail(
                "native child must be an owned, protected, executable regular file",
            ));
        }
        let mut header = [0; 32];
        file.read_exact(&mut header)
            .map_err(|_| fail("native child lacks a complete Mach-O header"))?;
        let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().expect("Mach-O header word"));
        let count = u64::from(word(16));
        let bytes = u64::from(word(20));
        if word(0) != MACHO_64_LE
            || word(4) != CPU_TYPE
            || word(12) != MH_EXECUTE
            || count == 0
            || count * 8 > bytes
            || 32 + bytes > info.len()
        {
            return Err(fail(
                "native child must be a thin matching macOS Mach-O executable",
            ));
        }
        let child = Self {
            path,
            file,
            identity: identity(&info),
        };
        child.recheck()?;
        Ok(child)
    }

    pub(super) fn recheck(&self) -> io::Result<&Path> {
        if identity(&self.file.metadata()?) != self.identity
            || identity(&fs::symlink_metadata(self.path)?) != self.identity
        {
            return Err(fail("native child changed after admission"));
        }
        Ok(self.path)
    }
}
