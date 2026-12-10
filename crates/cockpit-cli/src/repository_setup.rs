use anyhow::{Context, Result};
use cockpit_protocol::DevelopmentBaseSelection;
use std::io::{IsTerminal, Write};
use std::path::Path;

struct SetupMessages {
    list: &'static str,
    attach: &'static str,
    selector: &'static str,
    choices: &'static str,
    choice_required: &'static str,
    prompt: &'static str,
    invalid_number: &'static str,
}

fn setup_messages() -> SetupMessages {
    match super::output_language(None) {
        "ja" => SetupMessages {
            list: "ローカルで確認できる開発ブランチ候補を取得",
            attach: "リポジトリをアタッチ",
            selector: "--development-base には REMOTE:BRANCH（例: origin:develop）を指定してください。",
            choices: "ローカルで確認できる開発ブランチ:",
            choice_required: "アタッチはまだ行っていません。--development-base REMOTE:BRANCH を指定して再実行してください。",
            prompt: "番号を選んでください。Enter のみで従来の既定ブランチを使用します: ",
            invalid_number: "一覧にある開発ブランチの番号を指定してください。",
        },
        "zh" => SetupMessages {
            list: "列出本地观察到的开发分支",
            attach: "接入仓库",
            selector: "--development-base 需要 REMOTE:BRANCH 格式，例如 origin:develop。",
            choices: "本地观察到的开发分支：",
            choice_required: "尚未接入仓库。请指定 --development-base REMOTE:BRANCH 后重试。",
            prompt: "请选择编号；直接按回车明确保留原有的默认分支行为：",
            invalid_number: "请选择列表中的开发分支编号。",
        },
        _ => SetupMessages {
            list: "list locally observed development branches",
            attach: "attach repository",
            selector: "--development-base requires REMOTE:BRANCH (for example, origin:develop)",
            choices: "Locally observed development branches:",
            choice_required: "The repository was not attached. Rerun with --development-base REMOTE:BRANCH.",
            prompt: "Choose a number, or press Enter to use the existing default branch behavior: ",
            invalid_number: "development branch choice must be a listed number",
        },
    }
}

pub(crate) fn attach(
    root: &Path,
    base: Option<&str>,
    list_bases: bool,
    non_interactive: bool,
) -> Result<()> {
    let messages = setup_messages();
    if list_bases {
        let choices = cockpit_repository::development_base_choices(root).context(messages.list)?;
        println!("{}", serde_json::to_string_pretty(&choices)?);
        return Ok(());
    }
    let selection = if let Some(base) = base {
        Some(parse_base_selector(base, &messages)?)
    } else if cockpit_repository::attachment_requires_base_choice(root).context(messages.attach)? {
        choose_during_new_setup(root, non_interactive, &messages)?
    } else {
        None
    };
    let profile = if let Some(selection) = selection {
        cockpit_repository::attach_with_development_base(root, &selection)
    } else {
        cockpit_repository::attach(root)
    }
    .context(messages.attach)?;
    println!("{}", serde_json::to_string_pretty(&profile)?);
    Ok(())
}

fn parse_base_selector(value: &str, messages: &SetupMessages) -> Result<DevelopmentBaseSelection> {
    let (remote, branch) = value
        .split_once(':')
        .filter(|(remote, branch)| !remote.is_empty() && !branch.is_empty())
        .context(messages.selector)?;
    Ok(DevelopmentBaseSelection {
        remote: remote.into(),
        branch: branch.into(),
    })
}

fn choose_during_new_setup(
    root: &Path,
    non_interactive: bool,
    messages: &SetupMessages,
) -> Result<Option<DevelopmentBaseSelection>> {
    let choices = cockpit_repository::development_base_choices(root).context(messages.list)?;
    if choices.len() < 2 {
        return Ok(None);
    }
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "{}", messages.choices)?;
    for (index, choice) in choices.iter().enumerate() {
        writeln!(
            stderr,
            "  {}. {}:{}",
            index + 1,
            choice.remote,
            choice.branch
        )?;
    }
    if non_interactive
        || !std::io::stdin().is_terminal()
        || !std::io::stdout().is_terminal()
        || !stderr.is_terminal()
    {
        anyhow::bail!("{}", messages.choice_required);
    }
    write!(stderr, "{}", messages.prompt)?;
    stderr.flush()?;
    let mut input = String::new();
    if std::io::stdin().read_line(&mut input)? == 0 {
        anyhow::bail!("{}", messages.choice_required);
    }
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    let index = input
        .parse::<usize>()
        .ok()
        .and_then(|number| number.checked_sub(1))
        .context(messages.invalid_number)?;
    Ok(Some(
        choices
            .into_iter()
            .nth(index)
            .context(messages.invalid_number)?,
    ))
}
