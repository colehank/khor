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
    var createdHere: Bool?
    var attempt: RunAttempt?
    var creator: CreatorSelection?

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
    var receipt: TaskReceipt?
}

private struct Action: Encodable {
    let op: String
    var store: String?
    var request: String?
    var goal: String?
    var task: TaskRef?
    var revision: UInt64?
    var command: ExecutionCommand?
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
    let detached: ExecutionPage?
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

    func deliveries(actor: String, route: DeviceRoute) throws -> [TaskEntry] {
        try entries().filter { $0.actor == actor && $0.node == route.node
            && $0.reference?.node == route.node }
    }

    /// A historical session locator cannot open a terminal or confer control.
    /// Only a read-only RunLookup and Inspect are issued here.
    func recovery(actor: String, route: DeviceRoute, entry: TaskEntry) throws -> TaskView {
        guard actor != route.node, try deliveries(actor: actor, route: route).contains(entry)
        else { throw TerminalError.staleBinding }
        let target = Selection(actor: actor, node: route.node, session: entry.session,
            generation: entry.generation, attachment: UUID().uuidString.lowercased(),
            write: false, bind: route.bind, hint: route.hint, file: nil, publicRelay: route.publicRelay, publicRelayMode: route.publicRelayMode)
        return try inspectPersisted(target, entry: entry)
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
                              request: UUID().uuidString.lowercased(), createdHere: true)
        try save(entry)
        let action = Action(op: "submit", store: store, request: entry.request, goal: title)
        return try update(target, entry, run(target, action, epoch: epoch))
    }

    func inspect(_ target: Selection, entry: TaskEntry) throws -> TaskView {
        guard entry.matches(target),
              let entry = try entries(for: target).first(where: { $0.request == entry.request })
        else { throw TerminalError.staleBinding }
        return try inspectPersisted(target, entry: entry)
    }

    private func inspectPersisted(_ target: Selection, entry: TaskEntry) throws -> TaskView {
        if let attempt = entry.attempt, let ref = entry.reference {
            let command = ExecutionCommand(kind: "receipt", attempt: attempt, task: ref)
            return try delivery(target, entry, run(target, Action(op: "detached", command: command)))
        }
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
        let view = try inspectPersisted(target, entry: entry)
        try save(view.entry)
        return view
    }

    func bind(_ target: Selection, view: TaskView) throws -> TaskView {
        guard target.write, view.entry.matches(target), view.binding == nil, !view.terminalDenied,
              view.entry.attempt == nil, view.phase == .draft,
              let ref = view.entry.reference else { throw TerminalError.staleBinding }
        let action = Action(op: "bind", task: ref, revision: view.revision)
        let confirmed = try update(target, view.entry, run(target, action))
        guard confirmed.revision == view.revision, confirmed.binding != nil
        else { throw TerminalError.staleBinding }
        return confirmed
    }

    private func draft(_ target: Selection, _ view: TaskView) throws -> ExecutionCommand.Draft {
        guard view.canPrepare(on: target), let ref = view.entry.reference,
              try entries(for: target).contains(view.entry)
        else { throw TerminalError.staleBinding }
        return ExecutionCommand.Draft(task: ref, revision: view.revision, origin: view.entry.request)
    }

    func routes(_ target: Selection, view: TaskView) throws -> [TaskRoute] {
        let epoch = khor_transport_task_epoch()
        let source = try draft(target, view)
        var result = [TaskRoute]()
        while true {
            let command = ExecutionCommand(kind: "choices", draft: source, offset: result.count)
            let page = try run(target, Action(op: "detached", command: command), epoch: epoch)
            guard let choices = page.detached,
                  try update(target, view.entry, page) == view,
                  choices.choices.allSatisfy({ $0.node == target.node })
            else { throw TerminalError.staleBinding }
            result.append(contentsOf: choices.choices)
            guard Set(result.map { $0.resource }).count == result.count, result.count <= 16
            else { throw TerminalError.staleBinding }
            guard let next = choices.next else { return result }
            guard !choices.choices.isEmpty, next == result.count, next < 16 else {
                throw TerminalError.invalidFrame
            }
        }
    }

    func execute(_ target: Selection, view: TaskView, route: TaskRoute, path: String,
                 epoch: UInt64) throws -> TaskView {
        guard epoch == khor_transport_task_epoch() else { throw TerminalError.staleBinding }
        let source = try draft(target, view)
        guard route.node == target.node, Self.validPath(path) else { throw TerminalError.invalidFrame }
        let previous = try entries().filter { $0.actor == target.actor && $0.node == target.node }
            .compactMap { $0.attempt?.operation }.max() ?? 0
        guard previous < UInt64.max else { throw TerminalError.invalidFrame }
        let millis = Date().timeIntervalSince1970 * 1000
        guard let clock = UInt64(exactly: millis.rounded(.down)) else { throw TerminalError.invalidFrame }
        let operation = max(previous + 1, clock)
        let attempt = RunAttempt(request: UUID().uuidString.lowercased(), revision: view.revision + 1,
                                 operation: operation)
        let command = ExecutionCommand(kind: "start", draft: source, attempt: attempt,
                                       goal: view.entry.label, route: route, path: path)
        let action = Action(op: "detached", command: command)
        let body = try packet(Envelope(launch: Launch(target, epoch: epoch), action: action))
        var entry = view.entry
        entry.attempt = attempt
        try Task.checkCancellation()
        // Persist before crossing the ABI. A lost edit or Start reply can only
        // lead to a read by the original request ID. No path can be replayed.
        try save(entry)
        try Task.checkCancellation()
        return try delivery(target, entry, decodePage(khor_transport_task(body)))
    }

    nonisolated static func validPath(_ path: String) -> Bool {
        path.hasPrefix("/") && !path.hasPrefix("//") && path.utf8.count <= 1024 &&
            path.utf8.allSatisfy { (33...126).contains($0) && $0 != 35 && $0 != 92 }
    }

    private func creatorOriginal(_ target: Selection, _ view: TaskView) throws -> CreatorOriginal {
        guard view.canContinueArtifacts, view.entry.actor == target.actor,
              view.entry.node == target.node, let task = view.entry.reference,
              let attempt = view.entry.attempt, let receipt = view.receipt,
              let saved = try entries().first(where: { $0.request == view.entry.request }),
              saved.reference == task, saved.attempt == attempt, saved.createdHere == true
        else { throw TerminalError.staleBinding }
        return CreatorOriginal(task: task, origin: view.entry.request, run: receipt.id, attempt: attempt)
    }

    func creatorChoices(_ target: Selection, view: TaskView) throws -> [CreatorArtifact] {
        let original = try creatorOriginal(target, view)
        let epoch = khor_transport_task_epoch()
        var artifacts = [CreatorArtifact]()
        while true {
            let page = try creatorCall(target, original: original,
                command: CreatorCommand(kind: "choices", original: original, offset: artifacts.count), epoch: epoch)
            guard page.artifacts.allSatisfy({ $0.reference.task == original.task && $0.run == original.run
                && $0.task_revision == original.attempt.revision }),
                artifacts.count + page.artifacts.count <= 8 else { throw TerminalError.staleBinding }
            artifacts.append(contentsOf: page.artifacts)
            guard Set(artifacts.map { $0.reference.artifact }).count == artifacts.count
            else { throw TerminalError.staleBinding }
            guard let next = page.next else { return artifacts }
            guard !page.artifacts.isEmpty, next == artifacts.count, next < 8
            else { throw TerminalError.invalidFrame }
        }
    }

    func creatorPending(_ target: Selection, view: TaskView) throws -> CreatorSelection? {
        let original = try creatorOriginal(target, view)
        let saved = try entries().first { $0.request == original.origin }?.creator
        guard saved == nil || saved?.original == original else { throw TerminalError.staleBinding }
        return saved
    }

    func creatorLookup(_ target: Selection, view: TaskView, selection: CreatorSelection) throws -> CreatorPage {
        let original = try creatorOriginal(target, view)
        guard original == selection.original,
              try creatorPending(target, view: view) == selection else { throw TerminalError.staleBinding }
        return try creatorCall(target, original: original,
            command: CreatorCommand(kind: "lookup", selection: selection), epoch: khor_transport_task_epoch())
    }

    // The journal is saved before Prepare. A lost reply exposes only Lookup,
    // never a second Prepare or a replacement request on reconnect.
    func creatorPrepare(_ target: Selection, view: TaskView, artifact: CreatorArtifact,
                        destination: CreatorTarget, epoch: UInt64) throws -> CreatorPage {
        let original = try creatorOriginal(target, view)
        guard epoch == khor_transport_task_epoch(), try creatorPending(target, view: view) == nil,
              artifact.reference.task == original.task, artifact.run == original.run,
              artifact.task_revision == original.attempt.revision,
              var entry = try entries().first(where: { $0.request == original.origin })
        else { throw TerminalError.staleBinding }
        let selection = CreatorSelection(original: original, artifact: artifact.reference,
            input_version: artifact.input_version, target: destination, request: UUID().uuidString.lowercased())
        try Task.checkCancellation()
        entry.creator = selection
        try save(entry)
        try Task.checkCancellation()
        return try creatorCall(target, original: original,
            command: CreatorCommand(kind: "prepare", selection: selection, confirmed: true), epoch: epoch)
    }

    private func creatorCall(_ target: Selection, original: CreatorOriginal,
                             command: CreatorCommand, epoch: UInt64) throws -> CreatorPage {
        let body = try packet(CreatorEnvelope(launch: Launch(target, epoch: epoch),
            action: CreatorAction(command: command)))
        try Task.checkCancellation()
        let reply: CreatorResponse = try decodePage(khor_transport_task(body))
        guard epoch == khor_transport_task_epoch(), reply.task == original.task,
              reply.store == original.task.store, reply.revision == original.attempt.revision,
              reply.creator.run == original.run else { throw TerminalError.staleBinding }
        return reply.creator
    }

    private func delivery(_ target: Selection, _ entry: TaskEntry, _ result: ResultEnvelope) throws -> TaskView {
        guard let page = result.detached, let attempt = entry.attempt, result.binding == nil
        else { throw TerminalError.staleBinding }
        var view = try update(target, entry, result)
        if let receipt = page.receipt {
            guard receipt.operation == String(attempt.operation), receipt.revision == attempt.revision,
                  receipt.revision <= view.revision, !receipt.id.isEmpty, (0...8).contains(receipt.artifacts)
            else { throw TerminalError.staleBinding }
            view.receipt = receipt
        }
        return view
    }
}
