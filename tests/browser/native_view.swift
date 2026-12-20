// Exclusive native fixture. Certificate pinning and snapshot output exist only in this test child.
import AppKit
import Foundation
import Security
import WebKit
struct Input: Decodable {
    let mode: String?
    let targetHost: String
    let targetPort: UInt16
    let scheme: String?
    let path: String?
    let proxyPort: UInt16?
    let username: String?
    let password: String?
    let ruleStore: String?
    let certificateDERBase64: String?
    let snapshotPath: String?
}
@available(macOS 14.0, *)
final class FixtureTrust: NSObject, WKNavigationDelegate {
    weak var target: BrowserViewController?
    let input: Input
    init(_ input: Input) { self.input = input }
    override func responds(to selector: Selector!) -> Bool { super.responds(to: selector) || target?.responds(to: selector) == true }
    override func forwardingTarget(for selector: Selector!) -> Any? { target }
    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        if challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
           challenge.protectionSpace.host == input.targetHost, challenge.protectionSpace.port == Int(input.targetPort),
           let trust = challenge.protectionSpace.serverTrust,
           let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = chain.first,
           let encoded = input.certificateDERBase64, let expected = Data(base64Encoded: encoded),
           SecCertificateCopyData(leaf) as Data == expected {
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else if let target = target { target.webView(webView, didReceive: challenge, completionHandler: completionHandler) }
        else { completionHandler(.cancelAuthenticationChallenge, nil) }
    }
}
@available(macOS 14.0, *)
final class Driver {
    let input: Input
    let trust: FixtureTrust
    var controller: BrowserViewController?
    var window: NSWindow?
    var done = false
    init(_ input: Input) { self.input = input; self.trust = FixtureTrust(input) }
    func finish(_ result: [String: Any]) {
        guard !done else { return }; done = true
        controller?.close(); window?.close()
        if let bytes = try? JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]) {
            FileHandle.standardOutput.write(bytes); FileHandle.standardOutput.write(Data([10]))
        }
        NSApplication.shared.terminate(nil)
    }
    func content() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            guard let view = self.controller?.webView else { self.finish(["loaded": false]); return }
            view.evaluateJavaScript("document.body.innerText.trim()") { value, error in
                let loaded = error == nil && (value as? String) == "isolated-proxy-marker"
                guard loaded, let path = self.input.snapshotPath else { self.finish(["loaded": loaded]); return }
                view.takeSnapshot(with: nil) { image, error in
                    guard error == nil, let image = image else {
                        self.finish(["loaded": false, "snapshot_error": (error as NSError?)?.code ?? -1,
                                     "width": view.bounds.width, "height": view.bounds.height,
                                     "attached": view.window != nil, "visible": view.window?.isVisible ?? false]); return
                    }
                    guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width), pixelsHigh: Int(view.bounds.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 32),
                          let context = NSGraphicsContext(bitmapImageRep: bitmap), let pixels = bitmap.bitmapData else {
                        self.finish(["loaded": false, "snapshot_bitmap_failed": true, "width": view.bounds.width, "height": view.bounds.height]); return
                    }
                    NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = context
                    NSColor.white.setFill(); NSRect(origin: .zero, size: view.bounds.size).fill()
                    image.draw(in: NSRect(origin: .zero, size: view.bounds.size))
                    NSGraphicsContext.restoreGraphicsState()
                    var ink = 0
                    for y in 0..<bitmap.pixelsHigh { for x in 0..<bitmap.pixelsWide {
                        let offset = y * bitmap.bytesPerRow + x * 4
                        if pixels[offset] < 200 || pixels[offset + 1] < 200 || pixels[offset + 2] < 200 { ink += 1 }
                    }}
                    guard let png = bitmap.representation(using: .png, properties: [:]) else { self.finish(["loaded": false]); return }
                    do {
                        try png.write(to: URL(fileURLWithPath: path))
                        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: path)
                    } catch { self.finish(["loaded": false, "snapshot_failed": true]); return }
                    self.finish(["loaded": ink > 100, "rendered_ink_pixels": ink, "width": bitmap.pixelsWide, "height": bitmap.pixelsHigh])
                }
            }
        }
    }
    func start() {
        do {
            let url = URL(string: "\(input.scheme ?? "http")://\(input.targetHost):\(input.targetPort)\(input.path ?? "/marker")")!
            let selected: BrowserSelection
            if input.mode == "local" { selected = .local(url) }
            else if input.mode == "borrowed", let port = input.proxyPort, let username = input.username, let password = input.password {
                selected = .borrowed(url, BrowserProxyConfiguration(address: "127.0.0.1:\(port)", authority: "\(input.targetHost):\(input.targetPort)", username: username, password: password))
            } else { finish(["loaded": false, "origin_rejected": true]); return }
            guard let directory = input.ruleStore else { finish(["loaded": false]); return }
            controller = try BrowserViewController(selection: selected, ticket: "fixture-navigation-1", rulesDirectory: URL(fileURLWithPath: directory)) { [weak self] event in
                guard let self = self else { return }
                switch event {
                case .loaded: self.content()
                case .emptyDocument: self.finish(["loaded": false, "empty_document": true])
                case .siteError(_, let code): self.finish(["loaded": false, "site_error": code])
                case .navigationError(_, let code): self.finish(["loaded": false, "navigation_error": code])
                case .exitUnconfirmed: self.finish(["loaded": false, "exit_unconfirmed": true])
                default: break
                }
            }
            trust.target = controller; controller?.webView.navigationDelegate = trust
            window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 480), styleMask: [.titled, .closable], backing: .buffered, defer: false)
            window?.isReleasedWhenClosed = false
            window?.title = "浏览器验证"; window?.contentViewController = controller
            window?.setContentSize(NSSize(width: 640, height: 480))
            window?.contentView?.layoutSubtreeIfNeeded(); window?.orderFront(nil)
            controller?.start()
        } catch { finish(["loaded": false, "origin_rejected": true]) }
    }
}
guard CommandLine.arguments.count == 2, #available(macOS 14.0, *) else { exit(2) }
let inputBytes: Data
if CommandLine.arguments[1] == "-" { inputBytes = FileHandle.standardInput.readDataToEndOfFile() }
else { inputBytes = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])) }
guard inputBytes.count <= 16384, let input = try? JSONDecoder().decode(Input.self, from: inputBytes) else { exit(2) }
let app = NSApplication.shared; app.setActivationPolicy(.accessory)
let driver = Driver(input); driver.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 12) { driver.finish(["loaded": false, "deadline": true]) }
app.run()
