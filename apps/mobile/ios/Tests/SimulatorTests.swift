#if KHOR_SIM_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
final class TestTransport: TerminalTransport {
    var writes: [TerminalWrite] = []
    var attempts: [TerminalBinding] = []
    var reject = false
    var enqueueCalls = 0

    func enqueue(_ write: TerminalWrite, for binding: TerminalBinding) throws {
        enqueueCalls += 1
        if reject { throw TerminalError.disconnected }
        writes.append(write)
    }
    func disconnect(_ binding: TerminalBinding) {}
    func revalidate(_ binding: TerminalBinding) { attempts.append(binding) }

    var typed: Data {
        writes.reduce(into: Data()) { result, write in
            if case .input(let bytes) = write { result.append(bytes) }
        }
    }
}

private struct Failure: Error { let message: String }

private func check(_ passes: Bool, _ message: String) throws {
    if !passes { throw Failure(message: message) }
}

@MainActor
private func denies(_ operation: () throws -> Void, _ message: String) throws {
    do { try operation() }
    catch is TerminalError { return }
    throw Failure(message: message)
}

// Keep the three independent input gates distinguishable. A local correction
// refusal must never stand in for the transport's actual disconnected error.
private func sameInputFailure(_ actual: TerminalError, _ expected: TerminalError) -> Bool {
    switch (actual, expected) {
    case (.inputTooLarge, .inputTooLarge), (.inputQueueFull, .inputQueueFull),
         (.disconnected, .disconnected): return true
    default: return false
    }
}

@MainActor
private func deniesInput(_ operation: () throws -> Void, expecting expected: TerminalError,
                         _ message: String) throws {
    do { try operation() }
    catch let error as TerminalError {
        try check(sameInputFailure(error, expected), message + ": unexpected \(error)")
        return
    }
    throw Failure(message: message + ": unexpectedly succeeded")
}

@MainActor
private func correctionButton(_ view: UIView) -> UIButton? {
    if let button = view as? UIButton, button.title(for: .normal) == "我来检查修正" { return button }
    for child in view.subviews { if let button = correctionButton(child) { return button } }
    return nil
}

private func read(_ name: String, at root: URL) async throws -> Data {
    for _ in 0..<200 {
        if let data = try? Data(contentsOf: root.appendingPathComponent(name)) { return data }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw Failure(message: "Missing PTY data: " + name)
}

@MainActor
func runTests(controller: TerminalController, transport: TestTransport) async {
    let root = URL.documentsDirectory
    var step = "attach"
    do {
        // Pure controls: none of the three typed errors may satisfy another
        // input gate. This runs without any transport operation.
        let errors: [TerminalError] = [.inputTooLarge, .inputQueueFull, .disconnected]
        for (i, actual) in errors.enumerated() {
            for (j, expected) in errors.enumerated() {
                try check(sameInputFailure(actual, expected) == (i == j), "input error classification")
            }
        }
        for wrong in [TerminalError.staleBinding, .invalidFrame, .rejected(-1)] {
            try check(!sameInputFailure(wrong, .disconnected), "unrelated error masked transport failure")
        }
        var successfulOperationDenied = false
        do { try deniesInput({}, expecting: .disconnected, "pure success control") }
        catch is Failure { successfulOperationDenied = true }
        try check(successfulOperationDenied, "successful operation accepted as a denial")
        var localRefusalDenied = false
        do {
            try deniesInput({ throw TerminalError.inputQueueFull },
                            expecting: .disconnected, "pure local refusal control")
        } catch is Failure { localRefusalDenied = true }
        try check(localRefusalDenied, "local correction accepted as transport failure")
        controller.loadViewIfNeeded()
        let session = controller.session
        let binding = try session.attach(authority: 7, access: .control)
        controller.refresh()
        controller.view.setNeedsLayout()
        controller.view.layoutIfNeeded()
        let canvas = controller.canvas, input = controller.input
        for _ in 0..<50 where transport.writes.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        try check(transport.writes.contains { if case .resize = $0 { return true }; return false },
                  "missing initial geometry \(canvas.bounds) \(controller.view.bounds) \(session.state)")
        step = "PTY prompt"
        let prompt = try await read("prompt", at: root)
        try session.receive(prompt, for: binding)
        controller.refresh()
        func text() -> String { canvas.viewport?.cells.map(\.text).joined() ?? "" }
        try check(text().contains("prompt"), "no PTY prompt rendered")
        try check(canvas.viewport?.cells.contains { $0.bold } == true, "ANSI bold lost")
        try check(!canvas.isHidden && canvas.bounds.width > 0, "missing UIKit surface")
        canvas.layer.displayIfNeeded()

        step = "native marked text"
        try check(input.becomeFirstResponder(), "IME focus refused")
        input.setMarkedText("pinyin", selectedRange: NSRange(location: 6, length: 0))
        try check(transport.typed.isEmpty, "sent uncommitted preedit")
        input.setMarkedText("你好", selectedRange: NSRange(location: 2, length: 0))
        try check(transport.typed.isEmpty, "sent an intermediate IME update")
        input.unmarkText()
        try check(transport.typed == Data("你好".utf8), "missing or duplicate commit")
        input.insertText("\n")
        try check(transport.typed == Data("你好\r".utf8), "terminal return key")
        try transport.typed.write(to: root.appendingPathComponent("typed"), options: .atomic)

        step = "real PTY reply"
        let output = try await read("reply", at: root)
        try session.receive(output, for: binding)
        controller.refresh()
        try check(text().contains("received:你好"), "PTY round trip")
        try check(canvas.viewport?.cells.contains { $0.text == "你" && $0.width == 2 } == true,
                  "wide glyph geometry")

        // Capture only this test host's view, never the status bar, keyboard
        // or other windows. All text on this canvas came from the fixed PTY.
        let view = controller.view!
        view.layoutIfNeeded()
        canvas.layer.displayIfNeeded()
        let image = UIGraphicsImageRenderer(bounds: view.bounds).pngData { renderer in
            view.layer.render(in: renderer.cgContext)
        }
        try image.write(to: root.appendingPathComponent("terminal.png"), options: .atomic)

        step = "scrollback and replies"
        try session.resize(columns: 20, lines: 4, for: binding)
        try session.receive(Data("\r\nfirst\r\nsecond\r\nthird\r\nfourth\r\nfifth\u{1b}[6n".utf8), for: binding)
        controller.refresh()
        try check(text().contains("fifth"), "missing final line")
        try check(transport.writes.contains { if case .response = $0 { return true }; return false },
                  "terminal reply not routed")
        let sent = transport.writes.count
        controller.scroll(-2)
        controller.refresh()
        try check(text().contains("first") && !text().contains("fifth"), "viewport did not scroll")
        controller.scroll(nil)
        controller.refresh()
        try check(text().contains("fifth") && transport.writes.count == sent,
                  "local scroll leaked a PTY write")

        step = "suspend and revalidate"
        input.setMarkedText("discard", selectedRange: NSRange(location: 7, length: 0))
        session.setActive(false)
        try check(canvas.viewport == nil && canvas.isHidden && input.text.isEmpty, "stale background UI")
        try check(transport.writes.count == sent, "suspension committed old input")
        try denies({ try session.send(Data([1]), for: binding) }, "write while backgrounded")
        session.setActive(true)
        guard let reconnect = transport.attempts.last else { throw Failure(message: "no reconnect") }
        try denies({ try session.finishReconnect(binding, access: .control) }, "old reconnect succeeded")
        session.revalidate()
        guard let fresh = transport.attempts.last else { throw Failure(message: "no fresh route") }
        try denies({ try session.finishReconnect(reconnect, access: .control) }, "old route succeeded")
        try session.finishReconnect(fresh, access: .observe)
        try denies({ try session.receive(Data([65]), for: binding) }, "stale callback")
        try denies({ try session.send(Data([65]), for: fresh) }, "observe wrote bytes")
        try session.receive(Data("\u{1b}[6n".utf8), for: fresh)
        try session.resize(columns: 21, lines: 5, for: fresh)
        try check(transport.writes.count == sent, "observe leaked resize or response")
        try session.setAccess(.control, for: fresh)
        step = "oversized edit and explicit correction"
        let offers = transport.enqueueCalls
        try deniesInput({ try session.send(Data(repeating: 65, count: 1025), for: fresh) },
                        expecting: .inputTooLarge, "partial paste")
        try check(transport.writes.count == sent, "partial command leaked")
        guard let correction = session.inputCorrection else { throw Failure(message: "missing correction notice") }
        try deniesInput({ try session.send(Data([13]), for: fresh) },
                        expecting: .inputQueueFull, "Return before correction")
        try check(transport.enqueueCalls == offers && transport.writes.count == sent,
                  "oversized edit or blocked Return reached transport")
        try check(session.inputCorrection == correction && session.state == .ready(.control),
                  "local refusal changed the live binding")
        controller.displayStatus(.ready)
        guard let acknowledge = correctionButton(controller.view), !acknowledge.isHidden else {
            throw Failure(message: "missing explicit correction action")
        }
        acknowledge.sendActions(for: .touchUpInside)
        try check(session.inputCorrection == nil && session.binding == fresh
                  && session.state == .ready(.control), "explicit correction did not clear local notice")
        try check(transport.enqueueCalls == offers && transport.writes.count == sent,
                  "correction acknowledgement sent bytes")

        step = "transport rejection and revalidation"
        let reconnects = transport.attempts.count
        transport.reject = true
        try deniesInput({ try session.send(Data([65]), for: fresh) },
                        expecting: .disconnected, "ignored transport failure")
        try check(transport.enqueueCalls == offers + 1 && transport.writes.count == sent,
                  "transport rejection was not exercised exactly once")
        try check(transport.attempts.count == reconnects + 1
                  && transport.attempts.last == session.binding && session.binding != fresh,
                  "transport rejection did not revalidate a fresh binding")
        try check(session.state == .reconnecting && canvas.viewport == nil, "failed write stayed live")
        try check(canvas.isHidden && input.text.isEmpty, "failed write retained old UI")

        step = "authority replacement"
        let next = try session.attach(authority: 12, access: .observe)
        try denies({ try session.setAccess(.control, for: fresh) }, "stale escalation")
        try check(session.state == .ready(.observe), "new binding gained control")
        try session.setAccess(.control, for: next)
        controller.refresh()
        try check(text().isEmpty, "old authority text leaked")
        session.revoke(fresh)
        try check(session.binding == next, "stale revoke detached another authority")
        try session.receive(Data("private".utf8), for: next)
        controller.refresh()
        try check(text().contains("private"), "new frame missing")
        session.revoke(next)
        try check(canvas.viewport == nil && canvas.isHidden && session.binding == nil, "revoke left data")
        try denies({ _ = try session.frame(for: next, dark: false) }, "frame after revoke")
        try denies({ _ = try TerminalFrame.decode(Data([255]), columns: 8, lines: 8) }, "truncated frame")
        try Data("PASS".utf8).write(to: root.appendingPathComponent("result"), options: .atomic)
    } catch {
        let failure = "FAIL \(step): \(error)"
        try? Data(failure.utf8).write(to: root.appendingPathComponent("result"), options: .atomic)
    }
}
#endif
