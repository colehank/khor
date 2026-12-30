// Controlled native retry fixture; commands and credentials stay on anonymous pipes.
import AppKit
import Foundation
import WebKit
#if KHOR_NATIVE_PROOF
import Darwin
#endif
struct RetryInput: Decodable {
    let url: URL
    let proxy: BrowserProxyConfiguration
    let replacement: BrowserProxyConfiguration
    let rules: String
    let partialViewport: Bool?
}
@available(macOS 14.0, *)
final class RetryDriver {
    let input: RetryInput
    var controller: BrowserViewController!
    var window: NSWindow!
    var original: WKWebView?
    var ticket = "retry.1"
    var responseSeen = false
#if KHOR_NATIVE_PROOF
    var proofView: WKWebView?
    var proofTaking = false
    var proofCount = 0
    var proofRevoked = false
#endif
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
#if KHOR_NATIVE_PROOF
        require(input.url.scheme == "http" && input.url.host == "borrowed.test"
            && input.url.path == "/page" && input.url.query == nil && input.url.fragment == nil)
#endif
        controller = try BrowserViewController(selection: .borrowed(input.url, input.proxy), ticket: ticket,
            rulesDirectory: URL(fileURLWithPath: input.rules)) { [weak self] event in
            guard let self = self else { return }
            switch event {
            case .responseStarted(let current):
                self.require(current == self.ticket); self.responseSeen = true
                if self.input.partialViewport == true && current == "retry.1" {
                    self.awaitPartial(self.controller.webView, current,
                        ProcessInfo.processInfo.systemUptime + 2)
                }
            case .loaded(let current):
                self.require(current == self.ticket && self.responseSeen)
                if current == "retry.1" {
                    self.require(self.input.partialViewport != true)
                    self.inspect("original-page") { self.original = self.controller.webView; self.emit("original_loaded") }
                } else if current == "retry.refresh" {
                    self.inspect("original-page") { self.original = self.controller.webView; self.emit("refreshed") }
                } else if current == "retry.3" {
                    self.inspect("replacement-page") {
                        self.require(self.original?.superview == nil)
                        self.emit("replacement_loaded")
                    }
                } else { exit(3) }
#if KHOR_NATIVE_PROOF
            case .exitUnconfirmed(let current):
                if current == self.ticket { self.proofRevoked = true }
#endif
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
    // Public read-only DOM observation of this fixture's fixed first document.
    // One absolute test-only ceiling; never another load or a reset budget.
    func awaitPartial(_ content: WKWebView, _ captured: String, _ until: TimeInterval) {
        require(ticket == captured && captured == "retry.1" && content === controller.webView
            && content.window === window && window.isVisible && content.isLoading)
        content.evaluateJavaScript("document.body && document.body.innerText.trim() === 'original-page' && document.body.scrollHeight > window.innerHeight") { value, error in
            self.require(self.ticket == captured && content === self.controller.webView && content.isLoading)
            if error == nil && value as? Bool == true {
                self.original = content; self.emit("original_partial_ready")
            } else {
                self.require(ProcessInfo.processInfo.systemUptime < until)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                    self.awaitPartial(content, captured, until)
                }
            }
        }
    }
#if KHOR_NATIVE_PROOF
    // Fixed synthetic origin/document and fixed names only. No caller JS/path.
    func eligible(_ content: WKWebView, _ captured: String, _ issued: TimeInterval) -> Bool {
        !proofRevoked && !proofTaking && ticket == "retry.3" && captured == ticket
            && content === controller.webView && content.window === window
            && window.isVisible && responseSeen && !content.isLoading
            && content.url == input.url
            && ProcessInfo.processInfo.systemUptime - issued <= 2
    }
    func snapshot(_ name: String) {
        require(["before", "after"].contains(name) && proofCount < 2)
        let content = controller.webView, captured = ticket
        let issued = ProcessInfo.processInfo.systemUptime
        require(eligible(content, captured, issued))
        if let previous = proofView { require(previous === content) }
        proofTaking = true
        content.evaluateJavaScript("document.body.innerText.trim()") { text, error in
            self.proofTaking = false
            self.require(error == nil && text as? String == "replacement-page" && self.eligible(content, captured, issued))
            self.proofTaking = true
            content.takeSnapshot(with: nil) { image, error in
                self.proofTaking = false
                self.require(error == nil && self.eligible(content, captured, issued))
                guard let image = image, let tiff = image.tiffRepresentation,
                      let bitmap = NSBitmapImageRep(data: tiff),
                      bitmap.pixelsWide > 0, bitmap.pixelsWide <= 2048,
                      bitmap.pixelsHigh > 0, bitmap.pixelsHigh <= 2048,
                      let png = bitmap.representation(using: .png, properties: [:]), png.count <= 8 * 1024 * 1024 else { exit(3) }
                var ink = 0
                for y in 0..<bitmap.pixelsHigh { for x in 0..<bitmap.pixelsWide {
                    if let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB),
                       color.alphaComponent > 0.1,
                       min(color.redComponent, min(color.greenComponent, color.blueComponent)) < 0.78 { ink += 1 }
                }}
                self.require(ink > 100)
                let root = URL(fileURLWithPath: self.input.rules)
                let values = try? root.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                self.require(values?.isDirectory == true && values?.isSymbolicLink == false)
                let attributes = try? FileManager.default.attributesOfItem(atPath: root.path)
                self.require((attributes?[.ownerAccountID] as? NSNumber)?.uint32Value == getuid()
                    && (attributes?[.posixPermissions] as? NSNumber)?.intValue == 0o700)
                let file = root.appendingPathComponent("qa-native-proof-" + name + ".png")
                let fd = open(file.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
                self.require(fd >= 0)
                let output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
                do { try output.write(contentsOf: png); try output.close() } catch { exit(3) }
                self.proofView = content; self.proofCount += 1
                self.emit("snapshot_" + name)
            }
        }
    }
#endif
    func command(_ action: String) {
        do {
            switch action {
            case "retain-position":
                let current = controller.webView
                require(current === original && current.superview != nil && window.isVisible)
                let partial = input.partialViewport == true && ticket == "retry.1"
                require(!partial || current.isLoading)
                current.evaluateJavaScript("window.scrollTo(0, 300); window.scrollY") { value, error in
                    guard error == nil, let before = (value as? NSNumber)?.doubleValue,
                          before > 0, before <= 10000 else { exit(3) }
                    self.require(!partial || current.isLoading)
                    self.controller.transportLost()
                    self.require(self.controller.webView === current && current.superview != nil)
                    current.evaluateJavaScript("window.scrollY") { value, error in
                        guard error == nil, let after = (value as? NSNumber)?.doubleValue,
                              abs(after - before) < 0.5 else { exit(3) }
                        self.inspect("original-page") {
                            var row: [String: Any] = ["stage": partial ? "retained_partial_position" : "retained_position", "same_view":true,
                                "mounted":true, "before_y":Int(before), "after_y":Int(after)]
                            if partial { row["loading_before_stop"] = true }
                            FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: row) + Data([10]))
                        }
                    }
                }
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
#if KHOR_NATIVE_PROOF
                proofRevoked = false
                require(!eligible(controller.webView, ticket, ProcessInfo.processInfo.systemUptime))
#endif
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
#if KHOR_NATIVE_PROOF
            case "proof-before": snapshot("before")
            case "proof-after": snapshot("after")
            case "proof-controls":
                let content = controller.webView, now = ProcessInfo.processInfo.systemUptime
                require(!eligible(content, "retired-ticket", now))
                require(!eligible(content, ticket, now - 3))
                if let old = original { require(!eligible(old, ticket, now)) }
                proofTaking = true; require(!eligible(content, ticket, now)); proofTaking = false
                emit("proof_controls_rejected")
            case "proof-revoke":
                controller.transportLost()
                require(proofRevoked && !eligible(controller.webView, ticket, ProcessInfo.processInfo.systemUptime))
                emit("proof_revoked_rejected")
#endif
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
