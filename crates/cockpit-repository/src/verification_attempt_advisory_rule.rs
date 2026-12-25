macro_rules! project_attempt_advisory {
    ($binding:expr, |$validated:ident| $read:expr) => {
        match $binding {
            Err(error) => Err(error),
            Ok($validated) => match $read {
                Ok(attempts) => Ok(VerificationAttemptAdvisory::Observed(attempts)),
                Err(_) => Ok(VerificationAttemptAdvisory::Unavailable),
            },
        }
    };
}

pub(super) use project_attempt_advisory;
