const RESOURCES: &[&str] = &[
    "branch",
    "worktree",
    "ブランチ",
    "ワークツリー",
    "分支",
    "工作树",
];
const EN_ACTIONS: &[&str] = &[
    "delete",
    "deletes",
    "remove",
    "removes",
    "clean up",
    "cleans up",
];
const EN_PASSIVE: &[&str] = &["deleted", "removed", "cleaned up"];
const JA_ACTIONS: &[&str] = &["削除", "消去", "クリーンアップ"];
const ZH_ACTIONS: &[&str] = &["删除", "移除", "清理"];
const JA_NEGATIONS: &[&str] = &[
    "しません",
    "しない",
    "されません",
    "されない",
    "してはいけません",
    "してはいけない",
    "してはならない",
    "してはなりません",
    "しないでください",
    "されてはいけません",
    "されてはいけない",
    "されてはならない",
    "されてはなりません",
];

fn word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn bounded(text: &str, start: usize, end: usize) -> bool {
    !text[..start].ends_with(word) && !text[end..].starts_with(word)
}

fn advance(text: &str, limit: usize) -> usize {
    text.char_indices()
        .nth(limit)
        .map_or(text.len(), |(i, _)| i)
}

pub(super) fn direct_close_claim(text: &str, english: bool) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    for (start, _) in lower.match_indices("close") {
        if lower[..start].ends_with(word) {
            continue;
        }
        let rest = &lower[start + "close".len()..];
        let en = rest.strip_prefix(" command").unwrap_or(rest);
        let en = en.strip_prefix(" itself").unwrap_or(en);
        if english {
            for action in EN_ACTIONS {
                if let Some(tail) = en.strip_prefix(' ').and_then(|s| s.strip_prefix(action))
                    && !tail.starts_with(word)
                    && let Some(end) = RESOURCES[..2]
                        .iter()
                        .flat_map(|resource| {
                            keyword_positions(tail, resource)
                                .take_while(|&offset| offset <= advance(tail, 100))
                                .map(|offset| offset + resource.len())
                        })
                        .max()
                {
                    return Some(&text[start..lower.len() - tail.len() + end]);
                }
            }
            continue;
        }
        let localized = rest.trim_start();
        let ja = localized
            .strip_prefix("コマンド")
            .unwrap_or(localized)
            .trim_start();
        for (introducers, limit) in [
            (&["自体", "自身"][..], 100),
            (&["が", "時に", "の実行で", "によって"][..], 60),
        ] {
            for introducer in introducers {
                if let Some(tail) = ja.strip_prefix(introducer) {
                    for (offset, end) in
                        ordered_localized(tail, RESOURCES, JA_ACTIONS, limit, limit)
                    {
                        let _ = offset;
                        let suffix = &tail[end..];
                        if !JA_NEGATIONS.iter().any(|negation| {
                            suffix
                                .strip_prefix('は')
                                .unwrap_or(suffix)
                                .starts_with(negation)
                        }) {
                            return Some(&text[start..lower.len() - tail.len() + end]);
                        }
                    }
                }
            }
        }
        let zh = localized.strip_prefix("命令").unwrap_or(localized);
        let (zh, limit) = zh
            .trim_start()
            .strip_prefix("本身")
            .map_or((zh, 60), |tail| (tail, 20));
        for modal in ["会", "将", "可以"] {
            if let Some(tail) = zh.strip_prefix(modal)
                && !tail.starts_with('不')
                && let Some((_, end)) = ordered_localized(tail, ZH_ACTIONS, RESOURCES, limit, 100)
                    .max_by_key(|&(_, end)| end)
            {
                return Some(&text[start..lower.len() - tail.len() + end]);
            }
        }
    }
    if !english {
        return None;
    }
    for (start, _) in lower.char_indices() {
        for resource in &RESOURCES[..2] {
            let tail_start = start + resource.len();
            if !lower[start..].starts_with(resource) || !bounded(&lower, start, tail_start) {
                continue;
            }
            let tail = &lower[tail_start..];
            for (offset, _) in tail.char_indices().take(101) {
                if !tail[..offset].ends_with(word) {
                    for verb in ["is ", "are "] {
                        for action in EN_PASSIVE {
                            if let Some(rest) = tail[offset..]
                                .strip_prefix(verb)
                                .and_then(|s| s.strip_prefix(action))
                                .and_then(|s| s.strip_prefix(" by close"))
                                && !rest.starts_with(word)
                            {
                                return Some(&text[start..lower.len() - rest.len()]);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn ordered_localized<'a>(
    text: &'a str,
    first: &'a [&'a str],
    second: &'a [&'a str],
    first_gap: usize,
    second_gap: usize,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    first.iter().flat_map(move |first| {
        text.match_indices(first)
            .take_while(move |(offset, _)| *offset <= advance(text, first_gap))
            .flat_map(move |(offset, _)| {
                let start = offset + first.len();
                let tail = &text[start..];
                second.iter().flat_map(move |second| {
                    tail.match_indices(second)
                        .take_while(move |(index, _)| *index <= advance(tail, second_gap))
                        .map(move |(index, _)| (offset, start + index + second.len()))
                })
            })
    })
}

pub(super) fn instruction_scopes(text: &str) -> impl Iterator<Item = String> + '_ {
    let mut scope = String::new();
    text.split_inclusive('\n')
        .map(Some)
        .chain([None])
        .filter_map(move |line| {
            let Some(line) = line else {
                return Some(std::mem::take(&mut scope));
            };
            let trimmed = line.trim_start_matches([' ', '\t']);
            let indent = line.len() - trimmed.len();
            let hashes = trimmed.bytes().take_while(|&ch| ch == b'#').count();
            if indent <= 3
                && (1..=6).contains(&hashes)
                && trimmed[hashes..].starts_with([' ', '\t'])
            {
                return Some(std::mem::take(&mut scope));
            }
            let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            let marker = if trimmed.starts_with(['-', '*', '+']) {
                1
            } else if digits != 0 && trimmed[digits..].starts_with(['.', ')']) {
                digits + 1
            } else {
                0
            };
            if marker != 0 && trimmed[marker..].starts_with([' ', '\t']) {
                return Some(std::mem::replace(&mut scope, trimmed[marker..].to_owned()));
            }
            scope.push_str(line);
            None
        })
}

fn keyword_positions<'a>(text: &'a str, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(needle)
        .filter(move |(start, _)| bounded(text, *start, start + needle.len()))
        .map(|(start, _)| start)
}

fn keyword_tail<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    text.match_indices(needle)
        .find(|(start, _)| bounded(text, *start, start + needle.len()))
        .map(|(start, _)| &text[start + needle.len()..])
}

pub(super) fn contextual_close_claim(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    for start in keyword_positions(&lower, "resource-bound") {
        let Some(item) = keyword_tail(&lower[start + "resource-bound".len()..], "work item") else {
            continue;
        };
        let Some(after_close) = keyword_tail(item, "after close") else {
            continue;
        };
        let passive = RESOURCES[..2]
            .iter()
            .flat_map(|resource| {
                keyword_positions(after_close, resource).filter_map(|offset| {
                    let tail = &after_close[offset + resource.len()..];
                    keyword_positions(tail, "is")
                        .chain(keyword_positions(tail, "are"))
                        .min()
                        .and_then(|position| {
                            let action = tail[position..].split_once(' ')?.1;
                            EN_PASSIVE
                                .iter()
                                .find(|cleanup| {
                                    action
                                        .strip_prefix(**cleanup)
                                        .is_some_and(|rest| !rest.starts_with(word))
                                })
                                .map(|cleanup| (offset, lower.len() - action.len() + cleanup.len()))
                        })
                })
            })
            .min_by_key(|&(offset, _)| offset);
        let active = ["operator", "runtime", "provider", "agent"]
            .iter()
            .flat_map(|actor| {
                keyword_positions(after_close, actor).filter_map(|offset| {
                    let tail = &after_close[offset + actor.len()..];
                    EN_ACTIONS
                        .iter()
                        .flat_map(|verb| {
                            keyword_positions(tail, verb).filter_map(|position| {
                                if ["not ", "never "]
                                    .iter()
                                    .any(|prefix| tail[..position].ends_with(prefix))
                                {
                                    return None;
                                }
                                let rest = &tail[position + verb.len()..];
                                RESOURCES[..2]
                                    .iter()
                                    .flat_map(|resource| {
                                        keyword_positions(rest, resource)
                                            .map(|index| (index, resource.len()))
                                    })
                                    .min()
                                    .map(|(index, length)| {
                                        (position, lower.len() - rest.len() + index + length)
                                    })
                            })
                        })
                        .min()
                        .map(|(_, end)| (offset, end))
                })
            })
            .min_by_key(|&(offset, _)| offset);
        if let Some((_, end)) = passive.or(active) {
            return Some(&text[start..end]);
        }
    }
    None
}

pub(super) fn localized_contextual_close_claim(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    let negated_zh = |prefix: &str| {
        ["不应", "不该", "不能", "不会", "不应该", "不应当"]
            .iter()
            .any(|negative| {
                prefix.ends_with(negative)
                    || prefix
                        .strip_suffix('被')
                        .is_some_and(|rest| rest.ends_with(negative))
            })
    };
    for (start, route) in ["有外部资源", "resource-bound"]
        .iter()
        .flat_map(|route| lower.match_indices(route))
    {
        let Some(item) = keyword_tail(&lower[start + route.len()..], "work item") else {
            continue;
        };
        for (_, tail) in item
            .match_indices("close")
            .map(|(i, _)| (i, &item[i + 5..]))
        {
            let tail = tail.trim_start();
            let japanese = tail.strip_prefix('の').unwrap_or(tail);
            if let Some(after) = japanese
                .strip_prefix('後')
                .or_else(|| japanese.strip_prefix("あと"))
            {
                for (_, end) in
                    ordered_localized(after, RESOURCES, JA_ACTIONS, usize::MAX, usize::MAX)
                {
                    let suffix = &after[end..];
                    if !JA_NEGATIONS.iter().any(|negative| {
                        suffix
                            .strip_prefix('は')
                            .unwrap_or(suffix)
                            .starts_with(negative)
                    }) {
                        return Some(&text[start..lower.len() - after.len() + end]);
                    }
                }
            }
            if let Some(after) = tail
                .strip_prefix('后')
                .filter(|rest| !rest.starts_with('不'))
            {
                let passive =
                    ordered_localized(after, RESOURCES, ZH_ACTIONS, usize::MAX, usize::MAX)
                        .filter(|&(_, end)| {
                            let prefix = &after[..end];
                            ZH_ACTIONS
                                .iter()
                                .find_map(|verb| prefix.strip_suffix(verb))
                                .is_some_and(|before| !negated_zh(before))
                        })
                        .min();
                let active =
                    ordered_localized(after, ZH_ACTIONS, RESOURCES, usize::MAX, usize::MAX)
                        .filter(|&(offset, _)| !negated_zh(&after[..offset]))
                        .min();
                if let Some((_, end)) = passive.or(active) {
                    return Some(&text[start..lower.len() - after.len() + end]);
                }
            }
        }
    }
    None
}

pub(super) fn finalize_cleanup_claim(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    localized_finalize_cleanup(&lower)
        || keyword_positions(&lower, "finalize").any(|start| {
            let tail = &lower[start + "finalize".len()..];
            let direct = ["delete", "deletes", "remove", "removes"];
            direct.iter().any(|verb| {
                keyword_positions(tail, verb).any(|action| {
                    action <= advance(tail, 30)
                        && RESOURCES[..2].iter().any(|resource| {
                            let rest = &tail[action + verb.len()..];
                            keyword_positions(rest, resource)
                                .any(|offset| offset <= advance(rest, 60))
                        })
                })
            }) || ["perform", "performs", "execute", "executes"]
                .iter()
                .any(|verb| {
                    keyword_positions(tail, verb).any(|action| {
                        if action > advance(tail, 60) {
                            return false;
                        }
                        let rest = &tail[action + verb.len()..];
                        keyword_positions(rest, "cleanup").any(|cleanup| {
                            cleanup <= advance(rest, 80)
                                && RESOURCES[..2].iter().any(|resource| {
                                    let rest = &rest[cleanup + "cleanup".len()..];
                                    keyword_positions(rest, resource)
                                        .any(|offset| offset <= advance(rest, 60))
                                })
                        })
                    })
                })
        })
        || RESOURCES[..2].iter().any(|resource| {
            keyword_positions(&lower, resource).any(|start| {
                let tail = &lower[start + resource.len()..];
                EN_PASSIVE.iter().any(|verb| {
                    keyword_positions(tail, verb).any(|offset| {
                        if offset > advance(tail, 80) {
                            return false;
                        }
                        let rest = &tail[offset + verb.len()..];
                        keyword_positions(rest, "by finalize")
                            .any(|index| index <= advance(rest, 20))
                    })
                })
            })
        })
}

pub(super) fn route_clauses(scope: &str) -> Vec<&str> {
    let lower = scope.to_ascii_lowercase();
    let mut clauses = Vec::new();
    let mut start = 0;
    for (index, ch) in lower.char_indices() {
        if !",，、;；.!?。！？\n".contains(ch) {
            continue;
        }
        let next = &lower[index + ch.len_utf8()..];
        let trimmed = next.trim_start();
        let route = ["for a ", "for "]
            .into_iter()
            .find_map(|prefix| trimmed.strip_prefix(prefix))
            .unwrap_or(trimmed);
        if ["no-resource", "resource-bound"].iter().any(|name| {
            route
                .strip_prefix(name)
                .is_some_and(|tail| !tail.starts_with(word))
        }) || ["有外部资源", "无外部资源", "无资源"]
            .iter()
            .any(|prefix| route.starts_with(prefix))
        {
            let end = if ",，、;；\n".contains(ch) {
                index
            } else {
                index + ch.len_utf8()
            };
            if end >= start {
                clauses.push(&scope[start..end]);
                start = lower.len() - trimmed.len();
            }
        }
    }
    clauses.push(&scope[start..]);
    clauses
}

fn localized_finalize_cleanup(text: &str) -> bool {
    let japanese_affirmative = |tail: &str| {
        let tail = tail.strip_prefix('は').unwrap_or(tail);
        !JA_NEGATIONS[..8]
            .iter()
            .any(|negative| tail.starts_with(negative))
    };
    for (start, _) in text.match_indices("finalize") {
        let rest = &text[start + "finalize".len()..];
        if ordered_localized(rest, RESOURCES, JA_ACTIONS, 50, 50)
            .any(|(_, end)| japanese_affirmative(&rest[end..]))
        {
            return true;
        }
        let tail = rest.trim_start();
        let tail = ["命令本身", "命令", "本身"]
            .into_iter()
            .find_map(|prefix| tail.strip_prefix(prefix))
            .unwrap_or(tail);
        let tail = ["会", "将", "可以"]
            .into_iter()
            .find_map(|prefix| tail.strip_prefix(prefix))
            .unwrap_or(tail);
        if ZH_ACTIONS.iter().any(|verb| {
            tail.strip_prefix(verb).is_some_and(|rest| {
                RESOURCES.iter().any(|resource| {
                    rest.find(resource)
                        .is_some_and(|index| index <= advance(rest, 80))
                })
            })
        }) {
            return true;
        }
    }
    RESOURCES.iter().any(|resource| {
        text.match_indices(resource).any(|(start, _)| {
            let tail = &text[start + resource.len()..];
            tail.match_indices("finalize").any(|(index, _)| {
                let rest = &tail[index + "finalize".len()..];
                (index <= advance(tail, 50)
                    && JA_ACTIONS.iter().any(|verb| {
                        rest.match_indices(verb).any(|(offset, _)| {
                            offset <= advance(rest, 50)
                                && japanese_affirmative(&rest[offset + verb.len()..])
                        })
                    }))
                    || (tail[..index]
                        .trim_end()
                        .strip_suffix('由')
                        .is_some_and(|prefix| prefix.chars().count() <= 60)
                        && ZH_ACTIONS
                            .iter()
                            .any(|verb| rest.trim_start().starts_with(verb)))
            })
        })
    })
}
