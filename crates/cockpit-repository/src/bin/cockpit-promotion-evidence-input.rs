use cockpit_repository::{
    PromotionCheckAllFailure, PromotionTerminalError, check_all_promotion_documents,
    check_promotion_documents, closed_promotion_candidates, promote_promotion_documents,
    read_promotion_evidence_input, read_promotion_policy, select_closed_promotion,
    validate_promotion_terminal,
};
use serde_json::json;
use std::{env, path::Path, process::ExitCode};

fn usage() -> ExitCode {
    eprintln!(
        "usage: cockpit-promotion-evidence-input REPOSITORY (WORK_ITEM [--terminal | --check | --promote] | --check-all | --closed-candidates | --closed-selection | --projection-policy)"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(root), Some(id), mode, None) = (args.next(), args.next(), args.next(), args.next())
    else {
        return usage();
    };
    if mode.is_none() {
        let root = Path::new(&root);
        match id.to_str() {
            Some("--check-all") => return emit_check_all(Path::new(&root)),
            Some("--closed-candidates") => return emit_read(closed_promotion_candidates(root)),
            Some("--closed-selection") => return emit_read(select_closed_promotion(root)),
            Some("--projection-policy") => return emit_read(read_promotion_policy(root)),
            _ => {}
        }
    }
    let Some(id) = id.to_str() else {
        eprintln!("invalid Work Item ID");
        return ExitCode::from(2);
    };
    if let Some(mode) = mode {
        return match mode.to_str() {
            Some("--terminal") => match validate_promotion_terminal(Path::new(&root), id) {
                Ok(evidence) => emit_json(&evidence, ExitCode::SUCCESS),
                Err(error) => emit_json(&error, ExitCode::FAILURE),
            },
            Some("--check") => match check_promotion_documents(Path::new(&root), id) {
                Ok(report) => emit_json(&report, ExitCode::SUCCESS),
                Err(error) => emit_terminal_failure(error),
            },
            Some("--promote") => match promote_promotion_documents(Path::new(&root), id) {
                Ok(report) => emit_pretty_json(&report, ExitCode::SUCCESS),
                Err(error) => emit_terminal_failure(error),
            },
            _ => usage(),
        };
    }
    match read_promotion_evidence_input(Path::new(&root), id)
        .and_then(|input| serde_json::to_string(&input).map_err(|error| error.to_string()))
    {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn emit_check_all(root: &Path) -> ExitCode {
    match check_all_promotion_documents(root) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => emit_check_all_failure(error),
    }
}

fn emit_check_all_failure(error: PromotionCheckAllFailure) -> ExitCode {
    emit_promotion_failure(&error.message, error.diagnostic.as_deref())
}

fn emit_terminal_failure(error: PromotionTerminalError) -> ExitCode {
    match serde_json::to_value(error) {
        Ok(value) => {
            let message = value
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("promotion document check failed");
            let diagnostic = value
                .get("diagnostic")
                .filter(|diagnostic| !diagnostic.is_null());
            emit_promotion_failure(message, diagnostic)
        }
        Err(error) => emit_promotion_failure(&error.to_string(), None),
    }
}

fn emit_promotion_failure(message: &str, diagnostic: Option<&serde_json::Value>) -> ExitCode {
    eprintln!("closed Work Item promotion failed: {message}");
    if let Some(diagnostic) = diagnostic {
        let details = json!({
            "diagnostic": diagnostic,
            "failureCode": "documentation_promotion_invalid",
            "remediation": "repair the bound close or recovery evidence, then rerun this promotion gate",
            "state": "failed",
        });
        if let Ok(details) = python_json_dumps(&details) {
            eprintln!("{details}");
        }
    }
    ExitCode::FAILURE
}

fn python_json_dumps(value: &impl serde::Serialize) -> Result<String, serde_json::Error> {
    let compact = serde_json::to_string(value)?;
    let mut output = String::with_capacity(compact.len() + compact.len() / 8);
    let mut in_string = false;
    let mut escaped = false;
    for character in compact.chars() {
        if in_string {
            output.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        output.push(character);
        match character {
            '"' => in_string = true,
            ',' | ':' => output.push(' '),
            _ => {}
        }
    }
    Ok(output)
}

fn emit_read(result: Result<impl serde::Serialize, String>) -> ExitCode {
    match result {
        Ok(value) => emit_json(&value, ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn emit_json(value: &impl serde::Serialize, status: ExitCode) -> ExitCode {
    match serde_json::to_string(value) {
        Ok(output) if status == ExitCode::SUCCESS => println!("{output}"),
        Ok(output) => eprintln!("{output}"),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    status
}

fn emit_pretty_json(value: &impl serde::Serialize, status: ExitCode) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(output) if status == ExitCode::SUCCESS => println!("{output}"),
        Ok(output) => eprintln!("{output}"),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    status
}
