use std::{env, fs, io::Write, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 9
        || args[0..6] != ["run", "download", "42", "--repo", "fixture/local", "--name"]
        || args[7] != "--dir"
    {
        return Err("unexpected download invocation".into());
    }
    let name = args[6].to_str().ok_or("download name is not UTF-8")?;
    let directory = Path::new(&args[8]);
    let root = env::var_os("RUNNER_TEMP").ok_or("no fixture root")?;
    let root = Path::new(&root);
    let repo_artifact = root.join("artifacts").join(name);
    let mut entries = fs::read_dir(repo_artifact)?.peekable();
    if entries.peek().is_none() {
        return Err("fixture artifact is empty".into());
    }
    let mut downloads = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("downloads"))?;
    writeln!(downloads, "{name}")?;
    for entry in entries {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with('.') {
            fs::copy(entry.path(), directory.join(entry.file_name()))?;
        }
    }
    Ok(())
}
