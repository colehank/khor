import Foundation

/// The authenticated host owns the capability, remote PTY and route. This value
/// identifies one subscription, including reconnects to the same authority.
struct TerminalBinding: Equatable {
    let authority: UInt64
    let generation = UUID()
}

enum TerminalWrite: Equatable {
    case input(Data)
    case response(Data)
    case resize(columns: UInt32, lines: UInt32)
}

@MainActor
protocol TerminalTransport: AnyObject {
    /// Accept the write synchronously into a bounded, authority-checked queue.
    /// Never block the main thread on I/O or replay bytes on a new route.
    func enqueue(_ write: TerminalWrite, for binding: TerminalBinding) throws
    /// Synchronous local-queue observation, not permission or delivery proof.
    func hasUnsentInput(for binding: TerminalBinding) -> Bool
    func disconnect(_ binding: TerminalBinding)
    func revalidate(_ binding: TerminalBinding)
}

extension TerminalTransport {
    func hasUnsentInput(for binding: TerminalBinding) -> Bool { false }
}

@MainActor
final class TerminalSession {
    enum Access { case observe, control }
    enum State: Equatable { case detached, suspended, reconnecting, ready(Access) }

    private var handle: UInt64
    private let transport: any TerminalTransport
    private(set) var binding: TerminalBinding?
    private(set) var state = State.detached
    private(set) var active = true
    struct InputCorrection: Equatable {
        let binding: TerminalBinding
        let epoch: UUID
    }
    private(set) var inputCorrection: InputCorrection?
    var onReset: (() -> Void)?
    var onFrameChanged: (() -> Void)?

    init(transport: any TerminalTransport, columns: UInt32 = 80, lines: UInt32 = 24) throws {
        self.transport = transport
        handle = khor_mobile_create(columns, lines)
        guard handle != 0 else { throw TerminalError.invalidFrame }
    }

    isolated deinit { khor_mobile_destroy(handle) }

    /// Called only with an externally authenticated grant. A replacement has
    /// no screen, queued output or uncommitted IME data from its predecessor.
    @discardableResult
    func attach(authority: UInt64, access: Access) throws -> TerminalBinding {
        detach()
        guard active, authority != 0 else { throw TerminalError.staleBinding }
        let fresh = TerminalBinding(authority: authority)
        try requireSuccess(khor_mobile_attach(handle, authority))
        binding = fresh
        try authorize(access, for: fresh)
        return fresh
    }

    func detach() {
        let old = binding
        state = .detached
        inputCorrection = nil
        binding = nil
        onReset?()
        guard let old else { return }
        _ = khor_mobile_detach_for(handle, old.authority)
        transport.disconnect(old)
    }

    func revoke(_ current: TerminalBinding) {
        if binding == current { detach() }
    }

    func setAccess(_ access: Access, for current: TerminalBinding) throws {
        try ensureReady(current)
        try authorize(access, for: current)
    }

    private func authorize(_ access: Access, for current: TerminalBinding) throws {
        let mode = access == .control ? KHOR_MOBILE_CONTROL : KHOR_MOBILE_OBSERVE
        do {
            try requireSuccess(khor_mobile_set_access_for(handle, current.authority, UInt8(mode)))
            state = .ready(access)
            onReset?()
            onFrameChanged?()
        } catch {
            revoke(current)
            throw error
        }
    }

    /// No automatic resumption. The host must authenticate the fresh binding
    /// and provide its capability even when the numeric authority is unchanged.
    func setActive(_ value: Bool) {
        guard active != value else { return }
        active = value
        let lifecycle = value ? KHOR_MOBILE_FOREGROUND : KHOR_MOBILE_BACKGROUND
        guard khor_mobile_set_lifecycle(handle, UInt8(lifecycle)) == KHOR_MOBILE_OK
        else { detach(); return }
        guard binding != nil else { return }
        if value { revalidate() } else { suspend() }
    }

    private func suspend() {
        guard let current = binding else { return }
        noteInputLossBeforeDisconnect(current)
        let fresh = TerminalBinding(authority: current.authority)
        preserveInputCorrection(from: current, to: fresh)
        binding = fresh
        state = .suspended
        onReset?()
        transport.disconnect(current)
    }

    func revalidate() {
        guard active, let old = binding else { return }
        let disconnect = state != .suspended
        guard khor_mobile_begin_reconnect_for(handle, old.authority) == KHOR_MOBILE_OK else { detach(); return }
        if disconnect { noteInputLossBeforeDisconnect(old) }
        let fresh = TerminalBinding(authority: old.authority)
        preserveInputCorrection(from: old, to: fresh)
        binding = fresh
        state = .reconnecting
        onReset?()
        if disconnect { transport.disconnect(old) }
        if binding == fresh { transport.revalidate(fresh) }
    }

    /// Only this Session's synchronous owned transition may carry a loss notice
    /// while inactive. It grants no access, and is never used by attach/revoke.
    private func noteInputLossBeforeDisconnect(_ current: TerminalBinding) {
        guard binding == current, transport.hasUnsentInput(for: current), inputCorrection == nil else { return }
        inputCorrection = InputCorrection(binding: current, epoch: UUID())
    }

    private func preserveInputCorrection(from old: TerminalBinding, to fresh: TerminalBinding) {
        if let correction = inputCorrection, correction.binding == old {
            inputCorrection = InputCorrection(binding: fresh, epoch: correction.epoch)
        }
    }

    /// The transport has discarded edits which never left its local queue.
    /// This is independent of the in-flight batch's remote receipt. Keep the
    /// existing correction epoch until the user checks the resulting command.
    func noteDiscardedInput(for current: TerminalBinding) {
        guard active, binding == current, case .ready = state else { return }
        if inputCorrection == nil {
            inputCorrection = InputCorrection(binding: current, epoch: UUID())
        }
    }

    /// Explicit local acknowledgement only. It never emits bytes, retries an
    /// edit, clears an accepted prefix, or changes remote authority/access.
    func acknowledgeInputLoss(_ expected: InputCorrection) throws {
        try ensureReady(expected.binding)
        guard state == .ready(.control), inputCorrection == expected else { throw TerminalError.staleBinding }
        inputCorrection = nil
    }

    func finishReconnect(_ current: TerminalBinding, access: Access) throws {
        guard active, binding == current, state == .reconnecting else { throw TerminalError.staleBinding }
        do {
            try requireSuccess(khor_mobile_finish_reconnect(handle, current.authority))
            try authorize(access, for: current)
        } catch {
            revoke(current)
            throw error
        }
    }

    private func ensureReady(_ current: TerminalBinding) throws {
        guard active, current == binding, case .ready = state else { throw TerminalError.staleBinding }
    }

    func receive(_ output: Data, for current: TerminalBinding) throws {
        try ensureReady(current)
        do {
            try chunks(output) { packed, count in
                try requireSuccess(khor_mobile_feed_chunk(handle, current.authority, packed, count))
                try drainReplies(current)
            }
            onFrameChanged?()
        } catch {
            if binding == current { revalidate() }
            throw error
        }
    }

    func primaryClick(column: UInt32, row: UInt32, generation: UInt64, for current: TerminalBinding) -> Data? {
        guard binding == current, active, state == .ready(.control), inputCorrection == nil else { return nil }
        var click = khor_mobile_primary_click(handle, current.authority, generation, column, row)
        let count = Int(click.count)
        guard click.code == KHOR_MOBILE_OK, count > 0,
              count <= MemoryLayout.size(ofValue: click.bytes) else { return nil }
        return withUnsafeBytes(of: &click.bytes) { Data($0.prefix(count)) }
    }

    func send(_ input: Data, for current: TerminalBinding) throws {
        try ensureReady(current)
        guard state == .ready(.control) else { throw TerminalError.staleBinding }
        guard !input.isEmpty else { return }
        guard inputCorrection == nil else { throw TerminalError.inputQueueFull }
        // Gate all chunks before submitting a single committed edit. Reject
        // oversized edits atomically rather than typing a truncated command.
        guard input.count <= 128 * 8 else {
            // This entire local edit is definitely unsubmitted. Do not let a
            // following Return execute an already accepted partial command.
            inputCorrection = InputCorrection(binding: current, epoch: UUID())
            throw TerminalError.inputTooLarge
        }
        do {
            try chunks(input) { packed, count in
                try requireSuccess(khor_mobile_send_input(handle, current.authority, packed, count))
            }
            try enqueue(.input(input), queue: KHOR_MOBILE_QUEUE_INPUT, for: current)
        } catch TerminalError.inputQueueFull {
            if inputCorrection == nil {
                inputCorrection = InputCorrection(binding: current, epoch: UUID())
            }
            // Previous accepted edits have already left this CPU queue. Only
            // this synchronously rejected edit is staged here; never replay it
            // or retire the transport's accepted prefix to make room.
            do {
                try ensureReady(current)
                try requireSuccess(khor_mobile_clear_queue_for(handle, current.authority, UInt8(KHOR_MOBILE_QUEUE_INPUT)))
            } catch {
                if binding == current { revalidate() }
                throw error
            }
            throw TerminalError.inputQueueFull
        } catch {
            if binding == current { revalidate() }
            throw error
        }
    }

    private func chunks(_ bytes: Data, consume: (UInt64, UInt8) throws -> Void) throws {
        try bytes.withUnsafeBytes { raw in
            for start in stride(from: 0, to: raw.count, by: 8) {
                let count = min(raw.count - start, 8)
                var packed: UInt64 = 0
                for j in 0..<count { packed |= UInt64(raw[start+j]) << (j * 8) }
                try consume(packed, UInt8(count))
            }
        }
    }

    private func drainReplies(_ current: TerminalBinding) throws {
        let status = khor_mobile_status(handle)
        try requireSuccess(status.code)
        guard status.pending_response > 0 else { return }
        let queue = UInt8(KHOR_MOBILE_QUEUE_RESPONSE)
        var bytes = Data()
        for index in 0..<status.pending_response {
            let length = khor_mobile_pending_message_len_for(handle, current.authority, queue, index)
            guard length >= 0 else { throw TerminalError.rejected(length) }
            for offset in 0..<UInt32(length) {
                let byte = khor_mobile_pending_message_byte_for(handle, current.authority, queue, index, offset)
                guard let value = UInt8(exactly: byte) else { throw TerminalError.rejected(byte) }
                bytes.append(value)
            }
        }
        try enqueue(.response(bytes), queue: KHOR_MOBILE_QUEUE_RESPONSE, for: current)
    }

    private func enqueue(_ write: TerminalWrite, queue: Int, for current: TerminalBinding) throws {
        guard state == .ready(.control) else { throw TerminalError.staleBinding }
        try transport.enqueue(write, for: current)
        try ensureReady(current)
        try requireSuccess(khor_mobile_clear_queue_for(handle, current.authority, UInt8(queue)))
    }

    func resize(columns: UInt32, lines: UInt32, for current: TerminalBinding) throws {
        try ensureReady(current)
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.localViewportChange(current)
#endif
        try requireSuccess(khor_mobile_resize(handle, current.authority, columns, lines))
        if state == .ready(.control) {
            do {
                try enqueue(.resize(columns: columns, lines: lines), queue: KHOR_MOBILE_QUEUE_RESIZE, for: current)
            } catch {
                if binding == current { revalidate() }
                throw error
            }
        }
        onFrameChanged?()
    }

    func scroll(lines: Int32?, for current: TerminalBinding) throws {
        try ensureReady(current)
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.localViewportChange(current)
#endif
        if let lines {
            try requireSuccess(khor_mobile_scroll(handle, current.authority, lines))
        } else {
            try requireSuccess(khor_mobile_scroll_to_bottom(handle, current.authority))
        }
        onFrameChanged?()
    }

    func setCellPixels(_ width: UInt32, _ height: UInt32, for current: TerminalBinding) throws {
        try ensureReady(current)
        try requireSuccess(khor_mobile_cell_pixels(handle, current.authority, width, height))
    }

    func frame(for current: TerminalBinding, dark: Bool, previous: TerminalFrame? = nil) throws -> TerminalFrame {
        try ensureReady(current)
        return try TerminalFrame(handle: handle, authority: current.authority, dark: dark, previous: previous)
    }
}
