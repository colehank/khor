// Isolated native API probe, not a product browser or a rendering acceptance test.
import AppKit
import Foundation
import Network
import Security
import WebKit

struct Input: Decodable {
    let restrictedOrigin: Bool?
    let ruleStore: String?
    let path: String?
    let proxyKind: String?
    let targetHost: String
    let scheme: String?
    let certificateDERBase64: String?
    let targetPort: UInt16
    let proxyPort: UInt16?
    let username: String?
    let password: String?
}
final class Probe: NSObject, WKNavigationDelegate {
    let input: Input
    init(_ input: Input) { self.input = input }
    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        if challenge.protectionSpace.isProxy() {
            if challenge.protectionSpace.host == "127.0.0.1",
               challenge.protectionSpace.port == Int(input.proxyPort ?? 0),
               challenge.previousFailureCount == 0,
               let username = input.username, let password = input.password {
                completionHandler(.useCredential, URLCredential(user: username, password: password, persistence: .forSession))
            } else { completionHandler(.cancelAuthenticationChallenge, nil) }
            return
        }
        if input.scheme == "https", challenge.protectionSpace.host == input.targetHost,
           challenge.protectionSpace.port == Int(input.targetPort),
           challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
           let trust = challenge.protectionSpace.serverTrust,
           let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = chain.first,
           let encoded = input.certificateDERBase64, let expected = Data(base64Encoded: encoded),
           (SecCertificateCopyData(leaf) as Data) == expected {
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else { completionHandler(.performDefaultHandling, nil) }
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard input.restrictedOrigin == true else { decisionHandler(.allow); return }
        let url = action.request.url
        let allowed = url?.scheme == (input.scheme ?? "http") && url?.host == input.targetHost
            && url?.port == Int(input.targetPort) && url?.user == nil && url?.password == nil
        decisionHandler(allowed ? .allow : .cancel)
    }
    var view: WKWebView?
    var done = false
    func finish(_ result: [String: Any]) {
        guard !done else { return }; done = true
        var output = result
        output["proxy_configurations"] = view?.configuration.websiteDataStore.proxyConfigurations.count ?? -1
        if let bytes = try? JSONSerialization.data(withJSONObject: output, options: [.sortedKeys]) {
            FileHandle.standardOutput.write(bytes); FileHandle.standardOutput.write(Data([10]))
        }
        NSApplication.shared.terminate(nil)
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            webView.evaluateJavaScript("document.body.innerText.trim()") { value, error in
                self.finish(["loaded": error == nil && (value as? String) == "isolated-proxy-marker"])
            }
        }
    }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        finish(["loaded": false, "navigation_error": (error as NSError).code])
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        finish(["loaded": false, "navigation_error": (error as NSError).code])
    }
}
guard CommandLine.arguments.count == 2,
      let input = try? JSONDecoder().decode(Input.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) else { exit(2) }
guard #available(macOS 14.0, *) else { exit(3) }
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let config = WKWebViewConfiguration()
let store = WKWebsiteDataStore.nonPersistent()
if let port = input.proxyPort {
    let endpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!)
    var proxy = input.proxyKind == "socks5" ? ProxyConfiguration(socksv5Proxy: endpoint) : ProxyConfiguration(httpCONNECTProxy: endpoint, tlsOptions: nil)
    proxy.allowFailover = false
    proxy.matchDomains = input.restrictedOrigin == true ? [""] : [input.targetHost]
    proxy.excludedDomains = []
    if let username = input.username, let password = input.password {
        proxy.applyCredential(username: username, password: password)
    }
    store.proxyConfigurations = [proxy]
}
config.websiteDataStore = store
if input.restrictedOrigin == true {
    config.defaultWebpagePreferences.allowsContentJavaScript = false
}
let probe = Probe(input)
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 640, height: 480), configuration: config)
probe.view = view
view.navigationDelegate = probe
let pageURL = URL(string: "\(input.scheme ?? "http")://\(input.targetHost):\(input.targetPort)\(input.path ?? "/marker")")!
func load() { view.load(URLRequest(url: pageURL)) }
if input.restrictedOrigin == true {
    // A fixed logical DNS origin avoids WebKit's implicit local-address proxy bypass.
    guard input.targetHost.contains("."), !input.targetHost.contains(":"),
          input.targetHost != "localhost", !input.targetHost.hasSuffix(".localhost"),
          !input.targetHost.allSatisfy({ $0.isNumber || $0 == "." }),
          let directory = input.ruleStore else { probe.finish(["loaded": false, "origin_rejected": true]); exit(0) }
    let escaped = NSRegularExpression.escapedPattern(for: "\(input.scheme ?? "http")://\(input.targetHost):\(input.targetPort)/")
    let rules: [[String: Any]] = [
        ["trigger": ["url-filter": ".*"], "action": ["type": "block"]],
        ["trigger": ["url-filter": "^" + escaped, "url-filter-is-case-sensitive": true],
         "action": ["type": "ignore-previous-rules"]]
    ]
    let encoded = String(data: try JSONSerialization.data(withJSONObject: rules), encoding: .utf8)!
    let ruleStore = WKContentRuleListStore(url: URL(fileURLWithPath: directory))!
    ruleStore.compileContentRuleList(forIdentifier: UUID().uuidString, encodedContentRuleList: encoded) { rules, error in
        guard let rules = rules, error == nil else { probe.finish(["loaded": false, "rules_failed": true]); return }
        config.userContentController.add(rules)
        load()
    }
} else { load() }
DispatchQueue.main.asyncAfter(deadline: .now() + 12) { probe.finish(["loaded": false, "deadline": true]) }
app.run()
