use crate::superseded_review::ReviewObservation;
use cockpit_protocol::superseded_review::{HostedReview, ReviewProvider, ReviewState};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewMethod {
    Get,
    Patch,
    Put,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewApiRequest {
    pub host: String,
    pub path: String,
    pub method: ReviewMethod,
    pub body: Option<Value>,
}

pub fn review_request(target: &HostedReview, close: bool) -> ReviewApiRequest {
    let number = target.number();
    let (path, method, body) = match target.provider() {
        ReviewProvider::Github => (
            format!("repos/{}/pulls/{number}", target.project()),
            if close {
                ReviewMethod::Patch
            } else {
                ReviewMethod::Get
            },
            close.then(|| json!({"state":"closed"})),
        ),
        ReviewProvider::Gitlab => (
            format!(
                "projects/{}/merge_requests/{number}",
                target.project().replace('/', "%2F")
            ),
            if close {
                ReviewMethod::Put
            } else {
                ReviewMethod::Get
            },
            close.then(|| json!({"state_event":"close"})),
        ),
    };
    ReviewApiRequest {
        host: target.origin().trim_start_matches("https://").into(),
        path,
        method,
        body,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_requests_close_without_merge_reopen_or_delete_options() {
        let gh = HostedReview::parse("github", "https://github.com/example/core/pull/3").unwrap();
        let gl = HostedReview::parse(
            "gitlab",
            "https://git.example.test/group/sub/core/-/merge_requests/3",
        )
        .unwrap();
        let req = review_request(&gh, true);
        assert_eq!(req.path, "repos/example/core/pulls/3");
        assert_eq!(req.method, ReviewMethod::Patch);
        assert_eq!(req.body, Some(json!({"state":"closed"})));
        let req = review_request(&gl, true);
        assert_eq!(req.host, "git.example.test");
        assert_eq!(req.path, "projects/group%2Fsub%2Fcore/merge_requests/3");
        assert_eq!(req.method, ReviewMethod::Put);
        assert_eq!(req.body, Some(json!({"state_event":"close"})));
        assert_eq!(review_request(&gl, false).body, None);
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

pub struct HostedReviewCli<'a> {
    checkout: &'a std::path::Path,
    trusted_project: &'a HostedReview,
    allow_close: bool,
}

impl<'a> HostedReviewCli<'a> {
    pub fn read_only(checkout: &'a std::path::Path, trusted_project: &'a HostedReview) -> Self {
        Self {
            checkout,
            trusted_project,
            allow_close: false,
        }
    }

    pub fn close_only(checkout: &'a std::path::Path, approved_review: &'a HostedReview) -> Self {
        Self {
            checkout,
            trusted_project: approved_review,
            allow_close: true,
        }
    }

    fn execute(&self, target: &HostedReview, close: bool) -> Option<Value> {
        use std::{
            io::{Read, Seek},
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        if !target.same_project(self.trusted_project)
            || (close && (!self.allow_close || target != self.trusted_project))
        {
            return None;
        }
        let request = review_request(target, close);
        let binary = match target.provider() {
            ReviewProvider::Github => "gh",
            ReviewProvider::Gitlab => "glab",
        };
        let method = match request.method {
            ReviewMethod::Get => "GET",
            ReviewMethod::Patch => "PATCH",
            ReviewMethod::Put => "PUT",
        };
        let mut output = tempfile::tempfile().ok()?;
        let mut command = Command::new(binary);
        command
            .args([
                "api",
                "--hostname",
                &request.host,
                "--method",
                method,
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
        if let Some(body) = &request.body {
            for (key, value) in body.as_object()? {
                command.args(["--raw-field", &format!("{key}={}", value.as_str()?)]);
            }
        }
        let mut child = command.spawn().ok()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(40))
                }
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
        observe_review_response(target, &self.execute(target, false)?)
    }

    fn request_close(&self, target: &HostedReview, _: &str) {
        let _ = self.execute(target, true);
    }
}
