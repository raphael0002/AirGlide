import Foundation
import Observation
import UIKit

/// Connection state and input for the whole app, like the Android `AirSession`. Network calls
/// that block (handshakes) run off the main actor; state changes happen on it.
@MainActor
@Observable
final class AirSession {
    enum State: Equatable {
        case welcome
        case searching(String)
        case waitingForApproval
        case connected
        case failed(String)
    }

    private(set) var state: State = .welcome
    private(set) var paired: [PairedComputer]
    private(set) var roundTripMs: Double?
    let motion = Motion()
    let link: AirLink?
    private let discovery = Discovery()
    private var watchdog: Task<Void, Never>?
    private static let pairedKey = "paired"

    init() {
        // The identity lives in the Keychain; a missing link (Keychain failure) shows an error.
        link = (try? IdentityStore.load()).flatMap { try? AirLink.createWithIdentity(privateKey: $0) }
        let saved = UserDefaults.standard.data(forKey: Self.pairedKey)
        paired = saved.flatMap { try? JSONDecoder().decode([PairedComputer].self, from: $0) } ?? []
        if link == nil { state = .failed(String(localized: "AirGlide could not read its key from the Keychain. Restart the phone and try again.")) }
    }

    /// Looks for paired computers on the network and connects to the first one found.
    func autoConnect() {
        guard link != nil, state == .welcome || isFailed, let last = paired.last else { return }
        state = .searching(last.name)
        discovery.start { [weak self] fingerprint, host, port in
            guard let self, case .searching = self.state,
                  let match = matchDiscovered(self.paired, fingerprint: fingerprint, host: host, port: port)
            else { return }
            self.discovery.stop()
            self.connect(to: match, token: nil)
        }
    }

    /// A scanned or pasted pairing code: the computer must approve this phone, so the first
    /// attempts are refused until the user clicks Allow there.
    func pair(code: String) {
        guard let info = try? parsePairing(text: code) else {
            state = .failed(String(localized: "That is not an AirGlide pairing code. Scan the code the computer shows."))
            return
        }
        let computer = PairedComputer(
            fingerprint: info.fingerprint, keyHex: info.keyHex, name: info.name, host: info.host, port: info.port
        )
        state = .waitingForApproval
        connect(to: computer, token: info.tokenHex, attempts: 30)
    }

    func disconnect() {
        watchdog?.cancel()
        discovery.stop()
        motion.stop()
        link?.disconnect()
        UIApplication.shared.isIdleTimerDisabled = false
        state = .welcome
        roundTripMs = nil
    }

    private var isFailed: Bool {
        if case .failed = state { return true }
        return false
    }

    private func connect(to computer: PairedComputer, token: String?, attempts: Int = 3) {
        guard let link else { return }
        Task.detached {
            var result: Result<Void, Error> = .failure(LinkError.Timeout)
            for _ in 0..<attempts {
                result = Result {
                    try link.connect(
                        host: computer.host, port: computer.port,
                        companionKeyHex: computer.keyHex, pairingTokenHex: token
                    )
                }
                if case .success = result { break }
                try? await Task.sleep(for: .seconds(1))
            }
            await self.finish(result, computer: computer)
        }
    }

    private func finish(_ result: Result<Void, Error>, computer: PairedComputer) {
        switch result {
        case .success:
            remember(computer)
            state = .connected
            UIApplication.shared.isIdleTimerDisabled = true
            if let link { motion.start(link: link) }
            startWatchdog()
        case .failure:
            state = .failed(String(localized: "The computer did not answer. Check that the AirGlide helper is running and both are on the same Wi-Fi."))
        }
    }

    private func remember(_ computer: PairedComputer) {
        paired.removeAll { $0.fingerprint == computer.fingerprint }
        paired.append(computer)
        if let data = try? JSONEncoder().encode(paired) {
            UserDefaults.standard.set(data, forKey: Self.pairedKey)
        }
    }

    /// Shows the round trip, and reconnects through discovery after 3 s without echoes.
    private func startWatchdog() {
        watchdog?.cancel()
        watchdog = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self, let link = self.link, self.state == .connected else { return }
                let stats = link.stats()
                self.roundTripMs = stats.rttSamples > 0 ? Double(stats.rttP95Us) / 1000 : nil
                if stats.msSinceEcho > 3_000 {
                    self.motion.stop()
                    link.disconnect()
                    self.state = .welcome
                    self.autoConnect()
                    return
                }
            }
        }
    }
}
