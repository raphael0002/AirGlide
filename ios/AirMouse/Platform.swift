import CoreMotion
import Foundation
import Network
import os
import Security

/// The phone's X25519 identity, kept only in the Keychain (this device only, after first unlock).
enum IdentityStore {
    private static let service = "app.airmouse.identity"

    enum Failure: Error { case keychain(OSStatus) }

    static func load() throws -> Data {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        if SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
           let data = item as? Data, data.count == 32 {
            return data
        }
        // Missing or malformed: replace it with a fresh key.
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service] as CFDictionary)
        let fresh = try generateIdentity()
        let add: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecValueData as String: fresh,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let status = SecItemAdd(add as CFDictionary, nil)
        guard status == errSecSuccess else { throw Failure.keychain(status) }
        return fresh
    }
}

/// Core Motion device motion into the link: bias-corrected rotation rate and gravity, at the
/// fastest rate the phone offers. The clutch is read from the sensor queue, so it is lock-guarded.
/// `@unchecked Sendable`: the motion manager is only started and stopped from the main actor; the
/// handler runs on its own serial queue and touches only the lock and the (Sendable) link.
final class Motion: @unchecked Sendable {
    private let manager = CMMotionManager()
    private let queue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "air-motion"
        queue.qualityOfService = .userInteractive
        queue.maxConcurrentOperationCount = 1
        return queue
    }()
    private let clutchLock = OSAllocatedUnfairLock(initialState: false)

    var available: Bool { manager.isDeviceMotionAvailable }

    func setClutch(_ held: Bool) {
        clutchLock.withLock { $0 = held }
    }

    func start(link: AirLink) {
        guard manager.isDeviceMotionAvailable, !manager.isDeviceMotionActive else { return }
        manager.deviceMotionUpdateInterval = 1.0 / 200.0 // Clamped by Core Motion to the hardware maximum.
        manager.startDeviceMotionUpdates(using: .xArbitraryZVertical, to: queue) { [clutchLock] motion, _ in
            guard let motion else { return }
            // Core Motion's gravity points toward the earth in g; the core wants it away from the
            // earth in m/s², as Android reports it. The axes match Android's device frame.
            let gravity = motion.gravity
            link.onGravity(x: Float(-gravity.x * 9.81), y: Float(-gravity.y * 9.81), z: Float(-gravity.z * 9.81))
            let rate = motion.rotationRate
            link.onGyro(
                timestampNs: Int64(motion.timestamp * 1e9),
                x: Float(rate.x), y: Float(rate.y), z: Float(rate.z),
                clutch: clutchLock.withLock { $0 }
            )
        }
    }

    func stop() {
        manager.stopDeviceMotionUpdates()
    }
}

/// Sensor-clock time for touches: Core Motion and UIKit both count from boot (`systemUptime`).
func sensorNowNs() -> Int64 {
    Int64(ProcessInfo.processInfo.systemUptime * 1e9)
}

/// Bonjour discovery of companions (`_airmouse._udp`), resolved to IP literals so the link can
/// refuse anything off the LAN. Calls `found` on the main actor with (fingerprint, host, port).
@MainActor
final class Discovery {
    private var browser: NWBrowser?
    private var resolving: [NWConnection] = []

    func start(found: @escaping @Sendable @MainActor (String, String, UInt16) -> Void) {
        stop()
        let browser = NWBrowser(for: .bonjourWithTXTRecord(type: "_airmouse._udp", domain: nil), using: .udp)
        browser.browseResultsChangedHandler = { [weak self] results, _ in
            Task { @MainActor in
                for result in results {
                    guard case let .bonjour(txt) = result.metadata, let fp = txt["fp"] else { continue }
                    self?.resolve(result.endpoint, fingerprint: fp, found: found)
                }
            }
        }
        browser.start(queue: .main)
        self.browser = browser
    }

    func stop() {
        browser?.cancel()
        browser = nil
        resolving.forEach { $0.cancel() }
        resolving.removeAll()
    }

    /// A UDP connection to the service resolves it without sending anything; its remote endpoint
    /// is the address to use.
    private func resolve(_ endpoint: NWEndpoint, fingerprint: String, found: @escaping @Sendable @MainActor (String, String, UInt16) -> Void) {
        let connection = NWConnection(to: endpoint, using: .udp)
        resolving.append(connection)
        connection.stateUpdateHandler = { [weak connection] state in
            guard case .ready = state, let connection else { return }
            if case let .hostPort(host, port) = connection.currentPath?.remoteEndpoint {
                let address: String? = switch host {
                case let .ipv4(ip): "\(ip)"
                case let .ipv6(ip): "\(ip)".split(separator: "%").first.map(String.init)
                default: nil
                }
                if let address {
                    Task { @MainActor in found(fingerprint, address, port.rawValue) }
                }
            }
            connection.cancel()
        }
        connection.start(queue: .main)
    }
}
