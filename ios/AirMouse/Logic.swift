import Foundation

// Platform-free rules shared with the Android app (same behaviour, same tests): Pro access, the
// talk timer, keyboard diffing and paired-computer matching.

/// What the user may use of Pro.
enum ProAccess: Equatable, Sendable {
    case owned
    case trial(daysLeft: Int)
    case trialAvailable
    case expired

    var unlocked: Bool {
        switch self {
        case .owned, .trial: true
        case .trialAvailable, .expired: false
        }
    }
}

enum ProRules {
    static let trialDays = 7
    private static let day: TimeInterval = 24 * 60 * 60

    /// Pro access from the purchase and the trial's start (the free "7-day trial" product's
    /// purchase date in StoreKit). A clock before the trial's start ends it.
    static func access(owned: Bool, trialStartedAt: Date?, now: Date) -> ProAccess {
        if owned { return .owned }
        guard let start = trialStartedAt else { return .trialAvailable }
        let elapsed = now.timeIntervalSince(start)
        if elapsed < 0 || elapsed >= Double(trialDays) * day { return .expired }
        return .trial(daysLeft: trialDays - Int(elapsed / day))
    }
}

/// Presentation timer with silent alerts two minutes before the end and at the end.
struct TalkTimer: Equatable, Sendable {
    enum Alert: Equatable, Sendable { case twoMinutesLeft, timeUp }

    let duration: TimeInterval
    private var elapsedBefore: TimeInterval = 0
    private var startedAt: TimeInterval?
    private var warned = false
    private var ended = false
    private static let warning: TimeInterval = 120

    init(duration: TimeInterval) {
        self.duration = duration
    }

    var running: Bool { startedAt != nil }

    mutating func start(now: TimeInterval) {
        if startedAt == nil { startedAt = now }
    }

    mutating func pause(now: TimeInterval) {
        guard let started = startedAt else { return }
        elapsedBefore += now - started
        startedAt = nil
    }

    func remaining(now: TimeInterval) -> TimeInterval {
        let running = startedAt.map { now - $0 } ?? 0
        return max(0, duration - elapsedBefore - running)
    }

    /// The alert due now, each at most once per run.
    mutating func poll(now: TimeInterval) -> Alert? {
        let left = remaining(now: now)
        if left == 0, !ended {
            ended = true
            warned = true
            return .timeUp
        }
        if left <= Self.warning, !warned, duration > Self.warning {
            warned = true
            return .twoMinutesLeft
        }
        return nil
    }
}

/// Link quality from the round trip, as bars and a word: under 10 ms Good, under 30 ms Fair.
enum Signal: Int, Sendable {
    case poor = 1, fair, good

    init(rttMs: Double) {
        self = rttMs < 10 ? .good : rttMs < 30 ? .fair : .poor
    }

    var bars: Int { rawValue }
    var word: String {
        switch self {
        case .good: "Good"
        case .fair: "Fair"
        case .poor: "Poor"
        }
    }
}

/// "m:ss", rounding seconds down.
func formatClock(_ seconds: TimeInterval) -> String {
    let whole = Int(seconds)
    return String(format: "%d:%02d", whole / 60, whole % 60)
}

/// How to turn the text already sent into the new text: delete, then type.
struct TextEdit: Equatable, Sendable {
    let backspaces: Int
    let insert: String
}

/// Minimal edit after the common prefix, by characters (grapheme clusters), so autocorrect and
/// dictation retype only the changed tail.
func diffText(sent: String, now: String) -> TextEdit {
    let prefix = zip(sent, now).prefix { $0 == $1 }.count
    return TextEdit(backspaces: sent.count - prefix, insert: String(now.dropFirst(prefix)))
}

/// A computer this phone paired with (public data only: address and key, never secrets).
struct PairedComputer: Codable, Equatable, Sendable {
    let fingerprint: String
    let keyHex: String
    let name: String
    var host: String
    var port: UInt16
}

/// The paired computer a Bonjour result belongs to, at its new address. Only LAN IP literals.
func matchDiscovered(_ paired: [PairedComputer], fingerprint: String, host: String, port: UInt16) -> PairedComputer? {
    guard isLanLiteral(host), port > 0 else { return nil }
    guard var match = paired.first(where: { $0.fingerprint == fingerprint }) else { return nil }
    match.host = host
    match.port = port
    return match
}

/// Private, link-local, unique-local and loopback IP literals. Never resolves names.
func isLanLiteral(_ host: String) -> Bool {
    let parts = host.split(separator: ".", omittingEmptySubsequences: false)
    if parts.count == 4 {
        let octets = parts.compactMap { UInt8($0) }
        guard octets.count == 4 else { return false }
        switch (octets[0], octets[1]) {
        case (10, _), (127, _), (192, 168), (169, 254): return true
        case (172, let second): return (16...31).contains(second)
        default: return false
        }
    }
    let lower = host.lowercased()
    guard lower.contains(":"), lower.allSatisfy({ $0.isHexDigit || $0 == ":" }) else { return false }
    let prefixes = ["fe8", "fe9", "fea", "feb", "fc", "fd"]
    return lower == "::1" || prefixes.contains { lower.hasPrefix($0) }
}
