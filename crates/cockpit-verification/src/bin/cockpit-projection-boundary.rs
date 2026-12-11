use std::{env, fs, path::Path, process::ExitCode};

#[path = "projection_boundary/dependency_direction.rs"]
mod dependency_direction;
#[path = "projection_boundary/module_direction.rs"]
mod module_direction;
#[path = "projection_boundary/ssot.rs"]
mod ssot;

const LOCALES: [&str; 3] = ["", ".zh-CN", ".ja"];
const WRITE_FREE_CLAIMS: [&str; 3] = [
    "never writes `.ai/`",
    "查询不会写入 `.ai/`",
    "`.ai/` に書き込まず",
];

#[derive(Clone, Copy)]
enum Boundary {
    Inspect,
    Knowledge,
}

impl Boundary {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "inspect" => Some(Self::Inspect),
            "knowledge" => Some(Self::Knowledge),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Inspect => "inspect",
            Self::Knowledge => "knowledge",
        }
    }
}

fn require(text: &str, needle: &str) -> Result<(), String> {
    if text.contains(needle) {
        Ok(())
    } else {
        Err(format!("missing {needle:?}"))
    }
}

fn inspect_source(cli: &str, projection: &str) -> Result<(), String> {
    let (_, start) = cli
        .split_once("WorkItemCommand::Inspect")
        .ok_or("missing Work Item inspect branch")?;
    let (inspect, _) = start
        .split_once("WorkItemCommand::Declare")
        .ok_or("missing end boundary for the Work Item inspect branch")?;
    require(inspect, "implementation_approach_read_only(&repo, &id)")?;
    if inspect.contains("implementation_approach(&repo, &id)") {
        return Err("inspect still calls the persisting approach API".to_owned());
    }
    require(projection, "fn implementation_approach_internal(")?;
    require(projection, "if persist {")
}

fn inspect_docs(capabilities: &str, commands: &str) -> Result<(), String> {
    require(capabilities, "`work-item inspect`")?;
    require(commands, "work-item inspect --repo")
}

fn knowledge_docs(implementation: &str, commands: &str) -> Result<(), String> {
    if WRITE_FREE_CLAIMS
        .iter()
        .any(|claim| implementation.contains(claim))
    {
        return Err("documentation still claims query is write-free".to_owned());
    }
    require(implementation, "repository-local-derived")?;
    for required in ["knowledge query", "repository-local", "projection"] {
        require(commands, required)?;
    }
    Ok(())
}

fn read(root: &Path, relative: &str) -> Result<String, String> {
    let path = root.join(relative);
    fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
}

fn validate(root: &Path, boundary: Boundary) -> Result<(), String> {
    if matches!(boundary, Boundary::Inspect) {
        let cli = read(root, "crates/cockpit-cli/src/dispatch/command_execution.rs")?;
        let projection = read(
            root,
            "crates/cockpit-repository/src/knowledge_projection.rs",
        )?;
        inspect_source(&cli, &projection)?;
    }
    for locale in LOCALES {
        let command_path = format!("docs/reference/commands{locale}.md");
        let commands = read(root, &command_path)?;
        let (reference_path, result) = match boundary {
            Boundary::Inspect => {
                let path = format!("docs/capabilities{locale}.md");
                let capabilities = read(root, &path)?;
                (path, inspect_docs(&capabilities, &commands))
            }
            Boundary::Knowledge => {
                let path = format!("docs/reference/implementation-knowledge{locale}.md");
                let implementation = read(root, &path)?;
                (path, knowledge_docs(&implementation, &commands))
            }
        };
        result.map_err(|error| format!("{reference_path} or {command_path}: {error}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(mode), Some(repository), None) = (args.next(), args.next(), args.next()) else {
        eprintln!(
            "usage: cockpit-projection-boundary <dependencies|inspect|knowledge|ssot> REPOSITORY"
        );
        return ExitCode::from(2);
    };
    if mode == "dependencies" {
        return match dependency_direction::validate(Path::new(&repository))
            .and_then(|()| module_direction::validate(Path::new(&repository)))
        {
            Ok(()) => {
                println!("dependency direction boundary passed");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("dependency direction boundary regression: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "ssot" {
        return match ssot::validate(Path::new(&repository)) {
            Ok(()) => {
                println!("source ownership and archive impact boundaries passed");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("source ownership or archive impact boundary regression: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(boundary) = mode.to_str().and_then(Boundary::parse) else {
        eprintln!("projection boundary must be dependencies, inspect, knowledge, or ssot");
        return ExitCode::from(2);
    };
    match validate(Path::new(&repository), boundary) {
        Ok(()) => {
            println!("{} projection boundary passed", boundary.name());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "{} projection boundary regression: {error}",
                boundary.name()
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTION: &str = "fn implementation_approach_internal( if persist {";
    const READ_ONLY: &str = "implementation_approach_read_only(&repo, &id)";
    const PERSISTING: &str = "implementation_approach(&repo, &id)";

    #[test]
    fn rejects_inspect_branch_persistence_missing_boundary_and_moved_read_only_call() {
        let good = format!("WorkItemCommand::Inspect {READ_ONLY} WorkItemCommand::Declare");
        assert!(inspect_source(&good, PROJECTION).is_ok());
        let both =
            format!("WorkItemCommand::Inspect {READ_ONLY} {PERSISTING} WorkItemCommand::Declare");
        assert_eq!(
            inspect_source(&both, PROJECTION).unwrap_err(),
            "inspect still calls the persisting approach API"
        );
        let moved = format!("WorkItemCommand::Inspect WorkItemCommand::Declare {READ_ONLY}");
        assert!(inspect_source(&moved, PROJECTION).is_err());
        let missing_end = format!("WorkItemCommand::Inspect {READ_ONLY}");
        assert!(inspect_source(&missing_end, PROJECTION).is_err());
        assert!(inspect_source(&good, "fn implementation_approach_internal(").is_err());
    }

    #[test]
    fn rejects_missing_localized_commands_and_write_free_overclaims() {
        assert!(inspect_docs("`work-item inspect`", "work-item inspect --repo .").is_ok());
        assert!(inspect_docs("", "work-item inspect --repo .").is_err());
        assert!(inspect_docs("`work-item inspect`", "work-item inspect").is_err());
        let reference = "repository-local-derived";
        let commands = "knowledge query uses a repository-local projection";
        assert!(knowledge_docs(reference, commands).is_ok());
        for claim in WRITE_FREE_CLAIMS {
            assert!(knowledge_docs(&format!("{reference} {claim}"), commands).is_err());
        }
        assert!(knowledge_docs("", commands).is_err());
        for term in ["knowledge query", "repository-local", "projection"] {
            assert!(knowledge_docs(reference, &commands.replace(term, "")).is_err());
        }
    }
}
