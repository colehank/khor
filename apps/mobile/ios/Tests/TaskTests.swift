#if KHOR_TASK_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
private func eventually(seconds: Int = 30, _ ready: () -> Bool) async throws {
    for _ in 0..<(seconds * 20) {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

@MainActor
private func capture(_ controller: UIViewController?, _ name: String) throws {
    guard let view = controller?.view else { throw TerminalError.invalidFrame }
    view.layoutIfNeeded()
    let image = UIGraphicsImageRenderer(bounds: view.bounds).pngData { renderer in
        view.layer.render(in: renderer.cgContext)
    }
    try image.write(to: URL.documentsDirectory.appendingPathComponent(name + ".png"), options: .atomic)
}

private struct Approval: Decodable {
    let nonce: String
    let target: Selection
}

/// Exercise production controls. Only the test build can request gateway
/// restart and grant withdrawal, both through its own simulator sandbox.
@MainActor
func runTaskTests(_ list: TaskListController) async {
    let arguments = CommandLine.arguments
    guard arguments.count >= 3, arguments[arguments.count - 2] == "--task-fixture" else { return }
    let root = URL.documentsDirectory
    let result = root.appendingPathComponent("task-result")
    var step = "profiles"
    do {
        try await eventually { list.idle && list.targets.count == 1 }
        guard let target = list.targets.first, list.current == nil, list.terminal == nil
        else { throw TerminalError.staleBinding }
        step = "fixture authorization"
        let once = URL.applicationSupportDirectory.appendingPathComponent("fixture-once.json")
        let approval = try JSONDecoder().decode(Approval.self, from: Data(contentsOf: once))
        guard approval.nonce == arguments.last, approval.target == target,
              target.file?.resource == "document", target.write, target.task == nil
        else { throw TerminalError.staleBinding }
        try FileManager.default.moveItem(at: once, to: URL.applicationSupportDirectory
            .appendingPathComponent("fixture-used.json"))
        list.choose(target)
        try await eventually { list.idle }
        step = "create"
        list.create("验证远程终端")
        try await eventually { list.idle }
        guard let head = list.current, head.binding == nil, head.revision == 1,
              list.entries.count == 1 else { throw TerminalError.staleBinding }
        step = "recover missing reply"
        var unresolved = head.entry
        unresolved.reference = nil
        list.inspect(unresolved)
        try await eventually { list.idle }
        guard list.current == head, list.entries.count == 1 else { throw TerminalError.staleBinding }
        step = "bind"
        list.bind()
        try await eventually { list.idle }
        guard let bound = list.current, bound.binding?.session == target.session
        else { throw TerminalError.staleBinding }
        try capture(list.navigationController, "tasks")
        step = "terminal"
        list.open()
        try await eventually { list.terminal?.session.state == .ready(.control) }
        guard let first = list.terminal, let firstID = first.session.binding else { throw TerminalError.disconnected }
        step = "input"
        try first.session.send(Data("printf X >> task-output; printf 'TASK_%s\\n' READY\r".utf8), for: firstID)
        try await eventually {
            first.refresh()
            return first.canvas.viewport?.cells.map(\.text).joined().contains("TASK_READY") == true
        }
        try await eventually { first.transitionCoordinator == nil }
        try capture(list.navigationController, "task-terminal")
        step = "file"
        list.readFile()
        try await eventually {
            list.preview?.text.text == "Khor mobile preview\n" && list.preview?.transitionCoordinator == nil
        }
        try capture(list.preview?.navigationController, "task-file")
        step = "background"
        list.active(false)
        guard list.preview == nil, first.canvas.viewport == nil else { throw TerminalError.invalidFrame }
        try Data().write(to: root.appendingPathComponent("restart"), options: .atomic)
        step = "gateway restart"
        try await eventually(seconds: 180) { FileManager.default.fileExists(atPath: root.appendingPathComponent("restarted").path) }
        list.active(true)
        try await eventually { list.link?.status == .unavailable }
        guard first.session.state != .ready(.control),
              (try? first.session.send(Data([65]), for: firstID)) == nil else { throw TerminalError.staleBinding }
        step = "reopen"
        list.navigationController?.popViewController(animated: false)
        try await eventually { list.terminal == nil }
        guard let saved = list.entries.first else { throw TerminalError.staleBinding }
        list.inspect(saved)
        try await eventually { list.idle }
        guard list.current == bound else { throw TerminalError.staleBinding }
        list.open()
        try await eventually { list.terminal?.session.state == .ready(.control) }
        guard let second = list.terminal, let secondID = second.session.binding, secondID != firstID
        else { throw TerminalError.staleBinding }
        step = "same shell"
        try second.session.send(Data("printf 'REOPEN_%s\\n' OK\r".utf8), for: secondID)
        try await eventually {
            second.refresh()
            return second.canvas.viewport?.cells.map(\.text).joined().contains("REOPEN_OK") == true
        }
        step = "expired file grant"
        try await eventually { second.transitionCoordinator == nil }
        list.readFile()
        try await eventually { list.preview?.text.text.hasPrefix("无法读取文件") == true }
        step = "withdraw"
        try Data().write(to: root.appendingPathComponent("revoke"), options: .atomic)
        try await eventually(seconds: 180) { list.link?.status == .revoked }
        guard list.preview == nil, second.session.state == .detached, second.canvas.viewport == nil,
              (try? second.session.send(Data([65]), for: secondID)) == nil else { throw TerminalError.staleBinding }
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        try? Data(("FAIL " + step).utf8).write(to: result, options: .atomic)
    }
}
#endif
