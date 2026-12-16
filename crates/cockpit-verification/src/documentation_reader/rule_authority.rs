use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(super) struct Section {
    pub path: &'static str,
    pub heading: &'static str,
}

pub(super) struct Rule {
    pub id: &'static str,
    pub owner: [Section; 3],
    pub delegates: &'static [[Section; 3]],
}

pub(super) fn check(root: &Path, rules: &[Rule], findings: &mut Vec<String>) {
    check_loaded(rules, |path| read_page(root, path), findings);
}

pub(super) struct PreviewRule {
    pub id: &'static str,
    pub owners: [&'static str; 3],
}

pub(super) fn check_declared_rules(
    path: &Path,
    text: &str,
    rules: &[Rule],
    previews: &[PreviewRule],
    findings: &mut Vec<String>,
) {
    if !text.contains("Rule ID:") {
        return;
    }
    for (line, heading) in Parsed::new(text).markers {
        let admitted = marker(line).is_some_and(|id| {
            previews.iter().any(|preview| {
                preview.id == id
                    && heading.is_some()
                    && preview.owners.iter().any(|owner| Path::new(owner) == path)
            }) || rules.iter().any(|rule| {
                rule.id == id
                    && rule.owner.iter().any(|section| {
                        Path::new(section.path) == path && Some(section.heading) == heading
                    })
            })
        });
        if !admitted {
            findings.push(format!(
                "{}: {line:?} is outside its registered owner section; register a unique trilingual owner or link to it, then rerun documentation acceptance",
                path.display(),
            ));
        }
    }
}

pub(super) fn check_preview_family(root: &Path, rule: &PreviewRule, findings: &mut Vec<String>) {
    let pages = rule.owners.map(|path| read_page(root, path));
    check_preview_pages(rule, &pages, findings);
}

fn check_preview_pages(
    rule: &PreviewRule,
    pages: &[Result<String, String>; 3],
    findings: &mut Vec<String>,
) {
    let pages = pages
        .each_ref()
        .map(|page| page.as_ref().ok().map(|text| Parsed::new(text)));
    let declared = |page: &Parsed<'_>| {
        page.markers
            .iter()
            .filter(|(line, _)| marker(line) == Some(rule.id))
            .count()
    };
    if !pages.iter().flatten().any(|page| declared(page) > 0) {
        return;
    }
    for (path, page) in rule.owners.into_iter().zip(pages) {
        let Some(page) = page else {
            findings.push(format!(
                "{path}: restore the localized owner for {}",
                rule.id
            ));
            continue;
        };
        let valid = declared(&page) == 1
            && page.markers.iter().any(|(line, heading)| {
                marker(line) == Some(rule.id)
                    && heading
                        .and_then(|title| page.section(path, title, &BTreeSet::new()))
                        .is_some_and(|section| section.first() == Some(line) && section.len() > 1)
            });
        if !valid {
            findings.push(format!(
                "{path}: declare one nonempty owner section for {}; other pages link to this owner",
                rule.id
            ));
        }
    }
}

pub(super) fn check_compatibility_entry(
    root: &Path,
    from: Section,
    owner: Section,
    findings: &mut Vec<String>,
) {
    match read_page(root, from.path) {
        Ok(text) if is_compatibility_navigation(&text, from, owner) => {}
        Ok(_) => findings.push(format!(
            "{}: keep the compatibility page as authority: navigation with only its title and one link to {}#{}; edit the registered owner instead and rerun documentation acceptance",
            from.path, owner.path, anchor(owner.heading),
        )),
        Err(reason) => findings.push(format!("{}: cannot read compatibility navigation: {reason}; restore its link to {}", from.path, owner.path)),
    }
}

fn is_compatibility_navigation(text: &str, from: Section, owner: Section) -> bool {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return false;
    }
    let mut authority = lines
        .by_ref()
        .take_while(|line| *line != "---")
        .filter_map(|line| line.strip_prefix("authority:").map(str::trim));
    if authority.next() != Some("navigation") || authority.next().is_some() {
        return false;
    }
    let title = format!("# {}", from.heading);
    let mut body = lines.map(str::trim_end).filter(|line| !line.is_empty());
    body.next() == Some(&title)
        && body.next().is_some_and(|line| links_to(line, from, owner))
        && body.next().is_none()
}

fn read_page(root: &Path, relative: &str) -> Result<String, String> {
    let mut path = root.to_owned();
    let components = Path::new(relative).components();
    if components
        .clone()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("expected a repository-relative documentation path".into());
    }
    let mut parts = components.peekable();
    while let Some(part) = parts.next() {
        path.push(part.as_os_str());
        let metadata = path.symlink_metadata().map_err(|error| error.to_string())?;
        if if parts.peek().is_some() {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        } {
            return Err("expected a real directory or regular documentation file".into());
        }
    }
    const MAX: u64 = 128 * 1024;
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX + 1).read_to_string(&mut text))
        .map_err(|error| error.to_string())?;
    if text.len() as u64 > MAX {
        return Err("authority page exceeds the read budget".into());
    }
    Ok(text)
}

fn marker(line: &str) -> Option<&str> {
    let candidate = line.strip_prefix("Rule ID: `")?.strip_suffix('`')?;
    valid_id(candidate).then_some(candidate)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'.'
        })
}

fn family(sections: [Section; 3]) -> bool {
    let Some(base) = sections[0].path.strip_suffix(".md") else {
        return false;
    };
    sections[1].path.strip_suffix(".ja.md") == Some(base)
        && sections[2].path.strip_suffix(".zh-CN.md") == Some(base)
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches(' ');
    let (prefix, title) = line.split_once(' ')?;
    ((1..=6).contains(&prefix.len()) && prefix.bytes().all(|byte| byte == b'#'))
        .then(|| (prefix.len(), title.trim()))
}

fn anchor(title: &str) -> String {
    title
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| match ch {
            ' ' => Some('-'),
            '-' | '_' => Some(ch),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

fn relative_destination(base_file: &str, link_path: &str) -> Option<PathBuf> {
    let mut target = Path::new(base_file).parent()?.to_owned();
    for component in Path::new(link_path).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => target.push(part),
            Component::ParentDir if target.pop() => {}
            _ => return None,
        }
    }
    Some(target)
}

fn links_to(line: &str, from: Section, to: Section) -> bool {
    let Some((label, destination)) = line
        .strip_prefix('[')
        .and_then(|body| body.split_once("]("))
    else {
        return false;
    };
    let Some((path, fragment)) = destination
        .strip_suffix(')')
        .and_then(|dest| dest.split_once('#'))
    else {
        return false;
    };
    !label.trim().is_empty()
        && !label.contains(['[', ']'])
        && !path.is_empty()
        && fragment == anchor(to.heading)
        && relative_destination(from.path, path).as_deref() == Some(Path::new(to.path))
}

struct Parsed<'a> {
    heads: Vec<(usize, &'a str, Vec<&'a str>)>,
    markers: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Parsed<'a> {
    fn new(text: &'a str) -> Self {
        let mut parsed = Self {
            heads: Vec::new(),
            markers: Vec::new(),
        };
        let mut lines = text.lines().peekable();
        if lines.peek() == Some(&"---") {
            lines.next();
            for line in lines.by_ref() {
                if line == "---" {
                    break;
                }
            }
        }
        let mut fence: Option<(u8, usize)> = None;
        for original in lines {
            let text = original.trim();
            let fence_info = text
                .as_bytes()
                .first()
                .copied()
                .filter(|symbol| matches!(symbol, b'`' | b'~'))
                .map(|symbol| {
                    (
                        symbol,
                        text.bytes().take_while(|value| *value == symbol).count(),
                    )
                })
                .filter(|(_, count)| *count >= 3);
            if let Some((symbol, count)) = fence {
                if let Some((end, width)) = fence_info
                    && end == symbol
                    && width >= count
                    && text[width..].trim().is_empty()
                {
                    fence = None;
                }
            } else if let Some(fence_info) = fence_info {
                fence = Some(fence_info);
            } else if let Some((level, title)) = heading(original) {
                parsed.heads.push((level, title, Vec::new()));
                continue;
            } else if text.starts_with("Rule ID:") {
                parsed
                    .markers
                    .push((text, parsed.heads.last().map(|(_, title, _)| *title)));
            }
            if !text.is_empty()
                && let Some((_, _, content)) = parsed.heads.last_mut()
            {
                content.push(text);
            }
        }
        parsed
    }

    fn section(
        &self,
        path: &str,
        title: &str,
        registered: &BTreeSet<(&str, String)>,
    ) -> Option<Vec<&str>> {
        let expected = anchor(title);
        let mut matching = self
            .heads
            .iter()
            .enumerate()
            .filter(|(_, (_, head, _))| anchor(head) == expected);
        let (start, (level, actual, content)) = matching.next()?;
        if *actual != title || matching.next().is_some() {
            return None;
        }
        let mut full = content.clone();
        for (depth, child, lines) in &self.heads[start + 1..] {
            if depth <= level || registered.contains(&(path, anchor(child))) {
                break;
            }
            full.push(child);
            full.extend(lines);
        }
        Some(full)
    }
}

fn check_loaded(
    rules: &[Rule],
    read: impl Fn(&str) -> Result<String, String>,
    findings: &mut Vec<String>,
) {
    let mut owners = BTreeMap::new();
    let mut paths = BTreeSet::new();
    let mut registrations = BTreeSet::new();
    let mut audit_sections = |id, sections: [Section; 3], findings: &mut Vec<String>| {
        for section in sections {
            paths.insert(section.path);
            if !registrations.insert((section.path, anchor(section.heading))) {
                findings.push(format!(
                    "{}: duplicate rule section; register one section for {id}",
                    section.path
                ));
            }
        }
        if !family(sections) {
            findings.push(format!("{id}: expected one English/Japanese/Chinese page family; fix rule authority registration"));
        }
    };
    for rule in rules {
        if !valid_id(rule.id) || owners.insert(rule.id, rule.owner).is_some() {
            findings.push(format!("{}: invalid or duplicate rule ID; define one owner in the rule authority registration", rule.id));
        }
        audit_sections(rule.id, rule.owner, findings);
        for delegates in rule.delegates {
            audit_sections(rule.id, *delegates, findings);
        }
    }
    let contents: BTreeMap<_, _> = paths.into_iter().filter_map(|path| match read(path) {
        Ok(text) => Some((path, text)),
        Err(reason) => {
            findings.push(format!("{path}: cannot read registered authority or navigation page: {reason}; restore it and rerun documentation acceptance"));
            None
        }
    }).collect();
    let pages: BTreeMap<_, _> = contents
        .iter()
        .map(|(&path, text)| (path, Parsed::new(text)))
        .collect();
    let mut seen = BTreeSet::new();
    for (&path, page) in &pages {
        for &(line, heading) in &page.markers {
            let Some(id) = marker(line).filter(|id| owners.contains_key(id)) else {
                findings.push(format!("{path}: unregistered or malformed authority marker {line:?}; bind it in the rule authority registration"));
                continue;
            };
            if !seen.insert((path, id)) {
                findings.push(format!("{path}: duplicate authority marker {id}; keep the sole registered owner section"));
            }
            let owner = owners[id];
            if !owner
                .iter()
                .any(|section| section.path == path && Some(section.heading) == heading)
            {
                findings.push(format!("{path}: misplaced authority marker {id}; edit the registered owner family {} instead", owner[0].path));
            }
        }
    }
    for rule in rules {
        for (index, owner) in rule.owner.into_iter().enumerate() {
            let diagnostic = |problem| {
                format!(
                    "{}: {problem} for {} at {:?}; repair the registered owner and rerun documentation acceptance",
                    owner.path, rule.id, owner.heading
                )
            };
            match pages
                .get(owner.path)
                .and_then(|page| page.section(owner.path, owner.heading, &registrations))
            {
                Some(lines) if lines.first().and_then(|line| marker(line)) != Some(rule.id) => {
                    findings.push(diagnostic("missing authority marker"));
                }
                Some(lines) if lines.len() < 2 => {
                    findings.push(diagnostic("missing normative text"))
                }
                None => findings.push(diagnostic("missing owner heading or ambiguous fragment")),
                _ => {}
            }
            for delegate in rule.delegates {
                let navigation = delegate[index];
                if !matches!(pages.get(navigation.path).and_then(|page| page.section(navigation.path, navigation.heading, &registrations)).as_deref(),
                    Some([line]) if links_to(line, navigation, owner))
                {
                    findings.push(format!("{}: {:?} must delegate directly to {}#{} for {}; put rule changes in that owner, not this navigation section; rerun documentation acceptance",
                        navigation.path, navigation.heading, owner.path, anchor(owner.heading), rule.id));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "rule_authority/tests.rs"]
mod tests;
