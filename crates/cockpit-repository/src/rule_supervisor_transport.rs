use crate::governance::rule_publication::{
    PublicationResult, RulePublicationPort,
    supervisor_entry::{
        AuthenticatedRuleSupervisorSession, MAX_SUPERVISOR_REQUEST, RuleRevocationOutcome,
        RuleSupervisorResult, RuleSupervisorRevocationPort, dispatch_rule_supervisor,
    },
};
use cockpit_core::Digest;
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

pub(crate) mod wire_reply;
pub use wire_reply::RuleSupervisorDenialReason;
use wire_reply::{WireReply, WireStatus};

const CHANNEL_BINDING_BYTES: usize = 71;

pub struct VerifiedRuleSupervisorConnection<'a> {
    channel_binding: &'a Digest,
    session: &'a dyn AuthenticatedRuleSupervisorSession,
}

impl<'a> VerifiedRuleSupervisorConnection<'a> {
    pub fn new(
        channel_binding: &'a Digest,
        session: &'a dyn AuthenticatedRuleSupervisorSession,
    ) -> Option<Self> {
        channel_binding.as_str().parse::<Digest>().ok()?;
        Some(Self {
            channel_binding,
            session,
        })
    }
}

pub fn serve_rule_supervisor_once(
    input: &mut impl Read,
    output: &mut impl Write,
    connection: Option<&VerifiedRuleSupervisorConnection<'_>>,
    publication: &mut impl RulePublicationPort,
    revocation: &mut impl RuleSupervisorRevocationPort,
) -> io::Result<()> {
    serve_one(
        input,
        output,
        connection,
        publication,
        revocation,
        || Ok(()),
    )
}

fn serve_one(
    input: &mut impl Read,
    output: &mut impl Write,
    connection: Option<&VerifiedRuleSupervisorConnection<'_>>,
    publication: &mut impl RulePublicationPort,
    revocation: &mut impl RuleSupervisorRevocationPort,
    before_dispatch: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let Some(connection) = connection else {
        return write_reply(output, simple(WireStatus::Unsupported));
    };
    let mut length = [0u8; 4];
    if !read_frame_part(input, &mut length)? {
        return write_reply(output, simple(WireStatus::InvalidFrame));
    }
    let count = u32::from_be_bytes(length) as usize;
    if !(CHANNEL_BINDING_BYTES + 1..=CHANNEL_BINDING_BYTES + MAX_SUPERVISOR_REQUEST)
        .contains(&count)
    {
        return write_reply(output, simple(WireStatus::InvalidFrame));
    }
    let mut echoed = [0u8; CHANNEL_BINDING_BYTES];
    if !read_frame_part(input, &mut echoed)? {
        return write_reply(output, simple(WireStatus::InvalidFrame));
    }
    if echoed.as_slice() != connection.channel_binding.as_str().as_bytes() {
        return write_reply(output, simple(WireStatus::BindingMismatch));
    }
    let mut request = vec![0u8; count - CHANNEL_BINDING_BYTES];
    if !read_frame_part(input, &mut request)? {
        return write_reply(output, simple(WireStatus::InvalidFrame));
    }
    before_dispatch()?;
    let result =
        dispatch_rule_supervisor(&request, Some(connection.session), publication, revocation);
    write_reply(output, project(&result))
}

fn read_frame_part(input: &mut impl Read, field: &mut [u8]) -> io::Result<bool> {
    match input.read_exact(field) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

pub trait ConnectedRuleSupervisorIo: Read + Write {
    fn read_timeout(&self, remaining: Duration) -> io::Result<()>;
    fn write_timeout(&self, remaining: Duration) -> io::Result<()>;
    fn close_connection(&self);
}

impl ConnectedRuleSupervisorIo for TcpStream {
    fn read_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(remaining))
    }

    fn write_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(remaining))
    }

    fn close_connection(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

#[cfg(unix)]
impl ConnectedRuleSupervisorIo for std::os::unix::net::UnixStream {
    fn read_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(remaining))
    }

    fn write_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(remaining))
    }

    fn close_connection(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

struct CloseOnReturn<T: ConnectedRuleSupervisorIo>(T);

impl<T: ConnectedRuleSupervisorIo> Drop for CloseOnReturn<T> {
    fn drop(&mut self) {
        self.0.close_connection();
    }
}

struct DeadlineIo<'a, T: ConnectedRuleSupervisorIo> {
    stream: &'a RefCell<CloseOnReturn<T>>,
    absolute: Instant,
}

fn remaining_until(absolute: Instant) -> io::Result<Duration> {
    let remaining = absolute.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "rule supervisor IO deadline",
        ));
    }
    Ok(remaining)
}

impl<T: ConnectedRuleSupervisorIo> Read for DeadlineIo<'_, T> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let mut stream = self.stream.borrow_mut();
        stream.0.read_timeout(remaining_until(self.absolute)?)?;
        stream.0.read(bytes)
    }
}

impl<T: ConnectedRuleSupervisorIo> Write for DeadlineIo<'_, T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut stream = self.stream.borrow_mut();
        stream.0.write_timeout(remaining_until(self.absolute)?)?;
        stream.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut stream = self.stream.borrow_mut();
        stream.0.write_timeout(remaining_until(self.absolute)?)?;
        stream.0.flush()
    }
}

pub fn serve_connected_rule_supervisor_once(
    stream: impl ConnectedRuleSupervisorIo,
    budget: Duration,
    connection: Option<&VerifiedRuleSupervisorConnection<'_>>,
    publication: &mut impl RulePublicationPort,
    revocation: &mut impl RuleSupervisorRevocationPort,
) -> io::Result<()> {
    let stream = RefCell::new(CloseOnReturn(stream));
    let absolute = Instant::now().checked_add(budget).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "invalid supervisor IO budget")
    })?;
    let input = &mut DeadlineIo {
        stream: &stream,
        absolute,
    };
    let output = &mut DeadlineIo {
        stream: &stream,
        absolute,
    };
    serve_one(input, output, connection, publication, revocation, || {
        remaining_until(absolute).map(|_| ())
    })
}

fn write_reply(output: &mut impl Write, reply: WireReply<&Digest>) -> io::Result<()> {
    let body = serde_json::to_vec(&reply).map_err(io::Error::other)?;
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()
}

fn simple(status: WireStatus) -> WireReply<&'static Digest> {
    WireReply {
        status,
        reason: None,
        revision: None,
    }
}

fn project(result: &RuleSupervisorResult) -> WireReply<&Digest> {
    use RuleSupervisorResult as Result;
    use WireStatus as Status;
    match result {
        Result::Unsupported => simple(Status::Unsupported),
        Result::InvalidRequest => simple(Status::InvalidRequest),
        Result::AuthorizationUnavailable => simple(Status::AuthorizationUnavailable),
        Result::Publication(outcome) | Result::Inspection(outcome) => match outcome {
            PublicationResult::Published(revision) => WireReply {
                status: if matches!(result, Result::Inspection(_)) {
                    Status::OriginalPublicationObserved
                } else {
                    Status::Published
                },
                reason: None,
                revision: Some(revision),
            },
            PublicationResult::Blocked(reason) => WireReply {
                status: Status::Denied,
                reason: Some((*reason).into()),
                revision: None,
            },
            PublicationResult::InvalidProjectDraft(problem) => WireReply {
                status: Status::Denied,
                reason: Some(problem.into()),
                revision: None,
            },
            PublicationResult::AwaitingObservation => simple(Status::AwaitingObservation),
        },
        Result::Revocation(outcome) => match outcome {
            RuleRevocationOutcome::Recorded => simple(Status::Revoked),
            RuleRevocationOutcome::Denied => simple(Status::Denied),
            RuleRevocationOutcome::AwaitingObservation => simple(Status::AwaitingObservation),
        },
    }
}
