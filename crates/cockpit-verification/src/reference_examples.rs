use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy)]
pub enum RuntimeSelection {
    CurrentExecutable,
    ColdPrebuilt,
    ColdCurrentFallback,
}

#[derive(Debug, thiserror::Error)]
pub enum ReferenceExampleError {
    #[error("read {}", file.display())]
    Read {
        file: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path}: {fragment}: {problem}")]
    Parse {
        path: &'static str,
        fragment: String,
        problem: &'static str,
    },
    #[error("no prebuilt reference-help Runtime is available")]
    PrebuiltUnavailable,
    #[error(transparent)]
    Launch(#[from] io::Error),
    #[error("{label}: help output is not UTF-8")]
    InvalidHelpEncoding { label: String },
    #[error("{0}")]
    Rejected(String),
}

impl ReferenceExampleError {
    pub fn cold_diagnostic(&self) -> String {
        match self {
            Self::Read { file, source } => format!("{}: {source}", file.display()),
            _ => self.to_string(),
        }
    }
}

struct HelpOutput {
    success: bool,
    stdout: Vec<u8>,
    stderr: String,
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn trim(text: &str, selection: RuntimeSelection) -> &str {
    match selection {
        RuntimeSelection::CurrentExecutable => text.trim(),
        RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback => {
            text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
        }
    }
}

fn runtime_command(
    root: &Path,
    selection: RuntimeSelection,
) -> Result<Command, ReferenceExampleError> {
    let configured =
        env::var_os("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN").filter(|path| !path.is_empty());
    for candidate in configured
        .into_iter()
        .map(PathBuf::from)
        .chain(["target/debug/ai-cockpit", "target/release/ai-cockpit"].map(PathBuf::from))
    {
        let absolute = root.join(&candidate);
        if reference_runtime_is_executable(&absolute, selection) {
            if matches!(
                selection,
                RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback
            ) {
                let normalized: PathBuf = candidate.components().collect();
                if normalized.is_relative() && normalized.components().count() == 1 {
                    return Ok(Command::new(normalized));
                }
            }
            return Ok(Command::new(absolute));
        }
    }
    if matches!(selection, RuntimeSelection::ColdPrebuilt) {
        Err(ReferenceExampleError::PrebuiltUnavailable)
    } else {
        Ok(Command::new(env::current_exe()?))
    }
}

fn run_help(
    root: &Path,
    selection: RuntimeSelection,
    arguments: &[String],
    label: &str,
) -> Result<HelpOutput, ReferenceExampleError> {
    let result = runtime_command(root, selection)?
        .args(arguments)
        .current_dir(root)
        .output()?;
    let decode = |bytes: Vec<u8>| match selection {
        RuntimeSelection::CurrentExecutable => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback => {
            String::from_utf8(bytes)
                .map(|text| normalize_newlines(&text))
                .map_err(|_| ReferenceExampleError::InvalidHelpEncoding {
                    label: label.to_owned(),
                })
        }
    };
    let stdout = match selection {
        RuntimeSelection::CurrentExecutable => result.stdout,
        RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback => {
            decode(result.stdout)?.into_bytes()
        }
    };
    Ok(HelpOutput {
        success: result.status.success(),
        stdout,
        stderr: decode(result.stderr)?,
    })
}

pub fn check(root: &Path, selection: RuntimeSelection) -> Result<usize, ReferenceExampleError> {
    let mut examples = Vec::new();
    for path in [
        "AGENTS.md",
        ".ai/README.md",
        "agents/skills/README.md",
        "docs/getting-started/README.md",
        "docs/getting-started/README.zh-CN.md",
        "docs/getting-started/README.ja.md",
    ] {
        let file = root.join(path);
        let text = fs::read_to_string(&file)
            .map_err(|source| ReferenceExampleError::Read { file, source })?;
        let text = normalize_newlines(&text);
        for fragment in text
            .split([
                '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                '\u{2029}',
            ])
            .flat_map(|line| line.split('`'))
        {
            if fragment.starts_with("ai-cockpit") {
                let tokens = split_reference_example(fragment).map_err(|problem| {
                    ReferenceExampleError::Parse {
                        path,
                        fragment: fragment.to_owned(),
                        problem,
                    }
                })?;
                if tokens.first().is_some_and(|token| token == "ai-cockpit") {
                    examples.push((path, tokens));
                }
            }
        }
    }

    let mut failures = Vec::new();
    for (path, tokens) in &examples {
        let label = match selection {
            RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback => {
                format!("{path}: ai-cockpit {}", tokens[1..].join(" "))
            }
            RuntimeSelection::CurrentExecutable => format!("{path}: {}", tokens.join(" ")),
        };
        if tokens.get(1).is_some_and(|command| command == "help")
            && tokens
                .get(2)
                .is_some_and(|flag| flag == "--format" || flag.starts_with("--format="))
        {
            let path_start = match tokens[2].as_str() {
                "--format=json" => Some(3),
                "--format" if tokens.get(3).is_some_and(|value| value == "json") => Some(4),
                _ => None,
            };
            if !path_start.is_some_and(|start| {
                tokens[start..].iter().all(|segment| {
                    segment
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                        && segment.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
                        })
                })
            }) {
                failures.push(format!(
                    "{label}: JSON help failed: expected a public command path and JSON format"
                ));
                continue;
            }
            let result = run_help(root, selection, &tokens[1..], &label)?;
            if !result.success {
                failures.push(format!(
                    "{label}: JSON help failed: {}",
                    trim(&result.stderr, selection)
                ));
            } else if !result.stderr.is_empty()
                || !valid_reference_json_help(&result.stdout, selection)
            {
                failures.push(format!("{label}: expected versioned public JSON help"));
            }
            continue;
        }
        let mut options = Vec::new();
        let mut arguments_for_help = Vec::new();
        let mut arguments = tokens.iter().skip(1).peekable();
        while let Some(token) = arguments.next() {
            if token.starts_with("--") {
                if let Some((option, _)) = token.split_once('=') {
                    options.push(option);
                } else {
                    options.push(token.as_str());
                    if arguments
                        .peek()
                        .is_some_and(|value| !value.starts_with("--"))
                    {
                        arguments.next();
                    }
                }
            } else if !token.starts_with(['<', '[']) {
                arguments_for_help.push(token.clone());
            }
        }
        arguments_for_help.push("--help".to_owned());
        let result = run_help(root, selection, &arguments_for_help, &label)?;
        let help = String::from_utf8_lossy(&result.stdout).into_owned() + &result.stderr;
        if !result.success {
            failures.push(format!("{label}: help failed: {}", trim(&help, selection)));
            continue;
        }
        for option in options {
            if !help.contains(option) {
                failures.push(format!(
                    "{label}: option {option} is absent from current help"
                ));
            }
        }
    }
    if !failures.is_empty() {
        return Err(ReferenceExampleError::Rejected(failures.join("\n")));
    }
    Ok(examples.len())
}

fn valid_reference_json_help(stdout: &[u8], selection: RuntimeSelection) -> bool {
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(stdout) else {
        return false;
    };
    json["schemaVersion"].as_u64() == Some(1)
        && json["executable"] == "ai-cockpit"
        && json["commands"].as_array().is_some_and(|commands| {
            !commands.is_empty()
                && commands.iter().all(|command| {
                    command["path"]
                        .as_array()
                        .is_some_and(|path| path.iter().all(serde_json::Value::is_string))
                        && ["description", "usage"].iter().all(|key| {
                            command[key]
                                .as_str()
                                .is_some_and(|text| !trim(text, selection).is_empty())
                        })
                        && command["aliases"].is_array()
                        && command["arguments"].is_array()
                })
        })
}

fn reference_runtime_is_executable(path: &Path, _selection: RuntimeSelection) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file()
            && match _selection {
                RuntimeSelection::CurrentExecutable => metadata.permissions().mode() & 0o111 != 0,
                RuntimeSelection::ColdPrebuilt | RuntimeSelection::ColdCurrentFallback => {
                    rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
                }
            }
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

fn split_reference_example(fragment: &str) -> Result<Vec<String>, &'static str> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut started = false;
    let mut quote = None;
    let mut characters = fragment.chars();
    while let Some(character) = characters.next() {
        match (quote, character) {
            (None, ' ' | '\t' | '\r' | '\n') => {
                if started {
                    tokens.push(std::mem::take(&mut token));
                    started = false;
                }
                continue;
            }
            (None, '\'' | '"') => quote = Some(character),
            (Some(delimiter), current) if delimiter == current => quote = None,
            (None | Some('"'), '\\') => {
                let escaped = characters.next().ok_or("No escaped character")?;
                if quote.is_some() && !matches!(escaped, '\\' | '"') {
                    token.push('\\');
                }
                token.push(escaped);
            }
            _ => token.push(character),
        }
        started = true;
    }
    if quote.is_some() {
        return Err("No closing quotation");
    }
    if started {
        tokens.push(token);
    }
    Ok(tokens)
}

#[cfg(test)]
mod reference_example_tests {
    use super::split_reference_example;

    #[test]
    fn reference_tokens_keep_quoted_values_comments_and_literal_escapes() {
        assert_eq!(
            split_reference_example(
                r#"ai-cockpit status --repo "two words" '' #prefix a\ b "\$c""#
            )
            .unwrap(),
            [
                "ai-cockpit",
                "status",
                "--repo",
                "two words",
                "",
                "#prefix",
                "a b",
                r"\$c"
            ]
        );
        assert!(split_reference_example("ai-cockpit 'status").is_err());
        assert!(split_reference_example("ai-cockpit status \\").is_err());
    }
}
