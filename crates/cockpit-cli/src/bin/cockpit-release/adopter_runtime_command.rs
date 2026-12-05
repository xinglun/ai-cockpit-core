use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};

pub(crate) mod install;
pub(crate) mod n_minus_one_finish_status;
pub(crate) mod n_minus_one_history;
pub(crate) mod n_minus_one_predecessor;
pub(crate) mod n_minus_one_upgrade;
pub(crate) mod n_minus_one_verification;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    run_root: PathBuf,
    #[arg(long)]
    rustup_home: PathBuf,
    #[arg(long)]
    rustup_toolchain: String,
    #[arg(long, value_enum)]
    step: Step,
    #[arg(long, requires_all = ["runtime_version", "runtime_digest"])]
    output: Option<PathBuf>,
    #[arg(long, requires = "output")]
    runtime_version: Option<String>,
    #[arg(long, requires = "output")]
    runtime_digest: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct OrdinaryCommandInputs {
    #[arg(long)]
    binary: PathBuf,
    #[arg(long)]
    name: String,
    #[arg(long)]
    stdout: PathBuf,
    #[arg(long)]
    stderr: PathBuf,
    #[arg(long)]
    failure_stderr: PathBuf,
    #[arg(long)]
    steps_jsonl: PathBuf,
    #[arg(long)]
    home: PathBuf,
    #[arg(long)]
    xdg_config_home: PathBuf,
    #[arg(long)]
    tmpdir: PathBuf,
    #[arg(long)]
    cargo_home: PathBuf,
    #[arg(long)]
    cargo_target_dir: PathBuf,
    #[arg(long)]
    rustup_home: PathBuf,
    #[arg(long)]
    rustup_toolchain: String,
    #[arg(long)]
    path: OsString,
    #[arg(last = true, allow_hyphen_values = true)]
    arguments: Vec<OsString>,
}

fn require_n_minus_one_root(root: &Path, operation: &str) -> Result<()> {
    ensure!(
        root.is_absolute()
            && root
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.starts_with("ai-cockpit-n-minus-one."))
            && fs::symlink_metadata(root)?.is_dir(),
        "N-1 {operation} requires the isolated acceptance run root"
    );
    Ok(())
}

pub(crate) fn append_step(
    path: &std::path::Path,
    name: &str,
    state: &str,
    reason: Option<&str>,
    create: bool,
) -> Result<()> {
    let entry = cockpit_release::upgrade_acceptance_summary::render_step(name, state, reason)?;
    let mut options = fs::OpenOptions::new();
    options.append(true).create(create);
    let mut file = options.open(path)?;
    writeln!(file, "{entry}")?;
    Ok(())
}

struct NMinusOneCommands<'a> {
    root: &'a Path,
    output: &'a Path,
    rustup_home: &'a Path,
    rustup_toolchain: &'a str,
    path: &'a OsStr,
}

impl NMinusOneCommands<'_> {
    fn run(&self, name: &str, arguments: Vec<OsString>) -> Result<ExitCode> {
        self.run_with(UpgradeRuntime::Predecessor, name, arguments)
    }

    fn run_with(
        &self,
        runtime: UpgradeRuntime,
        name: &str,
        arguments: Vec<OsString>,
    ) -> Result<ExitCode> {
        crate::adopter_install_acceptance::checkpoint()?;
        let stem = name.strip_suffix(".json").unwrap_or(name);
        let stderr = format!("{stem}.stderr");
        run_ordinary(OrdinaryCommandInputs {
            binary: runtime.binary(self.root),
            stdout: self.output.join(name),
            stderr: self.root.join(&stderr),
            failure_stderr: self.output.join(stderr),
            steps_jsonl: self.root.join("steps.jsonl"),
            home: self.root.join("home"),
            xdg_config_home: self.root.join("xdg"),
            tmpdir: self.root.join("tmp"),
            cargo_home: self.root.join("cargo"),
            cargo_target_dir: self.root.join("cargo/target"),
            rustup_home: self.rustup_home.to_path_buf(),
            rustup_toolchain: self.rustup_toolchain.to_owned(),
            path: self.path.to_os_string(),
            name: name.to_owned(),
            arguments,
        })
    }
}

#[derive(Clone, Copy)]
enum UpgradeRuntime {
    Predecessor,
    Successor,
}

impl UpgradeRuntime {
    fn binary(self, root: &Path) -> PathBuf {
        let directory = match self {
            Self::Predecessor => "from",
            Self::Successor => "to",
        };
        root.join(directory).join(host_executable_name())
    }
}

struct RuntimeEnvironment<'a> {
    home: &'a std::path::Path,
    xdg_config_home: &'a std::path::Path,
    tmpdir: &'a std::path::Path,
    cargo_home: &'a std::path::Path,
    cargo_target_dir: &'a std::path::Path,
    rustup_home: &'a std::path::Path,
    rustup_toolchain: &'a str,
    path: &'a OsStr,
}

fn isolate_environment(command: &mut Command, environment: RuntimeEnvironment<'_>) {
    let RuntimeEnvironment {
        home,
        xdg_config_home,
        tmpdir,
        cargo_home,
        cargo_target_dir,
        rustup_home,
        rustup_toolchain,
        path,
    } = environment;
    command
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg_config_home)
        .env("TMPDIR", tmpdir)
        .env("CARGO_HOME", cargo_home)
        .env("CARGO_TARGET_DIR", cargo_target_dir)
        .env("RUSTUP_HOME", rustup_home)
        .env("RUSTUP_TOOLCHAIN", rustup_toolchain)
        .env("PATH", path)
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    crate::adopter_platform::isolate_platform(command, home, xdg_config_home, tmpdir);
}

fn isolated_command(inputs: &OrdinaryCommandInputs) -> Command {
    let mut command = Command::new(&inputs.binary);
    command.args(&inputs.arguments);
    isolate_environment(
        &mut command,
        RuntimeEnvironment {
            home: &inputs.home,
            xdg_config_home: &inputs.xdg_config_home,
            tmpdir: &inputs.tmpdir,
            cargo_home: &inputs.cargo_home,
            cargo_target_dir: &inputs.cargo_target_dir,
            rustup_home: &inputs.rustup_home,
            rustup_toolchain: &inputs.rustup_toolchain,
            path: &inputs.path,
        },
    );
    command
}

pub(crate) fn run_ordinary(inputs: OrdinaryCommandInputs) -> Result<ExitCode> {
    let stdout = match fs::File::create(&inputs.stdout) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("could not redirect stdout for {}: {error}", inputs.name);
            let _ = append_step(
                &inputs.steps_jsonl,
                &inputs.name,
                "failed",
                Some("exit 1"),
                true,
            );
            return Ok(ExitCode::FAILURE);
        }
    };
    let stderr = match fs::File::create(&inputs.stderr) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("could not redirect stderr for {}: {error}", inputs.name);
            let _ = append_step(
                &inputs.steps_jsonl,
                &inputs.name,
                "failed",
                Some("exit 1"),
                true,
            );
            return Ok(ExitCode::FAILURE);
        }
    };
    let status = match crate::adopter_platform::status(
        isolated_command(&inputs).stdout(stdout).stderr(stderr),
    ) {
        Ok(status) => status,
        Err(error) => {
            let code = if error.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            };
            let diagnostic = format!("env: {}: {error}\n", inputs.binary.display());
            if let Ok(mut file) = fs::OpenOptions::new().append(true).open(&inputs.stderr) {
                let _ = file.write_all(diagnostic.as_bytes());
            }
            let _ = fs::copy(&inputs.stderr, &inputs.failure_stderr);
            let reason = format!("exit {code}");
            let _ = append_step(
                &inputs.steps_jsonl,
                &inputs.name,
                "failed",
                Some(&reason),
                true,
            );
            return Ok(ExitCode::from(code));
        }
    };
    if status.success() {
        append_step(&inputs.steps_jsonl, &inputs.name, "passed", None, true)?;
        return Ok(ExitCode::SUCCESS);
    }
    let code = exit_code(status);
    let _ = fs::copy(&inputs.stderr, &inputs.failure_stderr);
    let reason = format!("exit {code}");
    let _ = append_step(
        &inputs.steps_jsonl,
        &inputs.name,
        "failed",
        Some(&reason),
        true,
    );
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Step {
    CandidateSmoke,
    Attach,
    Inspect,
    ProfileConfirm,
    AgentList,
    AgentInstall,
    AgentDoctor,
    VerifyFirst,
    VerifyReuse,
}

pub(crate) fn run(inputs: Inputs) -> Result<Option<ExitStatus>> {
    if matches!(inputs.step, Step::CandidateSmoke) {
        candidate_smoke(&inputs)?;
        return Ok(None);
    }
    Ok(Some(
        command(&inputs, inputs.step)?
            .status()
            .context("run fixed isolated adopter step")?,
    ))
}

fn host_executable_name() -> &'static str {
    if cfg!(windows) {
        "ai-cockpit.exe"
    } else {
        "ai-cockpit"
    }
}

fn command(inputs: &Inputs, step: Step) -> Result<Command> {
    command_for_executable(inputs, step, host_executable_name())
}

fn command_for_executable(inputs: &Inputs, step: Step, name: &str) -> Result<Command> {
    ensure!(
        fs::symlink_metadata(&inputs.run_root)?.is_dir(),
        "run root must be a regular directory"
    );
    let root = crate::adopter_platform::canonical_command_path(&inputs.run_root)?;
    for name in [
        "runtime",
        "adopter",
        "home",
        "xdg-config",
        "tmp",
        "cargo-home",
    ] {
        ensure!(
            fs::symlink_metadata(root.join(name))?.is_dir(),
            "invalid adopter isolation directory: {name}"
        );
    }
    let executable = root.join("runtime").join(name);
    ensure!(
        fs::symlink_metadata(&executable)?.is_file(),
        "pinned Runtime must be a regular file"
    );
    let (command, options): (&[&str], &[&str]) = match step {
        Step::CandidateSmoke => anyhow::bail!("candidate smoke is a sequence"),
        Step::Attach => (&["attach"], &[]),
        Step::Inspect => (&["inspect"], &[]),
        Step::ProfileConfirm => (
            &["profile", "confirm"],
            &[
                "--program",
                "cargo",
                "--args",
                "test,--locked,--package,adopter",
            ],
        ),
        Step::AgentList => (&["agent", "list"], &[]),
        Step::AgentInstall => (&["agent", "install"], &["--provider", "auto"]),
        Step::AgentDoctor => (&["agent", "doctor"], &["--json"]),
        Step::VerifyFirst | Step::VerifyReuse => (&["verify"], &["--workers", "1"]),
    };
    let path = env::var_os("PATH").context("PATH is unavailable for isolated Runtime")?;
    let mut runtime = Command::new(executable);
    runtime
        .args(command)
        .arg("--repo")
        .arg(root.join("adopter"))
        .args(options);
    isolate_environment(
        &mut runtime,
        RuntimeEnvironment {
            home: &root.join("home"),
            xdg_config_home: &root.join("xdg-config"),
            tmpdir: &root.join("tmp"),
            cargo_home: &root.join("cargo-home"),
            cargo_target_dir: &root.join("cargo-home/target"),
            rustup_home: &inputs.rustup_home,
            rustup_toolchain: &inputs.rustup_toolchain,
            path: &path,
        },
    );
    runtime.stdin(Stdio::null());
    Ok(runtime)
}

fn candidate_smoke(inputs: &Inputs) -> Result<()> {
    match install::smoke(inputs, install::Mode::Candidate, host_executable_name()) {
        Ok(repository_id) => println!("{repository_id}"),
        Err(error) => {
            if let Some(failure) = error.downcast_ref::<install::RuntimeFailure>() {
                std::process::exit(failure.code);
            }
            return Err(error);
        }
    }
    Ok(())
}

pub(crate) fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
    }
    #[cfg(not(unix))]
    {
        let code = status.code().unwrap_or(1);
        #[cfg(windows)]
        if code == 0xC000_013A_u32 as i32 && crate::adopter_platform::native_windows_acceptance() {
            return 130;
        }
        code
    }
}
