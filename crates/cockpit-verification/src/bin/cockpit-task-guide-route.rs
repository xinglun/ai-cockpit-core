use std::{env, fs, path::Path, process::ExitCode};

const GUIDES: [(&str, &str); 4] = [
    ("ordinary-work-item", "agents/skills/ordinary-work-item.md"),
    (
        "verification-failure-recovery",
        "agents/skills/verification-failure-recovery.md",
    ),
    (
        "provider-resource-finalization",
        "agents/skills/provider-resource-finalization.md",
    ),
    (
        "release-upgrade-acceptance",
        "agents/skills/release-upgrade-acceptance.md",
    ),
];

const REQUIRED_HEADINGS: [&str; 6] = [
    "## Applicability",
    "## Authoritative inputs",
    "## Operations",
    "## Success conditions",
    "## Failure evidence",
    "## Continue or stop",
];

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| cockpit_verification::text_normalization::normalize_text_line_endings(&text))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn require_text(text: &str, source: &str, required: &str) -> Result<(), String> {
    if !text.contains(required) {
        return Err(format!("{source} lacks {required}"));
    }
    Ok(())
}

fn exclude_text(text: &str, source: &str, excluded: &str) -> Result<(), String> {
    if text.contains(excluded) {
        return Err(format!("{source} contains obsolete guidance: {excluded}"));
    }
    Ok(())
}

fn check_guide_sections(root: &Path) -> Result<(), String> {
    for (guide, relative) in GUIDES {
        let path = root.join(relative);
        if !path.is_file() {
            return Err(format!("missing guide {guide}: {}", path.display()));
        }
        let text = read_text(&path)?;
        for heading in REQUIRED_HEADINGS {
            require_text(&text, guide, heading)?;
        }
    }
    Ok(())
}

fn check_agent_entry(agents: &str) -> Result<(), String> {
    for (_, relative) in GUIDES {
        if !agents.contains(relative) {
            return Err(format!("AGENTS.md does not link {relative}"));
        }
    }
    for required in [
        "Runtime output is authoritative for action admission",
        "unknowns alone do not override a current",
    ] {
        require_text(agents, "AGENTS.md", required)?;
    }
    for obsolete in [
        "resource-bound Work Item uses latest remote default base",
        "for a no-resource Work Item, after removing its exact branch/worktree",
    ] {
        exclude_text(agents, "AGENTS.md", obsolete)?;
    }
    for route in [
        "ordinary-work-item",
        "`release-upgrade-acceptance` only",
        "`provider-resource-finalization` only",
    ] {
        require_text(agents, "AGENTS.md", route)?;
    }
    Ok(())
}

fn check_agent_readme(readme: &str) -> Result<(), String> {
    for required in [
        "inspect --repo",
        "status --repo",
        "doctor --repo",
        "../agents/skills/ordinary-work-item.md",
    ] {
        require_text(readme, ".ai/README.md", required)?;
    }
    Ok(())
}

fn check_routing_section(agents: &str) -> Result<(), String> {
    let heading = "## Task guide routing";
    let (_, after_heading) = agents
        .split_once(heading)
        .ok_or_else(|| format!("AGENTS.md lacks {heading}"))?;
    let route = after_heading
        .split_once("## ")
        .map_or(after_heading, |(section, _)| section);
    for guide in [
        "ordinary-work-item",
        "release-upgrade-acceptance",
        "provider-resource-finalization",
    ] {
        require_text(route, "Task guide routing", guide)?;
    }
    Ok(())
}

fn check_ordinary_guide(text: &str) -> Result<(), String> {
    let flattened = text
        .split(|character: char| {
            character.is_whitespace() || matches!(character, '\u{001c}'..='\u{001f}')
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let guide = "ordinary-work-item";
    for required in [
        "unknowns alone do not stop an operation admitted by the current Runtime",
        "Stop for missing authority, contradictory evidence",
    ] {
        require_text(&flattened, guide, required)?;
    }
    exclude_text(&flattened, guide, "Stop for missing authority, unknown or")
}

fn check_task_guide_route(root: &Path) -> Result<(), String> {
    check_guide_sections(root)?;
    let agents = read_text(&root.join("AGENTS.md"))?;
    check_agent_entry(&agents)?;
    check_agent_readme(&read_text(&root.join(".ai/README.md"))?)?;
    check_routing_section(&agents)?;
    check_ordinary_guide(&read_text(
        &root.join("agents/skills/ordinary-work-item.md"),
    )?)
}

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let (Some(root), None) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: cockpit-task-guide-route REPOSITORY");
        return ExitCode::from(2);
    };
    match check_task_guide_route(Path::new(&root)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
