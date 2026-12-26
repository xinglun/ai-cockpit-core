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
    template_ready: &'static str,
    template_unavailable: &'static str,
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
            template_ready: "任意のプロジェクトルールの雛形: .ai/rules.template.toml。この雛形を作ってもルールは有効になりません。",
            template_unavailable: "リポジトリはアタッチ済みですが、任意のルール雛形を配置できませんでした。必要な場合は .ai/rules.template.toml を確認してください。",
        },
        "zh" => SetupMessages {
            list: "列出本地观察到的开发分支",
            attach: "接入仓库",
            selector: "--development-base 需要 REMOTE:BRANCH 格式，例如 origin:develop。",
            choices: "本地观察到的开发分支：",
            choice_required: "尚未接入仓库。请指定 --development-base REMOTE:BRANCH 后重试。",
            prompt: "请选择编号；直接按回车明确保留原有的默认分支行为：",
            invalid_number: "请选择列表中的开发分支编号。",
            template_ready: "可选项目规则模板：.ai/rules.template.toml。生成此模板不会启用项目规则。",
            template_unavailable: "仓库已接入，但可选规则模板未能创建。如需使用，请检查 .ai/rules.template.toml。",
        },
        _ => SetupMessages {
            list: "list locally observed development branches",
            attach: "attach repository",
            selector: "--development-base requires REMOTE:BRANCH (for example, origin:develop)",
            choices: "Locally observed development branches:",
            choice_required: "The repository was not attached. Rerun with --development-base REMOTE:BRANCH.",
            prompt: "Choose a number, or press Enter to use the existing default branch behavior: ",
            invalid_number: "development branch choice must be a listed number",
            template_ready: "Optional project rule template: .ai/rules.template.toml. Creating this template does not enable project rules.",
            template_unavailable: "The repository is attached, but the optional rule template was not written. Check .ai/rules.template.toml if you need it.",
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
    let initial_primary =
        cockpit_repository::attachment_requires_base_choice(root).context(messages.attach)?;
    let selection = if let Some(base) = base {
        Some(parse_base_selector(base, &messages)?)
    } else if initial_primary {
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
    match cockpit_repository::provide_initial_project_rule_template(root, &profile, initial_primary)
    {
        Ok(true) => eprintln!("{}", messages.template_ready),
        Ok(false) => {}
        Err(_) => eprintln!("{}", messages.template_unavailable),
    }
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
    // A single candidate leaves nothing to ask. Without a recorded base the
    // managed publication entries cannot find the project rules.
    if choices.len() < 2 {
        return Ok(choices.into_iter().next());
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
