// On-demand native content only. The owning shell supplies navigation tickets and chrome.
import AppKit
import Foundation
import Network
import WebKit

struct BrowserProxyConfiguration: Decodable {
    let address: String
    let authority: String
    let username: String
    let password: String
    func endpoint() throws -> (NWEndpoint, Int) {
        guard let url = URL(string: "http://" + address), url.host == "127.0.0.1",
              url.user == nil, url.password == nil, url.path.isEmpty, url.query == nil, url.fragment == nil,
              let port = url.port, (1...65535).contains(port), !username.isEmpty,
              username.utf8.count <= 128, !password.isEmpty, password.utf8.count <= 256 else {
            throw BrowserOriginError.unsupportedOrigin
        }
        return (.hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: UInt16(port))!), port)
    }
}
enum BrowserSelection {
    case local(URL)
    case borrowed(URL, BrowserProxyConfiguration)
}
enum BrowserViewEvent {
    case location(String, URL)
    case loading(String)
    case responseStarted(String)
    case loaded(String)
    case emptyDocument(String)
    case siteError(String, Int)
    case navigationError(String, Int)
    case navigationRequested(String, URL)
    case exitUnconfirmed(String)
    case closed(String)
}
@available(macOS 14.0, *)
final class BrowserViewController: NSViewController, WKNavigationDelegate, WKUIDelegate {
    private(set) var webView: WKWebView
    private let origin: BrowserOrigin?
    private var proxy: BrowserProxyConfiguration?
    private let store: WKContentRuleListStore
    private let ruleID = UUID().uuidString
    private let event: (BrowserViewEvent) -> Void
    private var ticket: String
    private var desired: URL
    private var expected: WKNavigation?
    private var retired: WKWebView?
    private var mounted = true
    private var navigationStopped = false
    private var rulesReady = false
    private var initializationStarted = false
    private var siteError = false

    init(selection: BrowserSelection, ticket: String, rulesDirectory: URL,
         event: @escaping (BrowserViewEvent) -> Void) throws {
        guard !ticket.isEmpty, ticket.utf8.count <= 128 else { throw BrowserOriginError.unsupportedOrigin }
        let values = try rulesDirectory.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        let attributes = try FileManager.default.attributesOfItem(atPath: rulesDirectory.path)
        guard values.isDirectory == true, values.isSymbolicLink != true,
              (attributes[.ownerAccountID] as? NSNumber)?.uint32Value == getuid(),
              ((attributes[.posixPermissions] as? NSNumber)?.intValue ?? 0o777) & 0o077 == 0,
              let store = WKContentRuleListStore(url: rulesDirectory) else { throw BrowserOriginError.unsupportedOrigin }
        self.store = store; self.ticket = ticket; self.event = event
        let configuration = WKWebViewConfiguration()
        let data = WKWebsiteDataStore.nonPersistent()
        switch selection {
        case .local(let url):
            guard ["http", "https"].contains(url.scheme?.lowercased() ?? ""), url.user == nil, url.password == nil else {
                throw BrowserOriginError.unsupportedOrigin
            }
            self.desired = url; self.origin = nil; self.proxy = nil
        case .borrowed(let url, let credentials):
            self.desired = url; self.origin = try BrowserOrigin(url: url, authority: credentials.authority)
            self.proxy = credentials
            configuration.websiteDataStore = data
            try Self.configureProxy(credentials, configuration)
        }
        configuration.websiteDataStore = data
        self.webView = WKWebView(frame: .zero, configuration: configuration)
        super.init(nibName: nil, bundle: nil)
        webView.navigationDelegate = self; webView.uiDelegate = self
    }
    private static func configureProxy(_ credentials: BrowserProxyConfiguration,
                                       _ configuration: WKWebViewConfiguration) throws {
        let (endpoint, _) = try credentials.endpoint()
        var proxy = ProxyConfiguration(httpCONNECTProxy: endpoint, tlsOptions: nil)
        proxy.allowFailover = false; proxy.matchDomains = [""]; proxy.excludedDomains = []
        proxy.applyCredential(username: credentials.username, password: credentials.password)
        configuration.websiteDataStore.proxyConfigurations = [proxy]
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
    }
    required init?(coder: NSCoder) { return nil }
    override func loadView() {
        view = NSView(frame: .zero)
        install(webView)
    }
    private func install(_ content: WKWebView) {
        view.subviews.forEach { $0.removeFromSuperview() }
        content.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            content.topAnchor.constraint(equalTo: view.topAnchor),
            content.bottomAnchor.constraint(equalTo: view.bottomAnchor)
        ])
        view.layoutSubtreeIfNeeded()
        retired = nil
    }

    func start() {
        guard mounted, !initializationStarted else { return }
        initializationStarted = true
        guard let origin = origin else { rulesReady = true; load(); return }
        guard let rules = try? origin.contentRules() else {
            initializationStarted = false; transportLost(); return
        }
        store.compileContentRuleList(forIdentifier: ruleID, encodedContentRuleList: rules) { [weak self, store, ruleID] rules, error in
            guard let self = self, self.mounted else {
                store.removeContentRuleList(forIdentifier: ruleID) { _ in }; return
            }
            guard let rules = rules, error == nil else {
                self.initializationStarted = false; self.transportLost(); return
            }
            // Rules belong to this controller's immutable origin. A validated
            // explicit Retry may have replaced its desired ticket while this
            // initialization was pending; no old URL/content is replayed here.
            self.webView.configuration.userContentController.add(rules)
            self.rulesReady = true; self.load()
        }
    }
    /// The owner explicitly accepts a URL/retry and supplies a fresh ticket. No network event calls this.
    func navigate(to url: URL, ticket next: String) throws {
        try replace(to: url, ticket: next, configuration: webView.configuration)
    }
    /// Same authorization/origin, fresh private proxy pool. The visible page stays
    /// attached until the replacement document actually commits.
    func reconnect(to url: URL, ticket next: String, proxy credentials: BrowserProxyConfiguration) throws {
        guard let origin = origin, let previous = proxy,
              previous.authority.caseInsensitiveCompare(credentials.authority) == .orderedSame,
              origin.permits(URLRequest(url: url)) else { throw BrowserOriginError.unsupportedOrigin }
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController = webView.configuration.userContentController
        try Self.configureProxy(credentials, configuration)
        try replace(to: url, ticket: next, configuration: configuration)
        proxy = credentials
    }
    private func replace(to url: URL, ticket next: String, configuration: WKWebViewConfiguration) throws {
        guard mounted, !next.isEmpty, next.utf8.count <= 128, next != ticket else {
            throw BrowserOriginError.unsupportedOrigin
        }
        let request = URLRequest(url: url)
        if let origin = origin {
            guard origin.permits(request) else { throw BrowserOriginError.unsupportedOrigin }
        } else {
            guard ["http", "https"].contains(url.scheme?.lowercased() ?? ""), url.user == nil, url.password == nil else {
                throw BrowserOriginError.unsupportedOrigin
            }
        }
        let old = webView
        old.stopLoading()
        // The retained visual document must still reject every old-view action.
        old.navigationDelegate = self; old.uiDelegate = self
        expected = nil
        if old.superview != nil {
            retired?.removeFromSuperview(); retired = old
        }
        // Public response policy callbacks lack a WKNavigation identifier. A new
        // view identity fences them too, including a retry of the identical URL.
        webView = WKWebView(frame: .zero, configuration: configuration)
        webView.navigationDelegate = self; webView.uiDelegate = self
        // Only this explicitly validated new ticket may resume a stopped page.
        desired = url; ticket = next; navigationStopped = false
        if rulesReady { load() } else { start() }
    }
    private func load() {
        // Rules may finish after transportLost. Completion is not a new user
        // navigation and cannot revive the stopped ticket.
        guard mounted, rulesReady, !navigationStopped else { return }
        siteError = false; event(.loading(ticket))
        expected = webView.load(URLRequest(url: desired))
    }
    /// Retains the selected URL and rendered document; it never reloads or switches exit.
    func transportLost() {
        guard mounted, !navigationStopped else { return }
        navigationStopped = true; expected = nil
        webView.stopLoading(); event(.exitUnconfirmed(ticket))
    }
    func close() {
        guard mounted else { return }; mounted = false
        webView.stopLoading(); expected = nil
        webView.navigationDelegate = nil; webView.uiDelegate = nil
        webView.removeFromSuperview()
        retired?.navigationDelegate = nil; retired?.uiDelegate = nil
        retired?.stopLoading(); retired?.removeFromSuperview(); retired = nil
        store.removeContentRuleList(forIdentifier: ruleID) { _ in }
        event(.closed(ticket))
    }
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard mounted, expected != nil, webView === self.webView, let url = action.request.url, action.targetFrame != nil else { decisionHandler(.cancel); return }
        if let origin = origin, !origin.permits(action.request) { decisionHandler(.cancel); return }
        guard ["http", "https"].contains(url.scheme?.lowercased() ?? ""), url.user == nil, url.password == nil,
              action.request.httpMethod == "GET", !action.shouldPerformDownload, action.navigationType != .formSubmitted,
              action.navigationType != .formResubmitted else { decisionHandler(.cancel); return }
        if action.navigationType == .linkActivated || action.navigationType == .backForward || action.navigationType == .reload {
            decisionHandler(.cancel); event(.navigationRequested(ticket, url)); return
        }
        decisionHandler(.allow)
    }
    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        guard mounted, expected != nil, webView === self.webView, response.canShowMIMEType else { decisionHandler(.cancel); return }
        if response.isForMainFrame, let reply = response.response as? HTTPURLResponse,
           !(300..<400).contains(reply.statusCode) { event(.responseStarted(ticket)) }
        if response.isForMainFrame, let reply = response.response as? HTTPURLResponse, reply.statusCode >= 400 {
            siteError = true; event(.siteError(ticket, reply.statusCode))
        }
        decisionHandler(.allow)
    }
    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        guard mounted, webView === self.webView, let navigation = navigation,
              let expected = expected, navigation === expected else { return }
        install(webView)
        if let url = webView.url { event(.location(ticket, url)) }
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard mounted, webView === self.webView, let navigation = navigation,
              let expected = expected, navigation === expected, !siteError else { return }
        let captured = ticket
        webView.evaluateJavaScript("document.body ? document.body.innerText.trim().length === 0 && document.images.length === 0 && document.querySelectorAll('canvas,video,svg').length === 0 : true") { [weak self] value, error in
            guard let self = self, self.mounted, self.ticket == captured, navigation === self.expected else { return }
            // DOM emptiness is not a claim about actual rendered pixels.
            if error != nil { self.event(.navigationError(captured, -1)) }
            else { self.event((value as? Bool) == true ? .emptyDocument(captured) : .loaded(captured)) }
        }
    }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        if webView === self.webView { failed(navigation, error) }
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { if webView === self.webView { failed(navigation, error) } }
    private func failed(_ navigation: WKNavigation?, _ error: Error) {
        guard mounted, let navigation = navigation, let expected = expected, navigation === expected else { return }
        event(.navigationError(ticket, (error as NSError).code))
    }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        guard mounted, webView === self.webView else { return }; expected = nil; event(.navigationError(ticket, -1))
    }
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }
    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        completionHandler(nil)
    }
    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        if mounted, expected != nil, webView === self.webView, let proxy = proxy, let (_, port) = try? proxy.endpoint(), challenge.protectionSpace.isProxy(),
           challenge.protectionSpace.host == "127.0.0.1", challenge.protectionSpace.port == port,
           challenge.previousFailureCount == 0 {
            completionHandler(.useCredential, URLCredential(user: proxy.username, password: proxy.password, persistence: .forSession))
        } else if mounted, expected != nil, webView === self.webView, challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust {
            completionHandler(.performDefaultHandling, nil)
        } else { completionHandler(.cancelAuthenticationChallenge, nil) }
    }
}
