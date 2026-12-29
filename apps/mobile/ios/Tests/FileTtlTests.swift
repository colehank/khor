#if KHOR_FILE_TTL_TEST && KHOR_TASK_TEST && targetEnvironment(simulator)
import UIKit

private struct FileTtlApproval: Decodable {
    let nonce: String
    let target: Selection
}

@MainActor
private func ttlWait(_ ready: () -> Bool) async throws {
    for _ in 0..<400 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

// A completed network operation is not a completed UIKit presentation.
// Reuse the Task gate's transition checks before presenting or dismissing.
@MainActor
private func ttlSettled(_ controller: UIViewController) -> Bool {
    controller.viewIfLoaded?.window?.isKeyWindow == true &&
        controller.transitionCoordinator == nil &&
        controller.navigationController?.transitionCoordinator == nil &&
        !controller.isBeingPresented && !controller.isBeingDismissed &&
        controller.navigationController?.isBeingPresented != true &&
        controller.navigationController?.isBeingDismissed != true
}

/// Separate simulator-only entry; the existing restart-expiry test is retained.
@MainActor
func runTaskTests(_ list: TaskListController) async {
    let args = CommandLine.arguments
    guard args.count >= 3, args[args.count - 2] == "--file-ttl-fixture" else { return }
    let docs = URL.documentsDirectory, support = URL.applicationSupportDirectory
    var phase = "authorization"
    func signal(_ name: String) throws {
        try Data().write(to: docs.appendingPathComponent(name), options: .atomic)
    }
    func checkpoint(_ name: String) async throws {
        try await ttlWait { FileManager.default.fileExists(atPath: docs.appendingPathComponent(name).path) }
    }
    do {
        let once = support.appendingPathComponent("file-ttl-once.json")
        let approval = try JSONDecoder().decode(FileTtlApproval.self, from: Data(contentsOf: once))
        try await ttlWait { list.idle && list.targets.count == 1 }
        guard let target = list.targets.first, approval.nonce == args.last,
              approval.target == target, target.write, target.task == nil,
              target.file?.resource == "qa-document", target.actor != target.node,
              list.entries.isEmpty, list.current == nil, list.terminal == nil else {
            throw TerminalError.staleBinding
        }
        try FileManager.default.moveItem(at: once, to: support.appendingPathComponent("file-ttl-used.json"))
        phase = "task"
        list.choose(target)
        try await ttlWait { list.idle }
        list.create("Synthetic natural file TTL")
        try await ttlWait { list.idle }
        list.bind()
        try await ttlWait { list.idle }
        guard let bound = list.current, let reference = bound.entry.reference,
              bound.binding?.session == target.session, bound.revision == 1 else { throw TerminalError.staleBinding }
        list.open()
        try await ttlWait {
            guard let terminal = list.terminal else { return false }
            return terminal.session.state == .ready(.control) && list.link?.status == .ready &&
                ttlSettled(terminal) && terminal.presentedViewController == nil
        }
        guard let terminal = list.terminal, let binding = terminal.session.binding else { throw TerminalError.disconnected }
        phase = "ungranted-file-request"
        guard let ungranted = list.readFile() else { throw TerminalError.staleBinding }
        phase = "ungranted-file-response"
        try await ttlWait { ungranted.outcome != .loading && ttlSettled(ungranted) }
        guard ungranted.outcome == .denied, list.preview === ungranted,
              list.terminal === terminal, terminal.session.binding == binding,
              terminal.session.state == .ready(.control) else { throw TerminalError.invalidFrame }
        phase = "ungranted-file-dismiss"
        guard let ungrantedNavigation = ungranted.navigationController else { throw TerminalError.invalidFrame }
        ungrantedNavigation.dismiss(animated: false)
        try await ttlWait {
            list.preview == nil && ungranted.outcome == .retired && ungranted.text.text.isEmpty &&
                ttlSettled(terminal) && terminal.presentedViewController == nil
        }
        phase = "original-input"
        try terminal.session.send(Data("printf X >> khor-qa-effect; printf '%s' $$ > original-pid; printf 'TTL_%s\\n' BEFORE\r".utf8), for: binding)
        try await ttlWait {
            terminal.refresh()
            return terminal.canvas.viewport?.cells.map(\.text).joined().contains("TTL_BEFORE") == true
        }
        try JSONEncoder().encode(reference).write(to: docs.appendingPathComponent("ttl-task.json"), options: .atomic)
        try signal("terminal-ready")
        phase = "before-expiry"
        try await checkpoint("grant-issued")
        phase = "before-expiry-request"
        guard ttlSettled(terminal), list.terminal === terminal, terminal.session.binding == binding,
              terminal.session.state == .ready(.control), list.link?.status == .ready,
              let first = list.readFile() else { throw TerminalError.staleBinding }
        phase = "before-expiry-response"
        try await ttlWait { first.outcome != .loading && ttlSettled(first) }
        guard first.outcome == .content, list.preview === first, list.terminal === terminal,
              first.text.text == "Khor isolated device QA\n",
              terminal.session.binding == binding, terminal.session.state == .ready(.control)
        else { throw TerminalError.invalidFrame }
        phase = "before-expiry-dismiss"
        guard let firstNavigation = first.navigationController else { throw TerminalError.invalidFrame }
        firstNavigation.dismiss(animated: false)
        try await ttlWait {
            list.preview == nil && first.outcome == .retired && first.text.text.isEmpty &&
                ttlSettled(terminal) && terminal.presentedViewController == nil
        }
        try signal("before-complete")
        phase = "natural-expiry"
        try await checkpoint("after-expiry")
        phase = "natural-expiry-request"
        guard ttlSettled(terminal), list.terminal === terminal, terminal.session.binding == binding,
              terminal.session.state == .ready(.control), list.link?.status == .ready,
              let denied = list.readFile() else { throw TerminalError.staleBinding }
        phase = "natural-expiry-response"
        try await ttlWait { denied.outcome != .loading && ttlSettled(denied) }
        guard denied.outcome == .denied, list.preview === denied,
              list.terminal === terminal, terminal.session.binding == binding,
              terminal.session.state == .ready(.control), list.link?.status == .ready else {
            throw TerminalError.invalidFrame
        }
        phase = "natural-expiry-dismiss"
        guard let deniedNavigation = denied.navigationController else { throw TerminalError.invalidFrame }
        deniedNavigation.dismiss(animated: false)
        try await ttlWait {
            list.preview == nil && denied.outcome == .retired && denied.text.text.isEmpty &&
                ttlSettled(terminal) && terminal.presentedViewController == nil
        }
        phase = "terminal-after-expiry"
        try terminal.session.send(Data("printf Y >> ttl-after-effect; printf 'TTL_%s\\n' AFTER\r".utf8), for: binding)
        try await ttlWait {
            terminal.refresh()
            return terminal.canvas.viewport?.cells.map(\.text).joined().contains("TTL_AFTER") == true
        }
        phase = "task-after-expiry"
        // Inspect is intentionally disabled while a terminal is presented.
        // Return normally, invalidate the displayed entry, then perform normal
        // inspection of the persisted original Task; a stale row cannot pass.
        list.navigationController?.popViewController(animated: false)
        try await ttlWait { list.terminal == nil }
        var unresolved = bound.entry
        unresolved.reference = nil
        list.inspect(unresolved)
        try await ttlWait { list.idle }
        guard list.current == bound else { throw TerminalError.staleBinding }
        try Data("PASS".utf8).write(to: docs.appendingPathComponent("file-ttl-result"), options: .atomic)
    } catch {
        // Fixed phase only: unavailable/timeouts never become expiry evidence.
        try? Data(phase.utf8).write(to: docs.appendingPathComponent("file-ttl-failed"), options: .atomic)
    }
}
#endif
