import Foundation

/// Written only by an onboarding/selection surface. A selection conveys no
/// authority and never controls the private identity path.
struct Selection: Codable, Equatable {
    let actor, node, session, generation, attachment: String
    let write: Bool
    let bind, hint: String
    let file: FileTarget?
    var task: TaskBinding?
    // Never import a public service from stored selection files. A fresh
    // explicit choice goes on the outer launch envelope only.
    var publicRelay: String?
    var publicRelayMode: PublicRelayMode?
    private enum CodingKeys: String, CodingKey {
        case actor, node, session, generation, attachment, write, bind, hint, file, task
    }
    struct FileTarget: Codable, Equatable { let resource, generation: String }
}

struct Launch: Encodable {
    let version = Int(KHOR_TRANSPORT_VERSION)
    let store: String
    let network: Bool
    let public_relay: String?
    let public_relay_mode: String?
    let selection: Selection
    let epoch: UInt64?

    init(_ selection: Selection, epoch: UInt64? = nil) {
        self.epoch = epoch
        let device = URL.applicationSupportDirectory.appendingPathComponent("device", isDirectory: true)
        store = device.path
        network = FileManager.default.fileExists(atPath: device.appendingPathComponent("network.json").path)
        public_relay = selection.publicRelay
        public_relay_mode = selection.publicRelayMode?.rawValue
        self.selection = selection
    }
}

private struct Command: Encodable {
    let op: String
    var cursor: UInt64?
    var request: UInt64?
    var bytes: [UInt8]?
    var offset: UInt64?
    var bind: String?
    var hint: String?
    var within_ms: UInt64?
}

struct TerminalOutput: Decodable {
    let start, next: UInt64
    let bytes: [UInt8]
    let gap, exited: Bool
}

struct RemoteFile: Decodable {
    let offset, length: UInt64
    let bytes: [UInt8]
    let revision: String
    let eof: Bool
}

private struct ResultBody<T: Decodable>: Decodable {
    let value: T
}
private struct Attachment: Decodable {
    let write: Bool
}
private struct Receipt: Decodable {
    let request: UInt64
    let delivered: Bool
}

func packet<T: Encodable>(_ value: T) throws -> KhorTransportRequest {
    let body = try JSONEncoder().encode(value)
    var result = KhorTransportRequest()
    let prefix = MemoryLayout<UInt32>.size
    guard body.count <= MemoryLayout<KhorTransportRequest>.size - prefix else { throw TerminalError.invalidFrame }
    result.length = UInt32(body.count)
    // Swift cannot import an 8192-byte C array. Bridge.h layout is checked at build time.
    withUnsafeMutableBytes(of: &result) { $0.dropFirst(prefix).copyBytes(from: body) }
    return result
}


func decodePage<T: Decodable>(_ response: KhorTransportPage) throws -> T {
    var page = response
    guard page.code == 0 else { throw TerminalError.rejected(page.code) }
    let prefix = 2 * MemoryLayout<UInt32>.size
    let count = Int(page.length)
    guard count > 0, count <= MemoryLayout<KhorTransportPage>.size - prefix
    else { throw TerminalError.invalidFrame }
    let data = withUnsafeBytes(of: &page) { Data($0.dropFirst(prefix).prefix(count)) }
    return try JSONDecoder().decode(T.self, from: data)
}

/// All blocking foreign calls run off the main actor. This lane alone owns
/// the handle, the current route and the pending input receipt.
protocol RemoteOperations: Actor {
    func open() throws -> (UInt64, UInt64, Bool)
    func suspend() throws
    func reconnect() throws -> (UInt64, Bool)
    func checkReceipt() throws -> Bool
    func type(_ bytes: Data, on expected: UInt64) throws -> Bool
    func read(_ cursor: UInt64, on expected: UInt64) throws -> TerminalOutput
    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile
    func close()
    func type(_ bytes: Data, on expected: UInt64, batch: UUID, before: ContinuousClock.Instant) throws -> Bool
    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool
    func read(_ cursor: UInt64, on expected: UInt64, before: ContinuousClock.Instant) throws -> TerminalOutput
}

extension RemoteOperations {
    // Controlled native peers retain the same blocking boundary. The UI must
    // reject their late completion even when a backend cannot cancel its call.
    func type(_ bytes: Data, on expected: UInt64, batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        try type(bytes, on: expected)
    }
    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool { try checkReceipt() }
    func read(_ cursor: UInt64, on expected: UInt64, before: ContinuousClock.Instant) throws -> TerminalOutput {
        try read(cursor, on: expected)
    }
}

actor RemoteClient: RemoteOperations {
#if KHOR_DEVICE_QA
    private var qaReadTracker = DeviceQA.ReadTracker()
    private var qaReadSampler = DeviceQA.ReadSampler()
#endif
    private var handle: UInt64 = 0
    private var route: UInt64 = 0
    private var pending: UInt64 = 0
    private var inputBatch: (id: UUID, request: UInt64)?
    private var selection: Selection?
    private var suspended = false
    private var revoked = false

    private let selected: Selection?
    init(selected: Selection? = nil) { self.selected = selected }

    func open() throws -> (UInt64, UInt64, Bool) {
        guard handle == 0 else { throw TerminalError.staleBinding }
        let choice: Selection
        if let selected { choice = selected }
        else {
            #if KHOR_REMOTE_TEST && targetEnvironment(simulator)
            guard let profile = try TaskDirectory.readProfiles().first else { throw TerminalError.invalidFrame }
            choice = profile
            #else
            throw TerminalError.staleBinding
            #endif
        }
        let launch = Launch(choice, epoch: choice.task == nil ? nil : khor_transport_task_epoch())
        try Task.checkCancellation()
        let reply = khor_transport_open(try packet(launch))
        guard reply.code == 0, reply.handle != 0 else { throw TerminalError.rejected(reply.code) }
        handle = reply.handle
#if KHOR_DEVICE_QA
        qaReadTracker = DeviceQA.ReadTracker()
#endif
        pending = 0
        inputBatch = nil
        suspended = false
        revoked = false
        route = reply.route
        selection = choice
        return (handle, route, choice.write)
    }

    private func call(_ command: Command) throws -> Data {
        guard handle != 0 else { throw TerminalError.disconnected }
        guard !revoked else { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REVOKED)) }
        let reply = khor_transport_call(handle, route, try packet(command))
        if reply.handle == handle {
            pending = reply.pending
            if reply.code == KHOR_TRANSPORT_REVOKED || reply.code == KHOR_TRANSPORT_STALE_TASK { revoked = true }
        }
        guard reply.code == 0, reply.handle == handle, reply.route != 0 else {
            throw TerminalError.rejected(reply.code)
        }
        route = reply.route
        let length = Int(reply.length)
        guard length <= 128 * 1024 else { throw TerminalError.invalidFrame }
        var body = Data()
        body.reserveCapacity(length)
        var pageIndex: UInt32 = 0
        while body.count < length {
            var page = khor_transport_page(handle, route, reply.sequence, pageIndex)
            let count = Int(page.length)
            let prefix = 2 * MemoryLayout<UInt32>.size
            guard page.code == 0,
                  count == min(MemoryLayout<KhorTransportPage>.size - prefix, length - body.count)
            else { throw TerminalError.invalidFrame }
            withUnsafeBytes(of: &page) { body.append(contentsOf: $0.dropFirst(prefix).prefix(count)) }
            pageIndex += 1
        }
#if KHOR_DEVICE_QA
        struct QAEnvelope: Decodable { let _device_qa: DeviceQA.Evidence? }
        let visible = ["read", "input", "receipt", "reconnect"].contains(command.op)
        let evidence = visible ? (try? JSONDecoder().decode(QAEnvelope.self, from: body))?._device_qa : nil
        if let operation = DeviceQA.Operation(rawValue: command.op) {
            let firstRead = qaReadTracker.completed(operation)
            let now = DispatchTime.now().uptimeNanoseconds / 1_000_000
            if let skipped = qaReadSampler.accept(operation, path: evidence?.selected_path_after_response.rawValue ?? "unknown", first: firstRead, now: now) {
                DeviceQA.inbox.submit(DeviceQA.ResponseSample(operation: operation, evidence: evidence, firstRead: firstRead, skipped: skipped))
            }
        }
#endif
        return body
    }

    func suspend() throws {
        if suspended { return }
        _ = try call(Command(op: "suspend"))
        suspended = true
    }

    func reconnect() throws -> (UInt64, Bool) {
        guard suspended, let selection else { throw TerminalError.disconnected }
        let body = try call(Command(op: "reconnect", bind: selection.bind, hint: selection.hint))
        let attached = try JSONDecoder().decode(Attachment.self, from: body)
        suspended = false
        return (route, attached.write)
    }

    func checkReceipt() throws -> Bool {
        guard let original = inputBatch?.request ?? (pending == 0 ? nil : pending) else { return true }
        return try receipt(original, within: nil)
    }

    private func remaining(_ deadline: ContinuousClock.Instant) throws -> UInt64 {
        let remaining = ContinuousClock.now.duration(to: deadline).components
        let ms = remaining.seconds * 1000 + remaining.attoseconds / 1_000_000_000_000_000
        guard ms > 0 else { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_UNCONFIRMED)) }
        return UInt64(min(ms, 5000))
    }

    private func receipt(_ original: UInt64, within: UInt64?) throws -> Bool {
        let result = try call(Command(op: "receipt", request: original, within_ms: within))
        let receipt = try JSONDecoder().decode(Receipt.self, from: result)
        return receipt.request == original && receipt.delivered
    }

    func checkReceipt(batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        guard let original = inputBatch, original.id == batch else { throw TerminalError.staleBinding }
        return try receipt(original.request, within: remaining(before))
    }

    func type(_ bytes: Data, on expected: UInt64) throws -> Bool {
        try type(bytes, on: expected, within: nil, batch: nil)
    }

    func type(_ bytes: Data, on expected: UInt64, batch: UUID, before: ContinuousClock.Instant) throws -> Bool {
        // Compute after actor dequeue, not when a UI task joins the lane.
        let ms: UInt64
        do { ms = try remaining(before) }
        catch { throw TerminalError.rejected(Int32(KHOR_TRANSPORT_REJECTED)) } // This Input was not sent.
        return try type(bytes, on: expected, within: ms, batch: batch)
    }

    private func type(_ bytes: Data, on expected: UInt64, within: UInt64?, batch: UUID?) throws -> Bool {
        guard route == expected, !suspended, pending == 0 else { throw TerminalError.staleBinding }
        do {
            let body = try call(Command(op: "input", bytes: Array(bytes), within_ms: within))
            let receipt = try JSONDecoder().decode(Receipt.self, from: body)
            if let batch { inputBatch = (batch, receipt.request) }
            return receipt.delivered && pending == 0
        } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_UNCONFIRMED && pending != 0 {
            if let batch { inputBatch = (batch, pending) }
            return false
        }
    }

    func read(_ cursor: UInt64, on expected: UInt64) throws -> TerminalOutput {
        guard route == expected, !suspended else { throw TerminalError.staleBinding }
        let body = try call(Command(op: "read", cursor: cursor))
        return try JSONDecoder().decode(ResultBody<TerminalOutput>.self, from: body).value
    }

    func read(_ cursor: UInt64, on expected: UInt64, before: ContinuousClock.Instant) throws -> TerminalOutput {
        guard route == expected, !suspended else { throw TerminalError.staleBinding }
        let body = try call(Command(op: "read", cursor: cursor, within_ms: remaining(before)))
        return try JSONDecoder().decode(ResultBody<TerminalOutput>.self, from: body).value
    }

    func file(_ offset: UInt64, on expected: UInt64) throws -> RemoteFile {
        guard route == expected, !suspended else { throw TerminalError.staleBinding }
        let body = try call(Command(op: "file", offset: offset))
        return try JSONDecoder().decode(ResultBody<RemoteFile>.self, from: body).value
    }

    func close() {
        if handle != 0 {
            if !suspended && !revoked { _ = try? call(Command(op: "detach")) }
            _ = khor_transport_close(handle)
            handle = 0
            inputBatch = nil
        }
    }
}
