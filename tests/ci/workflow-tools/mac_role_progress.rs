use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) struct Marks {
    root: Option<PathBuf>,
    scope: &'static str,
    lane: &'static str,
    origin: Instant,
}

impl Marks {
    fn new(root: &Path, scope: &'static str, lane: &'static str) -> Self {
        let root = root.join("mac-live-progress");
        let root = fs::symlink_metadata(&root)
            .ok()
            .filter(|meta| meta.is_dir())
            .map(|_| root);
        Self {
            root,
            scope,
            lane,
            origin: Instant::now(),
        }
    }

    pub(super) fn scoped(root: &Path, scope: &'static str, lane: &str) -> Self {
        match (scope, lane) {
            ("batch", "all") => Self::new(root, scope, "all"),
            ("role", "libraries-docs") => Self::new(root, scope, "libraries-docs"),
            ("role", "harness-a") => Self::new(root, scope, "harness-a"),
            ("role", "harness-b") => Self::new(root, scope, "harness-b"),
            ("dispatch" | "cargo", _) => {
                let parent = root
                    .parent()
                    .filter(|path| path.file_name().is_some_and(|n| n == "mac-role-work"));
                let Some(phase_root) = parent.and_then(Path::parent) else {
                    return Self::disabled();
                };
                match (root.file_name().and_then(|name| name.to_str()), lane) {
                    (Some("libraries-docs"), "libraries") => {
                        Self::new(phase_root, scope, "libraries")
                    }
                    (Some("libraries-docs"), "rustdoc") => Self::new(phase_root, scope, "rustdoc"),
                    (Some("harness-a"), "harness-a") => Self::new(phase_root, scope, "harness-a"),
                    (Some("harness-b"), "harness-b") => Self::new(phase_root, scope, "harness-b"),
                    _ => Self::disabled(),
                }
            }
            _ => Self::disabled(),
        }
    }

    pub(super) fn disabled() -> Self {
        Self {
            root: None,
            scope: "disabled",
            lane: "none",
            origin: Instant::now(),
        }
    }

    pub(super) fn enter(&self, stage: &'static str) {
        self.write(stage, "enter", "enter");
    }

    pub(super) fn leave(&self, stage: &'static str, passed: bool) {
        self.write(stage, "leave", if passed { "0" } else { "error" });
    }

    pub(super) fn code(&self, stage: &'static str, code: Option<i32>) {
        if let Some(code) = code {
            self.write(stage, "leave", &code.to_string());
        } else {
            self.leave(stage, false);
        }
    }

    pub(super) fn wrap<T, E>(
        &self,
        stage: &'static str,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.enter(stage);
        let result = run();
        self.leave(stage, result.is_ok());
        result
    }

    fn write(&self, stage: &str, suffix: &str, result: &str) {
        let Some(root) = &self.root else {
            return;
        };
        let name = format!("{}.{}.{stage}.{suffix}", self.scope, self.lane);
        let staging = root.join(format!("{name}.pending"));
        if let Ok(mut file) = File::create_new(&staging)
            && writeln!(file, "{} {result}", self.origin.elapsed().as_millis()).is_ok()
        {
            drop(file);
            let _ = fs::rename(staging, root.join(name));
        }
    }
}
