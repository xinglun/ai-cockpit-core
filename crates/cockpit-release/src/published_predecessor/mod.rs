use serde::Deserialize;
use std::collections::BTreeSet;

mod rule;

enum PublishedPredecessorExit {
    RetryInventory,
    UseExactPredecessor,
    RetryWithExpectedTag,
    ReviewInventory,
    RetryWithoutPredecessor,
    FirstRelease,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PublishedRelease {
    pub tag_name: String,
    pub draft: bool,
    pub prerelease: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PairPurpose {
    BeforePublication,
    AfterPublication,
    HistoricalCompatibility,
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v')?.split('.');
    let mut number = || {
        let part = parts.next()?;
        if part.is_empty()
            || !part.bytes().all(|value| value.is_ascii_digit())
            || part.len() > 1 && part.starts_with('0')
        {
            return None;
        }
        part.parse().ok()
    };
    let version = [number()?, number()?, number()?];
    parts.next().is_none().then_some(version)
}

pub fn is_stable_tag(tag: &str) -> bool {
    version(tag).is_some()
}

pub fn is_older_release_tag(previous: &str, candidate: &str) -> bool {
    version(previous)
        .zip(version(candidate))
        .is_some_and(|(previous, candidate)| previous < candidate)
}

pub fn immediate_predecessor<'a>(
    pages: &'a [Vec<PublishedRelease>],
    candidate: &str,
) -> Option<&'a str> {
    let target = version(candidate)?;
    pages
        .iter()
        .flatten()
        .filter(|entry| !entry.draft && !entry.prerelease)
        .filter_map(|entry| {
            let tag = entry.tag_name.as_str();
            version(tag)
                .filter(|version| *version < target)
                .map(|version| (version, tag))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, tag)| tag)
}

pub fn select_published_predecessor<'a>(
    pages: &'a [Vec<PublishedRelease>],
    candidate: &str,
    selected: Option<&str>,
    purpose: PairPurpose,
) -> Result<Option<&'a str>, String> {
    if !is_stable_tag(candidate) {
        return Err("candidate is not a canonical semantic Release tag".into());
    }
    let mut stable = BTreeSet::new();
    for entry in pages.iter().flatten() {
        if entry.tag_name.is_empty() {
            return Err("published Release inventory contains a missing tag; rerun after it can be verified".into());
        }
        if !entry.draft && !entry.prerelease && !stable.insert(entry.tag_name.as_str()) {
            return Err("published Release inventory contains duplicate stable tags; rerun after it can be verified".into());
        }
    }
    if !pages.is_empty() && purpose != PairPurpose::BeforePublication && !stable.contains(candidate)
    {
        return Err(format!(
            "published stable candidate {candidate} is not in the verified Release inventory"
        ));
    }
    if purpose == PairPurpose::HistoricalCompatibility {
        if pages.is_empty() {
            return Err("published Release inventory is unavailable; retry historical compatibility after it can be verified".into());
        }
        return selected
            .filter(|selected| is_older_release_tag(selected, candidate))
            .and_then(|selected| stable.get(selected).copied())
            .map(Some)
            .ok_or_else(|| {
                "historical compatibility requires an explicit earlier published stable Release"
                    .into()
            });
    }
    let expected = immediate_predecessor(pages, candidate);
    use PublishedPredecessorExit::*;
    let exit = rule::predecessor_exit!(
        !pages.is_empty(),
        expected.is_some(),
        selected.is_some(),
        expected == selected,
        stable.iter().all(|tag| *tag == candidate)
    );
    match exit {
        UseExactPredecessor | FirstRelease => Ok(expected),
        RetryInventory => {
            Err("published Release inventory is unavailable; rerun after it can be verified".into())
        }
        RetryWithExpectedTag => {
            let expected = expected.ok_or("the trusted expected Release tag is unavailable")?;
            Err(format!(
                "N-1 for {candidate} must be the immediately preceding published stable Release {expected}; retry with from_tag={expected}"
            ))
        }
        RetryWithoutPredecessor => Err(format!(
            "{candidate} has no earlier published stable Release; omit from_tag and retry as a verified first release"
        )),
        ReviewInventory => Err(format!(
            "cannot verify a first release for {candidate}: the inventory contains another published stable tag; review the target and rerun"
        )),
    }
}
