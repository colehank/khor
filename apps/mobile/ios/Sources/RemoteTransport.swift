import Foundation
import Network

#if KHOR_DEVICE_QA
// One bounded mailbox and at most one scheduled MainActor drain. It owns only
// scalar samples, never a RemoteClient, connection or response Data.
final class DeviceQAInbox: @unchecked Sendable {
    private let lock = NSLock()
    private var pending: [DeviceQA.ResponseSample] = []
    private var scheduled = false
    func submit(_ sample: DeviceQA.ResponseSample) {
        let start = lock.withLock {
            Self.append(sample, to: &pending)
            if scheduled { return false }
            scheduled = true
            return true
        }
        if start {
            Task { @MainActor in
                for item in self.take() {
                    DeviceQA.recordResponse(item.operation, evidence: item.evidence, firstRead: item.firstRead, skipped: item.skipped)
                }
            }
        }
    }
    static func append(_ sample: DeviceQA.ResponseSample, to buffer: inout [DeviceQA.ResponseSample]) {
        if buffer.count == 32 { buffer.removeLast() }
        buffer.append(sample)
    }
    private func take() -> [DeviceQA.ResponseSample] {
        lock.withLock {
            let batch = pending
            pending.removeAll(keepingCapacity: true)
            scheduled = false
            return batch
        }
    }
}
/// Development builds only. Fixed vocabulary; never accepts payloads or identifiers.
@MainActor
enum DeviceQA {
    enum Event: String, Codable, Sendable { case pathChanged, inactive, foreground, opening, attached,
        reconnecting, recovered, inputDispatch, receiptChecking, receiptConfirmed, receiptUnknown,
        fileStarted, fileCompleted, revoked, response }
    enum Operation: String, Codable, Sendable { case read, input, receipt, file, reconnect, suspend, detach }
    struct ReadTracker: Sendable {
        private var waiting = true
        mutating func completed(_ operation: Operation) -> Bool {
            let first = operation == .read && waiting
            if operation == .reconnect { waiting = true }
            if operation == .read { waiting = false }
            return first
        }
    }
    struct ReadSampler: Sendable {
        private var path: String? = nil
        private var last: UInt64 = 0
        private var skipped: UInt64 = 0
        mutating func accept(_ operation: Operation, path current: String, first: Bool, now: UInt64) -> UInt64? {
            if operation == .read && !first && path == current && now >= last && now - last < 5000 {
                skipped = min(skipped, UInt64.max - 1) + 1
                return nil
            }
            let count = skipped
            skipped = 0
            path = current
            last = now
            return count
        }
    }
    struct ResponseSample: Sendable {
        let operation: Operation
        let evidence: Evidence?
        let firstRead: Bool
        let skipped: UInt64
    }
    nonisolated static let inbox = DeviceQAInbox()
    struct Evidence: Decodable, Sendable {
        enum Path: String, Decodable, Sendable { case ip, relay, peer, unknown }
        let selected_path_after_response: Path
        let successful_response_ms: UInt64
    }
    struct Row: Codable, Sendable {
        let event: Event; let elapsed_ms: UInt64
        var operation: Operation? = nil
        var selected_path_after_response: String? = nil
        var successful_response_ms: UInt64? = nil
        var first_read: Bool? = nil
        var aggregated_reads: UInt64? = nil
    }
    static func recordResponse(_ operation: Operation, evidence: Evidence?, firstRead: Bool, skipped: UInt64) {
        let now = DispatchTime.now().uptimeNanoseconds
        append(Row(event: .response, elapsed_ms: (now >= origin ? now - origin : 0) / 1_000_000,
                   operation: operation, selected_path_after_response: evidence?.selected_path_after_response.rawValue ?? "unknown",
                   successful_response_ms: evidence?.successful_response_ms, first_read: firstRead, aggregated_reads: skipped), to: &rows)
        dirty = true
        flush()
    }
    struct Document: Encodable, Sendable {
        let schema = 2
        let input_timing: DeviceInputTiming.Snapshot
        let actual_route = "unavailable"
        let first_network_packet_ms: UInt64? = nil
        let events: [Row]
        enum CodingKeys: String, CodingKey { case schema, input_timing, actual_route, first_network_packet_ms, events }
        func encode(to encoder: Encoder) throws {
            var box = encoder.container(keyedBy: CodingKeys.self)
            try box.encode(schema, forKey: .schema)
            try box.encode(input_timing, forKey: .input_timing)
            try box.encode(actual_route, forKey: .actual_route)
            try box.encodeNil(forKey: .first_network_packet_ms)
            try box.encode(events, forKey: .events)
        }
    }
    private static let origin = DispatchTime.now().uptimeNanoseconds
    static func timestamp() -> UInt64 {
        let now = DispatchTime.now().uptimeNanoseconds
        return (now >= origin ? now - origin : 0) / 1_000
    }
    static let inputTiming = DeviceInputTiming(clock: { timestamp() })
    private static var rows: [Row] = []
    private static var timingFlush: Task<Void, Never>?
    // At most one delayed flush, reusing the existing single writer. Stages do
    // no I/O; frame completion cannot be stranded by five-second Read sampling.
    static func inputTimingChanged() {
        dirty = true
        guard timingFlush == nil else { return }
        timingFlush = Task {
            try? await Task.sleep(for: .milliseconds(250))
            timingFlush = nil
            flush()
        }
    }
    private static var writing = false
    private static var dirty = false
    static func record(_ event: Event) {
        let now = DispatchTime.now().uptimeNanoseconds
        append(Row(event: event, elapsed_ms: (now >= origin ? now - origin : 0) / 1_000_000), to: &rows)
        dirty = true
        flush()
    }
    private static func flush() {
        guard !writing, dirty else { return }
        writing = true
        dirty = false
        let snapshot = Document(input_timing: inputTiming.snapshot(), events: rows)
        Task.detached(priority: .utility) {
            if let bytes = try? JSONEncoder().encode(snapshot), bytes.count < 65536 {
                let root = URL.applicationSupportDirectory
                try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
                try? bytes.write(to: root.appendingPathComponent("device-qa.json"),
                                 options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
            }
            await finished()
        }
    }
#if KHOR_REMOTE_TEST && targetEnvironment(simulator)
    static func checkSchemaAndRotation() throws {
        try DeviceInputTiming.checkBoundaries()
        var sampler = ReadSampler()
        guard sampler.accept(.read, path: "ip", first: true, now: 0) == 0,
              sampler.accept(.read, path: "ip", first: false, now: 4999) == nil,
              sampler.accept(.read, path: "ip", first: false, now: 5000) == 1,
              sampler.accept(.read, path: "relay", first: false, now: 5001) == 0,
              sampler.accept(.read, path: "relay", first: true, now: 5002) == 0,
              sampler.accept(.input, path: "relay", first: false, now: 5003) == 0
        else { throw TerminalError.invalidFrame }
        var protected: [Row] = [Row(event: .recovered, elapsed_ms: 0)]
        var mailbox: [ResponseSample] = []
        for _ in 0..<10000 {
            append(Row(event: .response, elapsed_ms: 1), to: &protected)
            DeviceQAInbox.append(ResponseSample(operation: .read, evidence: nil, firstRead: false, skipped: 0), to: &mailbox)
        }
        guard protected.count == 129, protected.first?.event == .recovered, mailbox.count == 32
        else { throw TerminalError.invalidFrame }
        var tracker = ReadTracker()
        guard !tracker.completed(.receipt), tracker.completed(.read), !tracker.completed(.read),
              !tracker.completed(.reconnect), !tracker.completed(.file), tracker.completed(.read)
        else { throw TerminalError.invalidFrame }
        var sample: [Row] = []
        for index in 0..<300 {
            append(Row(event: index == 299 ? .recovered : .opening, elapsed_ms: UInt64(index)), to: &sample)
        }
        guard sample.count == 256, sample.first?.elapsed_ms == 44,
              sample.last?.event == .recovered else { throw TerminalError.invalidFrame }
        let responseRows = (0..<256).map { index in
            Row(event: .response, elapsed_ms: UInt64.max, operation: .reconnect,
                selected_path_after_response: "unknown", successful_response_ms: UInt64.max, first_read: index == 255)
        }
        guard try JSONEncoder().encode(Document(input_timing: inputTiming.snapshot(), events: responseRows)).count < 65536 else { throw TerminalError.invalidFrame }
        let known = Data("{\"selected_path_after_response\":\"ip\",\"successful_response_ms\":12}".utf8)
        guard try JSONDecoder().decode(Evidence.self, from: known).selected_path_after_response == .ip else { throw TerminalError.invalidFrame }
        let forbidden = Data("{\"selected_path_after_response\":\"address\",\"successful_response_ms\":12}".utf8)
        if let _ = try? JSONDecoder().decode(Evidence.self, from: forbidden) { throw TerminalError.invalidFrame }
        let data = try JSONEncoder().encode(Document(input_timing: inputTiming.snapshot(), events: sample))
        let decoded = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        guard decoded?["actual_route"] as? String == "unavailable",
              decoded?["first_network_packet_ms"] is NSNull,
              (decoded?["events"] as? [Any])?.count == 256,
              data.count < 65536 else { throw TerminalError.invalidFrame }
    }
#endif
    private static func append(_ row: Row, to buffer: inout [Row]) {
        if row.event == .response, buffer.filter({ $0.event == .response }).count >= 128,
           let oldest = buffer.firstIndex(where: { $0.event == .response }) { buffer.remove(at: oldest) }
        buffer.append(row)
        if buffer.count > 256 { buffer.removeFirst(buffer.count - 256) }
    }
    private static func finished() {
        writing = false
        flush()
    }
}

#endif

enum RemoteStatus: Equatable {
    case idle, opening, ready, verifying, unknown, unavailable, refused, inputRefused, revoked, outdated, exited
    var canRetry: Bool { self == .unknown || self == .unavailable || self == .refused || self == .inputRefused }
}

/// One ordered pump per selected view. No byte or completion is transferred
/// from a retired binding to a replacement, even if the opaque handle matches.
@MainActor
final class RemoteTransport: TerminalTransport {
    private let client: any RemoteOperations
    private weak var session: TerminalSession?
    private var task: Task<Void, Never>?
    private var pause: Task<Void, Never>?
    private var route: UInt64 = 0
    private var cursor: UInt64 = 0
    private struct QueuedInput {
        let bytes: Data; let joinsPrevious: Bool
#if KHOR_DEVICE_QA
        var timing: DeviceInputTiming.Commit? = nil
#endif
    }
    private var input: [QueuedInput] = []
    private var mergeTail = false
    private var writesSinceRead = 0
    private var mustSuspend = false
    private var readingFile = false
    private var monitor: NWPathMonitor?
    private var lastPath: NWPath?
    private var retryRequested = false
    private var unresolved = false
    private struct InputBatch {
        let id = UUID()
        let deadline = ContinuousClock.now.advanced(by: .seconds(5))
    }
    private var batch: InputBatch?
    private var batchTimer: Task<Void, Never>?
    private var retryCount = 0
    private var desiredWrite = false
    private var opening = UUID()
    private(set) var status = RemoteStatus.idle {
        didSet { if status != oldValue { onStatus?(status) } }
    }
    var onStatus: ((RemoteStatus) -> Void)?

    init(client: any RemoteOperations = RemoteClient()) { self.client = client }

    func start(_ session: TerminalSession, watchPath: Bool = true) {
        guard task == nil else { return }
        self.session = session
        if watchPath {
            let monitor = NWPathMonitor()
            monitor.pathUpdateHandler = { [weak self] path in
                Task { @MainActor in
                    guard let self else { return }
                    let previous = self.lastPath
                    self.lastPath = path
                    if let previous, previous != path { self.pathChanged() }
                    self.pause?.cancel()
                }
            }
            self.monitor = monitor
            monitor.start(queue: DispatchQueue(label: "dev.khor.mobile.path"))
        }
        task = Task {
            await drive(session)
            monitor?.cancel()
            await client.close()
            monitor = nil
            task = nil
        }
    }

    func stop() {
#if KHOR_DEVICE_QA
        if let current = session?.binding {
            DeviceQA.inputTiming.interrupt(current)
            DeviceQA.inputTimingChanged()
        }
#endif
        monitor?.cancel()
        task?.cancel()
        pause?.cancel()
        batchTimer?.cancel()
        batchTimer = nil
        batch = nil
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.discardedCommits(input.compactMap(\.timing).count)
#endif
        input.removeAll()
        mergeTail = false
        writesSinceRead = 0
        opening = UUID()
    }

    func pathChanged() {
#if KHOR_DEVICE_QA
        DeviceQA.record(.pathChanged)
#endif
        guard let session, session.active else { return }
        if session.binding != nil {
            // A newly available route starts a fresh recovery budget.
            // Preserve the binding and any unresolved input receipt.
            retryCount = 0
            retryRequested = true
            // An in-flight recovery already owns the suspended proof. Do not
            // retire its binding or request a second Suspend.
            if session.state != .reconnecting { session.revalidate() }
            pause?.cancel()
        }
        else if status == .unavailable { retry() }
    }

    func sceneActive() {
#if KHOR_DEVICE_QA
        DeviceQA.record(.foreground)
#endif
    }

    func sceneInactive() {
#if KHOR_DEVICE_QA
        DeviceQA.record(.inactive)
#endif
        opening = UUID()
    }

    func retry() {
        guard status.canRetry else { return }
        if status == .inputRefused { session?.revalidate() }
        retryRequested = true
        retryCount = 0
        pause?.cancel()
    }

    // Only adjacent unsent plain text is compatible. CR/LF, escape, delete,
    // bracketed paste and every Unicode control stay independent commands.
    static func mergeable(_ bytes: Data) -> Bool {
        guard !bytes.isEmpty, let text = String(data: bytes, encoding: .utf8) else { return false }
        return !text.unicodeScalars.contains {
            switch $0.properties.generalCategory {
            case .control, .format, .lineSeparator, .paragraphSeparator: return true
            default: return false
            }
        }
    }

    func enqueue(_ write: TerminalWrite, for binding: TerminalBinding) throws {
        guard session?.binding == binding, session?.state == .ready(.control),
              !mustSuspend, route != 0 else { throw TerminalError.staleBinding }
        switch write {
        case .input(let data):
            guard input.count < 32 else { throw TerminalError.inputQueueFull }
            guard data.count <= 1024 else { throw TerminalError.disconnected }
            let compatible = Self.mergeable(data)
#if KHOR_DEVICE_QA
            var queued = QueuedInput(bytes: data, joinsPrevious: compatible && mergeTail)
            queued.timing = DeviceQA.inputTiming.admitted()
#else
            let queued = QueuedInput(bytes: data, joinsPrevious: compatible && mergeTail)
#endif
            input.append(queued)
            mergeTail = compatible
            pause?.cancel()
        case .resize, .response:
            // The remote protocol currently has no device-reply or resize
            // action. Never translate those events into Shell input.
            break
        }
    }

    func hasUnsentInput(for binding: TerminalBinding) -> Bool {
        session?.binding == binding && !input.isEmpty
    }

    func disconnect(_ binding: TerminalBinding) {
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.interrupt(binding)
        DeviceQA.inputTimingChanged()
#endif
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.discardedCommits(input.compactMap(\.timing).count)
#endif
        input.removeAll()
        mergeTail = false
        writesSinceRead = 0
        mustSuspend = true
        retryCount = 0
        pause?.cancel()
    }

    func revalidate(_ binding: TerminalBinding) {
        retryRequested = true
        pause?.cancel()
    }

    func readFile(offset: UInt64, for binding: TerminalBinding) async throws -> RemoteFile {
        guard !readingFile, session?.binding == binding, let session,
              case .ready = session.state else { throw TerminalError.staleBinding }
#if KHOR_DEVICE_QA
        DeviceQA.record(.fileStarted)
#endif
        readingFile = true
        defer { readingFile = false }
        let chunk: RemoteFile
        do { chunk = try await client.file(offset, on: route) }
        catch {
            if session.binding == binding { _ = retire(error, session, binding) }
            throw error
        }
        guard session.binding == binding, case .ready = session.state else { throw TerminalError.staleBinding }
#if KHOR_DEVICE_QA
        DeviceQA.record(.fileCompleted)
#endif
        return chunk
    }

    private func retire(_ error: Error, _ session: TerminalSession, _ current: TerminalBinding) -> Bool {
        guard case TerminalError.rejected(let code) = error,
              code == KHOR_TRANSPORT_REVOKED || code == KHOR_TRANSPORT_STALE_TASK else { return false }
#if KHOR_DEVICE_QA
        DeviceQA.record(.revoked)
#endif
        session.revoke(current)
        status = code == KHOR_TRANSPORT_REVOKED ? .revoked : .outdated
        return true
    }

    private func idle(_ ms: Int) async {
        let sleep = Task { try? await Task.sleep(for: .milliseconds(ms)); return }
        pause = sleep
        await sleep.value
        pause = nil
    }

    private func open(_ session: TerminalSession) async -> UInt64? {
        while !Task.isCancelled {
            if !session.active || (status.canRetry && !retryRequested) {
                await idle(1000)
                continue
            }
            retryRequested = false
            let attempt = opening
#if KHOR_DEVICE_QA
        DeviceQA.record(.opening)
#endif
            status = .opening
            do {
                let (handle, initialRoute, write) = try await client.open()
                guard !Task.isCancelled, opening == attempt, session.active else {
                    await client.close()
                    continue
                }
                route = initialRoute
                desiredWrite = write
                try session.attach(authority: handle, access: write ? .control : .observe)
#if KHOR_DEVICE_QA
        DeviceQA.record(.attached)
#endif
                status = .ready
                return handle
            } catch {
                await client.close()
                guard opening == attempt else { continue }
                if case TerminalError.rejected(let code) = error, code == KHOR_TRANSPORT_STALE_TASK {
                    status = .outdated
                    return nil
                }
                if case TerminalError.rejected(let code) = error, code == KHOR_TRANSPORT_REJECTED {
                    status = .refused
                } else { status = .unavailable }
            }
        }
        return nil
    }

    private func unknown(_ session: TerminalSession, _ current: TerminalBinding, batch id: UUID) {
        guard batch?.id == id, session.binding == current else { return }
        // The original in-flight batch remains unknown. These later edits,
        // however, are definitely unsent and must not disappear behind a
        // successful explicit check followed by a fresh Return.
        if !input.isEmpty { session.noteDiscardedInput(for: current) }
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.discardedCommits(input.compactMap(\.timing).count)
#endif
        input.removeAll()
        mergeTail = false
        writesSinceRead = 0
        // Expiry is not evidence that the original Input failed. Keep its
        // number and the real terminal; do not cover an authority/route error.
        guard case .ready = session.state else { return }
        if session.state == .ready(.control) {
            do { try session.setAccess(.observe, for: current) }
            catch { return }
        }
        guard status == .ready || status == .verifying || status == .unknown else { return }
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.unknown(id)
        if status != .unknown { DeviceQA.record(.receiptUnknown) }
#endif
        status = .unknown
    }

    private func beginBatch(_ session: TerminalSession, _ current: TerminalBinding) -> InputBatch {
        let fresh = InputBatch()
        batch = fresh
        batchTimer?.cancel()
        batchTimer = Task { [weak self] in
            try? await Task.sleep(until: fresh.deadline, clock: .continuous)
            guard !Task.isCancelled else { return }
            self?.unknown(session, current, batch: fresh.id)
        }
        return fresh
    }

    private func confirm(_ session: TerminalSession, _ current: TerminalBinding, batch id: UUID,
                         before deadline: ContinuousClock.Instant) throws {
        guard batch?.id == id, session.binding == current, !Task.isCancelled,
              session.active, !mustSuspend else { return }
        guard ContinuousClock.now < deadline else {
            unknown(session, current, batch: id)
            return
        }
        if desiredWrite, session.state != .ready(.control) {
            try session.setAccess(.control, for: current)
        }
        guard batch?.id == id, session.binding == current, session.active, !mustSuspend else { return }
        guard ContinuousClock.now < deadline else {
            unknown(session, current, batch: id)
            return
        }
        unresolved = false
        batchTimer?.cancel()
        batchTimer = nil
        batch = nil
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.confirmed(id)
        DeviceQA.record(.receiptConfirmed)
#endif
        status = .ready
    }

    private func verify(_ session: TerminalSession, _ current: TerminalBinding, explicit: Bool = false) async throws {
        guard let original = batch else { return }
        // A user's explicit check is still a fresh lookup of the same number.
        // It neither reopens the expired automatic window nor replays keys.
        let deadline = explicit ? ContinuousClock.now.advanced(by: .seconds(5)) : original.deadline
        guard ContinuousClock.now < deadline else {
            unknown(session, current, batch: original.id)
            return
        }
#if KHOR_DEVICE_QA
        DeviceQA.record(.receiptChecking)
#endif
        status = .verifying
        retryRequested = false
        for delay in [0, 80, 160, 320, 640] {
            guard ContinuousClock.now.advanced(by: .milliseconds(delay)) < deadline else { break }
            if delay != 0 { await idle(delay) }
            guard batch?.id == original.id, session.binding == current, !Task.isCancelled,
                  session.active, !mustSuspend else { return }
            guard ContinuousClock.now < deadline else { break }
            do {
                let confirmed = try await client.checkReceipt(batch: original.id, before: deadline)
                guard batch?.id == original.id, session.binding == current, !Task.isCancelled,
                      session.active, !mustSuspend else { return }
                guard ContinuousClock.now < deadline else { break }
                if confirmed {
                    try confirm(session, current, batch: original.id, before: deadline)
                    return
                }
            } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_UNCONFIRMED {
                continue
            }
        }
        unknown(session, current, batch: original.id)
    }

    // Keep the fast-backend eight-write ceiling, but hand back the lane after
    // one slow confirmation. This is scheduling only, never an authority TTL.
    static func needsRead(after writes: Int, elapsed: Duration) -> Bool {
        writes >= 8 || (writes > 0 && elapsed >= .milliseconds(40))
    }

    private func drive(_ session: TerminalSession) async {
        guard let handle = await open(session) else { return }
        var readAt = ContinuousClock.now
        var delay = 40
        while !Task.isCancelled, let current = session.binding, current.authority == handle {
            do {
                if mustSuspend {
                    mustSuspend = false
                    try await client.suspend()
                    continue
                }
                switch session.state {
                case .detached:
                    return
                case .suspended:
                    await idle(1000)
                case .reconnecting:
                    if lastPath?.status == .unsatisfied || (retryCount >= 3 && !retryRequested) {
                        status = .unavailable
                        await idle(1000)
                        continue
                    }
                    retryRequested = false
#if KHOR_DEVICE_QA
        DeviceQA.record(.reconnecting)
#endif
                    let (newRoute, write) = try await client.reconnect()
                    guard session.binding == current else { continue }
                    route = newRoute
                    desiredWrite = write
                    // No write until both the original authority and, if
                    // necessary, the previous operation have been confirmed.
                    try session.finishReconnect(current, access: write && !unresolved ? .control : .observe)
#if KHOR_DEVICE_QA
        DeviceQA.record(.recovered)
#endif
                    retryCount = 0
                    readAt = ContinuousClock.now
                    delay = 40
                    if unresolved {
                        // The reconnect and original binding were authenticated
                        // above. Retire the old route error before checking the
                        // original batch; expiry must expose its existing check.
                        status = .verifying
                        try await verify(session, current)
                    }
                    else { status = .ready }
                case .ready:
                    guard session.active else { continue }
                    if unresolved && retryRequested {
                        try await verify(session, current, explicit: true)
                        continue
                    }
                    if !unresolved && !input.isEmpty
                        && !Self.needsRead(after: writesSinceRead, elapsed: readAt.duration(to: ContinuousClock.now)) {
                        let first = input.removeFirst()
                        var bytes = first.bytes
#if KHOR_DEVICE_QA
                        var observations = first.timing.map { [$0] } ?? []
#endif
                        // Preserve the original 32-event capacity. Coalesce only
                        // after dequeue, never mutate in-flight or unknown bytes.
                        while let next = input.first, next.joinsPrevious,
                              bytes.count + next.bytes.count <= 1024 {
                            let dequeued = input.removeFirst()
                            bytes.append(dequeued.bytes)
#if KHOR_DEVICE_QA
                            if let observation = dequeued.timing { observations.append(observation) }
#endif
                        }
                        if input.isEmpty { mergeTail = false }
                        writesSinceRead += 1
                        unresolved = true
                        let original = beginBatch(session, current)
#if KHOR_DEVICE_QA
                        DeviceQA.inputTiming.dispatch(observations, batch: original.id, binding: current)
#endif
                        let confirmed: Bool
                        do {
#if KHOR_DEVICE_QA
                            DeviceQA.record(.inputDispatch)
                            defer { DeviceQA.inputTiming.returned(original.id) }
#endif
                            confirmed = try await client.type(bytes, on: route, batch: original.id, before: original.deadline)
                        } catch TerminalError.rejected(let code) where code != KHOR_TRANSPORT_REVOKED
                            && code != KHOR_TRANSPORT_STALE_TASK {
                            guard session.binding == current else { continue }
                            // A possibly dispatched write returns UNCONFIRMED
                            // and is handled inside the client. Other rejection
                            // here was before the executor offered a number.
                            unresolved = false
                            batchTimer?.cancel()
                            batchTimer = nil
                            batch = nil
                            // Queued edits are definitely unsent. REJECTED also
                            // identifies this current pre-offer edit as unsent;
                            // unknown/revoked/stale keep their original paths.
                            if !input.isEmpty || code == KHOR_TRANSPORT_REJECTED {
                                session.noteDiscardedInput(for: current)
                            }
#if KHOR_DEVICE_QA
                            DeviceQA.inputTiming.discardedCommits(input.compactMap(\.timing).count)
#endif
                            input.removeAll()
                            mergeTail = false
                            writesSinceRead = 0
                            try session.setAccess(.observe, for: current)
                            status = .inputRefused
                            continue
                        }
                        guard batch?.id == original.id, session.binding == current else { continue }
                        if confirmed { try confirm(session, current, batch: original.id, before: original.deadline) }
                        else { try await verify(session, current) }
                        delay = 40
                        // Always return through cancellation, suspend, binding
                        // and retry checks. A slow batch yields to Read on the
                        // next turn; fast batches retain the eight-write bound.
                        continue
                    }
#if KHOR_DEVICE_QA
                    let readObservation = DeviceQA.inputTiming.readBegan(current)
#endif
                    let output: TerminalOutput
                    if unresolved, let original = batch, ContinuousClock.now < original.deadline {
                        do { output = try await client.read(cursor, on: route, before: original.deadline) }
                        catch TerminalError.rejected(let code) where ContinuousClock.now >= original.deadline
                            && (code == KHOR_TRANSPORT_UNCONFIRMED || code == KHOR_TRANSPORT_UNAVAILABLE) {
                            unknown(session, current, batch: original.id)
                            continue
                        }
                    } else {
                        // After expiry output remains readable on its own live
                        // authority. It cannot confirm or replay the old Input.
                        output = try await client.read(cursor, on: route)
                    }
#if KHOR_DEVICE_QA
                    let readEnded = DeviceQA.timestamp()
#endif
                    guard !Task.isCancelled, session.active, !mustSuspend,
                          session.binding == current else { continue }
                    guard case .ready = session.state else { continue }
                    writesSinceRead = 0
                    readAt = ContinuousClock.now
                    guard !output.gap, output.start == cursor,
                          output.next >= cursor, output.next - cursor == UInt64(output.bytes.count)
                    else { throw TerminalError.invalidFrame }
                    if !output.bytes.isEmpty {
                        try session.receive(Data(output.bytes), for: current)
#if KHOR_DEVICE_QA
                        DeviceQA.inputTiming.fed(readObservation, readEnded: readEnded)
#endif
                        cursor = output.next
                        delay = 40
                    } else if output.exited {
                        try session.setAccess(.observe, for: current)
                        status = .exited
                        return
                    } else if input.isEmpty {
                        await idle(delay)
                        delay = min(500, delay * 2)
                    }
                }
            } catch {
                guard session.binding == current else { continue }
                if retire(error, session, current) { return }
                status = .unavailable
                if case .ready = session.state {
                    session.revalidate()
                } else {
                    retryCount += 1
                    await idle(250 * min(retryCount, 3))
                }
            }
        }
    }
}
