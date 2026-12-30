use anyhow::{Context, Result, ensure};
use clap::{
    Command, CommandFactory, Parser,
    builder::{PossibleValue, StringValueParser, TypedValueParser},
};
use std::{collections::BTreeSet, ffi::OsString, fmt::Write as _, path::PathBuf};

pub(crate) const COORDINATION_ACCEPTANCE_COMMAND: &str = "__coordination-cli-help-acceptance";

#[derive(Debug, Parser)]
#[command(name = COORDINATION_ACCEPTANCE_COMMAND)]
struct CoordinationAcceptanceOptions {
    #[arg(long)]
    binary: PathBuf,
}

pub(crate) fn run_coordination_acceptance(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = match CoordinationAcceptanceOptions::try_parse_from(
        std::iter::once(OsString::from(COORDINATION_ACCEPTANCE_COMMAND)).chain(arguments),
    ) {
        Ok(options) => options,
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            return code;
        }
    };
    match check_coordination_cli_help(&options.binary) {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn check_coordination_cli_help(binary: &std::path::Path) -> Result<serde_json::Value> {
    let coordination_help = rendered_help(binary, &["work-item", "coordination", "--help"])?;
    let coordination_commands = rendered_subcommands(&coordination_help);
    let expected_coordination_commands =
        cockpit_cli::cross_wi_acceptance::REQUIRED_COORDINATION_COMMANDS
            .iter()
            .copied()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
    ensure!(
        coordination_commands == expected_coordination_commands,
        "candidate coordination CLI subcommands differ: {coordination_help}"
    );
    ensure!(
        coordination_help.lines().any(|line| {
            line.starts_with("  ") && line.split_whitespace().next() == Some("help")
        }),
        "candidate coordination CLI omitted its nested built-in help row: {coordination_help}"
    );

    let slot_help = rendered_help(binary, &["work-item", "slot", "--help"])?;
    let slot_commands = rendered_subcommands(&slot_help);
    ensure!(
        cockpit_cli::cross_wi_acceptance::REQUIRED_SLOT_COMMANDS
            .iter()
            .copied()
            .all(|command| slot_commands.contains(command)),
        "candidate slot CLI omitted required commands: {slot_help}"
    );

    let composition_help = rendered_help(binary, &["work-item", "composition", "--help"])?;
    let composition_arguments = cockpit_cli::cross_wi_acceptance::REQUIRED_COMPOSITION_ARGUMENTS;
    ensure!(
        composition_arguments
            .iter()
            .all(|argument| composition_help.contains(argument)),
        "candidate composition CLI omitted required arguments: {composition_help}"
    );

    Ok(serde_json::json!({
        "coordinationCliCommands": coordination_commands,
        "slotCliCommands": slot_commands,
        "compositionCliArgsDiscovered": composition_arguments,
    }))
}

fn rendered_help(binary: &std::path::Path, arguments: &[&str]) -> Result<String> {
    let output = std::process::Command::new(binary)
        .args(arguments)
        .output()
        .with_context(|| format!("run candidate CLI {}", arguments.join(" ")))?;
    ensure!(
        output.status.success(),
        "candidate CLI {} failed ({:?}): {}",
        arguments.join(" "),
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .with_context(|| format!("decode candidate CLI {} stdout", arguments.join(" ")))
}

fn rendered_subcommands(help_text: &str) -> BTreeSet<String> {
    help_text
        .lines()
        .filter_map(|line| {
            if !line.starts_with("  ") {
                return None;
            }
            let command = line.split_whitespace().next()?;
            command
                .chars()
                .next()
                .is_some_and(char::is_lowercase)
                .then(|| command.to_owned())
        })
        .collect()
}

#[derive(Clone)]
pub(crate) struct AdvertisedStringValues(pub &'static [&'static str]);

impl TypedValueParser for AdvertisedStringValues {
    type Value = String;

    fn parse_ref(
        &self,
        command: &Command,
        argument: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Self::Value, clap::Error> {
        StringValueParser::new().parse_ref(command, argument, value)
    }

    fn parse(
        &self,
        command: &Command,
        argument: Option<&clap::Arg>,
        value: std::ffi::OsString,
    ) -> Result<Self::Value, clap::Error> {
        StringValueParser::new().parse(command, argument, value)
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(self.0.iter().copied().map(PossibleValue::new)))
    }
}

pub(crate) const INDEX_HEADER: &str =
    "Public command index (run ai-cockpit help <command path> for usage):";

pub(crate) fn root() -> Command {
    crate::Cli::command()
        .subcommand(crate::managed_verification::help_command())
        .bin_name("ai-cockpit")
}

pub(crate) fn render_public_cli_inventory(mut root: clap::Command, language: &str) -> String {
    fn paths(node: &clap::Command, path: Vec<String>, output: &mut Vec<Vec<String>>) {
        if node.is_hide_set() {
            return;
        }
        output.push(path.clone());
        for child in node.get_subcommands() {
            let mut next = path.clone();
            next.push(child.get_name().into());
            paths(child, next, output);
        }
    }
    fn rows(node: &clap::Command, path: &str, output: &mut String) {
        if node.is_hide_set() {
            return;
        }
        let mut arguments = node
            .get_arguments()
            .filter(|argument| !argument.is_hide_set())
            .map(|argument| {
                let mut names = flags(argument.get_short(), argument.get_long());
                if names.is_empty() {
                    names.extend(
                        argument
                            .get_value_names()
                            .into_iter()
                            .flatten()
                            .map(ToString::to_string),
                    );
                    if names.is_empty() {
                        names.push(argument.get_id().to_string());
                    }
                }
                names.extend(visible_argument_aliases(argument, |_| true));
                format!("`{}`", names.join(" / "))
            })
            .collect::<Vec<_>>();
        arguments.sort();
        let aliases = node
            .get_visible_aliases()
            .map(|alias| format!("`{alias}`"))
            .collect::<Vec<_>>();
        output.push_str(&format!(
            "| `{path}` | {} | {} |\n",
            arguments.join(", "),
            aliases.join(", ")
        ));
    }
    let mut canonical_paths = Vec::new();
    paths(&root, vec![root.get_name().into()], &mut canonical_paths);
    root.build();
    let (title, note, command, arguments, aliases) =
        match cockpit_protocol::normalize_work_item_outcome_language(language) {
            "zh" => (
                "完整 CLI 目录",
                "从当前 Clap 命令树生成；包括继承的全局参数与内建 help/version 参数。这里只列名称，具体语义请查询对应命令的 --help；help [COMMAND]... 使用相同的公开命令路径。",
                "命令",
                "参数名称",
                "可见命令别名",
            ),
            "ja" => (
                "完全な CLI 一覧",
                "現在の Clap command tree から生成。継承した global parameter と組み込み help/version 引数を含みます。意味は各 command の --help を確認してください。help [COMMAND]... は同じ公開 command path を使います。",
                "コマンド",
                "引数名",
                "公開コマンド別名",
            ),
            _ => (
                "Complete CLI inventory",
                "Generated from the current Clap command tree, including inherited global arguments and built-in help/version arguments. Names only; use each command's --help for semantics. The built-in help [COMMAND]... uses these same public command paths.",
                "Command",
                "Argument names",
                "Visible command aliases",
            ),
        };
    let begin = cockpit_cli::PUBLIC_CLI_INVENTORY_BEGIN;
    let end = cockpit_cli::PUBLIC_CLI_INVENTORY_END;
    let mut output = format!(
        "{begin}\n## {title}\n\n{note}\n\n<details>\n<summary>{title}</summary>\n\n| {command} | {arguments} | {aliases} |\n| --- | --- | --- |\n"
    );
    for path in canonical_paths {
        let node = path.iter().skip(1).fold(&root, |node, part| {
            node.find_subcommand(part).expect("declared node")
        });
        rows(node, &path.join(" "), &mut output);
    }
    output.push_str("\n</details>\n");
    output.push_str(end);
    output.push('\n');
    output
}

pub(crate) fn render_index(root: &Command) -> String {
    fn append(node: &Command, parent: &str, result: &mut String) {
        for child in node
            .get_subcommands()
            .filter(|child| exposed_command(child))
        {
            let path = format!("{parent}{}", child.get_name());
            let about = child.get_about().or_else(|| child.get_long_about());
            let description = about
                .map(|description| {
                    description
                        .to_string()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            let aliases = child
                .get_visible_aliases()
                .filter(|alias| exposed(alias))
                .collect::<Vec<_>>();
            if aliases.is_empty() {
                writeln!(result, "  {path}  {description}").unwrap();
            } else {
                writeln!(
                    result,
                    "  {path}  {description} [aliases: {}]",
                    aliases.join(", ")
                )
                .unwrap();
            }
            append(child, &format!("{path} "), result);
        }
    }

    let mut result = format!("{INDEX_HEADER}\n");
    append(root, "", &mut result);
    result
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    schema_version: u32,
    executable: String,
    commands: Vec<PublicCommand>,
}

#[derive(Debug, serde::Serialize)]
struct PublicCommand {
    path: Vec<String>,
    aliases: Vec<String>,
    description: String,
    usage: String,
    arguments: Vec<PublicArgument>,
    #[serde(rename = "argumentGroups", skip_serializing_if = "Vec::is_empty")]
    argument_groups: Vec<PublicArgumentGroup>,
}

#[derive(Debug, serde::Serialize)]
struct PublicArgumentGroup {
    members: Vec<String>,
    required: bool,
    multiple: bool,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicArgument {
    description: String,
    flags: Vec<String>,
    aliases: Vec<String>,
    position: Option<usize>,
    required: bool,
    takes_value: bool,
    repeatable: bool,
    global: bool,
    value_names: Vec<String>,
    allowed_values: Vec<String>,
}

fn exposed(name: &str) -> bool {
    !name.starts_with("__")
}

fn exposed_argument(argument: &clap::Arg) -> bool {
    !argument.is_hide_set()
        && argument.get_long().is_none_or(exposed)
        && exposed(argument.get_id().as_str())
        && !matches!(
            argument.get_action(),
            clap::ArgAction::Help
                | clap::ArgAction::HelpShort
                | clap::ArgAction::HelpLong
                | clap::ArgAction::Version
        )
}

fn exposed_command(command: &Command) -> bool {
    !command.is_hide_set() && exposed(command.get_name())
}

fn flags(short: Option<char>, long: Option<&str>) -> Vec<String> {
    short
        .map(|short| format!("-{short}"))
        .into_iter()
        .chain(long.map(|long| format!("--{long}")))
        .collect()
}

fn visible_argument_aliases(
    argument: &clap::Arg,
    include_long: impl Fn(&str) -> bool,
) -> impl Iterator<Item = String> {
    argument
        .get_visible_short_aliases()
        .unwrap_or_default()
        .into_iter()
        .map(|short| format!("-{short}"))
        .chain(
            argument
                .get_visible_aliases()
                .unwrap_or_default()
                .into_iter()
                .filter(move |alias| include_long(alias))
                .map(|long| format!("--{long}")),
        )
}

fn describe_argument(argument: &clap::Arg) -> PublicArgument {
    let takes_value = argument.get_action().takes_values();
    let value_names = if takes_value {
        argument
            .get_value_names()
            .map(|names| names.iter().map(ToString::to_string).collect())
            .unwrap_or_else(|| vec![argument.get_id().to_string()])
    } else {
        Vec::new()
    };
    let allowed_values = if argument.is_hide_possible_values_set() {
        Vec::new()
    } else {
        argument
            .get_possible_values()
            .iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().into())
            .collect()
    };
    PublicArgument {
        description: argument
            .get_long_help()
            .or_else(|| argument.get_help())
            .map(ToString::to_string)
            .unwrap_or_default(),
        flags: flags(argument.get_short(), argument.get_long()),
        aliases: visible_argument_aliases(argument, exposed).collect(),
        position: argument.get_index(),
        required: argument.is_required_set(),
        takes_value,
        repeatable: matches!(
            argument.get_action(),
            clap::ArgAction::Append | clap::ArgAction::Count
        ) || argument
            .get_num_args()
            .is_some_and(|range| range.max_values() > 1),
        global: argument.is_global_set(),
        value_names,
        allowed_values,
    }
}

fn public_usage(node: &Command, path: &[String], arguments: &[PublicArgument]) -> String {
    if !node.get_arguments().any(|argument| {
        argument.is_hide_set()
            || !exposed(argument.get_id().as_str())
            || argument.get_long().is_some_and(|name| !exposed(name))
    }) {
        return node
            .clone()
            .render_usage()
            .to_string()
            .trim_start_matches("Usage: ")
            .trim()
            .to_owned();
    }
    let mut usage = std::iter::once("ai-cockpit".into())
        .chain(path.iter().cloned())
        .collect::<Vec<_>>();
    if arguments
        .iter()
        .any(|argument| !argument.required && argument.position.is_none())
    {
        usage.push("[OPTIONS]".into());
    }
    for argument in arguments
        .iter()
        .filter(|argument| argument.required && argument.position.is_none())
    {
        usage.extend(argument.flags.last().cloned());
        usage.extend(argument.value_names.iter().map(|name| format!("<{name}>")));
    }
    let mut positionals: Vec<_> = arguments
        .iter()
        .filter_map(|argument| argument.position.map(|position| (position, argument)))
        .collect();
    positionals.sort_by_key(|(position, _)| *position);
    for (_, argument) in positionals {
        let name = argument.value_names.join(" ");
        usage.push(if argument.required {
            format!("<{name}>")
        } else {
            format!("[{name}]")
        });
    }
    if node.get_subcommands().any(exposed_command) {
        usage.push(if node.is_subcommand_required_set() {
            "<COMMAND>".into()
        } else {
            "[COMMAND]".into()
        });
    }
    usage.join(" ")
}

fn describe_argument_groups(node: &Command) -> Vec<PublicArgumentGroup> {
    node.get_groups()
        .filter_map(|group| {
            let required = group.is_required_set();
            let multiple = group.clone().is_multiple();
            if !required && multiple {
                return None;
            }
            let members = group
                .get_args()
                .map(|id| {
                    let arg = node
                        .get_arguments()
                        .find(|arg| arg.get_id() == id && exposed_argument(arg))?;
                    Some(
                        arg.get_long()
                            .map(|long| format!("--{long}"))
                            .or_else(|| arg.get_short().map(|short| format!("-{short}")))
                            .unwrap_or_else(|| arg.get_id().to_string()),
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            if members.is_empty() {
                return None;
            }
            Some(PublicArgumentGroup {
                members,
                required,
                multiple,
            })
        })
        .collect()
}

fn describe_command(node: &Command, path: Vec<String>) -> PublicCommand {
    let arguments = node
        .get_arguments()
        .filter(|argument| exposed_argument(argument))
        .map(describe_argument)
        .collect::<Vec<_>>();
    PublicCommand {
        usage: public_usage(node, &path, &arguments),
        argument_groups: describe_argument_groups(node),
        path,
        aliases: node
            .get_visible_aliases()
            .filter(|alias| exposed(alias))
            .map(str::to_owned)
            .collect(),
        description: node
            .get_long_about()
            .or_else(|| node.get_about())
            .map(ToString::to_string)
            .unwrap_or_default(),
        arguments,
    }
}

fn help_descriptor(root: &Command) -> Command {
    Command::new("help")
        .about(
            root.find_subcommand("help")
                .and_then(Command::get_about)
                .cloned()
                .unwrap_or_default(),
        )
        .override_usage(
            "ai-cockpit help [COMMAND]...\n       ai-cockpit help --format json [COMMAND]...",
        )
        .arg(
            clap::Arg::new("format")
                .long("format")
                .value_parser(["json"])
                .help("Emit versioned JSON for the public command catalog or one command path"),
        )
        .arg(
            clap::Arg::new("command")
                .index(1)
                .value_name("COMMAND")
                .num_args(0..)
                .help("Print help for the subcommand(s)"),
        )
}

fn catalog(mut root: Command, selection: &[std::ffi::OsString]) -> Option<Catalog> {
    fn add_public_commands(node: &Command, path: Vec<String>, out: &mut Vec<PublicCommand>) {
        out.push(describe_command(node, path.clone()));
        for child in node
            .get_subcommands()
            .filter(|child| exposed_command(child) && child.get_name() != "help")
        {
            let mut next = path.clone();
            next.push(child.get_name().into());
            add_public_commands(child, next, out);
        }
    }

    root.build();
    let executable = root.get_name().to_owned();
    let mut commands = Vec::new();
    if selection.is_empty() || selection == ["help"] {
        let mut help = help_descriptor(&root);
        help.build();
        commands.push(describe_command(&help, vec!["help".into()]));
    }
    if selection.is_empty() {
        add_public_commands(&root, Vec::new(), &mut commands);
        commands.sort_by(|left, right| left.path.cmp(&right.path));
    } else if selection != ["help"] {
        let mut node = &root;
        let mut path = Vec::new();
        for name in selection {
            let name = name
                .to_str()
                .filter(|name| exposed(name) && !name.starts_with('-'))?;
            node = node.get_subcommands().find(|child| {
                exposed_command(child)
                    && child.get_name() != "help"
                    && (child.get_name() == name
                        || child.get_visible_aliases().any(|alias| alias == name))
            })?;
            path.push(node.get_name().into());
        }
        commands.push(describe_command(node, path));
    }
    Some(Catalog {
        schema_version: 1,
        executable,
        commands,
    })
}

pub(crate) fn is_json_request(arguments: &[std::ffi::OsString]) -> bool {
    arguments
        .first()
        .and_then(|argument| argument.to_str())
        .is_some_and(|argument| argument == "--format" || argument.starts_with("--format="))
}

pub(crate) fn print_json(arguments: &[std::ffi::OsString]) -> i32 {
    use std::io::Write as _;

    let selection = match arguments {
        [flag, value, tail @ ..] if flag == "--format" && value == "json" => tail,
        [flag, tail @ ..] if flag == "--format=json" => tail,
        _ => {
            eprintln!("expected ai-cockpit help --format json [COMMAND]...");
            return 2;
        }
    };

    let Some(help) = catalog(root(), selection) else {
        eprintln!(
            "unknown public command path; run ai-cockpit help --format json to list commands"
        );
        return 2;
    };
    let mut stdout = std::io::stdout().lock();
    match serde_json::to_writer(&mut stdout, &help)
        .map_err(std::io::Error::other)
        .and_then(|()| stdout.write_all(b"\n"))
    {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("could not write JSON help: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate_index(root: &Command, rendered: &str, prefix: &str) -> Result<usize, String> {
        let mut count = 0;
        for child in root.get_subcommands() {
            if child.is_hide_set() {
                continue;
            }
            let path = format!("{prefix}{}", child.get_name());
            let description = rendered
                .lines()
                .find_map(|line| line.strip_prefix(&format!("  {path}  ")));
            if !description.is_some_and(|description| !description.trim().is_empty()) {
                return Err(path);
            }
            count += 1 + validate_index(child, rendered, &format!("{path} "))?;
        }
        Ok(count)
    }

    #[test]
    fn inventory_and_json_help_keep_distinct_visible_aliases() {
        let option = clap::Arg::new("output")
            .short('o')
            .long("output")
            .visible_short_alias('d')
            .visible_alias("destination")
            .visible_alias("__internal")
            .alias("hidden");
        let mut root = Command::new("fixture")
            .arg(option)
            .arg(clap::Arg::new("input").value_name("FILE"));
        for language in ["en", "zh-CN", "ja"] {
            let inventory = render_public_cli_inventory(root.clone(), language);
            let rows = inventory
                .lines()
                .filter(|row| row.starts_with("| `fixture`"))
                .collect::<Vec<_>>();
            assert_eq!(
                rows,
                [
                    "| `fixture` | `-h / --help`, `-o / --output / -d / --destination / --__internal`, `FILE` |  |"
                ],
                "{language}"
            );
        }
        root.build();
        let option = root
            .get_arguments()
            .find(|arg| arg.get_id() == "output")
            .unwrap();
        let descriptor = serde_json::to_value(describe_argument(option)).unwrap();
        assert_eq!(descriptor["flags"], serde_json::json!(["-o", "--output"]));
        assert_eq!(
            descriptor["aliases"],
            serde_json::json!(["-d", "--destination"])
        );
    }

    #[test]
    fn public_help_index_covers_the_registered_tree() {
        crate::run_cli_parser_test(check_registered_tree);
    }

    fn check_registered_tree() {
        let root = root();
        let index = render_index(&root);
        let count = validate_index(&root, &index, "").unwrap();
        assert_eq!(index.lines().count(), count + 1);
        println!("{count} authored public command paths");
    }

    #[test]
    fn public_help_index_rejects_omissions_and_ignores_hidden_members() {
        let root = Command::new("fixture")
            .subcommand(
                Command::new("visible")
                    .about("Visible")
                    .visible_alias("v")
                    .subcommand(Command::new("child").about("Child")),
            )
            .subcommand(
                Command::new("hidden")
                    .hide(true)
                    .subcommand(Command::new("private")),
            );
        let index = render_index(&root);
        assert_eq!(validate_index(&root, &index, ""), Ok(2));
        assert!(index.contains("[aliases: v]"));
        assert!(!index.contains("hidden"));
        assert!(!index.contains("private"));
        assert_eq!(
            validate_index(&root, "  visible  Visible", ""),
            Err("visible child".into())
        );
        assert_eq!(
            validate_index(&root, "  visible  \n  visible child  Child", ""),
            Err("visible".into())
        );
    }

    #[test]
    fn public_help_json_covers_every_registered_argument() {
        crate::run_cli_parser_test(|| {
            let mut root = self::root();
            root.build();
            let catalog = catalog(self::root(), &[]).unwrap();
            for command in catalog.commands {
                if command.path == ["help"] {
                    continue;
                }
                let mut node = &root;
                for name in &command.path {
                    node = node.find_subcommand(name).unwrap();
                }
                let expected = node
                    .get_arguments()
                    .filter(|argument| !argument.is_hide_set())
                    .filter(|argument| {
                        !matches!(
                            argument.get_action(),
                            clap::ArgAction::Help
                                | clap::ArgAction::HelpShort
                                | clap::ArgAction::HelpLong
                                | clap::ArgAction::Version
                        )
                    })
                    .map(|argument| {
                        (
                            argument.get_short().map(|short| format!("-{short}")),
                            argument.get_long().map(|long| format!("--{long}")),
                            argument.get_index(),
                            argument.is_required_set(),
                            if !argument.get_action().takes_values()
                                || argument.is_hide_possible_values_set()
                            {
                                Vec::new()
                            } else {
                                argument
                                    .get_value_parser()
                                    .possible_values()
                                    .into_iter()
                                    .flatten()
                                    .filter(|value| !value.is_hide_set())
                                    .map(|value| value.get_name().to_owned())
                                    .collect::<Vec<_>>()
                            },
                        )
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                let actual = command
                    .arguments
                    .iter()
                    .map(|argument| {
                        (
                            argument
                                .flags
                                .iter()
                                .find(|flag| !flag.starts_with("--"))
                                .cloned(),
                            argument
                                .flags
                                .iter()
                                .find(|flag| flag.starts_with("--"))
                                .cloned(),
                            argument.position,
                            argument.required,
                            argument.allowed_values.clone(),
                        )
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(
                    command.arguments.len(),
                    expected.len(),
                    "{:?}",
                    command.path
                );
                assert_eq!(actual, expected, "{:?}", command.path);
                for argument in &command.arguments {
                    assert!(
                        !argument.description.trim().is_empty(),
                        "missing parameter help: {:?} / {argument:?}",
                        command.path
                    );
                }
            }
        });
    }

    #[test]
    fn public_help_choice_groups_preserve_the_parser_truth_table() {
        crate::run_cli_parser_test(|| {
            for id in [false, true] {
                for all in [false, true] {
                    for authorization in [false, true] {
                        let mut arguments =
                            vec!["ai-cockpit", "work-item", "status", "--repo", "."];
                        if id {
                            arguments.extend(["--id", "WI-1"]);
                        }
                        if all {
                            arguments.push("--all");
                        }
                        if authorization {
                            arguments.extend(["--authorization-request", "request.json"]);
                        }
                        let result = <crate::Cli as clap::Parser>::try_parse_from(&arguments);
                        assert_eq!(
                            result.is_ok(),
                            id != all && !(all && authorization),
                            "{arguments:?}"
                        );
                    }
                }
            }
            let reopen_modes = [
                ("--input", Some("decision.json")),
                ("--delegated", None),
                ("--prepare-delegated", Some("prepare.json")),
                ("--resume-prepared", Some("resume.json")),
            ];
            for selection in 0u32..1 << reopen_modes.len() {
                let mut arguments = vec![
                    "ai-cockpit",
                    "work-item",
                    "reopen",
                    "--repo",
                    ".",
                    "--id",
                    "WI-1",
                ];
                for (index, (flag, value)) in reopen_modes.iter().enumerate() {
                    if selection & (1 << index) != 0 {
                        arguments.push(flag);
                        arguments.extend(value);
                    }
                }
                assert_eq!(
                    <crate::Cli as clap::Parser>::try_parse_from(&arguments).is_ok(),
                    selection.count_ones() == 1,
                    "{arguments:?}"
                );
            }
        });
    }

    #[test]
    fn public_help_route_value_metadata_leaves_string_parser_behavior_unchanged() {
        crate::run_cli_parser_test(|| {
            let (command, field) = ("gate-plan", "stage");
            let mut arguments = vec![
                "ai-cockpit",
                command,
                "--repo",
                ".",
                "--manifest",
                "manifest.json",
            ];
            arguments.extend(["--receipt", "receipt.json"]);
            let plain = || {
                crate::Cli::command().mut_subcommand(command, |sub| {
                    sub.mut_arg(field, |arg| arg.value_parser(StringValueParser::new()))
                })
            };
            let samples = vec!["", "unrecognized", "pre_ci", "release", "  mixed Case  "]
                .into_iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>();
            #[cfg(unix)]
            let samples = {
                use std::os::unix::ffi::OsStringExt;
                let mut samples = samples;
                samples.push(std::ffi::OsString::from_vec(vec![0xff]));
                samples
            };
            for value in samples {
                let mut argv: Vec<_> = arguments.iter().map(std::ffi::OsString::from).collect();
                argv.push(format!("--{field}").into());
                argv.push(value);
                match (
                    plain().try_get_matches_from(&argv),
                    crate::Cli::command().try_get_matches_from(&argv),
                ) {
                    (Ok(before), Ok(after)) => {
                        assert_eq!(
                            before
                                .subcommand_matches(command)
                                .unwrap()
                                .get_one::<String>(field),
                            after
                                .subcommand_matches(command)
                                .unwrap()
                                .get_one::<String>(field)
                        );
                    }
                    (Err(before), Err(after)) => {
                        assert_eq!(before.kind(), after.kind());
                        assert_eq!(before.exit_code(), after.exit_code());
                        assert_eq!(before.to_string(), after.to_string());
                    }
                    pair => panic!("parser behavior changed: {argv:?}, {pair:?}"),
                }
            }
        });
    }

    #[test]
    fn public_help_json_never_discloses_private_parsing_details() {
        use clap::{
            Arg,
            builder::{PossibleValue, PossibleValuesParser},
        };
        let command = Command::new("ai-cockpit")
            .subcommand(
                Command::new("visible")
                    .about("Public fixture")
                    .visible_alias("public-alias")
                    .alias("private-alias")
                    .arg(
                        Arg::new("target")
                            .long("target")
                            .help("Public choices")
                            .visible_alias("destination")
                            .alias("private-target")
                            .value_parser(PossibleValuesParser::new([
                                PossibleValue::new("default"),
                                PossibleValue::new("private-value").hide(true),
                            ])),
                    )
                    .arg(
                        Arg::new("private-flag")
                            .long("private-flag")
                            .required(true)
                            .hide(true),
                    )
                    .group(clap::ArgGroup::new("private-choice").args(["target", "private-flag"])),
            )
            .subcommand(Command::new("private-command").hide(true))
            .subcommand(Command::new("__internal-command"));
        let result = catalog(command.clone(), &[]).unwrap();
        let rendered = serde_json::to_string(&result).unwrap();
        assert!(rendered.contains("public-alias"));
        assert!(rendered.contains("destination"));
        assert!(rendered.contains("default"));
        assert!(!rendered.contains("private-"));
        assert!(!rendered.contains("argumentGroups"));
        assert!(!rendered.contains("__internal"));
        for selection in ["private-command", "__internal-command", "private-alias"] {
            assert!(catalog(command.clone(), &[selection.into()]).is_none());
        }
        let matched = catalog(command, &["public-alias".into()]).unwrap();
        assert_eq!(matched.commands[0].path, ["visible"]);
    }
}
