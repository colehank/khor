// Offline actual BrowserViewController lifecycle. No window or page request.
import AppKit
import Foundation

func report(_ scenario: String, _ passed: Bool, _ reason: String) -> Never {
    let row: [String: Any] = ["case": scenario, "passed": passed, "reason": reason]
    let data = try! JSONSerialization.data(withJSONObject: row)
    FileHandle.standardOutput.write(data + Data([10]))
    exit(passed ? 0 : 1)
}
@available(macOS 14.0, *)
func runComponent() throws {
    let args = CommandLine.arguments
    guard args.count == 3, ["before-start", "repeat-stop", "after-close", "early-retry"].contains(args[1]) else { exit(2) }
    let scenario = args[1]
    _ = NSApplication.shared
    var stopped = 0, closed = 0
    // The observer aborts synchronously at .loading, before production load()
    // can invoke WKWebView.load. Even a RED cannot send a page request.
    let localURL = URL(string: "http://127.0.0.1:1/component-only")!
    let borrowedURL = URL(string: "http://borrowed.test:1/component-only")!
    let url = scenario == "early-retry" ? borrowedURL : localURL
    let credentials = BrowserProxyConfiguration(address: "127.0.0.1:1", authority: "borrowed.test:1",
        username: "component-only", password: "synthetic-component-only")
    let selection: BrowserSelection = scenario == "early-retry" ? .borrowed(url, credentials) : .local(url)
    let controller = try BrowserViewController(
        selection: selection,
        ticket: "component.1", rulesDirectory: URL(fileURLWithPath: args[2], isDirectory: true)
    ) { event in
        switch event {
        case .loading(let ticket):
            if scenario == "early-retry", ticket == "component.2", stopped == 1 {
                report(scenario, true, "verified")
            }
            report(scenario, false, "retired_initialization_started_a_load")
        case .exitUnconfirmed: stopped += 1
        case .closed: closed += 1
        default: report(scenario, false, "unexpected_component_event")
        }
    }
    switch scenario {
    case "before-start":
        controller.transportLost()
        guard stopped == 1 else { report(scenario, false, "stop_not_observed") }
        controller.start()
    case "repeat-stop":
        controller.transportLost(); controller.transportLost()
        guard stopped == 1 else { report(scenario, false, "stop_report_was_not_once") }
    case "early-retry":
        // Deterministically not ready: no WK rule compilation has started.
        // This is also the predicate met by an immediate real Retry while it is pending.
        controller.transportLost()
        do { try controller.reconnect(to: url, ticket: "component.2", proxy: credentials) }
        catch { report(scenario, false, "early_retry_rejected") }
        controller.start()
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) {
            report(scenario, false, "early_retry_did_not_initialize")
        }
        NSApplication.shared.run()
        report(scenario, false, "early_retry_renderer_stopped")
    case "after-close":
        controller.close(); controller.start(); controller.transportLost()
        guard closed == 1 && stopped == 0 else { report(scenario, false, "closed_component_reopened") }
    default: exit(2)
    }
    controller.close()
    guard closed == 1 else { report(scenario, false, "close_not_idempotent") }
    report(scenario, true, "verified")
}
if #available(macOS 14.0, *) {
    do { try runComponent() } catch { exit(2) }
} else { exit(2) }
