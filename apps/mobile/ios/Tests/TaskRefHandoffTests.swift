#if KHOR_TASK_HANDOFF_TEST && KHOR_TASK_TEST && targetEnvironment(simulator)
import UIKit

private struct HandoffApproval: Decodable {
    let nonce: String
    let target: Selection
}

@MainActor
private func handoffWait(seconds: Int = 20, _ ready: () -> Bool) async throws {
    for _ in 0..<(seconds * 20) {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

/// Test-only continuation through production Task controls, never in device builds.
@MainActor
func runTaskRefHandoff(_ list: TaskListController) async {
    let args = CommandLine.arguments
    guard args.count >= 3, args[args.count - 2] == "--task-fixture" else { return }
    let docs = URL.documentsDirectory
    let support = URL.applicationSupportDirectory
    var phase = "authorization"
    do {
        let once = support.appendingPathComponent("handoff-once.json")
        let approval = try JSONDecoder().decode(HandoffApproval.self, from: Data(contentsOf: once))
        try await handoffWait { list.idle && list.targets.count == 1 }
        guard let target = list.targets.first, approval.nonce == args.last,
              approval.target == target, target.write, target.task == nil,
              target.file?.resource == "qa-document", target.actor != target.node,
              list.entries.isEmpty, list.current == nil, list.terminal == nil else {
            throw TerminalError.staleBinding
        }
        try FileManager.default.moveItem(at: once, to: support.appendingPathComponent("handoff-used.json"))
        phase = "create"
        list.choose(target)
        try await handoffWait { list.idle }
        list.create("Synthetic iOS original Shell handoff")
        try await handoffWait { list.idle }
        guard let created = list.current, created.binding == nil, created.revision == 1,
              list.entries.count == 1 else { throw TerminalError.staleBinding }
        phase = "bind"
        list.bind()
        try await handoffWait { list.idle }
        guard let bound = list.current, bound.entry.reference != nil,
              bound.binding?.session == target.session, bound.binding?.generation == target.generation,
              bound.revision == 1, bound.receipt == nil else { throw TerminalError.staleBinding }
        list.open()
        try await handoffWait { list.terminal?.session.state == .ready(.control) }
        guard let terminal = list.terminal, let binding = terminal.session.binding else {
            throw TerminalError.disconnected
        }
        phase = "input"
        let line = "printf '%s' $$ > original-pid; printf X >> khor-qa-effect; printf 'KHOR_TASK_GUI_%s\\n' SYNTHETIC\r"
        try terminal.session.send(Data(line.utf8), for: binding)
        try await handoffWait {
            terminal.refresh()
            return terminal.canvas.viewport?.cells.map(\.text).joined().contains("KHOR_TASK_GUI_SYNTHETIC") == true
        }
        // The locator is produced by the same checked formatter as the copy UI.
        // No Run ID, binding, grant, key or shell command is exported with it.
        let reference = try DevicePicker.referenceText(expected: bound, verified: bound,
                                                       actor: target.actor, node: target.node)
        guard !reference.contains("\n") else { throw TerminalError.staleBinding }
        try Data(reference.utf8).write(to: docs.appendingPathComponent("mobile-task.json"), options: .atomic)
        try Data("ready".utf8).write(to: docs.appendingPathComponent("handoff-ready"), options: .atomic)
        phase = "withdraw"
        // Administrative coordination only; each real operation keeps its own
        // original timeout. The desktop's cold window must first become ready.
        try await handoffWait(seconds: 90) { FileManager.default.fileExists(atPath: docs.appendingPathComponent("writer-revoked").path) }
        try await handoffWait {
            terminal.refresh()
            return terminal.session.state != .ready(.control) && terminal.canvas.viewport == nil
        }
        guard (try? terminal.session.send(Data("printf BAD >> forbidden-mobile-effect\r".utf8), for: binding)) == nil
        else { throw TerminalError.staleBinding }
        try Data("PASS".utf8).write(to: docs.appendingPathComponent("old-writer-denied"), options: .atomic)
    } catch {
        // Fixed phase only, never an error description or private value.
        try? Data(phase.utf8).write(to: docs.appendingPathComponent("handoff-failed"), options: .atomic)
    }
}
#endif
