#if KHOR_REMOTE_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
private func eventually(_ ready: () -> Bool) async throws {
    for _ in 0..<240 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

@MainActor
func runRemoteTests(controller: TerminalController, transport: RemoteTransport) async {
    let root = URL.documentsDirectory
    let session = controller.session
    let result = root.appendingPathComponent("remote-result")
    var step = "authentication"
    do {
        try await eventually { session.state == .ready(.control) }
        guard let first = session.binding else { throw TerminalError.disconnected }
        step = "submit"
        // The echo of the command cannot itself satisfy the output assertion.
        let command = "printf X >> side-effect; printf 'MOBILE_%s\\n' READY\r"
        try session.send(Data(command.utf8), for: first)
        step = "PTY output"
        try await eventually {
            controller.refresh()
            return controller.canvas.viewport?.cells.map(\.text).joined().contains("MOBILE_READY") == true
        }
        step = "file"
        let a = try await transport.readFile(offset: 0, for: first)
        guard !a.eof, a.bytes.count == 16384 else { throw TerminalError.invalidFrame }
        step = "suspend"
        session.setActive(false)
        guard controller.canvas.viewport == nil, controller.input.text.isEmpty else { throw TerminalError.invalidFrame }
        try await Task.sleep(for: .milliseconds(100))
        session.setActive(true)
        step = "resume"
        try await eventually { session.state == .ready(.control) }
        guard let second = session.binding, second != first, second.authority == first.authority
        else { throw TerminalError.staleBinding }
        guard (try? await transport.readFile(offset: 0, for: first)) == nil,
              (try? session.send(Data([65]), for: first)) == nil else { throw TerminalError.staleBinding }
        step = "continued file"
        let b = try await transport.readFile(offset: UInt64(a.bytes.count), for: second)
        guard b.eof, a.revision == b.revision, a.length == 20480,
              a.bytes + b.bytes == (0..<20480).map({ UInt8(truncatingIfNeeded: $0) })
        else { throw TerminalError.invalidFrame }
        step = "network callback"
        transport.pathChanged()
        try await eventually { session.state == .ready(.control) && session.binding != second }
        guard let latest = session.binding else { throw TerminalError.disconnected }
        step = "fresh output"
        try session.send(Data("printf 'AFTER_%s\\n' RESUME\r".utf8), for: latest)
        try await eventually {
            controller.refresh()
            return controller.canvas.viewport?.cells.map(\.text).joined().contains("AFTER_RESUME") == true
        }
        let view = controller.view!
        view.layoutIfNeeded()
        controller.canvas.layer.displayIfNeeded()
        let image = UIGraphicsImageRenderer(bounds: view.bounds).pngData { renderer in
            view.layer.render(in: renderer.cgContext)
        }
        try image.write(to: root.appendingPathComponent("remote.png"), options: .atomic)
        step = "revocation"
        try Data().write(to: root.appendingPathComponent("revoke"), options: .atomic)
        try await eventually { session.state == .detached }
        guard session.binding == nil, controller.canvas.viewport == nil,
              (try? session.send(Data([65]), for: latest)) == nil else { throw TerminalError.staleBinding }
        step = "delay, unknown, reconnect and revoke controls"
        try await runLifecycleFlowControls()
        try await runInputFlowControls()
        try await runRecoveryControls()
        step = "slow input queue and echo controls"
        try await runSlowInputControls()
        step = "interrupted input queue controls"
        try await runInputInterruptionControls()
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        // Keep only the stage in artifacts. Never emit identities or payloads.
        try? Data(("FAIL " + step).utf8).write(to: result, options: .atomic)
    }
}
/// Fault injection is separate from the real PTY and file assertions above.
/// One bounded fixture can exercise timing that would otherwise require NFS.
private actor DelayedReceipts: RemoteOperations {
    private var opens = 0
    private var route: UInt64 = 1
    private(set) var writes = 0
    private(set) var checks = 0
    private(set) var reconnects = 0
    private var unavailable = false
    private var revoked = false
    private var manual = false

    func interrupt() { unavailable = true }
    func restore() { unavailable = false }
    func revoke() { revoked = true }
    func resolve() { manual = true }

    func open() throws -> (UInt64, UInt64, Bool) {
        opens += 1
        if opens == 1 { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REJECTED)) }
        return (1, route, true)
    }
    func suspend() {}
    func reconnect() throws -> (UInt64, Bool) {
        reconnects += 1
        if unavailable { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_UNAVAILABLE)) }
        route += 1
        return (route, true)
    }
    func checkReceipt() -> Bool {
        checks += 1
        return writes == 1 ? checks >= 3 : manual
    }
    func type(_ bytes: Data, on expected: UInt64) -> Bool {
        writes += 1
        return false
    }
    func read(_ cursor: UInt64, on expected: UInt64) throws -> TerminalOutput {
        if revoked { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REVOKED)) }
        if unavailable { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_UNAVAILABLE)) }
        let bytes = cursor == 0 ? Array("history".utf8) : []
        return TerminalOutput(start: cursor, next: cursor + UInt64(bytes.count),
                              bytes: bytes, gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

@MainActor
private func runRecoveryControls() async throws {
#if KHOR_DEVICE_QA
    try DeviceQA.checkSchemaAndRotation()
#endif
    let backend = DelayedReceipts()
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    controller.onRetry = { [weak link] in link?.retry() }
    link.onStatus = { [weak controller] state in controller?.displayStatus(state) }
    link.start(session, watchPath: false)
    defer { link.stop() }
    try await eventually { link.status == .refused }
    guard session.binding == nil else { throw TerminalError.staleBinding }
    link.retry()
    try await eventually { link.status == .ready }
    guard let original = session.binding else { throw TerminalError.disconnected }
    try session.send(Data([65]), for: original)
    try await eventually { link.status == .verifying }
    try await eventually { link.status == .ready }
    guard await backend.writes == 1, await backend.checks == 3,
          await backend.reconnects == 0, session.binding == original else { throw TerminalError.staleBinding }
    try session.send(Data([66]), for: original)
    try await eventually { link.status == .unknown }
    guard await backend.checks == 8, await backend.writes == 2, session.state == .ready(.observe),
          (try? session.send(Data([67]), for: original)) == nil else { throw TerminalError.staleBinding }
    await backend.resolve()
    link.retry()
    try await eventually { link.status == .ready && session.state == .ready(.control) }
    controller.refresh()
    await backend.interrupt()
    try await eventually { link.status == .unavailable && session.state == .reconnecting }
    for _ in 0..<70 {
        if await backend.reconnects == 3 { break }
        try await Task.sleep(for: .milliseconds(40))
    }
    guard await backend.reconnects == 3, session.binding != nil,
          controller.canvas.viewport?.cells.map(\.text).joined().contains("history") == true
    else { throw TerminalError.disconnected }
    let recovering = session.binding
    link.pathChanged()
    link.pathChanged()
    guard session.binding == recovering else { throw TerminalError.staleBinding }
    await backend.restore()
    // A Wi-Fi/cellular path change must recover an exhausted retry budget
    // without asking the user to retry or sending either input again.
    link.pathChanged()
    try await eventually { link.status == .ready }
    guard session.binding != original, await backend.writes == 2,
          (try? session.send(Data([67]), for: original)) == nil else { throw TerminalError.staleBinding }
    await backend.revoke()
    try await eventually { link.status == .revoked }
    guard session.binding == nil, controller.canvas.viewport == nil, await backend.writes == 2
    else { throw TerminalError.staleBinding }
}

private actor InputFlowProbe: RemoteOperations {
    private(set) var events: [String] = []
    private(set) var payloads: [Data] = []
    func open() -> (UInt64, UInt64, Bool) { (1, 1, true) }
    func suspend() {}
    func reconnect() -> (UInt64, Bool) { (2, true) }
    func checkReceipt() -> Bool { true }
    func type(_ bytes: Data, on expected: UInt64) -> Bool {
        events.append("write"); payloads.append(bytes); return true
    }
    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        events.append("read")
        return TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

@MainActor
private func runInputFlowControls() async throws {
    let backend = InputFlowProbe()
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    link.start(session, watchPath: false)
    defer { link.stop() }
    try await eventually { session.state == .ready(.control) }
    guard let binding = session.binding else { throw TerminalError.disconnected }
    // Controls are command boundaries and must never coalesce. Queue the whole
    // burst without yielding MainActor; the old drain-first loop starves reads.
    for _ in 0..<16 { try session.send(Data([13]), for: binding) }
    for _ in 0..<240 {
        if await backend.payloads.count == 16 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    let events = await backend.events
    var consecutive = 0
    for event in events {
        if event == "write" { consecutive += 1; guard consecutive <= 8 else { throw TerminalError.invalidFrame } }
        else { consecutive = 0 }
    }
    guard await backend.payloads == Array(repeating: Data([13]), count: 16) else { throw TerminalError.invalidFrame }
    let before = await backend.payloads.count
    // These are all pending on this MainActor turn; control bytes separate
    // commands. Invalid UTF-8 and multi-byte text are not byte-truncated.
    let chunks = [Data("你".utf8), Data("好".utf8), Data([13]), Data([27,91,65]), Data("a".utf8), Data("b".utf8)]
    for bytes in chunks { try session.send(bytes, for: binding) }
    for _ in 0..<240 {
        if await backend.payloads.count >= before + 4 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    let combined = await backend.payloads
    guard Array(combined.dropFirst(before)) == [Data("你好".utf8), Data([13]), Data([27,91,65]), Data("ab".utf8)] else { throw TerminalError.invalidFrame }
    guard !RemoteTransport.mergeable(Data([0xff])), !RemoteTransport.mergeable(Data([127])),
          !RemoteTransport.mergeable(Data("x\ny".utf8)), RemoteTransport.mergeable(Data("中文".utf8)) else { throw TerminalError.invalidFrame }
    for text in ["\u{200D}", "\u{2028}", "\u{2029}"] {
        guard !RemoteTransport.mergeable(Data(text.utf8)) else { throw TerminalError.invalidFrame }
    }
    let sizeStart = await backend.payloads.count
    for _ in 0..<2 { try session.send(Data(repeating: 65, count: 700), for: binding) }
    for _ in 0..<240 {
        if await backend.payloads.count >= sizeStart + 2 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    let sizes = await backend.payloads
    guard Array(sizes.dropFirst(sizeStart)).map(\.count) == [700, 700] else { throw TerminalError.invalidFrame }
    // Capacity stays 32 original events even though dequeue will coalesce them.
    for _ in 0..<32 { try session.send(Data([65]), for: binding) }
    guard (try? session.send(Data([66]), for: binding)) == nil else { throw TerminalError.invalidFrame }
}

/// Deterministic cross-actor completion gates: mutate lifecycle on MainActor
/// before the actor call returns, so no timing/sleep race selects the result.
private actor LifecycleFlowProbe: RemoteOperations {
    private var receiptGate: (@MainActor @Sendable () -> Void)?
    private var readGate: (@MainActor @Sendable () -> Void)?
    private(set) var reads = 0
    private(set) var readsAtReceipt = 0
    func gateReceipt(_ action: @escaping @MainActor @Sendable () -> Void) { receiptGate = action }
    func gateRead(_ action: @escaping @MainActor @Sendable () -> Void) { readGate = action }
    func open() -> (UInt64, UInt64, Bool) { (1, 1, true) }
    func suspend() {}
    func reconnect() -> (UInt64, Bool) { (2, true) }
    func type(_ bytes: Data, on expected: UInt64) -> Bool { false }
    func checkReceipt() -> Bool {
        if let action = receiptGate {
            readsAtReceipt = reads
            receiptGate = nil
            DispatchQueue.main.sync { MainActor.assumeIsolated { action() } }
        }
        return true
    }
    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        reads += 1
        if let action = readGate {
            readGate = nil
            DispatchQueue.main.sync { MainActor.assumeIsolated { action() } }
            return TerminalOutput(start: cursor, next: cursor + 5, bytes: Array("STALE".utf8), gap: false, exited: false)
        }
        return TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

@MainActor
private func runLifecycleFlowControls() async throws {
    for revoke in [false, true] {
        let backend = LifecycleFlowProbe()
        let link = RemoteTransport(client: backend)
        let session = try TerminalSession(transport: link)
        link.start(session, watchPath: false)
        try await eventually { session.state == .ready(.control) }
        guard let current = session.binding else { throw TerminalError.disconnected }
        await backend.gateReceipt {
            if revoke { session.revoke(current) } else { session.setActive(false) }
        }
        try session.send(Data([65]), for: current)
        try await eventually { revoke ? session.binding == nil : session.state == .suspended }
        // Wait for the gated completion and possible erroneous follow-on Read.
        try await Task.sleep(for: .milliseconds(100))
        let finalReads = await backend.reads
        let gatedReads = await backend.readsAtReceipt
        guard finalReads == gatedReads else { link.stop(); throw TerminalError.invalidFrame }
        link.stop()
    }
    let backend = LifecycleFlowProbe()
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    link.start(session, watchPath: false)
    defer { link.stop() }
    try await eventually { session.state == .ready(.control) }
    guard let old = session.binding else { throw TerminalError.disconnected }
    await backend.gateRead { session.setActive(false) }
    try await eventually { session.state == .suspended }
    try await Task.sleep(for: .milliseconds(100))
    guard session.binding != old, controller.canvas.viewport == nil else { throw TerminalError.invalidFrame }
}
#endif
