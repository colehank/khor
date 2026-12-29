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

/// Inspect the composited Simulator image. CALayer.render omits presented
/// sheets and the material, glyphs or shadows in system navigation controls.
private func hasContrast(_ image: CGImage, in rect: CGRect, scale: CGFloat) -> Bool {
    let region = rect.applying(CGAffineTransform(scaleX: scale, y: scale)).integral
    guard let crop = image.cropping(to: region), crop.width >= 8, crop.height >= 8 else { return false }
    // Downsample tall content, but keep enough resolution for thin glyphs.
    let width = min(512, crop.width)
    let height = min(256, crop.height)
    var rgb = [UInt8](repeating: 0, count: width * height * 4)
    let ok = rgb.withUnsafeMutableBytes { buffer in
        guard let context = CGContext(data: buffer.baseAddress, width: width, height: height,
                                      bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return false }
        context.draw(crop, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    guard ok else { return false }
    var dark = 0, light = 0
    for offset in stride(from: 0, to: rgb.count, by: 4) where rgb[offset + 3] > 224 {
        let brightness = (Int(rgb[offset]) + 2 * Int(rgb[offset + 1]) + Int(rgb[offset + 2])) / 4
        if brightness < 108 { dark += 1 }
        if brightness > 168 { light += 1 }
    }
    return dark >= 16 && light >= 16
}

@MainActor
private func capture(_ controller: UINavigationController?, _ name: String) async throws {
    guard let controller else { throw TerminalError.invalidFrame }
    try await eventually {
        controller.viewIfLoaded?.window?.isKeyWindow == true && controller.transitionCoordinator == nil
            && controller.topViewController?.viewIfLoaded?.window != nil
    }
    guard let window = controller.view.window else { throw TerminalError.invalidFrame }
    window.layoutIfNeeded()
    let root = URL.documentsDirectory
    try Data().write(to: root.appendingPathComponent(name + ".ready"), options: .atomic)
    let path = root.appendingPathComponent(name + ".png")
    try await eventually { FileManager.default.fileExists(atPath: path.path) }
    guard let image = UIImage(contentsOfFile: path.path)?.cgImage,
          controller.view.window === window, window.isKeyWindow else { throw TerminalError.invalidFrame }
    let scale = CGFloat(image.width) / window.bounds.width
    let bar = controller.navigationBar
    let header = bar.convert(bar.bounds, to: window)
    let title = header.insetBy(dx: header.width / 3, dy: 0)
    let body = CGRect(x: header.minX, y: header.maxY, width: header.width, height: header.height * 3)
    guard hasContrast(image, in: title, scale: scale), hasContrast(image, in: body, scale: scale)
    else { throw TerminalError.invalidFrame }
    if name == "task-terminal" {
        var button = header
        button.size.width = header.width / 6
        guard hasContrast(image, in: button, scale: scale),
              hasContrast(image, in: button.offsetBy(dx: header.width - button.width, dy: 0), scale: scale)
        else { throw TerminalError.invalidFrame }
    }
    if let preview = controller.topViewController as? FilePreview {
        guard let start = preview.text.textRange(from: preview.text.beginningOfDocument,
                                               to: preview.text.endOfDocument) else { throw TerminalError.invalidFrame }
        let line = preview.text.convert(preview.text.firstRect(for: start), to: window)
        guard hasContrast(image, in: line, scale: scale) else { throw TerminalError.invalidFrame }
    }
}

private struct Approval: Decodable {
    let nonce: String
    let target: Selection
}

/// Exercise production controls. Only the test build can request gateway
/// restart and grant withdrawal, both through its own simulator sandbox.
@MainActor
func runTaskTests(_ list: TaskListController) async {
    #if KHOR_TASK_HANDOFF_TEST
    await runTaskRefHandoff(list)
    #else
    let arguments = CommandLine.arguments
    guard arguments.count >= 3, arguments[arguments.count - 2] == "--task-fixture" else { return }
    let root = URL.documentsDirectory
    let result = root.appendingPathComponent("task-result")
    var step = "reference controls"
    var attempt: FilePreview?
    var fileResult = "not_requested"
    func recordPhase(_ phase: String) throws {
        // Allowlisted states only. Never log an error description, request,
        // user data, device, authority, route, or identifier.
        let state = [
            "phase": phase, "outcome": attempt?.outcome.rawValue ?? "not_requested",
            "expired_file": fileResult, "link": String(describing: list.link?.status ?? .idle),
            "binding": list.terminal?.session.binding == nil ? "absent" : "present",
            "preview": list.preview == nil ? "absent" : "present",
        ]
        try JSONEncoder().encode(state).write(to: root.appendingPathComponent("task-phase.json"), options: .atomic)
    }
    do {
        let ref = TaskRef(node: "executor", store: "store", task: "task")
        let entry = TaskEntry(actor: "actor", node: "executor", session: "session", generation: "generation",
                              label: "task", store: "store", request: "request", reference: ref)
        var ordinary = TaskView(entry: entry, phase: .ready, latestRun: nil, terminalDenied: false,
                                revision: 1, binding: nil)
        let plain = try DevicePicker.referenceText(expected: ordinary, verified: ordinary, actor: "actor", node: "executor")
        guard try JSONDecoder().decode(TaskRef.self, from: Data(plain.utf8)) == ref,
              !plain.contains("\n") else { throw TerminalError.invalidFrame }
        guard (try? DevicePicker.referenceText(expected: ordinary, verified: ordinary,
                                               actor: "revoked-actor", node: "executor")) == nil,
              (try? DevicePicker.referenceText(expected: ordinary, verified: ordinary,
                                               actor: "actor", node: "replacement")) == nil else { throw TerminalError.staleBinding }
        ordinary.receipt = TaskReceipt(id: "run", operation: "operation", revision: 1, phase: .completed, artifacts: 0)
        let runText = try DevicePicker.referenceText(expected: ordinary, verified: ordinary, actor: "actor", node: "executor")
        let lines = runText.components(separatedBy: "\n")
        guard lines.count == 2, lines[1] == "run",
              try JSONDecoder().decode(TaskRef.self, from: Data(lines[0].utf8)) == ref,
              let fields = try JSONSerialization.jsonObject(with: Data(lines[0].utf8)) as? [String: String],
              Set(fields.keys) == Set(["node", "store", "task"])
        else { throw TerminalError.invalidFrame }
        step = "profiles"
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
        step = "blank image rejection"
        let area = CGRect(x: 0, y: 0, width: 24, height: 24)
        let blank = UIGraphicsImageRenderer(bounds: area).image { _ in }
        guard let pixels = blank.cgImage, !hasContrast(pixels, in: area, scale: blank.scale)
        else { throw TerminalError.invalidFrame }
        step = "transient file control"
        let transient = FilePreview()
        transient.complete(.failure(TerminalError.rejected(Int32(KHOR_TRANSPORT_UNAVAILABLE))))
        guard transient.outcome == .unavailable else { throw TerminalError.invalidFrame }
        let retired = FilePreview()
        retired.clear()
        retired.complete(.success(RemoteFile(offset: 0, length: 1, bytes: [65], revision: "1", eof: true)))
        guard retired.outcome == .retired, retired.text.text.isEmpty else { throw TerminalError.staleBinding }
        let beforeSelection = khor_transport_task_epoch()
        list.choose(target)
        guard beforeSelection != khor_transport_task_epoch() else { throw TerminalError.staleBinding }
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
        try await capture(list.navigationController, "tasks")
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
        try await capture(list.navigationController, "task-terminal")
        step = "file request"
        attempt = list.readFile()
        guard let firstPreview = attempt else { throw TerminalError.staleBinding }
        step = "file response"
        try recordPhase(step)
        try await eventually { firstPreview.outcome != .loading }
        guard firstPreview.outcome == .content, list.preview === firstPreview,
              firstPreview.text.text == "Khor mobile preview\n" else { throw TerminalError.invalidFrame }
        try await eventually { firstPreview.transitionCoordinator == nil }
        try await capture(list.preview?.navigationController, "task-file")
        step = "background"
        let beforeSuspension = khor_transport_task_epoch()
        list.active(false)
        guard beforeSuspension != khor_transport_task_epoch(), list.preview == nil, first.canvas.viewport == nil,
              firstPreview.outcome == .retired, firstPreview.text.text.isEmpty else { throw TerminalError.invalidFrame }
        attempt = nil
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
        step = "expired file ready"
        try recordPhase(step)
        try await eventually {
            second.transitionCoordinator == nil && second.presentedViewController == nil &&
            second.session.state == .ready(.control) && list.link?.status == .ready
        }
        step = "expired file request"
        attempt = list.readFile()
        guard let expired = attempt else { throw TerminalError.staleBinding }
        step = "expired file response"
        try recordPhase(step)
        // An old terminal can finish resetting after the next one is visible.
        // Its callback must not dismiss the new binding's file sheet.
        first.onBindingChanged?()
        try await eventually { expired.outcome != .loading }
        fileResult = expired.outcome.rawValue
        guard expired.outcome == .denied, list.preview === expired else { throw TerminalError.invalidFrame }
        try await eventually { expired.transitionCoordinator == nil }
        guard list.preview === expired, expired.outcome == .denied else { throw TerminalError.staleBinding }
        step = "withdraw"
        try recordPhase(step)
        try Data().write(to: root.appendingPathComponent("revoke"), options: .atomic)
        try await eventually(seconds: 180) { list.link?.status == .revoked }
        guard list.preview == nil, second.session.state == .detached, second.canvas.viewport == nil,
              (try? second.session.send(Data([65]), for: secondID)) == nil else { throw TerminalError.staleBinding }
        guard expired.outcome == .retired, expired.text.text.isEmpty else { throw TerminalError.staleBinding }
        try recordPhase("complete")
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        let failure: String
        if error is DecodingError { failure = "decode" }
        else if error is EncodingError { failure = "encode" }
        else if error is CancellationError { failure = "cancelled" }
        else if error is TerminalError { failure = "terminal" }
        else { failure = "fixture" }
        try? Data(failure.utf8).write(to: root.appendingPathComponent("task-failure-kind"), options: .atomic)
        try? recordPhase(step)
        try? Data(("FAIL " + step + " " + (attempt?.outcome.rawValue ?? "not_requested")).utf8)
            .write(to: result, options: .atomic)
    }
    #endif
}
#endif
