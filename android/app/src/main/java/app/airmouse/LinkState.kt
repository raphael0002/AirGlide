package app.airmouse

import app.airmouse.core.LinkException

/** Connection lifecycle shown in the UI. */
sealed interface LinkState {
    /** No session and not looking for one. */
    data object Disconnected : LinkState

    /** Handshake with typed details in progress. */
    data object Connecting : LinkState

    /** A pairing code was scanned; waiting for the user to allow this phone on the computer. */
    data object WaitingForApproval : LinkState

    /** Looking for a paired computer on the network. */
    data class Searching(val name: String) : LinkState

    /** Session established; motion is streaming. */
    data object Connected : LinkState

    /** The last attempt failed. */
    data class Failed(val reason: FailureReason) : LinkState
}

/** Why connecting failed: one per [LinkException] case, plus app-level reasons. */
enum class FailureReason {
    InvalidAddress,
    InvalidKey,
    InvalidPairingCode,
    Unreachable,
    Timeout,
    Internal,
    LocalNetworkDenied,
    ApprovalTimeout,
    ScannerUnavailable
}

/** Maps the core's error to the UI reason. */
fun LinkException.toFailureReason(): FailureReason = when (this) {
    is LinkException.InvalidAddress -> FailureReason.InvalidAddress
    is LinkException.InvalidKey -> FailureReason.InvalidKey
    is LinkException.InvalidPairingCode -> FailureReason.InvalidPairingCode
    is LinkException.Unreachable -> FailureReason.Unreachable
    is LinkException.Timeout -> FailureReason.Timeout
    is LinkException.Internal -> FailureReason.Internal
}
