import SwiftUI
import UIKit
import VisionKit

@main
struct AirMouseApp: App {
    @State private var session = AirSession()
    @State private var store = Store()

    var body: some Scene {
        WindowGroup {
            ContentView(session: session, store: store)
                // Chrome follows the system; the input modes are pure black (OLED).
                .airTheme(pureBlack: session.state == .connected)
                .task {
                    await store.start()
                    session.autoConnect()
                }
        }
    }
}

struct ContentView: View {
    let session: AirSession
    let store: Store
    @Environment(\.air) private var air
    @State private var scanning = false

    var body: some View {
        NavigationStack {
            Group {
                switch session.state {
                case .connected:
                    ConnectedView(session: session, store: store)
                case .waitingForApproval:
                    Waiting(text: "On the computer, click Allow to let this phone in.")
                case let .searching(name):
                    Waiting(text: "Looking for \(name) on this Wi-Fi…")
                case .welcome, .failed:
                    welcome
                }
            }
            .padding()
            .toolbar {
                if session.state == .connected {
                    Button("Disconnect") { session.disconnect() }
                }
            }
            .sheet(isPresented: $scanning) {
                Scanner { code in
                    scanning = false
                    session.pair(code: code)
                }
                .ignoresSafeArea()
            }
        }
    }

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("AirGlide").font(.largeTitle.bold())
            Text("Install the free AirGlide helper on your computer, then scan the code it shows.")
            if case let .failed(message) = session.state {
                Text(message).foregroundStyle(air.error)
            }
            Button("Scan pairing code") { scanning = true }
                .buttonStyle(.borderedProminent)
                .disabled(!Scanner.available)
            if !session.paired.isEmpty {
                Button("Connect to \(session.paired.last?.name ?? "")") { session.autoConnect() }
            }
            Spacer()
        }
    }
}

private struct Waiting: View {
    let text: String

    var body: some View {
        VStack(spacing: 16) {
            ProgressView()
            Text(text).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Air, Touchpad, Keys, Media and Present.
struct ConnectedView: View {
    let session: AirSession
    let store: Store
    @State private var tab = 0

    var body: some View {
        VStack(spacing: 12) {
            if let rtt = session.roundTripMs {
                SignalStatus(rttMs: rtt)
            }
            Picker("Mode", selection: $tab) {
                Text("Air").tag(0)
                Text("Touchpad").tag(1)
                Text("Keys").tag(2)
                Text("Media").tag(3)
                Text("Present").tag(4)
            }
            .pickerStyle(.segmented)
            if let link = session.link {
                switch tab {
                case 0: AirPad(session: session, link: link)
                case 1: Touchpad(link: link)
                case 2: Keys(link: link)
                case 3: Media(link: link)
                default: Present(link: link, store: store)
                }
            }
        }
    }
}

/// Bars in the status color, the rest outline-variant, then "8 ms · Good". Never color alone.
private struct SignalStatus: View {
    let rttMs: Double
    @Environment(\.air) private var air

    var body: some View {
        let signal = Signal(rttMs: rttMs)
        let tone =
            switch signal {
            case .good: air.good
            case .fair: air.fair
            case .poor: air.error
            }
        HStack(spacing: 6) {
            HStack(alignment: .bottom, spacing: 2) {
                ForEach(1...3, id: \.self) { bar in
                    RoundedRectangle(cornerRadius: 1)
                        .fill(bar <= signal.bars ? tone : air.outlineVariant)
                        .frame(width: 3, height: CGFloat(4 * bar))
                }
            }
            Text("\(rttMs, specifier: "%.0f") ms · \(signal.word)").font(.footnote.monospacedDigit())
        }
        .accessibilityElement(children: .combine)
    }
}

/// Hold to move the pointer by tilting; the click zones press on touch-down so the click lands
/// where the pointer was before the thumb jolted the phone.
private struct AirPad: View {
    let session: AirSession
    let link: AirLink
    @Environment(\.air) private var air
    @State private var holding = false

    var body: some View {
        VStack(spacing: 12) {
            RoundedRectangle(cornerRadius: 28)
                // Neutral at rest; aqua only while the cursor is live.
                .fill(holding ? air.tertiaryContainer : air.surfaceContainerLow)
                .overlay(
                    Text(holding ? "Moving" : "Hold to move")
                        .foregroundStyle(holding ? air.onTertiaryContainer : air.onSurfaceVariant)
                )
                .animation(.easeInOut(duration: 0.15), value: holding)
                .accessibilityLabel("Move pad. Hold to move the pointer by tilting the phone.")
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { _ in
                            if !holding {
                                holding = true
                                session.motion.setClutch(true)
                            }
                        }
                        .onEnded { _ in
                            holding = false
                            session.motion.setClutch(false)
                        }
                )
            HStack(spacing: 12) {
                ClickZone(title: "Left click", button: .left, link: link)
                ClickZone(title: "Right click", button: .right, link: link)
            }
            .frame(height: 96)
        }
    }
}

private struct ClickZone: View {
    let title: String
    let button: MouseButton
    let link: AirLink
    @Environment(\.air) private var air
    @State private var down = false

    var body: some View {
        RoundedRectangle(cornerRadius: 20)
            .fill(down ? air.surfaceContainerHighest : air.surfaceContainerHigh)
            .overlay(Text(title))
            .accessibilityLabel(title)
            .accessibilityAddTraits(.isButton)
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        guard !down else { return }
                        down = true
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        link.press(button: button, timestampNs: sensorNowNs())
                    }
                    .onEnded { _ in
                        down = false
                        link.release(button: button)
                    }
            )
    }
}

/// One-finger move and tap to click; the strip on the right scrolls.
private struct Touchpad: View {
    let link: AirLink
    @Environment(\.air) private var air
    @State private var last: CGSize = .zero
    @State private var lastScroll: CGFloat = 0

    var body: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 24)
                .fill(air.surfaceContainerLow)
                .accessibilityLabel("Touchpad")
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            let dx = value.translation.width - last.width
                            let dy = value.translation.height - last.height
                            last = value.translation
                            link.touchMove(dx: Float(dx * 2), dy: Float(dy * 2))
                        }
                        .onEnded { value in
                            last = .zero
                            if hypot(value.translation.width, value.translation.height) < 4 {
                                link.press(button: .left, timestampNs: sensorNowNs())
                                link.release(button: .left)
                            }
                        }
                )
            RoundedRectangle(cornerRadius: 16)
                .fill(air.surfaceContainerHigh)
                .frame(width: 56)
                .accessibilityLabel("Scroll strip")
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            let dy = value.translation.height - lastScroll
                            lastScroll = value.translation.height
                            link.scroll(dx: 0, dy: Float(dy * 4))
                        }
                        .onEnded { _ in lastScroll = 0 }
                )
        }
    }
}

/// USB HID usages, as the Android app and the companion use.
private enum Usage {
    static let enter: UInt8 = 0x28, escape: UInt8 = 0x29, backspace: UInt8 = 0x2A, tab: UInt8 = 0x2B
    static let right: UInt8 = 0x4F, left: UInt8 = 0x50, down: UInt8 = 0x51, up: UInt8 = 0x52
}

private func tap(_ link: AirLink, _ usage: UInt8) {
    link.key(usage: usage, pressed: true)
    link.key(usage: usage, pressed: false)
}

/// The field mirrors what was sent: edits send backspaces and the changed tail. Never stored.
private struct Keys: View {
    let link: AirLink
    @State private var text = ""
    @State private var sent = ""

    var body: some View {
        VStack(spacing: 12) {
            TextField("Type here", text: $text, axis: .vertical)
                .textFieldStyle(.roundedBorder)
                .autocorrectionDisabled(false)
                .onChange(of: text) { _, now in
                    let edit = diffText(sent: sent, now: now)
                    for _ in 0..<edit.backspaces { tap(link, Usage.backspace) }
                    if !edit.insert.isEmpty { link.typeText(text: edit.insert) }
                    sent = now
                }
            HStack {
                KeyButton("Esc") { tap(link, Usage.escape) }
                KeyButton("Tab") { tap(link, Usage.tab) }
                KeyButton("⌫") { tap(link, Usage.backspace) }
                KeyButton("Enter") { tap(link, Usage.enter) }
            }
            HStack {
                KeyButton("←") { tap(link, Usage.left) }
                KeyButton("↑") { tap(link, Usage.up) }
                KeyButton("↓") { tap(link, Usage.down) }
                KeyButton("→") { tap(link, Usage.right) }
            }
            Spacer()
        }
    }
}

private struct KeyButton: View {
    let label: String
    let action: () -> Void

    init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }

    var body: some View {
        Button(label, action: action).buttonStyle(.bordered).frame(maxWidth: .infinity)
    }
}

private struct Media: View {
    let link: AirLink

    var body: some View {
        let rows: [[(String, String, UInt16)]] = [
            [("🔉", "Volume down", 0xEA), ("🔇", "Mute", 0xE2), ("🔊", "Volume up", 0xE9)],
            [("⏮", "Previous", 0xB6), ("⏯", "Play or pause", 0xCD), ("⏭", "Next", 0xB5)],
        ]
        VStack(spacing: 16) {
            ForEach(rows.indices, id: \.self) { row in
                HStack(spacing: 12) {
                    ForEach(rows[row], id: \.1) { label, description, usage in
                        Button(label) {
                            link.consumer(usage: usage, pressed: true)
                            link.consumer(usage: usage, pressed: false)
                        }
                        .font(.title)
                        .buttonStyle(.bordered)
                        .frame(maxWidth: .infinity, minHeight: 72)
                        .accessibilityLabel(description)
                    }
                }
            }
            Spacer()
        }
    }
}

/// Presentation mode (Pro): slides, spotlight and a talk timer; otherwise the offer.
private struct Present: View {
    let link: AirLink
    let store: Store
    @Environment(\.air) private var air
    @State private var spotlight = false
    @State private var minutes = 20
    @State private var timer = TalkTimer(duration: 20 * 60)
    @State private var now = ProcessInfo.processInfo.systemUptime
    private let tick = Timer.publish(every: 0.25, on: .main, in: .common).autoconnect()

    var body: some View {
        if store.access.unlocked {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if case let .trial(days) = store.access {
                        Text("Pro trial: \(days) days left")
                            .font(.footnote)
                            .foregroundStyle(air.onPrimaryContainer)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(air.primaryContainer, in: Capsule())
                    }
                    HStack(spacing: 12) {
                        Button("Previous") { tap(link, Usage.left) }
                            .frame(maxWidth: .infinity, minHeight: 96).buttonStyle(.bordered)
                        Button("Next") { tap(link, Usage.right) }
                            .frame(maxWidth: .infinity, minHeight: 96).buttonStyle(.borderedProminent)
                    }
                    Toggle("Spotlight on the computer", isOn: $spotlight)
                        .onChange(of: spotlight) { _, on in link.spotlight(on: on) }
                    Text("Talk timer").font(.headline)
                    Text(formatClock(timer.remaining(now: now))).font(.system(size: 48, weight: .medium).monospacedDigit())
                    if !timer.running {
                        Picker("Minutes", selection: $minutes) {
                            ForEach([5, 10, 20, 30, 45], id: \.self) { Text("\($0)").tag($0) }
                        }
                        .pickerStyle(.segmented)
                        .onChange(of: minutes) { _, m in timer = TalkTimer(duration: TimeInterval(m * 60)) }
                    }
                    HStack {
                        Button(timer.running ? "Pause" : "Start") {
                            now = ProcessInfo.processInfo.systemUptime
                            if timer.running { timer.pause(now: now) } else { timer.start(now: now) }
                        }
                        .buttonStyle(.borderedProminent)
                        Button("Reset") { timer = TalkTimer(duration: TimeInterval(minutes * 60)) }
                    }
                }
            }
            .onReceive(tick) { _ in
                now = ProcessInfo.processInfo.systemUptime
                if let alert = timer.poll(now: now) {
                    // Silent haptics: no sound reaches the audience.
                    UINotificationFeedbackGenerator().notificationOccurred(alert == .timeUp ? .error : .warning)
                }
            }
        } else {
            Paywall(store: store)
        }
    }
}

private struct Paywall: View {
    let store: Store

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("AirGlide Pro").font(.title2.bold())
            Text("Presentation mode: turn slides, show a spotlight on the computer and keep time with a silent talk timer.")
            Text("One purchase, yours to keep. No subscription, no ads. Everything else stays free.")
                .font(.footnote)
            if store.access == .trialAvailable {
                Button("Try free for 7 days") { Task { await store.startTrial() } }
                    .buttonStyle(.borderedProminent)
            } else if store.access == .expired {
                Text("Your free trial has ended.").font(.footnote)
            }
            Button(store.price.map { "Buy Pro for \($0)" } ?? "The App Store is not available") {
                Task { await store.buy() }
            }
            .buttonStyle(.bordered)
            .disabled(store.price == nil)
            Button("Restore purchases") { Task { await store.restore() } }
            Spacer()
        }
    }
}

/// QR scanning with VisionKit; the app only receives the decoded text and parses it strictly.
struct Scanner: UIViewControllerRepresentable {
    let found: (String) -> Void

    static var available: Bool {
        DataScannerViewController.isSupported && DataScannerViewController.isAvailable
    }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let found: (String) -> Void
        private var done = false

        init(found: @escaping (String) -> Void) {
            self.found = found
        }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for case let .barcode(code) in items {
                guard !done, let text = code.payloadStringValue else { continue }
                done = true
                scanner.stopScanning()
                found(text)
            }
        }
    }
}
