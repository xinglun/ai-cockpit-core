#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "../../../../../crates/cockpit-verification/src/execution/windows_owned_process.rs"]
pub mod windows_owned_process;

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod contract {
    pub(super) const C: &str = "d9ba2d052878b703d9e98b01b5a163eeeea799b8";
    pub(super) const TREE: &str = "4a297adc7de11565daf1601dde1f3912d14d2a64";

    #[derive(Default)]
    pub(super) struct Evidence {
        pub(super) init: Option<i32>,
        pub(super) commit: Option<i32>,
        pub(super) absolute: Option<i32>,
        pub(super) relative: Option<i32>,
        pub(super) abs_family: &'static str,
        pub(super) rel_family: &'static str,
        pub(super) tmp_form: &'static str,
    }

    impl Evidence {
        pub(super) fn line(&self, phase: &str, state: &str, proof: bool) -> String {
            let numeric = |x: Option<i32>| x.map_or("none".to_owned(), |v| v.to_string());
            let family = |x| if x == "" { "none" } else { x };
            format!(
                "windows_owner_git_ab_v1 candidate={C} tree={TREE} phase={phase} state={state} tmp_form={} init_exit={} commit_exit={} absolute_exit={} relative_exit={} absolute_family={} relative_family={} common_head_bound={proof} cleanup=not_attested formal=false",
                family(self.tmp_form),
                numeric(self.init),
                numeric(self.commit),
                numeric(self.absolute),
                numeric(self.relative),
                family(self.abs_family),
                family(self.rel_family)
            )
        }
    }

    pub(super) fn stderr_family(data: &[u8]) -> &'static str {
        if data.is_empty() {
            return "none";
        }
        let Ok(text) = std::str::from_utf8(data) else {
            return "opaque";
        };
        let mut family = "opaque";
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            let kind = if lower.starts_with("fatal: invalid path ")
                || lower.starts_with("fatal: cannot create directory ")
                || lower.starts_with("fatal: unable to normalize alternate object path")
                || lower.starts_with("fatal: cannot create leading directories")
            {
                "path_error"
            } else if lower.starts_with("fatal: cannot change to ") {
                "cwd_error"
            } else if lower.starts_with("fatal: not a git repository")
                || lower.starts_with("fatal: invalid reference: ")
            {
                "git_setup_error"
            } else if lower.starts_with("fatal: ") {
                "fatal_unclassified"
            } else {
                continue;
            };
            if family != "opaque" && family != kind {
                return "opaque";
            }
            family = kind;
        }
        family
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn typed_family_discloses_no_path_or_raw_message() {
            assert_eq!(
                stderr_family(
                    b"Preparing worktree (detached HEAD a)
fatal: Invalid path 'private'
"
                ),
                "path_error"
            );
            assert_eq!(
                stderr_family(
                    b"fatal: cannot change to 'private'
"
                ),
                "cwd_error"
            );
            assert_eq!(
                stderr_family(
                    b"fatal: not a git repository
"
                ),
                "git_setup_error"
            );
            assert_eq!(
                stderr_family(
                    b"fatal: ops private
"
                ),
                "fatal_unclassified"
            );
            assert_eq!(
                stderr_family(
                    b"fatal: Invalid path 'p'
fatal: cannot change to 'q'
"
                ),
                "opaque"
            );
            assert_eq!(stderr_family(&[255]), "opaque");
            assert_eq!(stderr_family(b""), "none");
        }
        #[test]
        fn specimen_result_is_partial_evidence_with_codes() {
            let evidence = Evidence {
                init: Some(0),
                commit: Some(0),
                absolute: Some(128),
                relative: Some(0),
                abs_family: "path_error",
                rel_family: "opaque",
                tmp_form: "verbatim",
            };
            let row = evidence.line("relative", "proved_operand_contrast", true);
            assert!(row.contains("absolute_exit=128 relative_exit=0"));
            assert!(row.ends_with("common_head_bound=true cleanup=not_attested formal=false"));
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod native {
    use super::{
        contract::{Evidence, stderr_family},
        windows_owned_process::output_windows_command_until,
    };
    use anyhow::{Context, Result, ensure};
    use sha2::{Digest, Sha256};
    use std::{
        env, fs, io,
        num::NonZeroUsize,
        os::windows::fs::MetadataExt,
        path::{Component, Path, PathBuf, Prefix},
        process::{Command, Output},
        time::{Duration, Instant},
    };

    fn regular(path: &Path) -> Result<fs::Metadata> {
        let stat = fs::symlink_metadata(path)?;
        ensure!(
            stat.is_file() && stat.file_attributes() & 0x400 == 0,
            "not a regular reviewed file"
        );
        Ok(stat)
    }

    fn hash(path: &Path) -> Result<String> {
        ensure!(
            regular(path)?.len() < 512 * 1024 * 1024,
            "oversized observed binary"
        );
        let mut sha = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut sha)?;
        Ok(format!("{:x}", sha.finalize()))
    }

    fn absent(path: &Path) -> bool {
        fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    fn verbatim_disk(path: &Path) -> bool {
        matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::VerbatimDisk(_)))
    }

    fn child(command: &mut Command, cutoff: Instant, bytes: usize) -> Result<Output> {
        let cutoff = cutoff.min(Instant::now() + Duration::from_secs(15));
        Ok(output_windows_command_until(
            command,
            cutoff,
            NonZeroUsize::new(bytes).unwrap(),
        )?)
    }

    fn choose_env(cmd: &mut Command) {
        cmd.env_clear();
        for key in [
            "PATH",
            "CARGO_HOME",
            "RUSTC",
            "CARGO_NET_OFFLINE",
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
    }

    struct ContextGit<'a> {
        program: &'a Path,
        pin: &'a str,
        cwd: &'a Path,
        cutoff: Instant,
    }

    impl ContextGit<'_> {
        fn execute(
            &self,
            repo: &Path,
            as_cwd: bool,
            argv: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
        ) -> Result<Output> {
            ensure!(hash(self.program)? == self.pin, "Git changed");
            let mut cmd = Command::new(self.program);
            choose_env(&mut cmd);
            for key in [
                "HOME",
                "USERPROFILE",
                "TMP",
                "TEMP",
                "TMPDIR",
                "CARGO_TARGET_DIR",
                "CARGO_BUILD_JOBS",
                "CI_FAILURE_DIAGNOSTIC_DIR",
                "CI_FAILURE_DIAGNOSTIC_SCOPE",
            ] {
                if let Some(value) = env::var_os(key) {
                    cmd.env(key, value);
                }
            }
            cmd.current_dir(self.cwd);
            if as_cwd {
                cmd.current_dir(repo);
            } else {
                cmd.arg("-C").arg(repo);
            }
            let result = child(cmd.args(argv), self.cutoff, 32768)?;
            ensure!(hash(self.program)? == self.pin, "Git changed");
            Ok(result)
        }
    }

    #[derive(Eq, PartialEq)]
    struct Baseline {
        head: String,
        registrations: Vec<u8>,
        git_config: String,
        git_head: String,
        physical_repo: PathBuf,
        physical_linked_parent: PathBuf,
    }

    fn clean_synthetic(
        git: &ContextGit<'_>,
        repo: &Path,
        parent: &Path,
        target: &Path,
    ) -> Result<Baseline> {
        ensure!(
            absent(target) && absent(&repo.join(".git/worktrees")),
            "target or administration has appeared"
        );
        let stat = fs::symlink_metadata(repo.join(".git"))?;
        ensure!(
            stat.is_dir() && stat.file_attributes() & 0x400 == 0,
            "unexpected Git administration"
        );
        let head = git.execute(repo, false, ["rev-parse", "--verify", "HEAD"])?;
        let worktree = git.execute(repo, false, ["worktree", "list", "--porcelain"])?;
        let status = git.execute(
            repo,
            false,
            [
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored=matching",
            ],
        )?;
        let sha = std::str::from_utf8(&head.stdout)?.trim_end();
        ensure!(
            head.status.success()
                && head.stderr.is_empty()
                && worktree.status.success()
                && worktree.stderr.is_empty()
                && status.status.success()
                && status.stdout.is_empty()
                && status.stderr.is_empty()
                && matches!(sha.len(), 40 | 64)
                && sha
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                && std::str::from_utf8(&worktree.stdout)?
                    .lines()
                    .filter(|line| line.starts_with("worktree "))
                    .count()
                    == 1,
            "synthetic fixture custody unavailable"
        );
        Ok(Baseline {
            head: sha.to_owned(),
            registrations: worktree.stdout,
            git_config: hash(&repo.join(".git/config"))?,
            git_head: hash(&repo.join(".git/HEAD"))?,
            physical_repo: repo.canonicalize()?,
            physical_linked_parent: parent.canonicalize()?,
        })
    }

    fn prove_linked(
        git: &ContextGit<'_>,
        repo: &Path,
        target: &Path,
        baseline: &Baseline,
    ) -> Result<bool> {
        let info = fs::symlink_metadata(target)?;
        if !info.is_dir() || info.file_attributes() & 0x400 != 0 {
            return Ok(false);
        }
        let head = git.execute(target, true, ["rev-parse", "--verify", "HEAD"])?;
        let common = git.execute(
            target,
            true,
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        if !head.status.success()
            || !common.status.success()
            || !head.stderr.is_empty()
            || !common.stderr.is_empty()
        {
            return Ok(false);
        }
        Ok(
            std::str::from_utf8(&head.stdout)?.trim_end() == baseline.head
                && Path::new(std::str::from_utf8(&common.stdout)?.trim_end()).canonicalize()?
                    == repo.join(".git").canonicalize()?,
        )
    }

    fn worker(git: &ContextGit<'_>, role_temp: &Path) -> (String, i32) {
        let mut receipt = Evidence::default();
        let not_ready = |e: &Evidence, phase| (e.line(phase, "unbound", false), 2);
        let (Ok(primary), Ok(other)) = (tempfile::tempdir(), tempfile::tempdir()) else {
            return not_ready(&receipt, "temp");
        };
        let repo = primary.path();
        let parent = other.path();
        let target = parent.join("linked");
        let Some(base) = parent.file_name().and_then(|x| x.to_str()) else {
            return not_ready(&receipt, "temp");
        };
        receipt.tmp_form = if verbatim_disk(&target) {
            "verbatim"
        } else if matches!(target.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        {
            "drive"
        } else {
            "none"
        };
        if receipt.tmp_form == "none"
            || repo.parent().and_then(|p| p.canonicalize().ok()).as_deref() != Some(role_temp)
            || parent
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .as_deref()
                != Some(role_temp)
            || repo == parent
            || !absent(&target)
            || !base.starts_with(".tmp")
            || base.len() > 16
            || !base[4..].bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return not_ready(&receipt, "temp");
        }
        let relative = format!("../{base}/linked");
        let Ok(init) = git.execute(repo, false, ["init", "--quiet"]) else {
            return not_ready(&receipt, "init");
        };
        receipt.init = init.status.code();
        if !init.status.success() {
            return (receipt.line("init", "git_nonzero", false), 1);
        }
        let Ok(commit) = git.execute(
            repo,
            false,
            [
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "base",
            ],
        ) else {
            return not_ready(&receipt, "commit");
        };
        receipt.commit = commit.status.code();
        if !commit.status.success() {
            return (receipt.line("commit", "git_nonzero", false), 1);
        }
        let Ok(baseline) = clean_synthetic(git, repo, parent, &target) else {
            return not_ready(&receipt, "before_absolute");
        };
        if repo
            .parent()
            .and_then(|p| p.join(base).canonicalize().ok())
            .as_ref()
            != Some(&baseline.physical_linked_parent)
        {
            return not_ready(&receipt, "before_absolute");
        }
        let argv = |operand| {
            [
                "worktree".as_ref(),
                "add".as_ref(),
                "--detach".as_ref(),
                operand,
            ]
        };
        let Ok(a) = git.execute(repo, false, argv(target.as_os_str())) else {
            return not_ready(&receipt, "absolute");
        };
        receipt.absolute = a.status.code();
        receipt.abs_family = stderr_family(&a.stderr);
        if a.status.success() {
            return (
                receipt.line("absolute", "absolute_green_unresolved", false),
                0,
            );
        }
        if receipt.absolute.is_none()
            || clean_synthetic(git, repo, parent, &target).ok().as_ref() != Some(&baseline)
        {
            return not_ready(&receipt, "after_absolute");
        }
        let Ok(b) = git.execute(repo, false, argv(relative.as_ref())) else {
            return not_ready(&receipt, "relative");
        };
        receipt.relative = b.status.code();
        receipt.rel_family = stderr_family(&b.stderr);
        if !b.status.success() {
            return (
                receipt.line("relative", "relative_red_unresolved", false),
                1,
            );
        }
        if !prove_linked(git, repo, &target, &baseline).unwrap_or(false) {
            return not_ready(&receipt, "relative_proof");
        }
        (receipt.line("relative", "proved_operand_contrast", true), 0)
    }

    pub(super) fn run() -> Result<i32> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        let [mode, native_scratch, candidate, git, git_pin] = args.as_slice() else {
            anyhow::bail!("scope unavailable");
        };
        let (native_scratch, candidate, git) = (
            Path::new(native_scratch),
            Path::new(candidate),
            Path::new(git),
        );
        let git_pin = git_pin.to_str().context("Git pin missing")?;
        let cwd = candidate.join("crates/cockpit-agent");
        ensure!(
            cwd.is_dir() && git.is_absolute() && hash(git)? == git_pin,
            "reviewed inputs unavailable"
        );
        let cutoff = Instant::now() + Duration::from_secs(90);
        if mode == "worker" {
            let role = PathBuf::from(env::var_os("TMP").context("role temp missing")?);
            ensure!(
                verbatim_disk(&role)
                    && role.canonicalize()? == role
                    && role.starts_with(native_scratch.canonicalize()?)
                    && ["TEMP", "TMPDIR"]
                        .iter()
                        .all(|key| env::var_os(key).as_deref() == Some(role.as_os_str())),
                "scope temporary path unavailable"
            );
            let (result, code) = worker(
                &ContextGit {
                    program: git,
                    pin: git_pin,
                    cwd: &cwd,
                    cutoff,
                },
                &role,
            );
            println!("{result}");
            return Ok(code);
        }
        ensure!(
            mode == "parent" && native_scratch.is_dir(),
            "invalid scope request"
        );
        let phase = tempfile::tempdir_in(native_scratch)?;
        let phase_c = phase.path().canonicalize()?;
        let home = phase_c.join("home");
        fs::create_dir(&home)?;
        let owned = tempfile::Builder::new().prefix("w").tempdir_in(&phase_c)?;
        let role = owned.path().join("b");
        fs::create_dir(&role)?;
        let me = env::current_exe()?;
        let my_hash = hash(&me)?;
        let mut cmd = Command::new(&me);
        choose_env(&mut cmd);
        cmd.current_dir(&cwd)
            .arg("worker")
            .args([
                native_scratch.as_os_str(),
                candidate.as_os_str(),
                git.as_os_str(),
                git_pin.as_ref(),
            ])
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("TMP", &role)
            .env("TEMP", &role)
            .env("TMPDIR", &role)
            .env(
                "CARGO_TARGET_DIR",
                owned.path().join("shard-0/cargo-target"),
            )
            .env(
                "CARGO_BUILD_JOBS",
                (std::thread::available_parallelism().map_or(1, NonZeroUsize::get) / 2)
                    .max(1)
                    .to_string(),
            )
            .env(
                "CI_FAILURE_DIAGNOSTIC_DIR",
                owned.path().join("diagnostics"),
            )
            .env("CI_FAILURE_DIAGNOSTIC_SCOPE", "windows-boundaries");
        let result =
            output_windows_command_until(&mut cmd, cutoff, NonZeroUsize::new(8192).unwrap())?;
        ensure!(
            hash(&me)? == my_hash && hash(git)? == git_pin,
            "owned tools changed"
        );
        let text = std::str::from_utf8(&result.stdout)?;
        let mut lines = text.lines();
        let row = lines.next().context("no typed result")?;
        let code = result.status.code().context("no direct result")?;
        ensure!(
            lines.next().is_none()
                && result.stderr.is_empty()
                && row.starts_with("windows_owner_git_ab_v1 ")
                && row.len() < 1024
                && row
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" _-=".contains(&b))
                && matches!(code, 0 | 1 | 2),
            "unbound worker result"
        );
        println!("{row}");
        Ok(code)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn main() {
    match native::run() {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            println!(
                "{}",
                contract::Evidence::default().line("transport", "unbound", false)
            );
            std::process::exit(2);
        }
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn main() {
    std::process::exit(2);
}
