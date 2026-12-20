// Actual Foundation URL parsing, with no network activity.
import Foundation
let accepted = ["http://borrowed.test:8080/page", "https://example.com/path", "http://example.com:80/"]
for text in accepted {
    let url = URL(string: text)!
    let authority = "\(url.host!):\(url.port ?? (url.scheme == "https" ? 443 : 80))"
    let origin = try BrowserOrigin(url: url, authority: authority)
    assert(origin.permits(URLRequest(url: url)))
    assert(!origin.permits(URLRequest(url: URL(string: "http://127.0.0.1:8080/")!)))
    var post = URLRequest(url: url); post.httpMethod = "POST"; assert(!origin.permits(post))
    var body = URLRequest(url: url); body.httpBody = Data([1]); assert(!origin.permits(body))
    let rules = try origin.contentRules()
    let decoded = try JSONSerialization.jsonObject(with: Data(rules.utf8))
    assert(decoded is [Any])
}
let rejected = ["http://127.0.0.1:8080/", "http://127.1:8080/", "http://0x7f.0.0.1:8080/", "http://2130706433:8080/", "http://[::1]:8080/", "http://a.local:8080/", "http://a.localhost:8080/", "http://a.home.arpa:8080/", "http://example.com.:8080/", "http://user@example.com:8080/", "http://example.com:0/", "file:///etc/hosts", "data:text/html,blocked", "javascript:void(0)"]
for text in rejected {
    if let url = URL(string: text) {
        let authority = "\(url.host ?? ""):8080"
        assert((try? BrowserOrigin(url: url, authority: authority)) == nil, text)
    }
}
print("Foundation origin positives and bypass negatives passed")
