use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io,
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
};

pub(crate) const COMMAND: &str = "__hosted-runtime-command";

#[derive(Clone, Copy)]
enum Operation {
    Status,
    Validate,
    Preflight,
    Verify,
}

impl Operation {
    fn parse(value: &OsStr) -> Option<Self> {
        match value.to_str()? {
            "status" => Some(Self::Status),
            "validate" => Some(Self::Validate),
            "preflight" => Some(Self::Preflight),
            "verify" => Some(Self::Verify),
            _ => None,
        }
    }
}

struct Options {
    contract: Option<OsString>,
    task_caller: Option<OsString>,
    timeout_seconds: Option<OsString>,
}

fn bad_arguments() -> i32 {
    eprintln!(
        "usage: ai-cockpit {{status|validate|preflight|verify}} <runtime-bin> <repository> <work-item-id> <stdout-file> <stderr-file> [--contract <file>] [--task-caller <file>] [--timeout-seconds <positive-integer>]"
    );
    2
}

fn parse_options(arguments: &[OsString]) -> Result<Options, ()> {
    let mut options = Options {
        contract: None,
        task_caller: None,
        timeout_seconds: None,
    };
    let mut index = 0;
    while index < arguments.len() {
        let key = arguments[index].as_os_str();
        let value = arguments.get(index + 1).ok_or(())?.clone();
        let slot = if key == OsStr::new("--contract") {
            &mut options.contract
        } else if key == OsStr::new("--task-caller") {
            &mut options.task_caller
        } else if key == OsStr::new("--timeout-seconds") {
            let seconds = value.to_str().ok_or(())?.parse::<u64>().map_err(|_| ())?;
            if seconds == 0 {
                return Err(());
            }
            &mut options.timeout_seconds
        } else {
            return Err(());
        };
        if slot.replace(value).is_some() {
            return Err(());
        }
        index += 2;
    }
    Ok(options)
}

fn runtime_arguments(
    operation: Operation,
    repository: &OsStr,
    work_item_id: &OsStr,
    options: Options,
) -> Result<Vec<OsString>, ()> {
    let mut arguments = Vec::new();
    match operation {
        Operation::Status | Operation::Validate => {
            if options.contract.is_some()
                || options.task_caller.is_some()
                || options.timeout_seconds.is_some()
            {
                return Err(());
            }
            arguments.extend([
                OsString::from("work-item"),
                OsString::from(if matches!(operation, Operation::Status) {
                    "status"
                } else {
                    "validate"
                }),
                OsString::from("--repo"),
                repository.to_owned(),
                OsString::from("--id"),
                work_item_id.to_owned(),
                OsString::from("--json"),
            ]);
        }
        Operation::Preflight => {
            if options.timeout_seconds.is_some() {
                return Err(());
            }
            let contract = options.contract.ok_or(())?;
            arguments.extend([
                OsString::from("preflight"),
                OsString::from("--repo"),
                repository.to_owned(),
                OsString::from("--contract"),
                contract,
            ]);
            if let Some(caller) = options.task_caller {
                arguments.extend([OsString::from("--task-caller"), caller]);
            }
        }
        Operation::Verify => {
            if options.contract.is_some() {
                return Err(());
            }
            arguments.extend([
                OsString::from("verify"),
                OsString::from("--repo"),
                repository.to_owned(),
                OsString::from("--work-item"),
                work_item_id.to_owned(),
                OsString::from("--workers"),
                OsString::from("1"),
            ]);
            if let Some(timeout) = options.timeout_seconds {
                arguments.extend([OsString::from("--timeout-seconds"), timeout]);
            }
            if let Some(caller) = options.task_caller {
                arguments.extend([OsString::from("--task-caller"), caller]);
            }
        }
    }
    Ok(arguments)
}

fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        128 + status.signal().unwrap_or(0)
    }
    #[cfg(not(unix))]
    {
        1
    }
}

fn invoke(
    runtime: &OsStr,
    arguments: &[OsString],
    stdout_path: &PathBuf,
    stderr_path: &PathBuf,
) -> i32 {
    let stdout = match File::create(stdout_path) {
        Ok(file) => file,
        Err(failure) => {
            eprintln!("could not create hosted Runtime stdout artifact: {failure}");
            return 1;
        }
    };
    let stderr = match File::create(stderr_path) {
        Ok(file) => file,
        Err(failure) => {
            eprintln!("could not create hosted Runtime stderr artifact: {failure}");
            return 1;
        }
    };
    match Command::new(runtime)
        .args(arguments)
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .status()
    {
        Ok(status) => exit_code(status),
        Err(failure) => {
            eprintln!("could not start candidate Runtime: {failure}");
            if failure.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    if arguments.len() < 6 {
        return bad_arguments();
    }
    let Some(operation) = Operation::parse(&arguments[0]) else {
        return bad_arguments();
    };
    let options = match parse_options(&arguments[6..]) {
        Ok(options) => options,
        Err(()) => return bad_arguments(),
    };
    let runtime_args = match runtime_arguments(operation, &arguments[2], &arguments[3], options) {
        Ok(arguments) => arguments,
        Err(()) => return bad_arguments(),
    };
    invoke(
        &arguments[1],
        &runtime_args,
        &PathBuf::from(&arguments[4]),
        &PathBuf::from(&arguments[5]),
    )
}

pub(crate) fn run_status(
    runtime: &std::path::Path,
    repository: &std::path::Path,
    work_item_id: &str,
    stdout_path: &std::path::Path,
    stderr_path: &std::path::Path,
) -> i32 {
    run([
        OsString::from("status"),
        runtime.as_os_str().to_owned(),
        repository.as_os_str().to_owned(),
        OsString::from(work_item_id),
        stdout_path.as_os_str().to_owned(),
        stderr_path.as_os_str().to_owned(),
    ]
    .into_iter())
}
