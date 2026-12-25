use crate::superseded_review::{CloseDispatch, ReviewClosePermit, ReviewObservation};
use cockpit_protocol::superseded_review::{
    HostedHandoffState, HostedReview, ReviewProvider, ReviewState,
};
use serde_json::Value;

struct ReviewApiRequest {
    host: String,
    path: String,
}

fn review_request(target: &HostedReview) -> ReviewApiRequest {
    let number = target.number();
    let path = match target.provider() {
        ReviewProvider::Github => format!("repos/{}/pulls/{number}", target.project()),
        ReviewProvider::Gitlab => format!(
            "projects/{}/merge_requests/{number}",
            target.project().replace('/', "%2F")
        ),
    };
    ReviewApiRequest {
        host: target.origin().trim_start_matches("https://").into(),
        path,
    }
}

pub fn observe_review_response(target: &HostedReview, value: &Value) -> Option<ReviewObservation> {
    let (number, url, state, head, provider) = match target.provider() {
        ReviewProvider::Github => (
            value["number"].as_u64()?,
            value["html_url"].as_str()?,
            match (value["state"].as_str()?, value["merged"].as_bool()?) {
                ("open", false) => ReviewState::Open,
                ("closed", false) => ReviewState::Closed,
                ("closed", true) => ReviewState::Merged,
                _ => return None,
            },
            value.pointer("/head/sha")?.as_str()?,
            "github",
        ),
        ReviewProvider::Gitlab => {
            let head = value["sha"].as_str()?;
            if value
                .pointer("/diff_refs/head_sha")
                .and_then(Value::as_str)
                .is_some_and(|sha| sha != head)
            {
                return None;
            }
            (
                value["iid"].as_u64()?,
                value["web_url"].as_str()?,
                match value["state"].as_str()? {
                    "opened" => ReviewState::Open,
                    "closed" => ReviewState::Closed,
                    "merged" => ReviewState::Merged,
                    _ => return None,
                },
                head,
                "gitlab",
            )
        }
    };
    let observed = HostedReview::parse(provider, url)?;
    if number != target.number()
        || number != observed.number()
        || !target.same_project(&observed)
        || !matches!(head.len(), 40 | 64)
        || !head.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    Some(ReviewObservation {
        target: target.clone(),
        state,
        head: head.into(),
    })
}

pub struct HostedReviewCli<'a> {
    checkout: &'a std::path::Path,
    trusted_project: &'a HostedReview,
}

impl<'a> HostedReviewCli<'a> {
    pub fn read_only(checkout: &'a std::path::Path, trusted_project: &'a HostedReview) -> Self {
        Self {
            checkout,
            trusted_project,
        }
    }

    fn execute(&self, target: &HostedReview) -> Option<Value> {
        if !target.same_project(self.trusted_project) {
            return None;
        }
        self.execute_request(target.provider(), review_request(target))
    }

    pub fn observe_handoff(
        &self,
        expected_head: &str,
        expected_base: &str,
        budget: std::time::Duration,
    ) -> Option<HostedHandoffState> {
        let target = self.trusted_project;
        let evidence =
            self.execute_request_bounded(target.provider(), review_request(target), budget)?;
        Some(
            observe_hosted_handoff_response(target, expected_head, expected_base, &evidence)
                .unwrap_or(HostedHandoffState::ResponseRejected),
        )
    }

    pub fn withdrawal_actor(&self, expected_head: &str, base_branch: &str) -> Option<u64> {
        let target = self.trusted_project;
        let review = self.execute(target)?;
        let user = self.execute_request(
            target.provider(),
            ReviewApiRequest {
                host: target.origin().trim_start_matches("https://").into(),
                path: "user".into(),
            },
        )?;
        verify_withdrawal_actor(target, expected_head, base_branch, &review, &user)
    }

    fn execute_request(
        &self,
        provider: ReviewProvider,
        request: ReviewApiRequest,
    ) -> Option<Value> {
        self.execute_request_bounded(provider, request, std::time::Duration::from_secs(20))
    }

    fn execute_request_bounded(
        &self,
        provider: ReviewProvider,
        request: ReviewApiRequest,
        budget: std::time::Duration,
    ) -> Option<Value> {
        use std::{
            io::{Read, Seek},
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        let budget = budget.min(Duration::from_secs(20));
        if budget.is_zero() {
            return None;
        }
        let deadline = Instant::now() + budget;
        let binary = match provider {
            ReviewProvider::Github => "gh",
            ReviewProvider::Gitlab => "glab",
        };
        let mut output = tempfile::tempfile().ok()?;
        let mut command = Command::new(binary);
        command
            .args([
                "api",
                "--hostname",
                &request.host,
                "--method",
                "GET",
                &request.path,
            ])
            .current_dir(self.checkout)
            .stdin(Stdio::null())
            .stdout(Stdio::from(output.try_clone().ok()?))
            .stderr(Stdio::null())
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GH_DEBUG")
            .env_remove("GLAB_DEBUG_HTTP");
        let mut child = command.spawn().ok()?;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(40)),
                ),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
        if !status.success() || output.metadata().ok()?.len() > MAX_RESPONSE_BYTES {
            return None;
        }
        output.rewind().ok()?;
        let mut bytes = Vec::new();
        output
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }
}

impl crate::superseded_review::CloseOnlyHost for HostedReviewCli<'_> {
    fn observe(&self, target: &HostedReview) -> Option<ReviewObservation> {
        observe_review_response(target, &self.execute(target)?)
    }

    fn request_close(&self, _: ReviewClosePermit<'_>) -> CloseDispatch {
        CloseDispatch::Indeterminate
    }
}

fn verify_withdrawal_actor(
    target: &HostedReview,
    expected_head: &str,
    base_branch: &str,
    review: &Value,
    authenticated_user: &Value,
) -> Option<u64> {
    let observed = observe_review_response(target, review)?;
    if observed.head != expected_head || observed.state == ReviewState::Merged {
        return None;
    }
    let (author, base) = match target.provider() {
        ReviewProvider::Github => {
            let repository = review.pointer("/base/repo/full_name")?.as_str()?;
            if !repository.eq_ignore_ascii_case(target.project()) {
                return None;
            }
            (review.pointer("/user/id")?, review.pointer("/base/ref")?)
        }
        ReviewProvider::Gitlab => (review.pointer("/author/id")?, &review["target_branch"]),
    };
    let actor = authenticated_user["id"].as_u64()?;
    (actor != 0 && author.as_u64() == Some(actor) && base.as_str() == Some(base_branch))
        .then_some(actor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builtin_review_adapters_are_observation_only() {
        let gh = HostedReview::parse("github", "https://github.com/example/core/pull/3").unwrap();
        let gl = HostedReview::parse(
            "gitlab",
            "https://git.example.test/group/sub/core/-/merge_requests/3",
        )
        .unwrap();
        let req = review_request(&gh);
        assert_eq!(req.path, "repos/example/core/pulls/3");
        assert_eq!(req.host, "github.com");
        let req = review_request(&gl);
        assert_eq!(req.host, "git.example.test");
        assert_eq!(req.path, "projects/group%2Fsub%2Fcore/merge_requests/3");
        use crate::superseded_review::CloseOnlyHost;
        for target in [gh, gl] {
            let adapter = HostedReviewCli::read_only(std::path::Path::new("."), &target);
            assert!(!adapter.supports_exact_head_close(&target));
        }
    }

    #[test]
    fn same_iid_from_a_different_gitlab_host_or_project_cannot_satisfy_observation() {
        let target = HostedReview::parse(
            "gitlab",
            "https://git.example.test/group/core/-/merge_requests/3",
        )
        .unwrap();
        let mut record =
            json!({"iid":3,"web_url":target.url(),"state":"closed","sha":"a".repeat(40)});
        assert_eq!(
            observe_review_response(&target, &record).unwrap().state,
            ReviewState::Closed
        );
        record["state"] = "merged".into();
        assert_eq!(
            observe_review_response(&target, &record).unwrap().state,
            ReviewState::Merged
        );
        for url in [
            "https://other.example.test/group/core/-/merge_requests/3",
            "https://git.example.test/group/other/-/merge_requests/3",
        ] {
            record["web_url"] = url.into();
            assert!(observe_review_response(&target, &record).is_none());
        }
    }
}

#[cfg(test)]
mod withdrawal_authentication_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn withdrawal_rejects_different_authenticated_author_head_base_or_project() {
        let target =
            HostedReview::parse("github", "https://github.com/demo/cockpit/pull/7").unwrap();
        let head = "a".repeat(40);
        let review = json!({
            "number":7, "html_url":target.url(), "state":"open", "merged":false,
            "head":{"sha":head}, "base":{"ref":"develop","repo":{"full_name":"demo/cockpit"}},
            "user":{"id":42}
        });
        let actor = json!({"id":42});
        let verify =
            |value: &Value| verify_withdrawal_actor(&target, &head, "develop", value, &actor);
        assert_eq!(verify(&review), Some(42));
        assert_eq!(
            verify_withdrawal_actor(&target, &head, "develop", &review, &json!({"id":7})),
            None
        );
        for (path, replacement) in [
            ("/head/sha", json!("b".repeat(40))),
            ("/base/ref", json!("main")),
            ("/base/repo/full_name", json!("demo/foreign")),
            ("/state", json!("invalid")),
        ] {
            let mut changed = review.clone();
            *changed.pointer_mut(path).unwrap() = replacement;
            assert_eq!(verify(&changed), None, "{path}");
        }
    }
}

pub fn observe_registered_hosted_handoff(
    checkout: &std::path::Path,
    review: &HostedReview,
    expected_head: &str,
    expected_base: &str,
    budget: std::time::Duration,
) -> Option<HostedHandoffState> {
    HostedReviewCli::read_only(checkout, review).observe_handoff(
        expected_head,
        expected_base,
        budget,
    )
}

pub fn observe_hosted_handoff_response(
    target: &HostedReview,
    expected_head: &str,
    expected_base: &str,
    value: &Value,
) -> Option<HostedHandoffState> {
    let observed = observe_review_response(target, value)?;
    let expected_base_is_bound = match target.provider() {
        ReviewProvider::Github => {
            value.pointer("/base/ref")?.as_str()? == expected_base
                && value
                    .pointer("/base/repo/full_name")?
                    .as_str()?
                    .eq_ignore_ascii_case(target.project())
        }
        ReviewProvider::Gitlab => {
            let project = value["project_id"].as_u64()?;
            project != 0
                && value["target_project_id"].as_u64() == Some(project)
                && value["target_branch"].as_str() == Some(expected_base)
                && value.pointer("/diff_refs/head_sha")?.as_str() == Some(expected_head)
        }
    };
    if observed.head != expected_head || expected_base.is_empty() || !expected_base_is_bound {
        return None;
    }
    match observed.state {
        ReviewState::Unknown => None,
        ReviewState::Open => Some(HostedHandoffState::AwaitingMerge),
        ReviewState::Closed => Some(HostedHandoffState::ClosedWithoutMerge),
        ReviewState::Merged => {
            let landing = value["merge_commit_sha"].as_str().filter(|revision| {
                revision.len() == expected_head.len()
                    && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && revision.bytes().any(|byte| byte != b'0')
            });
            Some(match landing {
                Some(revision) => HostedHandoffState::Merged {
                    landing_revision: revision.into(),
                },
                None => HostedHandoffState::MergedLandingUnconfirmed,
            })
        }
    }
}

#[cfg(test)]
mod hosted_handoff_resume_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hosted_handoff_resume_does_not_treat_github_test_merge_as_landed() {
        let target =
            HostedReview::parse("github", "https://github.com/fixture/core/pull/3").unwrap();
        let head = "a".repeat(40);
        let landing = "b".repeat(40);
        let mut review = json!({
            "number":3, "html_url":target.url(), "state":"open", "merged":false,
            "head":{"sha":head},
            "base":{"ref":"develop","repo":{"full_name":"fixture/core"}},
            "merge_commit_sha":landing
        });
        let observe =
            |value: &Value| observe_hosted_handoff_response(&target, &head, "develop", value);
        assert_eq!(observe(&review), Some(HostedHandoffState::AwaitingMerge));
        review["state"] = "closed".into();
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::ClosedWithoutMerge)
        );
        review["merged"] = true.into();
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::Merged {
                landing_revision: landing
            })
        );
        for (path, wrong) in [
            ("/base/ref", json!("main")),
            ("/base/repo/full_name", json!("fixture/other")),
            ("/head/sha", json!("c".repeat(40))),
        ] {
            let mut invalid = review.clone();
            *invalid.pointer_mut(path).unwrap() = wrong;
            assert_eq!(observe(&invalid), None, "{path}");
        }
        review["merge_commit_sha"] = Value::Null;
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::MergedLandingUnconfirmed)
        );
        review["merge_commit_sha"] = "0".repeat(40).into();
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::MergedLandingUnconfirmed)
        );
    }

    #[test]
    fn hosted_handoff_resume_requires_gitlab_target_project_and_reported_landing() {
        let target = HostedReview::parse(
            "gitlab",
            "https://git.example.test/group/core/-/merge_requests/3",
        )
        .unwrap();
        let head = "a".repeat(40);
        let landing = "b".repeat(40);
        let mut review = json!({
            "iid":3, "web_url":target.url(), "state":"opened", "sha":head,
            "target_branch":"develop", "project_id":42, "target_project_id":42,
            "diff_refs":{"head_sha":head},
            "merge_commit_sha":null, "squash_commit_sha":"c".repeat(40)
        });
        let observe =
            |value: &Value| observe_hosted_handoff_response(&target, &head, "develop", value);
        assert_eq!(observe(&review), Some(HostedHandoffState::AwaitingMerge));
        review["state"] = "merged".into();
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::MergedLandingUnconfirmed)
        );
        review["merge_commit_sha"] = landing.clone().into();
        assert_eq!(
            observe(&review),
            Some(HostedHandoffState::Merged {
                landing_revision: landing
            })
        );
        review["target_project_id"] = 43.into();
        assert_eq!(observe(&review), None);
        review["target_project_id"] = 42.into();
        review["diff_refs"]["head_sha"] = "d".repeat(40).into();
        assert_eq!(observe(&review), None);
    }
}
