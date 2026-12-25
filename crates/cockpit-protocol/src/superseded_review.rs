use serde::Serialize;

#[path = "superseded_review_identity_rule.rs"]
mod superseded_review_identity_rule;
use superseded_review_identity_rule::{hosted_review_ascii_fold, hosted_review_same_project};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupersessionEvidence {
    Verified,
    Missing,
    Conflicting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Open,
    Closed,
    Merged,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum HostedHandoffState {
    ResponseRejected,
    AwaitingMerge,
    ClosedWithoutMerge,
    MergedLandingUnconfirmed,
    Merged { landing_revision: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAccess {
    Authorized,
    ReadOnly,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupersededReviewAction {
    CheckReplacement,
    ResolveConflict,
    UseProvider,
    Observe,
    RequestAuthorization,
    CloseOnly,
    RetainClosed,
    RetainMerged,
}

impl SupersededReviewAction {
    pub fn from_observations(
        evidence: SupersessionEvidence,
        access: ReviewAccess,
        state: ReviewState,
    ) -> Self {
        use ReviewAccess::*;
        use ReviewState::*;
        use SupersessionEvidence::*;
        match (evidence, access, state) {
            (Conflicting, _, _) => Self::ResolveConflict,
            (Missing, _, _) => Self::CheckReplacement,
            (Verified, _, Closed) => Self::RetainClosed,
            (Verified, _, Merged) => Self::RetainMerged,
            (Verified, Unsupported, _) => Self::UseProvider,
            (Verified, _, Unknown) => Self::Observe,
            (Verified, ReadOnly, Open) => Self::RequestAuthorization,
            (Verified, Authorized, Open) => Self::CloseOnly,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_verified_authorized_open_review_can_be_closed() {
        use ReviewAccess::*;
        use ReviewState::*;
        use SupersessionEvidence::*;
        for evidence in [Verified, Missing, Conflicting] {
            for access in [Authorized, ReadOnly, Unsupported] {
                for state in [Open, Closed, Merged, Unknown] {
                    assert_eq!(
                        SupersededReviewAction::from_observations(evidence, access, state)
                            == SupersededReviewAction::CloseOnly,
                        (evidence, access, state) == (Verified, Authorized, Open),
                    );
                }
            }
        }
    }

    #[test]
    fn the_next_action_distinguishes_failure_modes_and_terminal_replays() {
        use ReviewAccess::*;
        use ReviewState::*;
        use SupersededReviewAction::*;
        use SupersessionEvidence::*;
        let cases = [
            (Missing, Authorized, Open, CheckReplacement),
            (Conflicting, Authorized, Open, ResolveConflict),
            (Verified, Unsupported, Open, UseProvider),
            (Verified, Authorized, Unknown, Observe),
            (Verified, ReadOnly, Open, RequestAuthorization),
            (Verified, Authorized, Closed, RetainClosed),
            (Verified, Authorized, Merged, RetainMerged),
        ];
        for (evidence, access, state, expected) in cases {
            assert_eq!(
                SupersededReviewAction::from_observations(evidence, access, state),
                expected,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewProvider {
    Github,
    Gitlab,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedReview {
    provider: ReviewProvider,
    origin: String,
    project: String,
    number: u64,
    url: String,
}

impl HostedReview {
    pub fn parse(provider: &str, url: &str) -> Option<Self> {
        let (provider, origin, project, number) = match provider {
            "github" => {
                let (project, number) = url
                    .strip_prefix("https://github.com/")?
                    .split_once("/pull/")?;
                if project.split('/').count() != 2 || !project.split('/').all(valid_project_part) {
                    return None;
                }
                let parsed: u64 = number.parse().ok()?;
                if parsed == 0 || parsed.to_string() != number {
                    return None;
                }
                (
                    ReviewProvider::Github,
                    "https://github.com",
                    project,
                    parsed,
                )
            }
            "gitlab" => {
                let (origin, project, number) =
                    crate::gitlab_finalization::gitlab_merge_request_url(url)?;
                if !valid_gitlab_origin(origin) {
                    return None;
                }
                (ReviewProvider::Gitlab, origin, project, number)
            }
            _ => return None,
        };
        Some(Self {
            provider,
            origin: origin.into(),
            project: project.into(),
            number,
            url: url.into(),
        })
    }

    pub fn provider(&self) -> ReviewProvider {
        self.provider
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn authorization_destination(&self) -> (&'static str, String) {
        match self.provider {
            ReviewProvider::Github => ("github", self.project.clone()),
            ReviewProvider::Gitlab => ("gitlab", format!("{}/{}", self.origin, self.project)),
        }
    }

    pub fn matches_configured_fetch_url(&self, remote: &str) -> bool {
        let Some(host) = self.origin.strip_prefix("https://") else {
            return false;
        };
        let (remote_host, project) = if let Some(url) = remote.strip_prefix("https://") {
            let Some(parts) = url.split_once('/') else {
                return false;
            };
            parts
        } else if let Some(url) = remote.strip_prefix("ssh://git@") {
            let Some(parts) = url.split_once('/') else {
                return false;
            };
            parts
        } else if let Some(url) = remote.strip_prefix("git@") {
            let Some(parts) = url.split_once(':') else {
                return false;
            };
            parts
        } else {
            return false;
        };
        if !host.eq_ignore_ascii_case(remote_host) || !project.split('/').all(valid_project_part) {
            return false;
        }
        let matches = |candidate: &str| match self.provider {
            ReviewProvider::Github => candidate.eq_ignore_ascii_case(&self.project),
            ReviewProvider::Gitlab => candidate == self.project,
        };
        matches(project) || project.strip_suffix(".git").is_some_and(matches)
    }

    pub fn same_project(&self, other: &Self) -> bool {
        hosted_review_same_project!(
            self.provider,
            self.origin.as_bytes(),
            self.project.as_bytes(),
            other.provider,
            other.origin.as_bytes(),
            other.project.as_bytes(),
            ascii_project_equal,
            exact_project_bytes_equal
        )
    }
}

fn exact_project_bytes_equal(left: &[u8], right: &[u8]) -> bool {
    left == right
}

fn ascii_project_equal(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            hosted_review_ascii_fold!(*left) == hosted_review_ascii_fold!(*right)
        })
}

fn valid_project_part(part: &str) -> bool {
    !part.is_empty()
        && !matches!(part, "." | "..")
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn valid_gitlab_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    host.contains('.')
        && !host.eq_ignore_ascii_case("github.com")
        && host.split('.').all(|label| {
            let bytes = label.as_bytes();
            bytes.first().is_some_and(u8::is_ascii_alphanumeric)
                && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
                && bytes
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        })
        && port.is_none_or(|value| {
            value
                .parse::<u16>()
                .is_ok_and(|number| number != 0 && number.to_string() == value)
        })
}

#[cfg(test)]
mod hosted_review_tests {
    use super::*;

    #[test]
    fn project_byte_folding_matches_native_ascii_equality_exhaustively() {
        for left in 0u8..=255 {
            for right in 0u8..=255 {
                assert_eq!(
                    ascii_project_equal(&[left], &[right]),
                    left.eq_ignore_ascii_case(&right)
                );
            }
        }
        assert!(!ascii_project_equal(b"example/core", b"example/core-extra"));
    }

    #[test]
    fn provider_identities_keep_hosts_namespaces_and_review_numbers_distinct() {
        let github =
            HostedReview::parse("github", "https://github.com/example/core/pull/3").unwrap();
        let github_next =
            HostedReview::parse("github", "https://github.com/Example/core/pull/4").unwrap();
        let gitlab = HostedReview::parse(
            "gitlab",
            "https://git.example.test:8443/group/sub/core/-/merge_requests/3",
        )
        .unwrap();
        let other_gitlab = HostedReview::parse(
            "gitlab",
            "https://other.example.test:8443/group/sub/core/-/merge_requests/3",
        )
        .unwrap();
        assert!(github.same_project(&github_next));
        assert!(!github.same_project(&gitlab));
        assert!(!gitlab.same_project(&other_gitlab));
        assert_eq!(gitlab.origin(), "https://git.example.test:8443");
        assert_eq!(gitlab.project(), "group/sub/core");
        assert_eq!(gitlab.number(), 3);
    }

    #[test]
    fn ambiguous_and_unsupported_targets_never_become_actionable() {
        for (provider, url) in [
            (
                "github",
                "https://github.com.example.test/example/core/pull/3",
            ),
            ("github", "https://github.com/../core/pull/3"),
            ("github", "https://github.com/example/core/pull/03"),
            (
                "github",
                "https://github.com/example/core/pull/3?force=true",
            ),
            (
                "gitlab",
                "https://example.test@another.test/group/core/-/merge_requests/3",
            ),
            (
                "gitlab",
                "https://git.example.test:99999/group/core/-/merge_requests/3",
            ),
            ("gitlab", "https://github.com/group/core/-/merge_requests/3"),
            (
                "gitlab",
                "https://git.example.test/group/../core/-/merge_requests/3",
            ),
            (
                "unknown",
                "https://git.example.test/group/core/-/merge_requests/3",
            ),
        ] {
            assert!(HostedReview::parse(provider, url).is_none(), "{url}");
        }
    }
}

#[cfg(test)]
mod configured_remote_tests {
    use super::*;

    #[test]
    fn repository_binding_matches_host_and_full_project_without_credentials() {
        let github = HostedReview::parse("github", "https://github.com/demo/core/pull/10").unwrap();
        let gitlab = HostedReview::parse(
            "gitlab",
            "https://git.example.test/demo/sub/core/-/merge_requests/10",
        )
        .unwrap();
        for url in [
            "https://github.com/Demo/Core.git",
            "git@github.com:demo/core.git",
            "ssh://git@github.com/demo/core.git",
        ] {
            assert!(github.matches_configured_fetch_url(url), "{url}");
            assert!(!gitlab.matches_configured_fetch_url(url), "{url}");
        }
        for url in [
            "https://git.example.test/demo/sub/core.git",
            "git@git.example.test:demo/sub/core.git",
        ] {
            assert!(gitlab.matches_configured_fetch_url(url), "{url}");
        }
        for url in [
            "https://git.example.test/demo/other/core.git",
            "https://user@git.example.test/demo/sub/core.git",
            "https://git.example.test.attacker.invalid/demo/sub/core.git",
            "https://git.example.test/demo/sub/CORE.git",
            "file:///demo/sub/core.git",
        ] {
            assert!(!gitlab.matches_configured_fetch_url(url), "{url}");
        }
    }
}
