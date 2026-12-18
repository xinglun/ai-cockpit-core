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
        pub(super) peer_init: Option<i32>,
        pub(super) peer_commit: Option<i32>,
        pub(super) seed_bound: bool,
        pub(super) after_target: &'static str,
        pub(super) after_admin: &'static str,
        pub(super) after_head: &'static str,
        pub(super) after_status: &'static str,
        pub(super) after_ledger: &'static str,
        pub(super) after_config: &'static str,
    }

    impl Evidence {
        pub(super) fn line(&self, phase: &str, state: &str, proof: bool) -> String {
            let numeric = |x: Option<i32>| x.map_or("none".to_owned(), |v| v.to_string());
            let family = |x| if x == "" { "none" } else { x };
            format!(
                "windows_owner_git_paired_ab_v1 candidate={C} tree={TREE} phase={phase} state={state} tmp_form={} seed_bound={} init_exit={} commit_exit={} peer_init_exit={} peer_commit_exit={} absolute_exit={} relative_exit={} absolute_family={} relative_family={} after_a_target={} after_a_admin={} after_a_head={} after_a_status={} after_a_ledger={} after_a_config={} common_head_bound={proof} cleanup=not_attested formal=false",
                family(self.tmp_form),
                self.seed_bound,
                numeric(self.init),
                numeric(self.commit),
                numeric(self.peer_init),
                numeric(self.peer_commit),
                numeric(self.absolute),
                numeric(self.relative),
                family(self.abs_family),
                family(self.rel_family),
                family(self.after_target),
                family(self.after_admin),
                family(self.after_head),
                family(self.after_status),
                family(self.after_ledger),
                family(self.after_config)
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
                seed_bound: true,
                peer_init: Some(0),
                peer_commit: Some(0),
                after_target: "present",
                after_admin: "absent",
                after_head: "same",
                after_status: "same",
                after_ledger: "same",
                after_config: "same",
            };
            let row = evidence.line("relative", "proved_paired_operand_contrast", true);
            assert!(row.contains("absolute_exit=128 relative_exit=0"));
            assert!(row.contains("seed_bound=true"));
            assert!(row.contains("after_a_target=present after_a_admin=absent after_a_head=same"));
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
            self.execute_mode(repo, as_cwd, false, argv)
        }

        fn execute_mode(
            &self,
            repo: &Path,
            as_cwd: bool,
            fixed_seed: bool,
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
            if fixed_seed {
                cmd.env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00+00:00")
                    .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00+00:00");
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

    fn presence(path: &Path) -> &'static str {
        match fs::symlink_metadata(path) {
            Ok(_) => "present",
            Err(error) if error.kind() == io::ErrorKind::NotFound => "absent",
            Err(_) => "unknown",
        }
    }

    fn compared<T: Eq>(observed: Option<T>, expected: T) -> &'static str {
        match observed {
            Some(value) if value == expected => "same",
            Some(_) => "changed",
            None => "unknown",
        }
    }

    fn observation(
        git: &ContextGit<'_>,
        repo: &Path,
        args: impl IntoIterator<Item = &'static str>,
    ) -> Option<Vec<u8>> {
        let result = git
            .execute(
                repo,
                false,
                std::iter::once("--no-optional-locks").chain(args),
            )
            .ok()?;
        if result.status.success() && result.stderr.is_empty() {
            Some(result.stdout)
        } else {
            None
        }
    }

    fn after_absolute(
        receipt: &mut Evidence,
        git: &ContextGit<'_>,
        repo: &Path,
        target: &Path,
        baseline: &Baseline,
    ) {
        receipt.after_target = presence(target);
        receipt.after_admin = presence(&repo.join(".git/worktrees"));
        let head = observation(git, repo, ["rev-parse", "--verify", "HEAD"])
            .and_then(|value| String::from_utf8(value).ok())
            .map(|value| value.trim_end().to_owned());
        receipt.after_head = compared(head, baseline.head.clone());
        receipt.after_status = compared(
            observation(
                git,
                repo,
                [
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=all",
                    "--ignored=matching",
                ],
            ),
            Vec::new(),
        );
        receipt.after_ledger = compared(
            observation(git, repo, ["worktree", "list", "--porcelain"]),
            baseline.registrations.clone(),
        );
        receipt.after_config = compared(
            hash(&repo.join(".git/config")).ok(),
            baseline.git_config.clone(),
        );
    }

    fn matched_fixture(
        git: &ContextGit<'_>,
        repo: &Path,
        init: &mut Option<i32>,
        commit: &mut Option<i32>,
    ) -> std::result::Result<(), (&'static str, bool)> {
        let started = git
            .execute(repo, false, ["init", "--quiet"])
            .map_err(|_| ("init", false))?;
        *init = started.status.code();
        if !started.status.success() {
            return Err(("init", true));
        }
        let seeded = git
            .execute_mode(
                repo,
                false,
                true,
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
            )
            .map_err(|_| ("commit", false))?;
        *commit = seeded.status.code();
        if !seeded.status.success() {
            return Err(("commit", true));
        }
        Ok(())
    }

    fn disk_form(path: &Path) -> &'static str {
        if verbatim_disk(path) {
            "verbatim"
        } else if matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        {
            "drive"
        } else {
            "none"
        }
    }

    fn worker(git: &ContextGit<'_>, role_temp: &Path) -> (String, i32) {
        use std::{collections::BTreeSet, os::windows::ffi::OsStrExt};
        let mut receipt = Evidence::default();
        let not_ready = |e: &Evidence, phase| (e.line(phase, "unbound", false), 2);
        let (Ok(a), Ok(a_parent), Ok(b), Ok(b_parent)) = (
            tempfile::tempdir(),
            tempfile::tempdir(),
            tempfile::tempdir(),
            tempfile::tempdir(),
        ) else {
            return not_ready(&receipt, "temp");
        };
        let (a_root, a_parent_dir, b_root, b_parent_dir) =
            (a.path(), a_parent.path(), b.path(), b_parent.path());
        let roots = [a_root, a_parent_dir, b_root, b_parent_dir];
        let resolved = roots
            .iter()
            .map(|path| path.canonicalize().ok())
            .collect::<Option<BTreeSet<_>>>();
        receipt.tmp_form = disk_form(a_root);
        if receipt.tmp_form == "none"
            || resolved.is_none_or(|paths| paths.len() != 4)
            || roots.iter().any(|root| {
                disk_form(root) != receipt.tmp_form
                    || root.as_os_str().encode_wide().count()
                        != a_root.as_os_str().encode_wide().count()
                    || root.parent().and_then(|p| p.canonicalize().ok()).as_deref()
                        != Some(role_temp)
                    || fs::symlink_metadata(root)
                        .map_or(true, |m| !m.is_dir() || m.file_attributes() & 0x400 != 0)
            })
        {
            return not_ready(&receipt, "temp");
        }
        let a_target = a_parent_dir.join("linked");
        let b_target = b_parent_dir.join("linked");
        let Some(b_name) = b_parent_dir.file_name().and_then(|n| n.to_str()) else {
            return not_ready(&receipt, "temp");
        };
        if !b_name.starts_with(".tmp")
            || b_name.len() > 16
            || !b_name[4..].bytes().all(|c| c.is_ascii_alphanumeric())
            || !absent(&a_target)
            || !absent(&b_target)
        {
            return not_ready(&receipt, "temp");
        }
        let b_relative = format!("../{b_name}/linked");
        if let Err((phase, nonzero)) =
            matched_fixture(git, a_root, &mut receipt.init, &mut receipt.commit)
        {
            return (
                receipt.line(
                    if phase == "init" {
                        "init_a"
                    } else {
                        "commit_a"
                    },
                    if nonzero { "git_nonzero" } else { "unbound" },
                    false,
                ),
                if nonzero { 1 } else { 2 },
            );
        }
        if let Err((phase, nonzero)) = matched_fixture(
            git,
            b_root,
            &mut receipt.peer_init,
            &mut receipt.peer_commit,
        ) {
            return (
                receipt.line(
                    if phase == "init" {
                        "init_b"
                    } else {
                        "commit_b"
                    },
                    if nonzero { "git_nonzero" } else { "unbound" },
                    false,
                ),
                if nonzero { 1 } else { 2 },
            );
        }
        let (Ok(baseline_a), Ok(baseline_b)) = (
            clean_synthetic(git, a_root, a_parent_dir, &a_target),
            clean_synthetic(git, b_root, b_parent_dir, &b_target),
        ) else {
            return not_ready(&receipt, "seed_pair");
        };
        if baseline_a.head != baseline_b.head
            || baseline_a.git_config != baseline_b.git_config
            || baseline_a.git_head != baseline_b.git_head
            || b_root
                .parent()
                .and_then(|parent| parent.join(b_name).canonicalize().ok())
                .as_ref()
                != Some(&baseline_b.physical_linked_parent)
        {
            return not_ready(&receipt, "seed_pair");
        }
        receipt.seed_bound = true;
        let argv = |operand| {
            [
                "worktree".as_ref(),
                "add".as_ref(),
                "--detach".as_ref(),
                operand,
            ]
        };
        let Ok(absolute) = git.execute(a_root, false, argv(a_target.as_os_str())) else {
            return not_ready(&receipt, "absolute");
        };
        receipt.absolute = absolute.status.code();
        receipt.abs_family = stderr_family(&absolute.stderr);
        after_absolute(&mut receipt, git, a_root, &a_target, &baseline_a);
        if absolute.status.success() {
            return (
                receipt.line("absolute", "absolute_green_unresolved", false),
                0,
            );
        }
        if receipt.absolute.is_none()
            || clean_synthetic(git, b_root, b_parent_dir, &b_target)
                .ok()
                .as_ref()
                != Some(&baseline_b)
        {
            return not_ready(&receipt, "before_relative");
        }
        let Ok(relative) = git.execute(b_root, false, argv(b_relative.as_ref())) else {
            return not_ready(&receipt, "relative");
        };
        receipt.relative = relative.status.code();
        receipt.rel_family = stderr_family(&relative.stderr);
        if !relative.status.success() {
            return (
                receipt.line("relative", "relative_red_unresolved", false),
                1,
            );
        }
        if !prove_linked(git, b_root, &b_target, &baseline_b).unwrap_or(false) {
            return not_ready(&receipt, "relative_proof");
        }
        (
            receipt.line("relative", "proved_paired_operand_contrast", true),
            0,
        )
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
                && row.starts_with("windows_owner_git_paired_ab_v1 ")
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
