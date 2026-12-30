#if KHOR_REMOTE_TEST && targetEnvironment(simulator)
import UIKit

private enum InterruptionReply: Sendable { case delivered, refused, revoked, stale, unknown }
private actor InterruptionProbe: RemoteOperations {
    private let reply: InterruptionReply
    private let seeded: Bool
    private var action: (@MainActor @Sendable (Bool) -> Void)?
    private var suspended = false
    private var route: UInt64 = 1
    private var original: UUID?
    private(set) var attempts: [Data] = []
    private(set) var effects: [Data] = []
    private(set) var receipts = 0
    private(set) var reconnects = 0
    private(set) var postInputReads = 0
    private(set) var closed = false
    private(set) var sameOriginal = true
    init(_ reply: InterruptionReply, seeded: Bool = false) { self.reply = reply; self.seeded = seeded }
    func gate(_ action: @escaping @MainActor @Sendable (Bool) -> Void) { self.action = action }
    func open() -> (UInt64, UInt64, Bool) { (1, route, true) }
    func suspend() { suspended = true }
    func reconnect() throws -> (UInt64, Bool) {
        guard suspended else { throw TerminalError.disconnected }
        suspended = false; reconnects += 1; route += 1
        return (route, true)
    }
    func type(_ bytes: Data, on expected: UInt64) throws -> Bool {
        attempts.append(bytes)
        if seeded && attempts.count == 1 { effects.append(bytes); return true }
        let controlled = attempts.count == (seeded ? 2 : 1)
        if !controlled { effects.append(bytes); return true }
        if reply == .delivered || reply == .unknown { effects.append(bytes) }
        if let action {
            self.action = nil
            let prefix = seeded ? attempts == [Data([80]), Data([65])] : attempts == [Data([65])]
            DispatchQueue.main.sync { MainActor.assumeIsolated { action(prefix) } }
        }
        switch reply {
        case .delivered: return true
        case .unknown: return false
        case .refused: throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REJECTED))
        case .revoked: throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REVOKED))
        case .stale: throw TerminalError.rejected(Int32(KHOR_TRANSPORT_STALE_TASK))
        }
    }
    func type(_ bytes: Data, on expected: UInt64, batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        original = batch
        return try type(bytes, on: expected)
    }
    func checkReceipt() -> Bool { receipts += 1; return reply != .unknown }
    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        guard original == batch else { sameOriginal = false; throw TerminalError.invalidFrame }
        return checkReceipt()
    }
    func read(_ cursor: UInt64, on expected: UInt64) -> TerminalOutput {
        if !attempts.isEmpty { postInputReads += 1 }
        return TerminalOutput(start: cursor, next: cursor, bytes: [], gap: false, exited: false)
    }
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile { throw TerminalError.disconnected }
    func close() { closed = true }
}

@MainActor
private final class InterruptionHandshake { var held = false; var admitted = false }
@MainActor
private func interruptionWait(_ predicate: () -> Bool) async throws {
    for _ in 0..<240 {
        if predicate() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}
@MainActor
private func interruptionLabel(_ view: UIView, _ text: String) -> Bool {
    if let label = view as? UILabel, label.text?.contains(text) == true { return true }
    return view.subviews.contains { interruptionLabel($0, text) }
}
@MainActor
private func interruptionButton(_ view: UIView) -> UIButton? {
    if let button = view as? UIButton, button.title(for: .normal) == "我来检查修正" { return button }
    for child in view.subviews { if let found = interruptionButton(child) { return found } }
    return nil
}

private struct InterruptionCheck: Codable {
    let name: String
    let passed: Bool
    let native_error: Bool
    let proofs: [String: Bool]
}
private enum DisconnectCase: Sendable { case text, enter, background, empty, replacement, revoke }
@MainActor
private func disconnectInputCheck() async throws -> [String: Bool] {
    var proof = Dictionary(uniqueKeysWithValues: disconnectKeys.map { ($0, true) })
    for mode in [DisconnectCase.text, .enter, .background, .empty, .replacement, .revoke] {
        let backend = InterruptionProbe(.delivered)
        let link = RemoteTransport(client: backend)
        let session = try TerminalSession(transport: link)
        let screen = TerminalController(session: session); screen.loadViewIfNeeded()
        link.onStatus = { [weak screen] next in screen?.displayStatus(next) }
        link.start(session, watchPath: false); defer { link.stop() }
        try await interruptionWait { session.state == .ready(.control) }
        guard let old = session.binding else { throw TerminalError.staleBinding }
        let state = InterruptionHandshake()
        let suffix = mode == .enter ? Data([13]) : Data([98])
        await backend.gate { received in
            state.held = received && session.binding == old
            state.admitted = mode == .empty || (try? session.send(suffix, for: old)) != nil
            switch mode {
            case .background: session.setActive(false)
            case .replacement:
                session.detach()
                _ = try? session.attach(authority: old.authority, access: .observe)
            case .revoke: session.revoke(old)
            default: session.revalidate()
            }
        }
        try session.send(Data([65]), for: old)
        try await interruptionWait { state.held }
        proof["prefix_held"] = proof["prefix_held"]! && state.held && state.admitted
        if mode == .background {
            let suspended = session.state == .suspended && !session.active
            proof["background_latched"] = suspended && session.inputCorrection != nil
            session.setActive(true)
        }
        if mode == .replacement || mode == .revoke {
            for _ in 0..<240 {
                let finished: Bool
                if mode == .revoke { finished = await backend.closed }
                else { let reads = await backend.postInputReads; finished = reads > 0 }
                if finished { break }
                try await Task.sleep(for: .milliseconds(50))
            }
            let before = session.inputCorrection
            session.noteDiscardedInput(for: old)
            let stale = TerminalSession.InputCorrection(binding: old, epoch: UUID())
            let oldDenied = (try? session.acknowledgeInputLoss(stale)) == nil
                && (try? session.send(Data([13]), for: old)) == nil && session.inputCorrection == before
            proof["old_callbacks_rejected"] = proof["old_callbacks_rejected"]! && oldDenied
            if mode == .replacement {
                proof["replacement_isolated"] = session.binding != nil && session.binding != old
                    && session.binding?.authority == old.authority && session.state == .ready(.observe)
                    && session.inputCorrection == nil
            } else {
                proof["revocation_cleared"] = session.binding == nil && session.state == .detached && session.inputCorrection == nil
            }
            let effects = await backend.effects
            proof["prefix_once"] = proof["prefix_once"]! && effects == [Data([65])]
            continue
        }
        try await interruptionWait { link.status == .ready && session.state == .ready(.control) && session.binding != old }
        guard let fresh = session.binding else { throw TerminalError.staleBinding }
        let same = await backend.sameOriginal
        let checks = await backend.receipts
        let reconnected = await backend.reconnects
        proof["same_session_revalidated"] = proof["same_session_revalidated"]! && fresh.authority == old.authority
            && same && checks == 1 && reconnected == 1
        let correction = session.inputCorrection
        let before = await backend.effects
        let admitted = (try? session.send(Data([13]), for: fresh)) != nil
        if mode == .empty {
            proof["empty_queue_writable"] = correction == nil && admitted
        } else {
            let latched = correction?.binding == fresh && !admitted
                && interruptionButton(screen.view)?.isHidden == false && interruptionLabel(screen.view, "系统不会补发")
            let key = mode == .text ? "text_latched" : mode == .enter ? "return_latched" : "background_latched"
            proof[key] = proof[key]! && latched
            let action = interruptionButton(screen.view)
            action?.sendActions(for: .touchUpInside)
            let after = await backend.effects
            proof["acknowledgement_sent_no_bytes"] = proof["acknowledgement_sent_no_bytes"]! && before == after && session.inputCorrection == nil
            try? session.send(Data([90]), for: fresh)
        }
        for _ in 0..<240 {
            if await backend.effects.count >= 2 { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let effects = await backend.effects
        proof["prefix_once"] = proof["prefix_once"]! && effects.first == Data([65]) && effects.filter { $0 == Data([65]) }.count == 1
        proof["no_replay"] = proof["no_replay"]! && effects == [Data([65]), mode == .empty ? Data([13]) : Data([90])]
        let oldCorrection = correction ?? TerminalSession.InputCorrection(binding: old, epoch: UUID())
        let current = session.inputCorrection
        proof["old_callbacks_rejected"] = proof["old_callbacks_rejected"]! && (try? session.acknowledgeInputLoss(oldCorrection)) == nil
            && session.inputCorrection == current
    }
    return proof
}

@MainActor
private func preofferInputCheck() async throws -> [String: Bool] {
    var proof = Dictionary(uniqueKeysWithValues: preofferKeys.map { ($0, true) })
    for (reply, suffix) in [(InterruptionReply.refused, Data([98])), (.refused, Data([13])), (.refused, Data()),
                            (.revoked, Data([98])), (.stale, Data([98])), (.unknown, Data([98]))] {
        let backend = InterruptionProbe(reply, seeded: true)
        let link = RemoteTransport(client: backend)
        let session = try TerminalSession(transport: link)
        let screen = TerminalController(session: session); screen.loadViewIfNeeded()
        link.onStatus = { [weak screen] next in screen?.displayStatus(next) }
        link.start(session, watchPath: false); defer { link.stop() }
        try await interruptionWait { session.state == .ready(.control) }
        guard let old = session.binding else { throw TerminalError.staleBinding }
        try session.send(Data([80]), for: old)
        for _ in 0..<240 {
            if await backend.effects == [Data([80])] { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let state = InterruptionHandshake()
        await backend.gate { received in
            state.held = received && session.binding == old
            state.admitted = suffix.isEmpty || (try? session.send(suffix, for: old)) != nil
        }
        try session.send(Data([65]), for: old)
        try await interruptionWait { state.held && link.status != .ready }
        proof["prefix_held"] = proof["prefix_held"]! && state.held && state.admitted
        if reply == .revoked || reply == .stale {
            try await interruptionWait { session.state == .detached }
            let key = reply == .revoked ? "revoked_retired" : "stale_retired"
            proof[key] = session.binding == nil && session.inputCorrection == nil && link.status == (reply == .revoked ? .revoked : .outdated)
            continue
        }
        if reply == .unknown {
            try await interruptionWait { link.status == .unknown }
            proof["unknown_not_misclassified"] = session.state == .ready(.observe) && session.binding == old
                && (try? session.send(Data([13]), for: old)) == nil && interruptionButton(screen.view)?.isHidden != false
            continue
        }
        let attempts = await backend.attempts
        let effects = await backend.effects
        let receipts = await backend.receipts
        proof["rejected_before_offer"] = proof["rejected_before_offer"]! && attempts == [Data([80]), Data([65])]
            && effects == [Data([80])] && receipts == 0
        proof["refusal_status_preserved"] = proof["refusal_status_preserved"]! && link.status == .inputRefused
            && session.state == .ready(.observe) && interruptionButton(screen.view)?.isHidden != false
        link.retry()
        try await interruptionWait { link.status == .ready && session.state == .ready(.control) && session.binding != old }
        guard let fresh = session.binding else { throw TerminalError.staleBinding }
        let correction = session.inputCorrection
        let admitted = (try? session.send(Data([13]), for: fresh)) != nil
        let key = suffix.isEmpty ? "failed_edit_latched_without_queue" : suffix == Data([13]) ? "return_latched" : "text_latched"
        proof[key] = correction?.binding == fresh && !admitted && interruptionButton(screen.view)?.isHidden == false
        let before = await backend.effects
        interruptionButton(screen.view)?.sendActions(for: .touchUpInside)
        let after = await backend.effects
        proof["acknowledgement_sent_no_bytes"] = proof["acknowledgement_sent_no_bytes"]! && before == after && session.inputCorrection == nil
        try? session.send(Data([90]), for: fresh)
        for _ in 0..<240 {
            if await backend.effects.count >= 2 { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        let finished = await backend.effects
        proof["prefix_once"] = proof["prefix_once"]! && finished.first == Data([80]) && finished.filter { $0 == Data([80]) }.count == 1
        proof["no_replay"] = proof["no_replay"]! && finished == [Data([80]), Data([90])]
        session.noteDiscardedInput(for: old)
        proof["old_callbacks_rejected"] = proof["old_callbacks_rejected"]! && session.inputCorrection == nil
    }
    return proof
}

private let disconnectKeys = ["prefix_held", "text_latched", "return_latched", "background_latched", "empty_queue_writable",
    "same_session_revalidated", "old_callbacks_rejected", "replacement_isolated", "revocation_cleared", "prefix_once", "no_replay", "acknowledgement_sent_no_bytes"]
private let preofferKeys = ["prefix_held", "rejected_before_offer", "text_latched", "return_latched", "failed_edit_latched_without_queue",
    "refusal_status_preserved", "unknown_not_misclassified", "revoked_retired", "stale_retired", "old_callbacks_rejected", "prefix_once", "no_replay", "acknowledgement_sent_no_bytes"]
@MainActor
func runInputInterruptionControls() async throws {
    var checks: [InterruptionCheck] = []
    for (name, keys, operation) in [("disconnect_discards_unsent", disconnectKeys, disconnectInputCheck),
                                    ("preoffer_refusal_discards_unsent", preofferKeys, preofferInputCheck)] {
        do {
            let proofs = try await operation()
            checks.append(InterruptionCheck(name: name, passed: proofs.values.allSatisfy { $0 }, native_error: false, proofs: proofs))
        } catch {
            checks.append(InterruptionCheck(name: name, passed: false, native_error: true,
                                           proofs: Dictionary(uniqueKeysWithValues: keys.map { ($0, false) })))
        }
    }
    struct Report: Encodable {
        let schema = 1
        let controlled_backend = true
        let real_network = false
        let checks: [InterruptionCheck]
    }
    try JSONEncoder().encode(Report(checks: checks)).write(to: URL.documentsDirectory.appendingPathComponent("interrupted-input-controls.json"), options: .atomic)
    guard checks.allSatisfy(\.passed) else { throw TerminalError.invalidFrame }
}
#endif
