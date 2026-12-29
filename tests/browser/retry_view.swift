// Controlled native retry fixture; commands and credentials stay on anonymous pipes.
import AppKit
import Foundation
import WebKit
struct RetryInput: Decodable {
    let url: URL
    let proxy: BrowserProxyConfiguration
    let replacement: BrowserProxyConfiguration
    let rules: String
}
@available(macOS 14.0, *)
final class RetryDriver {
    let input: RetryInput
    var controller: BrowserViewController!
    var window: NSWindow!
    var original: WKWebView?
    var ticket = "retry.1"
    var responseSeen = false
    init(_ input: RetryInput) { self.input = input }
    func emit(_ stage: String) {
        let data = try! JSONSerialization.data(withJSONObject: ["stage": stage])
        FileHandle.standardOutput.write(data + Data([10]))
    }
    func require(_ value: Bool) { if !value { exit(3) } }
    func inspect(_ text: String, then: @escaping () -> Void) {
        controller.webView.evaluateJavaScript("document.body.innerText.trim()") { value, error in
            self.require(error == nil && value as? String == text); then()
        }
    }
    func start() throws {
        controller = try BrowserViewController(selection: .borrowed(input.url, input.proxy), ticket: ticket,
            rulesDirectory: URL(fileURLWithPath: input.rules)) { [weak self] event in
            guard let self = self else { return }
            switch event {
            case .responseStarted(let current):
                self.require(current == self.ticket); self.responseSeen = true
            case .loaded(let current):
                self.require(current == self.ticket && self.responseSeen)
                if current == "retry.1" {
                    self.inspect("original-page") { self.original = self.controller.webView; self.emit("original_loaded") }
                } else if current == "retry.refresh" {
                    self.inspect("original-page") { self.original = self.controller.webView; self.emit("refreshed") }
                } else if current == "retry.3" {
                    self.inspect("replacement-page") {
                        self.require(self.original?.superview == nil)
                        self.emit("replacement_loaded")
                    }
                } else { exit(3) }
            case .siteError, .navigationError: exit(3)
            default: break
            }
        }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
                          styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.title = "Khor controlled retry QA"
        window.contentViewController = controller; window.setContentSize(NSSize(width: 640, height: 480))
        window.contentView?.layoutSubtreeIfNeeded(); window.orderFront(nil); controller.start()
    }
    func command(_ action: String) {
        do {
            switch action {
            case "refresh":
                let data = controller.webView.configuration.websiteDataStore
                ticket = "retry.refresh"; responseSeen = false
                try controller.navigate(to: input.url.deletingLastPathComponent().appendingPathComponent("refresh"), ticket: ticket)
                require(controller.webView.configuration.websiteDataStore === data)
            case "stall", "retry":
                require(original?.superview != nil)
                controller.transportLost()
                ticket = action == "stall" ? "retry.2" : "retry.3"; responseSeen = false
                try controller.reconnect(to: input.url, ticket: ticket,
                                         proxy: action == "stall" ? input.proxy : input.replacement)
                require(controller.webView !== original && original?.superview != nil)
                emit("retained_" + action)
            case "boundary":
                let current = controller.webView
                let wrong = BrowserProxyConfiguration(address: input.replacement.address, authority: "other.invalid:1",
                                                      username: input.replacement.username, password: input.replacement.password)
                do {
                    try controller.reconnect(to: input.url, ticket: "retry.forbidden", proxy: wrong)
                    exit(3)
                } catch { require(controller.webView === current); emit("authority_rejected") }
            case "inspect":
                inspect("replacement-page") { self.emit("inspected") }
            case "close":
                controller.close(); require(controller.webView.superview == nil && original?.superview == nil)
                window.close(); emit("closed"); NSApplication.shared.terminate(nil)
            default: exit(2)
            }
        } catch { exit(3) }
    }
}
guard #available(macOS 14.0, *) else { exit(2) }
let configuration = FileHandle.standardInput.availableData
// The driver receives one bounded JSON line before its command reader starts.
guard configuration.count <= 16384, let input = try? JSONDecoder().decode(RetryInput.self, from: configuration) else { exit(2) }
let app = NSApplication.shared; app.setActivationPolicy(.accessory)
let driver = RetryDriver(input); try driver.start()
DispatchQueue.global().async {
    while let line = readLine() { DispatchQueue.main.async { driver.command(line) } }
    DispatchQueue.main.async { NSApplication.shared.terminate(nil) }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 30) { exit(4) }
app.run()
