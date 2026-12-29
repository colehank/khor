#if KHOR_APPROVAL_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
private func waitFor(_ ready: () -> Bool) async throws {
    for _ in 0..<500 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

/// Only in a nonce-gated disposable simulator. No imported identity, tasks,
/// terminal rights or access to external publishing adapters.
@MainActor
func runApprovalTests(_ list: TaskListController) async {
    let args = CommandLine.arguments
    guard args.count >= 3, args[args.count - 2] == "--approval-fixture" else { return }
    let root = URL.documentsDirectory
    let result = root.appendingPathComponent("approval-result")
    var step = "new installation"
    func signal(_ name: String) throws {
        try Data().write(to: root.appendingPathComponent(name), options: .atomic)
    }
    func wait(_ name: String) async throws {
        try await waitFor { FileManager.default.fileExists(atPath: root.appendingPathComponent(name).path) }
    }
    do {
        let setup = root.appendingPathComponent("lab-once")
        guard try String(contentsOf: setup, encoding: .utf8) == args.last,
              !FileManager.default.fileExists(atPath: URL.applicationSupportDirectory
                .appendingPathComponent("device").path) else { throw TerminalError.staleBinding }
        try FileManager.default.removeItem(at: setup)
        try await waitFor { list.idle }
        guard list.targets.isEmpty else { throw TerminalError.staleBinding }
        step = "new device"
        list.manageDevices()
        try await waitFor {
            list.picker?.viewIfLoaded?.window?.isKeyWindow == true && list.picker?.transitionCoordinator == nil &&
                list.picker?.idle == true && list.picker?.loaded == true
        }
        guard let picker = list.picker, picker.actorID == nil else { throw TerminalError.staleBinding }
        picker.loadIdentity(create: true)
        try await waitFor { picker.idle }
        guard let actor = picker.actorID, picker.peers.isEmpty else { throw TerminalError.staleBinding }
        try Data(actor.utf8).write(to: root.appendingPathComponent("actor"), options: .atomic)
        try await wait("peer.json")
        let route = try JSONDecoder().decode(DeviceRoute.self, from: Data(contentsOf: root.appendingPathComponent("peer.json")))
        guard route.bind == "127.0.0.1:0", route.hint.hasPrefix("127.0.0.1:") else { throw TerminalError.staleBinding }
        step = "mutual pairing"
        picker.preview(route)
        try await waitFor { picker.idle }
        guard let current = picker.pending else { throw TerminalError.staleBinding }
        picker.confirm(current.value.proposal)
        try await waitFor { picker.idle }
        guard picker.peers == [route.node] else { throw TerminalError.staleBinding }
        step = "no inference from grant"
        picker.approvals(route)
        try await waitFor {
            picker.inbox?.viewIfLoaded?.window?.isKeyWindow == true && picker.inbox?.transitionCoordinator == nil &&
                picker.inbox?.idle == true
        }
        guard let screen = picker.inbox, screen.state == "confirmed", screen.entry == nil,
              !screen.actionable else { throw TerminalError.staleBinding }
        try signal("empty")
        try await wait("requested")
        step = "pending review"
        screen.refresh()
        try await waitFor { screen.idle }
        guard let first = screen.entry, screen.actionable, first.artifact.task.node == route.node,
              first.target.capability == "fixture_publish" else { throw TerminalError.staleBinding }
        screen.tableView.layoutIfNeeded()
        try signal("pending")
        try await wait("captured")
        step = "decline and reject second tap"
        screen.confirm(first, approve: false)
        screen.confirm(first, approve: true)
        try await waitFor { screen.idle }
        guard screen.entry?.outcome.state == "declined", !screen.actionable else { throw TerminalError.staleBinding }
        try signal("declined")
        try await wait("reissued")
        step = "replaced review hidden"
        screen.refresh()
        try await waitFor { screen.idle }
        guard screen.entry == nil, screen.state == "denied" else { throw TerminalError.staleBinding }
        screen.page(after: nil)
        try await waitFor { screen.idle }
        guard let next = screen.entry, next.request != first.request, next.manifest == first.manifest,
              screen.actionable else { throw TerminalError.staleBinding }
        step = "old confirmation does not approve new grant"
        screen.confirm(first, approve: true)
        guard screen.idle, screen.actionable else { throw TerminalError.staleBinding }
        step = "approve and check on foreground"
        screen.confirm(next, approve: true)
        try await waitFor { screen.idle }
        guard let decision = screen.entry?.outcome.decision, screen.entry?.applicable == true,
              !screen.actionable else { throw TerminalError.staleBinding }
        list.active(false)
        guard screen.entry == nil, !screen.actionable else { throw TerminalError.staleBinding }
        list.active(true)
        try await waitFor { screen.idle && picker.idle }
        guard screen.entry?.outcome.decision == decision, !screen.actionable else { throw TerminalError.staleBinding }
        try signal("approved")
        try await wait("revoked")
        step = "withdrawn authority"
        screen.refresh()
        try await waitFor { screen.idle }
        guard screen.entry == nil, screen.state == "denied", !screen.actionable,
              list.targets.isEmpty else { throw TerminalError.staleBinding }
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        try? Data(("FAIL " + step).utf8).write(to: result, options: .atomic)
    }
}
#endif
