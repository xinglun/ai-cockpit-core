use super::{BudgetMode, Path, PathBuf, source_precheck_root};

pub(super) fn start(repository: &Path, budget_mode: BudgetMode) -> Result<PathBuf, i32> {
    #[cfg(unix)]
    if budget_mode == BudgetMode::Runtime {
        return unix::run(repository);
    }
    let root = match source_precheck_root(repository) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("{error}");
            return Err(2);
        }
    };
    match cockpit_verification::documentation_budget::check(&root, budget_mode) {
        Ok(report) => println!("{report}"),
        Err(error) => {
            eprintln!("{error:#}");
            return Err(1);
        }
    }
    Ok(root)
}

#[cfg(unix)]
mod unix {
    //! Single-call Unix host handoff for the existing Runtime source precheck.
    use super::super::{SOURCE_WORKFLOW_INPUT, validated_source_root};
    use cap_std::fs::{Dir, MetadataExt as _};
    use cockpit_verification::documentation_budget::{
        BudgetError, RuntimeBudgetBorrow, ScopedBudgetError, check_runtime_scoped,
    };
    use std::{
        fs, io,
        os::unix::fs::MetadataExt as _,
        path::{Path, PathBuf},
    };

    struct Holder<'a> {
        root: &'a Path,
        validated: &'a fs::Metadata,
        directory: Dir,
    }

    impl<'a> Holder<'a> {
        fn confirm(&self) -> io::Result<()> {
            let current = fs::symlink_metadata(self.root)?;
            let opened = self.directory.dir_metadata()?;
            let expected = (self.validated.dev(), self.validated.ino());
            if !self.validated.is_dir()
                || !current.is_dir()
                || !opened.is_dir()
                || expected != (current.dev(), current.ino())
                || expected != (opened.dev(), opened.ino())
            {
                return Err(io::Error::other(
                    "source directory identity could not be confirmed",
                ));
            }
            let input = self.directory.symlink_metadata(SOURCE_WORKFLOW_INPUT)?;
            if !input.is_file() || input.file_type().is_symlink() {
                return Err(io::Error::other(
                    "missing or unsafe canonical precheck input",
                ));
            }
            Ok(())
        }

        fn paired_input(&self) -> io::Result<RuntimeBudgetBorrow<'_>> {
            self.confirm()?;
            Ok(RuntimeBudgetBorrow {
                root: self.root,
                validated: self.validated,
                directory: &self.directory,
            })
        }
    }

    fn inspect(root: &Path, source: io::Error) -> BudgetError {
        BudgetError::File {
            action: "inspect",
            path: root.to_owned(),
            source,
        }
    }

    struct Failure {
        code: i32,
        error: BudgetError,
        terminal: Option<BudgetError>,
    }

    fn finish(
        result: Result<String, ScopedBudgetError>,
        terminal: Result<(), BudgetError>,
    ) -> Result<String, Failure> {
        match result {
            Err(ScopedBudgetError::Budget(error)) => Err(Failure {
                code: 1,
                error,
                terminal: terminal.err(),
            }),
            Err(ScopedBudgetError::Root(error)) => Err(Failure {
                code: 2,
                error,
                terminal: terminal.err(),
            }),
            Ok(report) => terminal.map(|()| report).map_err(|error| Failure {
                code: 2,
                error,
                terminal: None,
            }),
        }
    }

    fn observe(root: &Path, validated: &fs::Metadata) -> Result<String, Failure> {
        let directory =
            Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(|source| {
                Failure {
                    code: 2,
                    error: inspect(root, source),
                    terminal: None,
                }
            })?;
        let holder = Holder {
            root,
            validated,
            directory,
        };
        let result = holder
            .paired_input()
            .map_err(|e| ScopedBudgetError::Root(inspect(root, e)))
            .and_then(check_runtime_scoped);
        finish(result, holder.confirm().map_err(|e| inspect(root, e)))
    }

    fn checked(validation: anyhow::Result<(PathBuf, fs::Metadata)>) -> Result<PathBuf, i32> {
        let (root, validated) = validation.map_err(|error| {
            eprintln!("{error}");
            2
        })?;
        match observe(&root, &validated) {
            Ok(report) => {
                println!("{report}");
                Ok(root)
            }
            Err(failure) => {
                eprintln!("{:#}", failure.error);
                if let Some(error) = failure.terminal {
                    eprintln!("{error:#}");
                }
                Err(failure.code)
            }
        }
    }

    pub(super) fn run(repository: &Path) -> Result<PathBuf, i32> {
        checked(validated_source_root(repository))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn confirmed_root_lends_once_and_preserves_report() {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let file = root.join(SOURCE_WORKFLOW_INPUT);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"fixture").unwrap();
            let validated = fs::metadata(&root).unwrap();
            let directory = Dir::from_std_file(fs::File::open(&root).unwrap());
            let holder = Holder {
                root: &root,
                validated: &validated,
                directory,
            };
            let input = holder.paired_input().unwrap();
            assert_eq!(input.root, root);
            assert!(std::ptr::eq(input.validated, &validated));
            assert!(std::ptr::eq(input.directory, &holder.directory));
            let result = finish(
                Ok("ordinary report".into()),
                holder.confirm().map_err(|e| inspect(&root, e)),
            );
            assert_eq!(result.ok().as_deref(), Some("ordinary report"));
            assert_eq!(fs::read(file).unwrap(), b"fixture");
        }

        #[test]
        fn original_root_failure_precedes_borrow() {
            assert_eq!(checked(Err(anyhow::anyhow!("original validation"))), Err(2));
        }

        #[test]
        fn budget_error_preserves_first_failure() {
            let first = BudgetError::Rule("first".into());
            let result = finish(
                Err(ScopedBudgetError::Budget(first)),
                Err(BudgetError::Rule("terminal".into())),
            );
            let failure = result.err().unwrap();
            assert_eq!(failure.code, 1);
            assert_eq!(failure.error.to_string(), "first");
            assert_eq!(failure.terminal.unwrap().to_string(), "terminal");
        }

        #[test]
        fn unknown_identity_cannot_confirm_success() {
            let tmp = tempfile::tempdir().unwrap();
            let other = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let validated = fs::metadata(other.path()).unwrap();
            let holder = Holder {
                root: &root,
                validated: &validated,
                directory: Dir::from_std_file(fs::File::open(&root).unwrap()),
            };
            assert!(holder.paired_input().is_err());
            let terminal = holder.confirm().map_err(|e| inspect(&root, e));
            assert_eq!(
                finish(Ok("not confirmed".into()), terminal)
                    .err()
                    .unwrap()
                    .code,
                2
            );
        }
    }
}
