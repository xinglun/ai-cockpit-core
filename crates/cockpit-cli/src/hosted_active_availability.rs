pub(super) enum HostedActiveAvailability {
    Unavailable(&'static str),
}

pub(super) const HOSTED_ACTIVE_AVAILABILITY: HostedActiveAvailability =
    HostedActiveAvailability::Unavailable(
        "this source distribution has no trusted hosted caller provider",
    );
