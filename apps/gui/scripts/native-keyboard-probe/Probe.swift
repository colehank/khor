import UIKit
import WebKit
import CoreFoundation

#if PASTE_PROBE
@_silgen_name("read_terminal_paste_probe")
func readTerminalPasteProbe(_ path: UnsafePointer<CChar>)

final class ClipboardProbe: NSObject, WKScriptMessageHandlerWithReply {
    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping (Any?, String?) -> Void
    ) {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        path.path.withCString { readTerminalPasteProbe($0) }
        Task { @MainActor in
            // UIKit may still be waiting for the person to allow the paste.
            // The host bounds the complete tap, consent and delivery check.
            while !Task.isCancelled {
                if let data = try? Data(contentsOf: path) {
                    try? FileManager.default.removeItem(at: path)
                    let value = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
                    replyHandler((value as? [String: Any])?["text"] as? String ?? "", nil)
                    return
                }
                try await Task.sleep(for: .milliseconds(100))
            }
        }
    }
}
#endif

@main
final class KeyboardProbe: UIResponder, UIApplicationDelegate, WKNavigationDelegate {
    var window: UIWindow?
    private var commandTimer: Timer?
    private var lastCommand = 0
    private var runLoopObservation: CFRunLoopObserver?
    private var lastLoopSample = 0.0
    private var lastTick = 0.0
    private func trace(_ web: WKWebView, _ event: String, serial: Int? = nil) {
        let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let request = (try? Data(contentsOf: directory.appendingPathComponent("keyboard-command.json")))
          .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
        let row: [String: Any] = ["at": ProcessInfo.processInfo.systemUptime, "event": event,
          "mode": RunLoop.current.currentMode?.rawValue ?? "", "state": UIApplication.shared.applicationState.rawValue,
          "loading": web.isLoading, "progress": web.estimatedProgress, "url": web.url?.absoluteString ?? "",
          "lastCommand": lastCommand, "serial": serial.map { $0 as Any } ?? NSNull(), "request": request?["serial"] ?? NSNull()]
        let path = directory.appendingPathComponent("keyboard-native-trace.jsonl")
        guard let data = try? JSONSerialization.data(withJSONObject: row) else { return }
        if !FileManager.default.fileExists(atPath:path.path) { FileManager.default.createFile(atPath:path.path,contents:nil) }
        if let file = try? FileHandle(forWritingTo:path) { defer { try? file.close() };try? file.seekToEnd();try? file.write(contentsOf:data + Data([10])) }
    }

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        #if PASTE_PROBE
        if let payload = Bundle.main.object(forInfoDictionaryKey: "KhorClipboardSeed") as? String {
            let source = UIWindow(frame: UIScreen.main.bounds)
            source.rootViewController = UIViewController()
            source.makeKeyAndVisible()
            window = source
            UIPasteboard.general.string = payload
            let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            try? Data().write(to: documents.appendingPathComponent("clipboard-seeded"))
            return true
        }
        #endif
        let origin = Bundle.main.object(forInfoDictionaryKey: "KhorProbeURL") as! String
        let controller = UIViewController()
        let configuration = WKWebViewConfiguration()
        #if PASTE_PROBE
        configuration.userContentController.addScriptMessageHandler(ClipboardProbe(), contentWorld: .page, name: "terminalPaste")
        configuration.userContentController.addUserScript(WKUserScript(source: """
            Object.defineProperty(navigator, 'clipboard', {
                value: { readText: () => window.webkit.messageHandlers.terminalPaste.postMessage(null) }
            });
            """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        #endif
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = self
        web.scrollView.bounces = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        controller.view = web

        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        web.load(URLRequest(url: URL(string: origin)!))

        // The host can read the sandbox of this disposable simulator app.
        // Keep JavaScript observations independent of Web Inspector discovery.
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        commandTimer = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { [weak self, weak web] _ in
            DispatchQueue.main.async {
                if let self, let web {
                    let now=ProcessInfo.processInfo.systemUptime
                    if now-self.lastTick >= 1 { self.lastTick=now;self.trace(web,"default-timer") }
                    self.observe(web, in: documents)
                }
            }
        }
        runLoopObservation = CFRunLoopObserverCreateWithHandler(kCFAllocatorDefault,
          CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.afterWaiting.rawValue, true, 0) { [weak self, weak web] _, _ in
            if let self, let web {
                let now=ProcessInfo.processInfo.systemUptime
                if now-self.lastLoopSample >= 1 { self.lastLoopSample=now;self.trace(web,"runloop-observer") }
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(),runLoopObservation,CFRunLoopMode.commonModes)
        return true
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { trace(webView,"navigation-finish") }
    private func recordWebFailure(_ web: WKWebView, _ message: String) {
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let value: [String: Any] = ["error": message, "url": web.url?.absoluteString ?? "", "loading": web.isLoading]
        if let data = try? JSONSerialization.data(withJSONObject: value) {
            try? data.write(to: documents.appendingPathComponent("keyboard-webview.json"), options: .atomic)
        }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        recordWebFailure(webView, "The WebKit content process terminated")
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        recordWebFailure(webView, error.localizedDescription)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        recordWebFailure(webView, error.localizedDescription)
    }

    private func observe(_ web: WKWebView, in directory: URL) {
        guard !web.isLoading,
              let data = try? Data(contentsOf: directory.appendingPathComponent("keyboard-command.json")),
              let command = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let serial = command["serial"] as? Int, serial > lastCommand,
              let script = command["script"] as? String
        else { return }
        lastCommand = serial
        trace(web,"evaluate-start",serial:serial)
        Task { @MainActor in
            var reply: [String: Any] = ["serial": serial]
            do {
                let value = try await web.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page)
                reply["value"] = value ?? NSNull()
            } catch {
                reply["error"] = error.localizedDescription
            }
            self.trace(web,"evaluate-finish",serial:serial)
            if let encoded = try? JSONSerialization.data(withJSONObject: reply) {
                try? encoded.write(to: directory.appendingPathComponent("keyboard-observation.json"), options: .atomic)
            }
        }
    }
}
