use std::path::Path;

pub const SELECTOR: &str = "workflow_convergence_exercises_native_local_gate_reports";
pub const CASES: [(&str, bool); 2] = [("orphaned-verdict", false), ("own-terminal", true)];

pub fn compile(directory: &Path, accepted: bool) {
    let prefix = format!("running 1 test\ntest {SELECTOR} ... ok\n");
    let positive_terminal = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
    let zero_terminal = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.00s\n";
    let stdout = if accepted {
        format!("{prefix}{positive_terminal}running 0 tests\n{zero_terminal}")
    } else {
        format!("{prefix}running 1 test\ntest unrelated ... ok\n{positive_terminal}")
    };
    let source = format!(
        r#"fn main() {{
    let args: Vec<_> = std::env::args().skip(1).collect();
    assert_eq!(args.first().map(String::as_str), Some("test"));
    if args.iter().any(|arg| arg == {SELECTOR:?}) {{
        print!("{{}}", {stdout:?});
        return;
    }}
    let selector = args.iter().skip_while(|arg| *arg != "--").skip(1)
        .find(|arg| !arg.starts_with('-')).map(String::as_str).unwrap_or("generic_case");
    println!("running 1 test\ntest {{selector}} ... ok");
    print!("{{}}", {positive_terminal:?});
}}"#
    );
    super::native_fixture::compile(directory, "cargo", &source);
}
