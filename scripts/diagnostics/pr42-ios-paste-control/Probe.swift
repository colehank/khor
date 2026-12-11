import UIKit
import WebKit

private var controlledObservationPauseUntil: TimeInterval = 0
private var controlledPauseUsed = false
private var controlledPausedSerial = 0

private var nativePasteDiagnostic: ((String, [String: Any]) -> Void)?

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
        if !controlledPauseUsed { controlledPauseUsed = true }
        let entered = Date().timeIntervalSince1970
        nativePasteDiagnostic?("paste-native-enter", ["main":Thread.isMainThread])
        path.path.withCString { readTerminalPasteProbe($0) }
        nativePasteDiagnostic?("paste-native-return", ["elapsed":Date().timeIntervalSince1970 - entered])
        Task { @MainActor in
            // UIKit may still be waiting for the person to allow the paste.
            // The host bounds the complete tap, consent and delivery check.
            while !Task.isCancelled {
                if let data = try? Data(contentsOf: path) {
                    try? FileManager.default.removeItem(at: path)
                    let value = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
                    nativePasteDiagnostic?("paste-result", ["elapsed":Date().timeIntervalSince1970 - entered, "bytes":data.count])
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
final class KeyboardProbe: UIResponder, UIApplicationDelegate, WKNavigationDelegate, WKScriptMessageHandler {
    var window: UIWindow?
    private var commandTimer: Timer?
    private var commonHeartbeat: Timer?
    private var lastCommonState = ""
    private var lastCommand = 0
    private var startupNotes: [[String: Any]] = []
    private var lastStartupState = ""

    private func startupTrace(_ web: WKWebView, _ event: String, detail: Any? = nil) {
        guard startupNotes.count < 384 else { return }
        var note: [String: Any] = ["event": event, "at": Date().timeIntervalSince1970,
            "url": web.url?.absoluteString ?? "", "loading": web.isLoading,
            "progress": web.estimatedProgress, "lastCommand": lastCommand,
            "appState": UIApplication.shared.applicationState.rawValue,
            "runLoopMode": RunLoop.current.currentMode?.rawValue ?? "none"]
        if let detail { note["detail"] = detail }
        startupNotes.append(note)
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        if let data = try? JSONSerialization.data(withJSONObject: startupNotes) {
            try? data.write(to: documents.appendingPathComponent("keyboard-native-state.json"), options: .atomic)
        }
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        if let web = window?.rootViewController?.view as? WKWebView {
            startupTrace(web, "javascript", detail: message.body)
        }
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) { startupTrace(webView, "navigation-start") }
    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) { startupTrace(webView, "navigation-commit") }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { startupTrace(webView, "navigation-finish") }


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
        configuration.userContentController.add(self, name: "startupDiagnostic")
        configuration.userContentController.addUserScript(WKUserScript(source: """
          (() => {
            const emit = (event, detail) => { try { window.webkit.messageHandlers.startupDiagnostic.postMessage(JSON.parse(JSON.stringify({event, detail, at:performance.now(), ready:document.readyState}))); } catch {} };
            addEventListener('error', e => emit('error', {message:e.message, stack:String(e.error?.stack??'').slice(0,1500), resource:e.target?.src??e.target?.href??null}), true);
            addEventListener('unhandledrejection', e => emit('rejection', String(e.reason?.stack??e.reason).slice(0,1500)));
            document.addEventListener('readystatechange', () => emit('readystatechange', null));
            addEventListener('DOMContentLoaded', () => emit('dom-ready', {root:document.querySelector('#root')?.childElementCount,scripts:[...document.scripts].map(s=>s.src)}));
            addEventListener('load', () => emit('load', performance.getEntriesByType('resource').map(r=>({name:r.name,duration:r.duration,end:r.responseEnd})).slice(-80)));
            emit('document-start', location.href);
          })();
          """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let web = WKWebView(frame: .zero, configuration: configuration)
        nativePasteDiagnostic = { [weak self, weak web] event, detail in
            if let self, let web { self.startupTrace(web, event, detail: detail) }
        }
        // Passive heartbeat in common modes; the original observation timer
        // and all actual inputs remain unchanged for the comparison.
        let heartbeat = Timer(timeInterval: 0.15, repeats: true) { [weak self, weak web] _ in
            guard let self, let web else { return }
            let key = "\(RunLoop.current.currentMode?.rawValue ?? "none"):\(Int(Date().timeIntervalSince1970 / 5))"
            if key != self.lastCommonState {
                self.lastCommonState = key
                self.startupTrace(web, "common-heartbeat")
            }
        }
        commonHeartbeat = heartbeat
        RunLoop.main.add(heartbeat, forMode: .common)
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
                if let self, let web { self.observe(web, in: documents) }
            }
        }
        return true
    }

    private func recordWebFailure(_ web: WKWebView, _ message: String) {
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        startupTrace(web, "web-failure", detail: message)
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
        // Controlled reproduction of the measured observation-only pause.
        // It never changes clipboard data, UI input, or the test's deadlines.
        if controlledPauseUsed,
           let bytes = try? Data(contentsOf: directory.appendingPathComponent("keyboard-command.json")),
           let command = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
           let serial = command["serial"] as? Int,
           let script = command["script"] as? String,
           script == "return window.__tabProbe.slice();" {
            if controlledObservationPauseUntil == 0 {
                controlledObservationPauseUntil = Date().timeIntervalSince1970 + 25
            }
            if Date().timeIntervalSince1970 >= controlledObservationPauseUntil {
                // Continue into the unmodified observer once the pause ends.
            } else {
            if serial != controlledPausedSerial {
                controlledPausedSerial = serial
                startupTrace(web, "controlled-observation-pause", detail: ["serial":serial, "seconds":25])
            }
            return
            }
        }
        let state = "\(web.isLoading):\(web.estimatedProgress):\(lastCommand):\(Int(Date().timeIntervalSince1970 / 5))"
        if state != lastStartupState { lastStartupState = state; startupTrace(web, "timer") }
        guard !web.isLoading,
              let data = try? Data(contentsOf: directory.appendingPathComponent("keyboard-command.json")),
              let command = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let serial = command["serial"] as? Int, serial > lastCommand,
              let script = command["script"] as? String
        else { return }
        lastCommand = serial
        startupTrace(web, "evaluate-start", detail: ["serial":serial, "script":script])
        Task { @MainActor in
            var reply: [String: Any] = ["serial": serial]
            do {
                let value = try await web.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page)
                reply["value"] = value ?? NSNull()
            } catch {
                reply["error"] = error.localizedDescription
            }
            self.startupTrace(web, "evaluate-finish", detail: reply)
            if let encoded = try? JSONSerialization.data(withJSONObject: reply) {
                try? encoded.write(to: directory.appendingPathComponent("keyboard-observation.json"), options: .atomic)
            }
        }
    }
}
