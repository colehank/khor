import Foundation

struct DeviceRoute: Codable, Equatable {
    let node, bind, hint: String
    var publicRelay: String?

    // Only the explicit public relay form can create an in-memory override.
    // The Rust host checks the effective policy again before every checkout.
    static func publicRoute(node: String, origin: String) -> Self? {
        guard !node.isEmpty, origin.hasPrefix("https://"),
              let url = URLComponents(string: origin), let host = url.host, !host.isEmpty,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
              url.path.isEmpty || url.path == "/" else { return nil }
        return Self(node: node, bind: "relay", hint: "relay", publicRelay: origin)
    }
}

struct PairProposal: Decodable {
    let proposal: UInt64
    let seconds: Int
}

struct DeviceResource: Decodable, Equatable {
    let resource, generation, kind, capability, availability: String
    let inputReady, writerAttached: Bool?

    var selectable: Bool {
        guard availability == "available" else { return false }
        switch (kind, capability) {
        case ("file", "read"), ("session", "view"): return true
        case ("session", "input"): return inputReady == true && writerAttached == false
        default: return false
        }
    }
}

struct DeviceCatalog {
    let route: DeviceRoute
    let resources: [DeviceResource]
    let sourcesConfirmed: Bool

    func choose(actor: String, session: DeviceResource, file: DeviceResource?) throws -> Selection {
        guard session.kind == "session", session.selectable, resources.contains(session),
              actor != route.node else { throw TerminalError.staleBinding }
        var document: Selection.FileTarget?
        if let file {
            guard sourcesConfirmed, file.kind == "file", file.selectable, resources.contains(file)
            else { throw TerminalError.staleBinding }
            document = Selection.FileTarget(resource: file.resource, generation: file.generation)
        }
        return Selection(actor: actor, node: route.node, session: session.resource,
                         generation: session.generation, attachment: UUID().uuidString.lowercased(),
                         write: session.capability == "input", bind: route.bind, hint: route.hint,
                         file: document, publicRelay: route.publicRelay)
    }
}

/// The store location is local to this installation. No pairing data can
/// specify an identity path, server credential, resource grant or command.
actor DeviceDirectory {
    private let base = URL.applicationSupportDirectory
    private struct Cursor: Codable { let position: Int; let snapshot: String }
    private struct Action: Encodable {
        let op: String
        var actor: String?
        var node: String?
        var bind: String?
        var hint: String?
        var proposal: UInt64?
        var offset: Int?
        var cursor: Cursor?
        var query: ReviewQuery?
    }
    private struct Envelope: Encodable {
        let version = Int(KHOR_TRANSPORT_VERSION)
        let store: String
        let action: Action
        let public_relay: String?
    }
    private struct Identity: Decodable { let actor: String? }
    private struct Peers: Decodable { let ids: [String]; let more: Bool }
    private struct Confirmation: Decodable { let paired: Bool }
    private struct Cancellation: Decodable {}
    private struct Resources: Decodable {
        let entries: [DeviceResource]
        let sourcesConfirmed: Bool
        let next: Cursor?
    }

    private func run<T: Decodable>(_ action: Action, relay: String? = nil) throws -> T {
        try Task.checkCancellation()
        let store = base.appendingPathComponent("device", isDirectory: true)
        let request = try packet(Envelope(store: store.path, action: action, public_relay: relay))
        return try decodePage(khor_transport_directory(request))
    }

    func identity(create: Bool = false) throws -> String? {
        if create {
            try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        }
        let response: Identity = try run(Action(op: create ? "initialize" : "identity"))
        return response.actor
    }

    func peers(_ actor: String) throws -> [String] {
        var devices: [String] = []
        while true {
            let page: Peers = try run(Action(op: "peers", actor: actor, offset: devices.count))
            guard page.ids.count <= 32, devices.count + page.ids.count <= 4096,
                  !page.more || !page.ids.isEmpty else { throw TerminalError.invalidFrame }
            devices.append(contentsOf: page.ids)
            if !page.more { return devices }
        }
    }

    func preview(_ actor: String, route: DeviceRoute) throws -> PairProposal {
        try run(Action(op: "preview", actor: actor, node: route.node, bind: route.bind, hint: route.hint),
                relay: route.publicRelay)
    }

    func cancel(_ actor: String, node: String, proposal: UInt64) throws {
        let _: Cancellation = try run(Action(op: "cancel", actor: actor, node: node, proposal: proposal))
    }

    func confirm(_ actor: String, node: String, proposal: UInt64) throws {
        let state: Confirmation = try run(Action(op: "confirm", actor: actor, node: node, proposal: proposal))
        guard state.paired else { throw TerminalError.staleBinding }
    }

    func remove(_ actor: String, node: String) throws {
        let state: Confirmation = try run(Action(op: "remove", actor: actor, node: node))
        guard !state.paired else { throw TerminalError.staleBinding }
    }

    func review(_ actor: String, route: DeviceRoute, query: ReviewQuery) throws -> ReviewPage {
        try run(Action(op: "review", actor: actor, node: route.node, bind: route.bind,
                       hint: route.hint, query: query), relay: route.publicRelay)
    }

    func inspect(_ actor: String, route: DeviceRoute) throws -> DeviceCatalog {
        var cursor: Cursor?
        var entries: [DeviceResource] = []
        var sources: Bool?
        repeat {
            let page: Resources = try run(Action(op: "catalog", actor: actor, node: route.node,
                                                  bind: route.bind, hint: route.hint, cursor: cursor),
                                          relay: route.publicRelay)
            guard page.entries.count <= 8, entries.count + page.entries.count <= 4096,
                  sources == nil || sources == page.sourcesConfirmed,
                  page.sourcesConfirmed || page.entries.allSatisfy({ $0.kind == "session" })
            else { throw TerminalError.invalidFrame }
            sources = page.sourcesConfirmed
            entries.append(contentsOf: page.entries)
            if let next = page.next {
                guard next.position == entries.count, !page.entries.isEmpty,
                      cursor == nil || cursor?.snapshot == next.snapshot else { throw TerminalError.invalidFrame }
            }
            cursor = page.next
        } while cursor != nil
        return DeviceCatalog(route: route, resources: entries, sourcesConfirmed: sources == true)
    }
}
