use cockpit_verification::development_cycle_cost::build_report;
use serde_json::Value;
use std::{env, fmt::Write, fs, path::Path, process::ExitCode};

const USAGE: &str = "usage: cockpit-development-cycle-cost INPUT OUTPUT";

fn render(report: &Value) -> Result<String, String> {
    let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    let mut output = String::with_capacity(json.len() + 1);
    for character in json.chars() {
        if character.is_ascii() && character != '\u{7f}' {
            output.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(output, "\\u{unit:04x}").map_err(|error| error.to_string())?;
            }
        }
    }
    output.push('\n');
    Ok(output)
}

fn write_report(input: &Path, output: &Path) -> Result<(), String> {
    let bytes = fs::read(input).map_err(|error| format!("{}: {error}", input.display()))?;
    let document =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    let report = build_report(&document)?;
    let report_bytes = render(&report)?;
    fs::write(output, report_bytes).map_err(|error| format!("{}: {error}", output.display()))
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next(), args.next()) {
        (Some(help), None, None) if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        (Some(input), Some(output), None) => {
            match write_report(Path::new(&input), Path::new(&output)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
