// Native origin checks shared by the view adapter and its real WebKit probes.
import Foundation

enum BrowserOriginError: Error { case unsupportedOrigin }
struct BrowserOrigin {
    let scheme: String
    let host: String
    let port: Int
    var authority: String { "\(host):\(port)" }
    init(url: URL, authority: String) throws {
        guard let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
              let host = url.host?.lowercased(), url.user == nil, url.password == nil else {
            throw BrowserOriginError.unsupportedOrigin
        }
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        // Reject literal/legacy numeric addresses and local names before WebKit
        // can apply its implicit local-address proxy bypass. Initial scope is ASCII DNS.
        guard host.utf8.count <= 253, labels.count >= 2,
              let last = labels.last, last.count >= 2,
              last.utf8.allSatisfy({ (97...122).contains($0) }),
              labels.allSatisfy({ label in
                  !label.isEmpty && label.utf8.count <= 63 && label.first != "-" && label.last != "-"
                  && label.utf8.allSatisfy { (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }
              }),
              !["local", "localhost", "localdomain"].contains(String(last)),
              !host.hasSuffix(".home.arpa") else { throw BrowserOriginError.unsupportedOrigin }
        let port = url.port ?? (scheme == "https" ? 443 : 80)
        guard (1...65535).contains(port), authority.lowercased() == "\(host):\(port)" else {
            throw BrowserOriginError.unsupportedOrigin
        }
        self.scheme = scheme; self.host = host; self.port = port
    }
    func permits(_ request: URLRequest) -> Bool {
        guard let url = request.url, url.scheme?.lowercased() == scheme,
              url.host?.lowercased() == host, (url.port ?? (scheme == "https" ? 443 : 80)) == port,
              url.user == nil, url.password == nil, request.httpMethod == "GET",
              request.httpBody == nil, request.httpBodyStream == nil else { return false }
        return true
    }
    func contentRules() throws -> String {
        let host = NSRegularExpression.escapedPattern(for: self.host)
        let defaultPort = scheme == "https" ? 443 : 80
        let suffix = port == defaultPort ? "(:\(port))?" : ":\(port)"
        let rules: [[String: Any]] = [
            ["trigger": ["url-filter": ".*"], "action": ["type": "block"]],
            ["trigger": ["url-filter": "^\(scheme)://\(host)\(suffix)/", "url-filter-is-case-sensitive": false],
             "action": ["type": "ignore-previous-rules"]]
        ]
        return String(data: try JSONSerialization.data(withJSONObject: rules), encoding: .utf8)!
    }
}
