import Foundation

struct TaskRef: Codable, Equatable {
    let node, store, task: String
}

struct TaskBinding: Codable, Equatable {
    let task: TaskRef
    let revision: UInt64
    let node, session, generation: String
}

/// Journal only selection, user-provided label and stable request identifiers.
/// Never record PTY output, file contents, grants or a replayable input.
struct TaskEntry: Codable, Equatable {
    let actor, node, session, generation, label, store, request: String
    var reference: TaskRef?

    func matches(_ target: Selection) -> Bool {
        actor == target.actor && node == target.node && session == target.session
            && generation == target.generation && target.task == nil
    }
}

enum TaskPhase: String, Decodable {
    case draft, ready, running, blocked
    case reconcile = "needs_reconciliation"
    case results = "results_available"

    var label: String {
        switch self {
        case .draft: "草稿"
        case .ready: "就绪"
        case .running: "执行中"
        case .reconcile: "待核实"
        case .results: "已有结果"
        case .blocked: "受阻"
        }
    }
}

enum RunPhase: String, Decodable {
    case pending, working, completed, denied, failed
    case reconcile = "needs_reconciliation"

    var label: String {
        switch self {
        case .pending: "等待执行"
        case .working: "执行中"
        case .completed: "已完成"
        case .denied: "执行被拒绝"
        case .failed: "执行失败"
        case .reconcile: "结果待核实"
        }
    }
}

struct TaskView: Equatable {
    let entry: TaskEntry
    let phase: TaskPhase
    let latestRun: RunPhase?
    let terminalDenied: Bool
    let revision: UInt64
    let binding: TaskBinding?
}

private struct Action: Encodable {
    let op: String
    var store: String?
    var request: String?
    var goal: String?
    var task: TaskRef?
    var revision: UInt64?
}

private struct Envelope: Encodable {
    let launch: Launch
    let action: Action
}

private struct ResultEnvelope: Decodable {
    let store: String
    let phase: TaskPhase?
    let latest_run: RunPhase?
    let terminal_denied: Bool
    let task: TaskRef?
    let revision: UInt64?
    let binding: TaskBinding?
}

actor TaskDirectory {
    private let journal = URL.applicationSupportDirectory.appendingPathComponent("task-history-v1.json")

    private static func read<T: Decodable>(_ type: T.Type, at path: URL, limit: Int) throws -> T {
        guard let size = try path.resourceValues(forKeys: [.fileSizeKey]).fileSize,
              size <= limit else { throw TerminalError.invalidFrame }
        return try JSONDecoder().decode(type, from: Data(contentsOf: path))
    }

    static func readProfiles() throws -> [Selection] {
        let root = URL.applicationSupportDirectory
        let multiple = root.appendingPathComponent("mobile-targets.json")
        let single = root.appendingPathComponent("mobile-selection.json")
        let result: [Selection]
        if FileManager.default.fileExists(atPath: multiple.path) {
            result = try read([Selection].self, at: multiple, limit: 128 * 1024)
        } else if FileManager.default.fileExists(atPath: single.path) {
            result = [try read(Selection.self, at: single, limit: 8192)]
        } else { return [] }
        guard result.count <= 64, result.allSatisfy({ $0.task == nil && $0.actor != $0.node })
        else { throw TerminalError.invalidFrame }
        return result
    }

    func profiles() throws -> [Selection] { try Self.readProfiles() }

    private func entries() throws -> [TaskEntry] {
        guard FileManager.default.fileExists(atPath: journal.path) else { return [] }
        return try Self.read([TaskEntry].self, at: journal, limit: 1024 * 1024)
    }

    func entries(for target: Selection) throws -> [TaskEntry] {
        try entries().filter { $0.matches(target) }
    }

    private func save(_ entry: TaskEntry) throws {
        var all = try entries()
        all.removeAll { $0.request == entry.request }
        all.insert(entry, at: 0)
        // An unresolved request must never be evicted to make room for a new one.
        let body = try JSONEncoder().encode(all)
        guard body.count <= 1024 * 1024 else { throw TerminalError.invalidFrame }
        try body.write(to: journal, options: [.atomic, .completeFileProtection])
    }

    private func run(_ target: Selection, _ action: Action,
                     epoch: UInt64 = khor_transport_task_epoch()) throws -> ResultEnvelope {
        let request = try packet(Envelope(launch: Launch(target, epoch: epoch), action: action))
        try Task.checkCancellation()
        return try decodePage(khor_transport_task(request))
    }

    private func update(_ target: Selection, _ entry: TaskEntry, _ result: ResultEnvelope) throws -> TaskView {
        guard let ref = result.task, let phase = result.phase, let revision = result.revision, revision > 0,
              !result.terminal_denied || result.binding == nil,
              result.store == entry.store, ref.node == target.node, ref.store == entry.store,
              entry.reference == nil || entry.reference == ref else { throw TerminalError.staleBinding }
        if let binding = result.binding {
            guard binding == TaskBinding(task: ref, revision: revision, node: target.node,
                                         session: target.session, generation: target.generation)
            else { throw TerminalError.staleBinding }
        }
        var confirmed = entry
        confirmed.reference = ref
        if confirmed != entry { try save(confirmed) }
        return TaskView(entry: confirmed, phase: phase, latestRun: result.latest_run,
                        terminalDenied: result.terminal_denied, revision: revision, binding: result.binding)
    }

    func create(_ target: Selection, goal: String) throws -> TaskView {
        let title = goal.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title.utf8.count <= 512 else { throw TerminalError.invalidFrame }
        // A path or lifecycle change between Info and Submit invalidates this
        // operation. Its original journal entry can only be looked up.
        let epoch = khor_transport_task_epoch()
        let store = try run(target, Action(op: "info"), epoch: epoch).store
        try Task.checkCancellation()
        let entry = TaskEntry(actor: target.actor, node: target.node, session: target.session,
                              generation: target.generation, label: title, store: store,
                              request: UUID().uuidString.lowercased())
        try save(entry)
        let action = Action(op: "submit", store: store, request: entry.request, goal: title)
        return try update(target, entry, run(target, action, epoch: epoch))
    }

    func inspect(_ target: Selection, entry: TaskEntry) throws -> TaskView {
        guard entry.matches(target) else { throw TerminalError.staleBinding }
        // Recovery is a read. There is deliberately no fallback to Submit.
        let action: Action
        if let ref = entry.reference { action = Action(op: "inspect", task: ref) }
        else { action = Action(op: "lookup", store: entry.store, request: entry.request) }
        return try update(target, entry, run(target, action))
    }

    func find(_ target: Selection, store: String, id: String) throws -> TaskView {
        let ref = TaskRef(node: target.node, store: store, task: id)
        if let saved = try entries(for: target).first(where: { $0.reference == ref }) {
            return try inspect(target, entry: saved)
        }
        let entry = TaskEntry(actor: target.actor, node: target.node, session: target.session,
                              generation: target.generation, label: id, store: store,
                              request: UUID().uuidString.lowercased(), reference: ref)
        let view = try inspect(target, entry: entry)
        try save(view.entry)
        return view
    }

    func bind(_ target: Selection, view: TaskView) throws -> TaskView {
        guard target.write, view.entry.matches(target), view.binding == nil, !view.terminalDenied,
              let ref = view.entry.reference else { throw TerminalError.staleBinding }
        let action = Action(op: "bind", task: ref, revision: view.revision)
        let confirmed = try update(target, view.entry, run(target, action))
        guard confirmed.revision == view.revision, confirmed.binding != nil
        else { throw TerminalError.staleBinding }
        return confirmed
    }
}
