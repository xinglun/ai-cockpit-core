#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacObserverCheckpoint {
    Plan,
    SpawnHandshake,
    ReceiverCollection,
    ObservationIdentity,
    ObservationCount,
    ObservedChildTerminal,
    DirectTerminalUnknown,
    CargoDirectNonzero,
    WarningRelayRejected,
    ReceiptWrite,
    DiaryWritten,
}

impl MacObserverCheckpoint {
    pub(crate) const ALL: [Self; 11] = [
        Self::Plan,
        Self::SpawnHandshake,
        Self::ReceiverCollection,
        Self::ObservationIdentity,
        Self::ObservationCount,
        Self::ObservedChildTerminal,
        Self::DirectTerminalUnknown,
        Self::CargoDirectNonzero,
        Self::WarningRelayRejected,
        Self::ReceiptWrite,
        Self::DiaryWritten,
    ];

    pub(crate) const fn direct_code(self) -> i32 {
        210 + self as i32
    }

    pub(crate) fn direct(code: Option<i32>) -> Option<Self> {
        let index = usize::try_from(code?.checked_sub(210)?).ok()?;
        Self::ALL.get(index).copied()
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Plan => "plan_input",
            Self::SpawnHandshake => "spawn_handshake",
            Self::ReceiverCollection => "receiver_collection",
            Self::ObservationIdentity => "observation_identity",
            Self::ObservationCount => "observation_count",
            Self::ObservedChildTerminal => "observed_child_terminal",
            Self::DirectTerminalUnknown => "direct_terminal_unknown",
            Self::CargoDirectNonzero => "cargo_direct_nonzero",
            Self::WarningRelayRejected => "warning_relay_rejected",
            Self::ReceiptWrite => "receipt_write",
            Self::DiaryWritten => "observed_child_diary_created",
        }
    }
}
