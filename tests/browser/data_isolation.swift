// Same-domain public WebKit store checks. Only the two borrowed stores navigate;
// the Local store cookie check does not claim a local DNS/network round trip.
import AppKit
import Foundation
import WebKit

struct Input: Decodable {
    let targetPort: Int
    let proxyPort: Int
    let username: String
    let password: String
    let rules: String
}
@available(macOS 14.0, *)
final class Isolation {
    let input: Input
    var views: [BrowserViewController] = []
    var windows: [NSWindow] = []
    var stage = 0
    var done = false
    init(_ input: Input) { self.input = input }
    func finish(_ ok: Bool, _ reason: String) {
        guard !done else { return }; done = true
        views.forEach { $0.close() }; windows.forEach { $0.close() }
        let result: [String: Any] = ["passed": ok, "check": reason,
            "same_domain": true, "borrowed_network_loads": stage,
            "local_cookie_api_only": true, "user_default_store_accessed": false]
        if let bytes = try? JSONSerialization.data(withJSONObject: result) {
            FileHandle.standardOutput.write(bytes); FileHandle.standardOutput.write(Data([10]))
        }
        NSApplication.shared.terminate(nil)
    }
    func expect(_ condition: Bool, _ reason: String) -> Bool {
        if !condition { finish(false, reason) }; return condition
    }
    func cookies(_ index: Int, _ body: @escaping ([HTTPCookie]) -> Void) {
        views[index].webView.configuration.websiteDataStore.httpCookieStore.getAllCookies(body)
    }
    func start() {
        do {
            let url = URL(string: "http://borrowed.test:\(input.targetPort)/marker")!
            let proxy = BrowserProxyConfiguration(address: "127.0.0.1:\(input.proxyPort)",
                authority: "borrowed.test:\(input.targetPort)", username: input.username, password: input.password)
            for index in 0..<3 {
                let directory = URL(fileURLWithPath: input.rules).appendingPathComponent("store-\(index)")
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
                                                       attributes: [.posixPermissions: 0o700])
                let selection: BrowserSelection = index == 2 ? .local(url) : .borrowed(url, proxy)
                let controller = try BrowserViewController(selection: selection, ticket: "profile-\(index)", rulesDirectory: directory) { [weak self] event in
                    guard let self = self, !self.done else { return }
                    switch event {
                    case .loaded: self.loaded(index)
                    case .navigationError, .exitUnconfirmed, .siteError, .emptyDocument: self.finish(false, "navigation failed")
                    default: break
                    }
                }
                views.append(controller)
                let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false; window.title = "Khor isolated store fixture"
                window.contentViewController = controller; window.orderFront(nil); windows.append(window)
                guard expect(!controller.webView.configuration.websiteDataStore.isPersistent, "nonpersistent stores") else { return }
            }
            guard expect(views[0].webView.configuration.websiteDataStore !== views[1].webView.configuration.websiteDataStore && views[0].webView.configuration.websiteDataStore !== views[2].webView.configuration.websiteDataStore, "distinct store objects") else { return }
            let cookie = HTTPCookie(properties: [.domain: "borrowed.test", .path: "/", .name: "isolated_sentinel", .value: "borrowed-only"])!
            views[0].webView.configuration.websiteDataStore.httpCookieStore.setCookie(cookie) {
                self.cookies(0) { own in
                    guard self.expect(own.contains { $0.name == "isolated_sentinel" && $0.value == "borrowed-only" }, "cookie positive control") else { return }
                    self.cookies(1) { other in
                        guard self.expect(other.isEmpty, "fresh borrowed cookie isolation") else { return }
                        self.cookies(2) { local in
                            guard self.expect(local.isEmpty, "local cookie isolation") else { return }
                            let local = HTTPCookie(properties: [.domain: "borrowed.test", .path: "/", .name: "isolated_sentinel", .value: "local-only"])!
                            self.views[2].webView.configuration.websiteDataStore.httpCookieStore.setCookie(local) {
                                self.cookies(2) { own in
                                    guard self.expect(own.count == 1 && own[0].value == "local-only", "local cookie positive control") else { return }
                                    self.cookies(0) { original in
                                        guard self.expect(original.count == 1 && original[0].value == "borrowed-only", "reverse local cookie isolation") else { return }
                                        self.views[0].start()
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } catch { finish(false, "profile construction") }
    }
    func loaded(_ index: Int) {
        guard !done else { return }; stage += 1
        let script = stage == 1
            ? "localStorage.setItem('isolated_sentinel', 'borrowed-only'); localStorage.getItem('isolated_sentinel')"
            : "localStorage.getItem('isolated_sentinel')"
        views[index].webView.evaluateJavaScript(script) { value, error in
            guard self.expect(error == nil, "storage API available") else { return }
            if self.stage == 1 {
                guard self.expect((value as? String) == "borrowed-only", "storage positive control") else { return }
                do { try self.views[0].navigate(to: URL(string: "http://borrowed.test:\(self.input.targetPort)/marker")!, ticket: "same-profile-retry") }
                catch { self.finish(false, "same profile navigation") }
            } else if self.stage == 2 {
                guard self.expect(index == 0 && (value as? String) == "borrowed-only", "same profile storage continuity") else { return }
                self.views[0].close(); self.views[1].start()
            } else {
                guard self.expect(self.stage == 3 && index == 1 && value is NSNull, "fresh borrowed storage isolation") else { return }
                self.finish(true, "cookies both directions and real same-origin borrowed storage")
            }
        }
    }
}
guard #available(macOS 14.0, *), CommandLine.arguments.count == 2,
      let input = try? JSONDecoder().decode(Input.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) else { exit(2) }
let app = NSApplication.shared; app.setActivationPolicy(.accessory)
let fixture = Isolation(input); fixture.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 15) { fixture.finish(false, "total deadline") }
app.run()
