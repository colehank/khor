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

private final class BatchReceiptState: @unchecked Sendable {
    struct Attempt: Sendable {
        let original: UInt64
        let started: UInt64
        var finished: UInt64 = 0
        var delivered = false
    }
    struct Snapshot: Sendable {
        var original: UInt64 = 0
        var attempts: [Attempt] = []
        var inputs: [Data] = []
        var receipts = 0
        var localShortcuts = 0
        var reads = 0
        var boundedReads = 0
        var receiptFinished = false
    }
    private let lock = NSLock()
    private var value = Snapshot()
    func change(_ body: (inout Snapshot) -> Void) { lock.withLock { body(&value) } }
    func snapshot() -> Snapshot { lock.withLock { value } }
}

/// The same synchronous actor boundary as RemoteClient, not a fake network result.
private actor BatchReceiptProbe: RemoteOperations {
    enum Mode: Sendable { case delayed, noRoomNextDelay, refused(Int32), changed }
    let observed: BatchReceiptState
    private let mode: Mode
    private var action: (@MainActor @Sendable () -> Void)?
    private var original: UInt64?
    init(_ observed: BatchReceiptState, mode: Mode) { self.observed = observed; self.mode = mode }
    func onReceipt(_ action: @escaping @MainActor @Sendable () -> Void) { self.action = action }
    func open() -> (UInt64, UInt64, Bool) { (1, 1, true) }
    func suspend() {}
    func reconnect() -> (UInt64, Bool) { (2, true) }
    func type(_ bytes: Data, on expected: UInt64) -> Bool {
        if observed.snapshot().inputs.isEmpty { original = 17 }
        observed.change { $0.inputs.append(bytes); if $0.original == 0 { $0.original = 17 } }
        return observed.snapshot().inputs.count > 1
    }
    func checkReceipt() throws -> Bool {
        observed.change { $0.receipts += 1 }
        guard let original else { observed.change { $0.localShortcuts += 1 }; return true }
        let index = observed.snapshot().attempts.count
        guard index < 16 else { throw TerminalError.invalidFrame }
        observed.change {
            $0.attempts.append(BatchReceiptState.Attempt(original: original, started: DispatchTime.now().uptimeNanoseconds))
        }
        var confirmed = false
        defer {
            observed.change {
                $0.receiptFinished = true
                $0.attempts[index].finished = DispatchTime.now().uptimeNanoseconds
                $0.attempts[index].delivered = confirmed
            }
        }
        switch mode {
        case .delayed:
            Thread.sleep(forTimeInterval: 1.2)
            confirmed = index >= 3
        case .noRoomNextDelay:
            let delays = [0.1, 0.2, 0.4, 3.46, 0.02]
            Thread.sleep(forTimeInterval: delays[min(index, delays.count - 1)])
        case .refused(let code): throw TerminalError.rejected(code)
        case .changed:
            if let action {
                self.action = nil
                DispatchQueue.main.sync { MainActor.assumeIsolated { action() } }
            }
            Thread.sleep(forTimeInterval: 0.080)
            confirmed = true
        }
        if confirmed { self.original = nil }
        return confirmed
    }

    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        // Model the real client's retained original-number proof for an
        // explicit/freshly authorized lookup, never its pending-zero shortcut.
        if original == nil { original = observed.snapshot().original }
        return try checkReceipt()
    }

    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        observed.change { $0.reads += 1 }
        return TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func read(_ cursor: UInt64, on expected: UInt64, before: ContinuousClock.Instant) -> TerminalOutput {
        observed.change { $0.boundedReads += 1 }
        return read(cursor, on: expected)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

/// Unknown is a real pump result; release only the original receipt after the
/// user explicitly requests reconciliation. No artificial 5 s timeout needed.
private actor DiscardedInputProbe: RemoteOperations {
    private(set) var payloads: [Data] = []
    private(set) var receipts = 0
    private var released = false
    private var firstAction: (@MainActor @Sendable (Bool) -> Void)?
    func gateFirst(_ action: @escaping @MainActor @Sendable (Bool) -> Void) { firstAction = action }
    private var originalBatch: UUID?
    private(set) var sameOriginalBatch = true
    func open() -> (UInt64, UInt64, Bool) { (1, 1, true) }
    func suspend() {}
    func reconnect() -> (UInt64, Bool) { (2, true) }
    func type(_ bytes: Data, on expected: UInt64) -> Bool {
        payloads.append(bytes)
        if let action = firstAction {
            firstAction = nil
            let prefixReceived = payloads == [Data([65])]
            // The actual synchronous Input call cannot return until the
            // MainActor has observed the original A and queued its suffix.
            DispatchQueue.main.sync { MainActor.assumeIsolated { action(prefixReceived) } }
        }
        return payloads.count > 1
    }
    func type(_ bytes: Data, on expected: UInt64, batch: UUID, before: ContinuousClock.Instant) -> Bool {
        if payloads.isEmpty { originalBatch = batch }
        return type(bytes, on: expected)
    }
    func checkReceipt() -> Bool { receipts += 1; return released }
    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        guard originalBatch == batch else {
            sameOriginalBatch = false
            throw TerminalError.invalidFrame
        }
        return checkReceipt()
    }
    func releaseOriginal() { released = true }
    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() {}
}

@MainActor
private final class DiscardedInputHandshake {
    var held = false
    var admitted = false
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
    var batch_stopped_after_deadline: Bool?
    var late_delivery_did_not_release_queue: Bool?
    var original_input_once: Bool?
    var read_progress_after_deadline: Bool?
    var explicit_refusal_retired: Bool?
    var changed_binding_preserved: Bool?
    var batch_deadline_ms: Int?
    var observed_elapsed_ms: Int?
    var automatic_receipt_calls: Int?
    var completed_receipt_calls: Int?
    var late_original_reply_completed: Bool?
    var original_receipt_number_preserved: Bool?
    var no_overdue_poll_started: Bool?
    var four_checks_completed_before_deadline: Bool?
    var overdue_poll_calls: Int?
    var late_receipt_started_ms: Int?
    var late_receipt_finished_ms: Int?
    var last_receipt_finished_ms: Int?
    var late_reply_did_not_restore_control: Bool?
    var pending_zero_shortcuts: Int?
    var background_reply_did_not_enable: Bool?
    var foreground_rechecked_original: Bool?
    var queued_return_not_replayed: Bool?
    var expired_reconnect_exposes_original_check: Bool?
    var explicit_original_check_confirmed: Bool?
    var no_replay_after_explicit_check: Bool?
    var held_text_before_suffix: Bool?
    var held_return_before_suffix: Bool?
    var held_no_discard_prefix: Bool?
    var coalesced_text_preserved: Bool?
    var original_batch_preserved: Bool?
    var discarded_text_latched: Bool?
    var discarded_return_latched: Bool?
    var no_discard_restores_input: Bool?
    var read_used_remaining_budget: Bool?
    var explicit_receipt_calls: Int?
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
private func batchDeadlineStopsLateReturn() async throws -> SlowInputCheck {
    try await checkBatchDeadline(mode: .delayed, name: "batch_deadline_blocks_late_return", requireLate: true)
}

@MainActor
private func batchSkipsOverduePoll() async throws -> SlowInputCheck {
    try await checkBatchDeadline(mode: .noRoomNextDelay, name: "batch_deadline_skips_overdue_poll", requireLate: false)
}

@MainActor
private func checkBatchDeadline(mode: BatchReceiptProbe.Mode, name: String, requireLate: Bool) async throws -> SlowInputCheck {
    let observed = BatchReceiptState()
    let backend = BatchReceiptProbe(observed, mode: mode)
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    let controller = TerminalController(session: session)
    controller.loadViewIfNeeded()
    link.onStatus = { [weak controller] next in controller?.displayStatus(next) }
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    let began = DispatchTime.now().uptimeNanoseconds
    try session.send(Data([65]), for: binding)
    try session.send(Data([13]), for: binding)
    func elapsed() -> UInt64 { (DispatchTime.now().uptimeNanoseconds - began) / 1_000_000 }
    while elapsed() < 5100 { try await Task.sleep(for: .milliseconds(20)) }
    // Sampling after the original boundary is distinct from the fixed 5000 ms
    // product deadline; record both, never claim this is a physical key time.
    let stopped = link.status == .unknown && session.state == .ready(.observe)
    let reads = observed.snapshot().reads
    while elapsed() < 5800 { try await Task.sleep(for: .milliseconds(20)) }
    let snapshot = observed.snapshot()
    let once = snapshot.inputs.filter { $0 == Data([65]) }.count == 1
    let noReturn = snapshot.inputs == [Data([65])]
    let progress = snapshot.reads > reads
    let deadline = began + 5_000_000_000
    let completed = snapshot.attempts.filter { $0.finished != 0 }
    let late = completed.first { $0.started < deadline && $0.finished > deadline && $0.delivered }
    let original = snapshot.original == 17 && !snapshot.attempts.isEmpty
        && snapshot.attempts.allSatisfy { $0.original == snapshot.original }
    let overdue = snapshot.attempts.filter { $0.started >= deadline }.count
    let fourTimely = completed.filter { $0.finished < deadline }.count == 4
    let remainedStopped = link.status == .unknown && session.state == .ready(.observe)
    let proof = requireLate ? late != nil : (overdue == 0 && fourTimely)
    var reconnectEntry = false
    var explicitConfirmed = false
    var noReplayAfterCheck = false
    var explicitCalls = 0
    if requireLate {
        session.revalidate()
        for _ in 0..<240 {
            if session.state == .ready(.observe) && link.status == .unknown { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        reconnectEntry = session.binding?.authority == binding.authority && session.binding != binding
            && session.state == .ready(.observe) && link.status == .unknown && link.status.canRetry
        if reconnectEntry {
            link.retry()
            for _ in 0..<240 {
                if session.state == .ready(.control) && link.status == .ready { break }
                try await Task.sleep(for: .milliseconds(50))
            }
            let checked = observed.snapshot()
            explicitCalls = checked.attempts.count - snapshot.attempts.count
            explicitConfirmed = session.state == .ready(.control) && link.status == .ready && explicitCalls == 1
                && checked.attempts.last?.original == 17 && checked.attempts.last?.delivered == true
                && (checked.attempts.last?.finished ?? 0) > deadline && checked.localShortcuts == 0
            noReplayAfterCheck = checked.inputs == [Data([65])]
        }
    }
    let followup = requireLate ? reconnectEntry && explicitConfirmed && noReplayAfterCheck : snapshot.boundedReads > 0
    func relative(_ stamp: UInt64?) -> Int? {
        guard let stamp, stamp >= began else { return nil }
        return Int((stamp - began) / 1_000_000)
    }
    return SlowInputCheck(name: name,
        passed: stopped && remainedStopped && noReturn && once && progress && original && proof && overdue == 0 && snapshot.localShortcuts == 0 && followup,
        batch_stopped_after_deadline: stopped, late_delivery_did_not_release_queue: noReturn,
        original_input_once: once, read_progress_after_deadline: progress,
        batch_deadline_ms: 5000, observed_elapsed_ms: Int(elapsed()), automatic_receipt_calls: snapshot.receipts,
        completed_receipt_calls: completed.count, late_original_reply_completed: late != nil,
        original_receipt_number_preserved: original, no_overdue_poll_started: overdue == 0,
        four_checks_completed_before_deadline: fourTimely, overdue_poll_calls: overdue,
        late_receipt_started_ms: relative(late?.started), late_receipt_finished_ms: relative(late?.finished),
        last_receipt_finished_ms: relative(completed.map(\.finished).max()),
        late_reply_did_not_restore_control: remainedStopped, pending_zero_shortcuts: snapshot.localShortcuts,
        expired_reconnect_exposes_original_check: reconnectEntry, explicit_original_check_confirmed: explicitConfirmed,
        no_replay_after_explicit_check: noReplayAfterCheck, read_used_remaining_budget: snapshot.boundedReads > 0,
        explicit_receipt_calls: explicitCalls)
}

@MainActor
private func batchReceiptAuthorityScope() async throws -> SlowInputCheck {
    var denied = true
    for code in [Int32(KHOR_TRANSPORT_REVOKED), Int32(KHOR_TRANSPORT_STALE_TASK)] {
        let observed = BatchReceiptState()
        let backend = BatchReceiptProbe(observed, mode: .refused(code))
        let link = RemoteTransport(client: backend)
        let session = try TerminalSession(transport: link)
        link.start(session, watchPath: false)
        let binding = try await waitReady(session)
        try session.send(Data([65]), for: binding)
        try session.send(Data([13]), for: binding)
        for _ in 0..<240 {
            if observed.snapshot().receiptFinished && session.binding == nil { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        denied = denied && session.binding == nil && session.state == .detached
            && observed.snapshot().inputs == [Data([65])]
        link.stop()
    }
    let observed = BatchReceiptState()
    let backend = BatchReceiptProbe(observed, mode: .changed)
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    await backend.onReceipt { _ = try? session.attach(authority: 2, access: .observe) }
    try session.send(Data([65]), for: binding)
    try session.send(Data([13]), for: binding)
    for _ in 0..<240 {
        if observed.snapshot().receiptFinished { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    try await Task.sleep(for: .milliseconds(100))
    let changed = session.binding?.authority == 2 && session.state == .ready(.observe)
        && observed.snapshot().inputs == [Data([65])]
    return SlowInputCheck(name: "batch_receipt_preserves_authority_scope", passed: denied && changed,
        explicit_refusal_retired: denied, changed_binding_preserved: changed)
}

@MainActor
private func batchReceiptForegroundScope() async throws -> SlowInputCheck {
    let observed = BatchReceiptState()
    let backend = BatchReceiptProbe(observed, mode: .changed)
    let link = RemoteTransport(client: backend)
    let session = try TerminalSession(transport: link)
    link.start(session, watchPath: false)
    defer { link.stop() }
    let binding = try await waitReady(session)
    await backend.onReceipt { session.setActive(false); link.sceneInactive() }
    try session.send(Data([65]), for: binding)
    try session.send(Data([13]), for: binding)
    for _ in 0..<240 {
        if observed.snapshot().receiptFinished { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    let background = observed.snapshot().attempts.count == 1 && observed.snapshot().receiptFinished
        && !session.active && session.state == .suspended && session.binding != binding
        && observed.snapshot().inputs == [Data([65])]
    session.setActive(true)
    link.sceneActive()
    for _ in 0..<240 {
        if session.state == .ready(.control) && observed.snapshot().attempts.count == 2 { break }
        try await Task.sleep(for: .milliseconds(50))
    }
    try await Task.sleep(for: .milliseconds(100))
    let snapshot = observed.snapshot()
    let rechecked = session.active && session.binding?.authority == binding.authority
        && session.binding != binding && session.state == .ready(.control)
        && snapshot.attempts.count == 2 && snapshot.attempts.allSatisfy {
            $0.original == 17 && $0.finished != 0 && $0.delivered
        } && snapshot.localShortcuts == 0
    let noReplay = snapshot.inputs == [Data([65])]
    return SlowInputCheck(name: "batch_receipt_foreground_rechecks_original", passed: background && rechecked && noReplay,
        background_reply_did_not_enable: background, foreground_rechecked_original: rechecked,
        queued_return_not_replayed: noReplay)
}

@MainActor
private func unknownDiscardRequiresCorrection() async throws -> SlowInputCheck {
    var textLatched = false, returnLatched = false, noLossWorks = false
    var heldText = false, heldReturn = false, heldNoLoss = false, coalescedWorks = false
    var originalOnce = true, originalBinding = true, noReplay = true, originalBatch = true
    var nextEdit = true
    var notice = true, acknowledgementQuiet = true, prefix = true, explicitOnly = true
    // Gate the three discard controls after backend acceptance of A. Keep a
    // separate intentional A+b same-turn coalescing control with no lost edit.
    for (suffix, coalesced) in [(Data([98]), false), (Data([13]), false), (Data(), false), (Data([98]), true)] {
        let backend = DiscardedInputProbe()
        let link = RemoteTransport(client: backend)
        let session = try TerminalSession(transport: link)
        let controller = TerminalController(session: session)
        controller.loadViewIfNeeded()
        link.onStatus = { [weak controller] next in controller?.displayStatus(next) }
        link.start(session, watchPath: false)
        defer { link.stop() }
        let binding = try await waitReady(session)
        let handshake = DiscardedInputHandshake()
        if !coalesced {
            await backend.gateFirst { received in
                handshake.held = received && session.binding == binding && session.state == .ready(.control)
                handshake.admitted = suffix.isEmpty || (try? session.send(suffix, for: binding)) != nil
            }
        }
        try session.send(Data([65]), for: binding)
        if coalesced { try session.send(suffix, for: binding) }
        let firstExpected = coalesced ? Data([65, 98]) : Data([65])
        for _ in 0..<240 {
            if link.status == .unknown { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let before = await backend.payloads
        let checks = await backend.receipts
        let unknown = link.status == .unknown && session.state == .ready(.observe)
        let pendingCorrection = session.inputCorrection
        // Reconciliation must remain the actual unknown action, not the local
        // correction action. A correction never confirms the remote batch.
        let unknownNotOverwritten = buttonTitled(controller.view, "核实")?.isHidden == false
        await backend.releaseOriginal()
        link.retry()
        for _ in 0..<240 {
            if link.status == .ready && session.state == .ready(.control) { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let checked = await backend.receipts
        let batchMatched = await backend.sameOriginalBatch
        originalBatch = originalBatch && batchMatched
        let recovered = link.status == .ready && session.state == .ready(.control)
        originalOnce = originalOnce && before == [firstExpected]
        if !coalesced {
            let held = handshake.held && handshake.admitted && before == [Data([65])]
            if suffix.isEmpty { heldNoLoss = held }
            else if suffix == Data([13]) { heldReturn = held }
            else { heldText = held }
        }
        originalBinding = originalBinding && session.binding == binding
        explicitOnly = explicitOnly && unknown && unknownNotOverwritten && checks == 5 && checked == 6 && recovered
        let afterCheck = await backend.payloads
        noReplay = noReplay && afterCheck == [firstExpected]
        let admitted = (try? session.send(Data([13]), for: binding)) != nil
        if suffix.isEmpty || coalesced {
            let normal = pendingCorrection == nil && session.inputCorrection == nil && admitted
            if coalesced { coalescedWorks = normal && before == [Data([65, 98])] }
            else { noLossWorks = normal }
        } else {
            let latched = pendingCorrection != nil && session.inputCorrection == pendingCorrection && !admitted
            if suffix == Data([13]) { returnLatched = latched } else { textLatched = latched }
            let action = buttonTitled(controller.view, "我来检查修正")
            notice = notice && action?.isHidden == false && labelContains(controller.view, "系统不会补发")
            let prior = await backend.payloads
            action?.sendActions(for: .touchUpInside)
            let afterAcknowledgement = await backend.payloads
            acknowledgementQuiet = acknowledgementQuiet && session.inputCorrection == nil && afterAcknowledgement == prior
            // The next new key is explicitly the user's choice after checking.
            try? session.send(Data([90]), for: binding)
        }
        for _ in 0..<240 {
            if await backend.payloads.count >= 2 { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let expected = [firstExpected, suffix.isEmpty || coalesced ? Data([13]) : Data([90])]
        let finished = await backend.payloads
        prefix = prefix && finished.first == firstExpected && finished.filter { $0 == firstExpected }.count == 1
        nextEdit = nextEdit && finished == expected
    }
    return SlowInputCheck(name: "unknown_discard_requires_correction",
        passed: textLatched && returnLatched && noLossWorks && originalOnce && originalBinding && noReplay && notice && acknowledgementQuiet && prefix && explicitOnly && nextEdit && originalBatch && heldText && heldReturn && heldNoLoss && coalescedWorks,
        accepted_prefix_preserved: prefix, original_binding_preserved: originalBinding,
        next_edit_accepted_without_replay: nextEdit,
        following_return_blocked: textLatched && returnLatched, notice_until_acknowledged: notice,
        acknowledgement_sent_no_bytes: acknowledgementQuiet,
        original_input_once: originalOnce,
        explicit_original_check_confirmed: explicitOnly, no_replay_after_explicit_check: noReplay,
        held_text_before_suffix: heldText, held_return_before_suffix: heldReturn,
        held_no_discard_prefix: heldNoLoss, coalesced_text_preserved: coalescedWorks,
        original_batch_preserved: originalBatch, discarded_text_latched: textLatched, discarded_return_latched: returnLatched,
        no_discard_restores_input: noLossWorks)
}

@MainActor
func runSlowInputControls() async throws {
    var checks: [SlowInputCheck] = []
    for (name, run) in [("blocked_confirmation_noop_boundaries", blockedNoopCoalescing),
                        ("full_queue_preserves_accepted_prefix", blockedCapacityPrefix),
                        ("overload_blocks_following_return", blockedFollowingReturn),
                        ("oversized_edit_blocks_following_return", oversizedFollowingReturn),
                        ("batch_deadline_blocks_late_return", batchDeadlineStopsLateReturn),
                        ("batch_deadline_skips_overdue_poll", batchSkipsOverduePoll),
                        ("batch_receipt_preserves_authority_scope", batchReceiptAuthorityScope),
                        ("batch_receipt_foreground_rechecks_original", batchReceiptForegroundScope),
                        ("unknown_discard_requires_correction", unknownDiscardRequiresCorrection)] {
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
