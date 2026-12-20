// Isolated native API probe, not a product browser or a rendering acceptance test.
import AppKit
import Foundation
import Network
import Security
import WebKit

struct Input: Decodable {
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
        webView.evaluateJavaScript("document.body.innerText") { value, error in
            self.finish(["loaded": error == nil && (value as? String) == "isolated-proxy-marker"])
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
    proxy.matchDomains = [input.targetHost]
    proxy.excludedDomains = []
    if let username = input.username, let password = input.password {
        proxy.applyCredential(username: username, password: password)
    }
    store.proxyConfigurations = [proxy]
}
config.websiteDataStore = store
let probe = Probe(input)
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 640, height: 480), configuration: config)
probe.view = view
view.navigationDelegate = probe
view.load(URLRequest(url: URL(string: "\(input.scheme ?? "http")://\(input.targetHost):\(input.targetPort)/marker")!))
DispatchQueue.main.asyncAfter(deadline: .now() + 12) { probe.finish(["loaded": false, "deadline": true]) }
app.run()
