use std::num::NonZeroU64;

pub const WORKFLOW_NAME: &str = "Release full tests (diagnostic only)";

pub const OWNED_STEPS: &[&str] = &[
    "Checkout immutable controller",
    "Checkout exact candidate",
    "Install pinned native Rust",
    "Prepare locked native test dependencies",
    "Run owned Release verification tests",
];

#[derive(Clone, Copy)]
pub struct ExpectedJob<'a> {
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub approved_controller_sha: &'a str,
    pub native_target: &'a str,
    pub native_runner_label: &'a str,
}

#[derive(Clone, Copy)]
pub struct Step<'a> {
    pub name: &'a str,
    pub number: NonZeroU64,
    pub completed_successfully: bool,
}

pub struct Job<'a> {
    pub id: NonZeroU64,
    pub run: NonZeroU64,
    pub head_sha: &'a str,
    pub workflow: &'a str,
    pub name: &'a str,
    pub labels: &'a [&'a str],
    pub completed_successfully: bool,
    pub steps: &'a [Step<'a>],
}

#[derive(Debug, Eq, PartialEq)]
pub enum Mismatch {
    WrongReadbackRequest,
    IncompleteJobsPage,
    WrongSelectedJob,
    BadStepTerminal,
}

#[derive(Debug, Eq, PartialEq)]
pub struct MatchingCompletedJob {
    run: NonZeroU64,
    attempt: NonZeroU64,
    job: NonZeroU64,
}

impl MatchingCompletedJob {
    pub fn identifiers(&self) -> (NonZeroU64, NonZeroU64, NonZeroU64) {
        (self.run, self.attempt, self.job)
    }
}

pub fn match_completed_job(
    expected: ExpectedJob<'_>,
    actual_request: (NonZeroU64, NonZeroU64),
    total: usize,
    jobs: &[Job<'_>],
) -> Result<MatchingCompletedJob, Mismatch> {
    if actual_request != (expected.run, expected.attempt) {
        return Err(Mismatch::WrongReadbackRequest);
    }
    let [job] = jobs else {
        return Err(Mismatch::IncompleteJobsPage);
    };
    if total != 1 {
        return Err(Mismatch::IncompleteJobsPage);
    }
    if !job.completed_successfully
        || job.run != expected.run
        || job.head_sha != expected.approved_controller_sha
        || job.workflow != WORKFLOW_NAME
        || job.name != format!("Release tests only ({})", expected.native_target)
        || job.labels != [expected.native_runner_label]
    {
        return Err(Mismatch::WrongSelectedJob);
    }
    let mut last = 0;
    let mut required = OWNED_STEPS.iter().peekable();
    for step in job.steps {
        if step.number.get() <= last || !step.completed_successfully {
            return Err(Mismatch::BadStepTerminal);
        }
        last = step.number.get();
        if required.peek().is_some_and(|name| **name == step.name) {
            required.next();
        } else if !matches!(
            step.name,
            "Set up job"
                | "Complete job"
                | "Post Checkout exact candidate"
                | "Post Checkout immutable controller"
        ) {
            return Err(Mismatch::BadStepTerminal);
        }
    }
    if required.next().is_some() {
        return Err(Mismatch::BadStepTerminal);
    }
    Ok(MatchingCompletedJob {
        run: expected.run,
        attempt: expected.attempt,
        job: job.id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }

    #[test]
    fn same_attempt_requires_one_complete_job_and_all_ordered_steps() {
        let expected = ExpectedJob {
            run: id(30),
            attempt: id(2),
            approved_controller_sha: "b4c0bbba37ff98b40e2f69979d1d1eac34aaaaaa",
            native_target: "x86_64-unknown-linux-gnu",
            native_runner_label: "ubuntu-24.04",
        };
        let steps = OWNED_STEPS
            .iter()
            .enumerate()
            .map(|(index, name)| Step {
                name,
                number: id((index + 1) as u64),
                completed_successfully: true,
            })
            .collect::<Vec<_>>();
        let labels = [expected.native_runner_label];
        let job = || Job {
            id: id(410),
            run: expected.run,
            head_sha: expected.approved_controller_sha,
            workflow: WORKFLOW_NAME,
            name: "Release tests only (x86_64-unknown-linux-gnu)",
            labels: &labels,
            completed_successfully: true,
            steps: &steps,
        };
        assert_eq!(
            match_completed_job(expected, (id(30), id(2)), 1, &[job()])
                .unwrap()
                .identifiers(),
            (id(30), id(2), id(410))
        );
        assert_eq!(
            match_completed_job(expected, (id(30), id(1)), 1, &[job()]),
            Err(Mismatch::WrongReadbackRequest)
        );
        assert_eq!(
            match_completed_job(expected, (id(30), id(2)), 2, &[job()]),
            Err(Mismatch::IncompleteJobsPage)
        );
        assert_eq!(
            match_completed_job(
                expected,
                (id(30), id(2)),
                1,
                &[Job {
                    labels: &["self-hosted"],
                    ..job()
                }]
            ),
            Err(Mismatch::WrongSelectedJob)
        );
        assert_eq!(
            match_completed_job(
                expected,
                (id(30), id(2)),
                1,
                &[Job {
                    steps: &steps[..4],
                    ..job()
                }]
            ),
            Err(Mismatch::BadStepTerminal)
        );
        let mut skipped = steps.clone();
        skipped[4].completed_successfully = false;
        let mut repeated = steps.clone();
        repeated[4].number = repeated[3].number;
        let displaced = [steps[1], steps[0], steps[2], steps[3], steps[4]];
        for invalid in [&skipped[..], &repeated[..], &displaced[..]] {
            assert_eq!(
                match_completed_job(
                    expected,
                    (id(30), id(2)),
                    1,
                    &[Job {
                        steps: invalid,
                        ..job()
                    }]
                ),
                Err(Mismatch::BadStepTerminal)
            );
        }
        assert_eq!(
            match_completed_job(
                expected,
                (id(30), id(2)),
                1,
                &[Job {
                    head_sha: "candidate-is-not-controller",
                    ..job()
                }]
            ),
            Err(Mismatch::WrongSelectedJob)
        );
    }
}

#[derive(Clone, Copy)]
pub struct ReviewedTemporaryPush<'a> {
    pub repository_id: NonZeroU64,
    pub workflow_id: NonZeroU64,
    pub workflow_path: &'a str,
    pub branch: &'a str,
    pub controller_sha: &'a str,
    pub owner_id: NonZeroU64,
    pub ran_after_epoch: u64,
    pub ran_before_epoch: u64,
}

#[derive(Clone, Copy)]
pub struct ReadBackTemporaryRun<'a> {
    pub id: NonZeroU64,
    pub attempt: NonZeroU64,
    pub repository_id: NonZeroU64,
    pub head_repository_id: NonZeroU64,
    pub workflow_id: NonZeroU64,
    pub workflow_path: &'a str,
    pub branch: &'a str,
    pub head_sha: &'a str,
    pub event: &'a str,
    pub actor_id: NonZeroU64,
    pub triggering_actor_id: NonZeroU64,
    pub created_epoch: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TemporaryPushMismatch {
    InvalidReviewedScope,
    IncompleteReadback,
    AbsentOrAmbiguous,
    NotOriginalAttempt,
}

pub fn find_reviewed_temporary_push(
    scope: ReviewedTemporaryPush<'_>,
    reported_total: usize,
    readback: &[ReadBackTemporaryRun<'_>],
) -> Result<NonZeroU64, TemporaryPushMismatch> {
    let valid_sha = scope.controller_sha.len() == 40
        && scope
            .controller_sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && scope.controller_sha.bytes().any(|b| b != b'0');
    let valid_branch = scope
        .branch
        .strip_prefix("validation/")
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    let valid_path = scope
        .workflow_path
        .strip_prefix(".github/workflows/")
        .and_then(|name| name.strip_suffix(".yml"))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    if !valid_sha || !valid_branch || !valid_path || scope.ran_after_epoch > scope.ran_before_epoch
    {
        return Err(TemporaryPushMismatch::InvalidReviewedScope);
    }
    if reported_total != readback.len() || readback.len() > 100 {
        return Err(TemporaryPushMismatch::IncompleteReadback);
    }
    let mut matches = readback.iter().filter(|run| {
        run.repository_id == scope.repository_id
            && run.head_repository_id == scope.repository_id
            && run.workflow_id == scope.workflow_id
            && run.workflow_path == scope.workflow_path
            && run.branch == scope.branch
            && run.head_sha == scope.controller_sha
            && run.event == "push"
            && run.actor_id == scope.owner_id
            && run.triggering_actor_id == scope.owner_id
            && (scope.ran_after_epoch..=scope.ran_before_epoch).contains(&run.created_epoch)
    });
    let Some(run) = matches.next() else {
        return Err(TemporaryPushMismatch::AbsentOrAmbiguous);
    };
    if matches.next().is_some() {
        return Err(TemporaryPushMismatch::AbsentOrAmbiguous);
    }
    if run.attempt.get() != 1 {
        return Err(TemporaryPushMismatch::NotOriginalAttempt);
    }
    Ok(run.id)
}

#[cfg(test)]
mod temporary_push_tests {
    use super::*;
    use std::num::NonZeroU64;

    fn id(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }

    #[test]
    fn reviewed_push_discovery_refuses_foreign_controller_replay_and_ambiguity() {
        let scope = ReviewedTemporaryPush {
            repository_id: id(70),
            workflow_id: id(90),
            workflow_path: ".github/workflows/release-tests-temporary.yml",
            branch: "validation/release-native-20261217",
            controller_sha: "12abcc0012abcc0012abcc0012abcc0012abcc00",
            owner_id: id(5),
            ran_after_epoch: 100,
            ran_before_epoch: 200,
        };
        let row = ReadBackTemporaryRun {
            id: id(26),
            attempt: id(1),
            repository_id: scope.repository_id,
            head_repository_id: scope.repository_id,
            workflow_id: scope.workflow_id,
            workflow_path: scope.workflow_path,
            branch: scope.branch,
            head_sha: scope.controller_sha,
            event: "push",
            actor_id: scope.owner_id,
            triggering_actor_id: scope.owner_id,
            created_epoch: 120,
        };
        assert_eq!(find_reviewed_temporary_push(scope, 1, &[row]), Ok(id(26)));
        for invalid in [
            ReadBackTemporaryRun {
                head_sha: "candidate-not-controller",
                ..row
            },
            ReadBackTemporaryRun {
                repository_id: id(999),
                ..row
            },
            ReadBackTemporaryRun {
                head_repository_id: id(999),
                ..row
            },
            ReadBackTemporaryRun {
                workflow_id: id(999),
                ..row
            },
            ReadBackTemporaryRun {
                workflow_path: ".github/workflows/release.yml",
                ..row
            },
            ReadBackTemporaryRun {
                branch: "validation/foreign",
                ..row
            },
            ReadBackTemporaryRun {
                event: "workflow_dispatch",
                ..row
            },
            ReadBackTemporaryRun {
                actor_id: id(999),
                ..row
            },
            ReadBackTemporaryRun {
                triggering_actor_id: id(999),
                ..row
            },
            ReadBackTemporaryRun {
                created_epoch: 201,
                ..row
            },
        ] {
            assert_eq!(
                find_reviewed_temporary_push(scope, 1, &[invalid]),
                Err(TemporaryPushMismatch::AbsentOrAmbiguous)
            );
        }
        assert_eq!(
            find_reviewed_temporary_push(
                scope,
                1,
                &[ReadBackTemporaryRun {
                    attempt: id(2),
                    ..row
                }]
            ),
            Err(TemporaryPushMismatch::NotOriginalAttempt)
        );
        assert_eq!(
            find_reviewed_temporary_push(scope, 2, &[row]),
            Err(TemporaryPushMismatch::IncompleteReadback)
        );
        assert_eq!(
            find_reviewed_temporary_push(
                scope,
                2,
                &[row, ReadBackTemporaryRun { id: id(27), ..row }]
            ),
            Err(TemporaryPushMismatch::AbsentOrAmbiguous)
        );
        assert_eq!(
            find_reviewed_temporary_push(
                ReviewedTemporaryPush {
                    branch: "main",
                    ..scope
                },
                1,
                &[row]
            ),
            Err(TemporaryPushMismatch::InvalidReviewedScope)
        );
    }
}
