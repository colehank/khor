#if KHOR_REMOTE_TEST && targetEnvironment(simulator)
import UIKit

private final class InputCompletionGate: @unchecked Sendable {
    private let gate = DispatchSemaphore(value: 0)
    func release() { gate.signal() }
    func wait() -> Bool { gate.wait(timeout: .now() + .seconds(2)) == .success }
}

/// A controlled blocking actor, not a network/PTY/physical-keyboard result.
/// Production TerminalSession, terminal engine, input view and pump are unchanged.
private actor SlowInputProbe: RemoteOperations {
    private var firstAction: (@MainActor @Sendable () -> Void)?
    private let completion = InputCompletionGate()
    private(set) var payloads: [Data] = []
    private(set) var events: [String] = []
    private(set) var expired = false
    func gateFirst(_ action: @escaping @MainActor @Sendable () -> Void) { firstAction = action }
    func open() -> (UInt64, UInt64, Bool) { (1, 1, true) }
    func suspend() {}
    func reconnect() -> (UInt64, Bool) { (2, true) }
    func type(_ bytes: Data, on expected: UInt64) -> Bool {
        payloads.append(bytes); events.append("write")
        guard let action = firstAction else { return true }
        firstAction = nil
        DispatchQueue.main.sync { MainActor.assumeIsolated { action() } }
        // Complete on an independent queue while this actor's real synchronous
        // operation is blocked. No extra wait is introduced into product code.
        let completion = completion
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + .milliseconds(80)) {
            completion.release()
        }
        expired = !completion.wait()
        return false // One unknown receipt, reconciled once below.
    }
    func checkReceipt() -> Bool { events.append("receipt"); return true }
    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        events.append("read")
        return TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

@MainActor
private final class InputProbeState {
    var admitted = true
    var preserved = false
    var feedback = false
    var terminalPreserved = false
}

private struct SlowInputCheck: Codable {
    let name: String
    let passed: Bool
    var native_error = false
    var payload_order_preserved: Bool?
    var queued_text_coalesced: Bool?
    var read_before_next_batch: Bool?
    var fast_write_budget_preserved: Bool?
    var accepted_prefix_preserved: Bool?
    var original_binding_preserved: Bool?
    var rejected_edit_visible: Bool?
    var terminal_view_preserved: Bool?
    var next_edit_accepted_without_replay: Bool?
    var following_return_blocked: Bool?
    var notice_until_acknowledged: Bool?
    var acknowledgement_sent_no_bytes: Bool?
    var correction_epoch_scoped: Bool?
    var remote_status_preserved: Bool?
    var dismissal_did_not_acknowledge: Bool?
    var bracketed_paste_preserved: Bool?
    var oversized_edit_latched: Bool?
}

@MainActor
private func waitReady(_ session: TerminalSession) async throws -> TerminalBinding {
    for _ in 0..<240 {
        if session.state == .ready(.control), let binding = session.binding { return binding }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

@MainActor
private func waitBytes(_ backend: SlowInputProbe, _ count: Int) async throws {
    for _ in 0..<240 {
        if await backend.payloads.reduce(0, { $0 + $1.count }) >= count { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

@MainActor
private func labelContains(_ view: UIView, _ needle: String) -> Bool {
    if let label = view as? UILabel, label.text?.contains(needle) == true { return true }
    return view.subviews.contains { labelContains($0, needle) }
}

@MainActor
private func buttonTitled(_ view: UIView, _ title: String) -> UIButton? {
    if let button = view as? UIButton, button.title(for: .normal) == title { return button }
    for child in view.subviews { if let button = buttonTitled(child, title) { return button } }
    return nil
}

@MainActor
private final class FullInputTransport: TerminalTransport {
    func enqueue(_ write: TerminalWrite, for binding: TerminalBinding) throws { throw TerminalError.inputQueueFull }
    func disconnect(_ binding: TerminalBinding) {}
    func revalidate(_ binding: TerminalBinding) {}
}

@MainActor
private func checkCorrectionScope() throws -> Bool {
    let session = try TerminalSession(transport: FullInputTransport())
    let first = try session.attach(authority: 7, access: .control)
    guard (try? session.send(Data([65]), for: first)) == nil,
          let old = session.inputCorrection else { return false }
    session.revalidate()
    guard let recovered = session.binding, let carried = session.inputCorrection,
          recovered != first, carried.binding == recovered, carried.epoch == old.epoch,
          (try? session.acknowledgeInputLoss(old)) == nil else { return false }
    try session.finishReconnect(recovered, access: .control)
    try session.acknowledgeInputLoss(carried)
    guard (try? session.send(Data([66]), for: recovered)) == nil,
          let next = session.inputCorrection, next.epoch != old.epoch,
          (try? session.acknowledgeInputLoss(carried)) == nil, session.inputCorrection == next else { return false }
    session.setActive(false)
    session.setActive(true)
    guard let foreground = session.binding, let retained = session.inputCorrection,
          retained.binding == foreground, retained.epoch == next.epoch else { return false }
    try session.finishReconnect(foreground, access: .control)
    guard (try? session.acknowledgeInputLoss(next)) == nil, session.inputCorrection == retained else { return false }
    _ = try session.attach(authority: 8, access: .control)
    return session.inputCorrection == nil && (try? session.acknowledgeInputLoss(retained)) == nil
}

@MainActor
private func blockedNoopCoalescing() async throws -> SlowInputCheck {
    let backend = SlowInputProbe(); let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    let state = InputProbeState()
    let chunks = [Data("你".utf8), Data("好".utf8), Data([13]), Data("a".utf8), Data("b".utf8),
                  Data([127]), Data([21]), Data([27,91,65]), Data([27,91,68])]
    let expected = [Data([90]), Data("你好".utf8), Data([13]), Data("ab".utf8),
                    Data([127]), Data([21]), Data([27,91,65]), Data([27,91,68])]
    await backend.gateFirst {
        do {
            for bytes in chunks {
                try session.send(bytes, for: binding)
                // Actual core feed with no terminal reply, then a local resize.
                // Neither has a corresponding action in the current wire protocol.
                try session.receive(Data([0]), for: binding)
                try session.resize(columns: 80, lines: 24, for: binding)
            }
        } catch { state.admitted = false }
    }
    try session.send(Data([90]), for: binding)
    try await waitBytes(backend, expected.reduce(0) { $0 + $1.count })
    let actual = await backend.payloads
    let events = await backend.events
    let writes = events.indices.filter { events[$0] == "write" }
    let timelyRead = writes.count > 1 && events[(writes[0]+1)..<writes[1]].contains("read")
    let ordered = actual.reduce(Data(), +) == expected.reduce(Data(), +)
    let grouped = actual == expected
    let expired = await backend.expired
    let fast = !RemoteTransport.needsRead(after: 0, elapsed: .seconds(1))
        && !RemoteTransport.needsRead(after: 1, elapsed: .milliseconds(39))
        && !RemoteTransport.needsRead(after: 7, elapsed: .zero)
        && RemoteTransport.needsRead(after: 8, elapsed: .zero)
        && RemoteTransport.needsRead(after: 1, elapsed: .milliseconds(40))
    let passed = state.admitted && ordered && grouped && timelyRead && fast && !expired
    return SlowInputCheck(name: "blocked_confirmation_noop_boundaries", passed: passed,
        payload_order_preserved: ordered, queued_text_coalesced: grouped, read_before_next_batch: timelyRead,
        fast_write_budget_preserved: fast)
}

@MainActor
private func blockedCapacityPrefix() async throws -> SlowInputCheck {
    let backend = SlowInputProbe(); let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    let state = InputProbeState()
    try session.receive(Data("QUEUE_VIEW".utf8), for: binding)
    controller.refresh()
    // Exactly32 accepted commits: a maximum paste, one committed IME value,
    // then30 keys. Event/byte limits are not enlarged for this control.
    let chunks = [Data(repeating: 65, count: 1024), Data("中文".utf8)] + Array(repeating: Data([97]), count: 30)
    let expected = Data([90]) + chunks.reduce(Data(), +)
    await backend.gateFirst {
        do { for bytes in chunks { try session.send(bytes, for: binding) } }
        catch { state.admitted = false }
        controller.input.text = "B"
        controller.input.textViewDidChange(controller.input)
        state.preserved = session.binding == binding && session.state == .ready(.control)
        // A subsequent ready notification must not silently erase the notice.
        controller.displayStatus(.ready)
        state.feedback = labelContains(controller.view, "这一笔")
        state.terminalPreserved = controller.canvas.viewport?.cells.map(\.text).joined().contains("QUEUE_VIEW") == true
    }
    try session.send(Data([90]), for: binding)
    // A lost binding is already the failure: do not wait/retry another write.
    for _ in 0..<240 {
        if state.preserved || !state.admitted || session.binding != binding { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    if state.preserved { try await waitBytes(backend, expected.count) }
    let actual = await backend.payloads.reduce(Data(), +)
    let prefix = actual == expected
    var nextAccepted = false
    if state.preserved && prefix {
        guard let acknowledge = buttonTitled(controller.view, "我来检查修正"), !acknowledge.isHidden else { throw TerminalError.invalidFrame }
        acknowledge.sendActions(for: .touchUpInside)
        guard session.inputCorrection == nil else { throw TerminalError.invalidFrame }
        // A new user edit, not a retry of rejected B. The staged CPU queue
        // must contain neither B nor an old accepted edit on this next send.
        controller.input.text = "C"
        controller.input.textViewDidChange(controller.input)
        try await waitBytes(backend, expected.count + 1)
        let final = await backend.payloads.reduce(Data(), +)
        nextAccepted = final == expected + Data([67]) && !labelContains(controller.view, "这一笔")
    }
    return SlowInputCheck(name: "full_queue_preserves_accepted_prefix",
        passed: state.admitted && state.preserved && prefix && state.feedback && state.terminalPreserved && nextAccepted,
        accepted_prefix_preserved: prefix, original_binding_preserved: state.preserved, rejected_edit_visible: state.feedback,
        terminal_view_preserved: state.terminalPreserved, next_edit_accepted_without_replay: nextAccepted)
}

@MainActor
private func blockedFollowingReturn() async throws -> SlowInputCheck {
    let backend = SlowInputProbe(); let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    link.onStatus = { [weak controller] status in controller?.displayStatus(status) }
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    let state = InputProbeState()
    let expected = Data([90]) + Data(repeating: 97, count: 32)
    try session.receive(Data("\u{1b}[?2004h".utf8), for: binding)
    controller.refresh()
    guard controller.input.bracketedPaste else { throw TerminalError.invalidFrame }
    await backend.gateFirst {
        do { for _ in 0..<32 { try session.send(Data([97]), for: binding) } }
        catch { state.admitted = false }
        controller.input.text = "B"
        controller.input.textViewDidChange(controller.input)
    }
    try session.send(Data([90]), for: binding)
    try await waitBytes(backend, expected.count)
    let prefix = await backend.payloads.reduce(Data(), +) == expected
    let before = await backend.events.filter { $0 == "read" }.count
    // The accepted prefix has drained, so there is capacity again. Ordinary
    // Return must still be blocked: a missing middle edit is not repaired by
    // admitting the next key. No test retries the rejected edit B.
    let beforeDismissal = session.inputCorrection
    controller.input.resignFirstResponder()
    let dismissalPreserved = beforeDismissal != nil && session.inputCorrection == beforeDismissal
    controller.input.text = "\n"
    controller.input.textViewDidChange(controller.input)
    controller.input.deleteBackward()
    controller.input.text = "中文"
    controller.input.textViewDidChange(controller.input)
    let pasteBlocked = (try? session.send(Data(repeating: 65, count: 1024), for: binding)) == nil
    for _ in 0..<240 {
        if await backend.events.filter({ $0 == "read" }).count >= before + 2 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    guard await backend.events.filter({ $0 == "read" }).count >= before + 2 else { throw TerminalError.disconnected }
    let blocked = await backend.payloads.reduce(Data(), +) == expected
    let notice = labelContains(controller.view, "这一笔")
    let preserved = session.binding == binding && session.state == .ready(.control)
    guard let correction = session.inputCorrection,
          let acknowledge = buttonTitled(controller.view, "我来检查修正"), !acknowledge.isHidden else { throw TerminalError.invalidFrame }
    // A changed remote status takes precedence and cannot be used as a local
    // acknowledgement. This does not simulate a successful remote recovery.
    var remotePreserved = true
    for (status, label) in [(RemoteStatus.unknown, "输入结果待核实"), (.unavailable, "连接暂不可用"),
                            (.revoked, "终端授权已失效")] {
        controller.displayStatus(status)
        acknowledge.sendActions(for: .touchUpInside)
        remotePreserved = remotePreserved && session.inputCorrection == correction
            && labelContains(controller.view, label) && buttonTitled(controller.view, "我来检查修正") == nil
    }
    controller.displayStatus(.ready)
    guard let readyAction = buttonTitled(controller.view, "我来检查修正") else { throw TerminalError.invalidFrame }
    readyAction.sendActions(for: .touchUpInside)
    let afterAcknowledgement = await backend.payloads.reduce(Data(), +)
    let noBytes = session.inputCorrection == nil && afterAcknowledgement == expected
    // No general clipboard access: Simulator host synchronization is not an
    // isolation guarantee. Check the actual same-binding core/input modes
    // immediately after acknowledgement, without delivering a new frame.
    let modePreserved = controller.input.bracketedPaste
    let coreMode = try session.frame(for: binding, dark: false).bracketedPaste
    let bracketed = modePreserved && coreMode
    let scoped = try checkCorrectionScope()
    return SlowInputCheck(name: "overload_blocks_following_return",
        passed: state.admitted && prefix && blocked && notice && preserved && noBytes && scoped && remotePreserved && dismissalPreserved && pasteBlocked && bracketed,
        accepted_prefix_preserved: prefix, original_binding_preserved: preserved,
        following_return_blocked: blocked, notice_until_acknowledged: notice,
        acknowledgement_sent_no_bytes: noBytes, correction_epoch_scoped: scoped, remote_status_preserved: remotePreserved,
        dismissal_did_not_acknowledge: dismissalPreserved, bracketed_paste_preserved: bracketed)
}

@MainActor
private func oversizedFollowingReturn() async throws -> SlowInputCheck {
    let backend = SlowInputProbe(); let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    link.onStatus = { [weak controller] status in controller?.displayStatus(status) }
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    controller.input.text = "ACCEPTED"
    controller.input.textViewDidChange(controller.input)
    let expected = Data("ACCEPTED".utf8)
    try await waitBytes(backend, expected.count)
    controller.input.text = String(repeating: "x", count: 1025)
    controller.input.textViewDidChange(controller.input)
    let latched = session.inputCorrection != nil
    let before = await backend.events.filter { $0 == "read" }.count
    controller.input.text = "\n"
    controller.input.textViewDidChange(controller.input)
    for _ in 0..<240 {
        if await backend.events.filter({ $0 == "read" }).count >= before + 2 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    guard await backend.events.filter({ $0 == "read" }).count >= before + 2 else { throw TerminalError.disconnected }
    let actual = await backend.payloads.reduce(Data(), +)
    let prefix = actual.starts(with: expected)
    let blocked = actual == expected
    let notice = labelContains(controller.view, "这一笔")
    let preserved = session.binding == binding && session.state == .ready(.control)
    return SlowInputCheck(name: "oversized_edit_blocks_following_return", passed: latched && prefix && blocked && notice && preserved,
        accepted_prefix_preserved: prefix, original_binding_preserved: preserved, following_return_blocked: blocked,
        notice_until_acknowledged: notice, oversized_edit_latched: latched)
}

@MainActor
func runSlowInputControls() async throws {
    var checks: [SlowInputCheck] = []
    for (name, run) in [("blocked_confirmation_noop_boundaries", blockedNoopCoalescing),
                        ("full_queue_preserves_accepted_prefix", blockedCapacityPrefix),
                        ("overload_blocks_following_return", blockedFollowingReturn),
                        ("oversized_edit_blocks_following_return", oversizedFollowingReturn)] {
        do { checks.append(try await run()) }
        catch { checks.append(SlowInputCheck(name: name, passed: false, native_error: true)) }
    }
    struct Report: Encodable {
        let schema = 1
        let controlled_backend = true
        let real_network = false
        let system_keyboard = false
        let product_session_and_pump = true
        let checks: [SlowInputCheck]
    }
    try JSONEncoder().encode(Report(checks: checks)).write(to: URL.documentsDirectory.appendingPathComponent("slow-input-controls.json"), options: .atomic)
    guard checks.allSatisfy(\.passed) else { throw TerminalError.invalidFrame }
}
#endif
