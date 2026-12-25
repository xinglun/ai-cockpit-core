use std::ffi::OsString;

const GIT_SYSTEM_DISABLED: &str = "1";
const GIT_GLOBAL_UNIX: &str = "/dev/null";
const GIT_GLOBAL_WINDOWS: &str = "NUL";

pub fn isolated_git_config() -> [(OsString, OsString); 2] {
    [
        ("GIT_CONFIG_NOSYSTEM".into(), GIT_SYSTEM_DISABLED.into()),
        (
            "GIT_CONFIG_GLOBAL".into(),
            if cfg!(windows) {
                GIT_GLOBAL_WINDOWS
            } else {
                GIT_GLOBAL_UNIX
            }
            .into(),
        ),
    ]
}
