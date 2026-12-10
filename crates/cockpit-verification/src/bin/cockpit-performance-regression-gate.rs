use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[path = "../p0_regression.rs"]
mod p0_regression;

const REQUIRED_FIELDS: [&str; 6] = [
    "schemaVersion",
    "runtimeVersion",
    "runtimeDigest",
    "repositoryId",
    "samples",
    "budgets",
];

fn main() -> ExitCode {
    let mut arguments = env::args_os();
    let program = arguments.next().unwrap_or_default();
    let mut first = arguments.next();
    let p0 = first.as_deref() == Some(std::ffi::OsStr::new("--p0"));
    if p0 {
        first = arguments.next();
    }
    let paths = (first, arguments.next(), arguments.next());
    let (Some(baseline), Some(candidate), None) = paths else {
        eprintln!(
            "usage: {} [--p0] <baseline.json> <candidate.json>",
            Path::new(&program).display()
        );
        return ExitCode::from(2);
    };
    let baseline_path = PathBuf::from(baseline);
    let candidate_path = PathBuf::from(candidate);
    let result = if p0 {
        load_document(&baseline_path).and_then(|baseline| {
            load_document(&candidate_path)
                .and_then(|candidate| p0_regression::compare(&baseline, &candidate))
        })
    } else {
        compare_files(&baseline_path, &candidate_path)
    };
    match result {
        Ok((report, status)) => {
            println!("{report}");
            ExitCode::from(status)
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn compare_files(baseline_path: &Path, candidate_path: &Path) -> Result<(String, u8), String> {
    let baseline = load_document(baseline_path)?;
    let candidate = load_document(candidate_path)?;
    validate_identity("baseline", &baseline)?;
    validate_identity("candidate", &candidate)?;
    for field in ["runtimeVersion", "runtimeDigest", "repositoryId"] {
        if !python_json_equal(&candidate[field], &baseline[field]) {
            return Err(format!("identity mismatch for {field}"));
        }
    }

    let samples = candidate["samples"]
        .as_array()
        .ok_or_else(|| "candidate has malformed samples".to_owned())?;
    let mut indexed_samples = Vec::with_capacity(samples.len());
    for sample in samples {
        let object = sample
            .as_object()
            .ok_or_else(|| "candidate has malformed sample".to_owned())?;
        let Some(name) = object.get("name").cloned() else {
            return Err("candidate has malformed sample".to_owned());
        };
        if python_string(&name).trim().is_empty() || !is_hashable_json_value(&name) {
            return Err("candidate has malformed sample".to_owned());
        }
        if indexed_samples
            .iter()
            .any(|(existing, _): &(Value, &Value)| python_json_equal(existing, &name))
        {
            return Err(format!(
                "candidate has duplicate sample: {}",
                python_string(&name)
            ));
        }
        indexed_samples.push((name, sample));
    }

    let budgets = baseline["budgets"]
        .as_array()
        .ok_or_else(|| "baseline has malformed budgets".to_owned())?;
    let mut failures = Vec::new();
    for budget in budgets {
        let object = budget
            .as_object()
            .ok_or_else(|| "baseline has malformed budget".to_owned())?;
        let name = object.get("name").cloned().unwrap_or(Value::Null);
        let Some((_, sample)) = indexed_samples
            .iter()
            .find(|(sample_name, _)| python_json_equal(sample_name, &name))
        else {
            failures.push(format!("sample_missing:{}", python_string(&name)));
            continue;
        };
        let sample = sample
            .as_object()
            .ok_or_else(|| format!("sample_malformed:{}", python_string(&name)))?;
        let elapsed = sample.get("elapsedMs");
        let iterations = sample.get("iterations");
        let limit = object.get("maxElapsedMs");
        let (Some(elapsed), Some(iterations), Some(limit)) = (
            elapsed.and_then(python_integer),
            iterations.and_then(python_integer),
            limit.and_then(python_integer),
        ) else {
            failures.push(format!("sample_malformed:{}", python_string(&name)));
            continue;
        };
        if iterations <= 0 {
            failures.push(format!("iterations_zero:{}", python_string(&name)));
        } else if elapsed > limit {
            failures.push(format!(
                "budget_exceeded:{}:{}>{}",
                python_string(&name),
                elapsed,
                limit
            ));
        }
    }
    if failures.is_empty() {
        Ok((
            format!("{{\"budgets\": {}, \"state\": \"passed\"}}", budgets.len()),
            0,
        ))
    } else {
        let failures = failures
            .iter()
            .map(|failure| python_json_quote(failure))
            .collect::<Vec<_>>()
            .join(", ");
        Ok((
            format!("{{\"failures\": [{failures}], \"state\": \"failed\"}}"),
            1,
        ))
    }
}

fn load_document(path: &Path) -> Result<Value, String> {
    let contents = fs::read_to_string(path).map_err(|error| {
        format!(
            "performance evidence unreadable: {}: {error}",
            path.display()
        )
    })?;
    let value: Value = serde_json::from_str(&contents).map_err(|error| {
        format!(
            "performance evidence unreadable: {}: {error}",
            path.display()
        )
    })?;
    if !value.is_object() {
        return Err(format!(
            "performance evidence must be an object: {}",
            path.display()
        ));
    }
    Ok(value)
}

fn validate_identity(label: &str, value: &Value) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{label} evidence must be an object"))?;
    let missing = REQUIRED_FIELDS
        .iter()
        .filter(|field| !object.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "{label} missing required fields: {}",
            missing.join(", ")
        ));
    }
    if !python_one(&object["schemaVersion"]) {
        return Err(format!("{label} has unsupported schemaVersion"));
    }
    for field in ["runtimeDigest", "repositoryId"] {
        if !valid_digest(&object[field]) {
            return Err(format!("{label} has invalid {field}"));
        }
    }
    Ok(())
}

fn valid_digest(value: &Value) -> bool {
    let value = python_string(value);
    let Some(suffix) = value.strip_prefix("sha256:") else {
        return false;
    };
    suffix.len() == 64 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn python_one(value: &Value) -> bool {
    value.as_bool() == Some(true)
        || value.as_i64() == Some(1)
        || value.as_u64() == Some(1)
        || value.as_f64() == Some(1.0)
}

fn python_integer(value: &Value) -> Option<i128> {
    if let Some(value) = value.as_i64() {
        Some(i128::from(value))
    } else if let Some(value) = value.as_u64() {
        Some(i128::from(value))
    } else {
        value.as_bool().map(|value| i128::from(u8::from(value)))
    }
}

fn python_json_equal(left: &Value, right: &Value) -> bool {
    if left == right {
        return true;
    }
    match (left, right) {
        (Value::Bool(left), Value::Number(right)) => {
            right.as_i64() == Some(i64::from(u8::from(*left)))
                || right.as_u64() == Some(u64::from(u8::from(*left)))
        }
        (Value::Number(left), Value::Bool(right)) => {
            left.as_i64() == Some(i64::from(u8::from(*right)))
                || left.as_u64() == Some(u64::from(u8::from(*right)))
        }
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        _ => false,
    }
}

fn is_hashable_json_value(value: &Value) -> bool {
    !value.is_array() && !value.is_object()
}

fn python_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

fn python_json_quote(value: &str) -> String {
    let mut encoded = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => encoded.push_str("\\\""),
            '\\' => encoded.push_str("\\\\"),
            '\u{8}' => encoded.push_str("\\b"),
            '\u{c}' => encoded.push_str("\\f"),
            '\n' => encoded.push_str("\\n"),
            '\r' => encoded.push_str("\\r"),
            '\t' => encoded.push_str("\\t"),
            character if character <= '\u{1f}' => {
                encoded.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            character if character.is_ascii() => encoded.push(character),
            character if u32::from(character) <= 0xffff => {
                encoded.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            character => {
                let scalar = u32::from(character) - 0x1_0000;
                let high = 0xd800 + (scalar >> 10);
                let low = 0xdc00 + (scalar & 0x3ff);
                encoded.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
            }
        }
    }
    encoded.push('"');
    encoded
}
