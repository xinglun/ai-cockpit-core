use std::{
    fs::{self, File},
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, Prefix},
    ptr,
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FileAttributeTagInfo, GetFileInformationByHandleEx,
        MAXIMUM_REPARSE_DATA_BUFFER_SIZE,
    },
    System::{
        IO::DeviceIoControl, Ioctl::FSCTL_SET_REPARSE_POINT,
        SystemServices::IO_REPARSE_TAG_MOUNT_POINT,
    },
};

pub(super) fn junction(link: &Path, target: &Path) {
    let target = target.canonicalize().expect("resolve junction destination");
    assert!(target.is_dir(), "junction destination must be a directory");
    let reparse_data = mount_point_data(&target);
    fs::create_dir(link).expect("create empty junction directory");
    let handle = File::options()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(link)
        .expect("open empty junction directory without following a reparse point");
    let mut returned = 0;
    let result = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            FSCTL_SET_REPARSE_POINT,
            reparse_data.as_ptr().cast(),
            u32::try_from(reparse_data.len()).expect("bounded input size"),
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        )
    };
    assert_ne!(
        result,
        0,
        "set junction {link:?} to {target:?}: {}",
        io::Error::last_os_error()
    );
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    let result = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut tag).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    assert_ne!(
        result,
        0,
        "read junction tag: {}",
        io::Error::last_os_error()
    );
    assert_ne!(tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT, 0);
    assert_eq!(tag.ReparseTag, IO_REPARSE_TAG_MOUNT_POINT);
}

fn mount_point_data(target: &Path) -> Vec<u8> {
    const OUTER_HEADER_BYTES: usize = 8;
    const MOUNT_HEADER_BYTES: usize = 8;
    const WCHAR_BYTES: usize = size_of::<u16>();
    let mut print_name: Vec<u16> = target.as_os_str().encode_wide().collect();
    match target.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(_) => {
                print_name.drain(..4);
            }
            Prefix::Disk(_) => {}
            _ => panic!("junction destination must be on a local drive: {target:?}"),
        },
        _ => panic!("junction destination must be absolute: {target:?}"),
    };
    assert!(target.is_absolute() && !print_name.contains(&0));
    let substitute_name: Vec<u16> = r"\??\"
        .encode_utf16()
        .chain(print_name.iter().copied())
        .collect();
    let substitute_length = substitute_name.len() * WCHAR_BYTES;
    let print_offset = substitute_length + WCHAR_BYTES;
    let print_length = print_name.len() * WCHAR_BYTES;
    let data_length = MOUNT_HEADER_BYTES + print_offset + print_length + WCHAR_BYTES;
    assert!(OUTER_HEADER_BYTES + data_length <= MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize);
    let mut bytes = Vec::with_capacity(OUTER_HEADER_BYTES + data_length);
    bytes.extend(IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    for field in [
        data_length,
        0,
        0,
        substitute_length,
        print_offset,
        print_length,
    ] {
        bytes.extend(
            u16::try_from(field)
                .expect("bounded reparse field")
                .to_le_bytes(),
        );
    }
    for code in substitute_name
        .into_iter()
        .chain([0])
        .chain(print_name)
        .chain([0])
    {
        bytes.extend(code.to_le_bytes());
    }
    bytes
}
