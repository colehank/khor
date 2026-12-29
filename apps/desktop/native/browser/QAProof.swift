#if KHOR_NATIVE_PROOF
import AppKit
import Darwin
import Foundation
import WebKit

// Only the QA helper links this type. It reads no screen, other window or profile.
@available(macOS 14.0, *)
final class BrowserQAProof {
    private var attempts = 0
    private var completed = 0
    private var taking = false
    private var previous: WKWebView?
    private var previousTicket: String?
    private func directory(_ root: URL, port: Int, token: String) -> FileHandle? {
        guard port > 0 && port <= 65535, token.utf8.count == 64 else { return nil }
        let fd = open(root.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return nil }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_uid == getuid(), info.st_mode & 0o777 == 0o700 else { return nil }
        let marker = openat(fd, "qa-native-proof.json", O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard marker >= 0 else { return nil }
        let input = FileHandle(fileDescriptor: marker, closeOnDealloc: true)
        guard fstat(marker, &info) == 0, info.st_uid == getuid(), info.st_mode & 0o777 == 0o600,
              info.st_nlink == 1, info.st_size > 0 && info.st_size <= 512,
              let bytes = try? input.read(upToCount: 513), let value = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
              Set(value.keys) == Set(["version", "port", "token"]), value["version"] as? Int == 1,
              value["port"] as? Int == port, value["token"] as? String == token else { return nil }
        return handle
    }
    private func origin(_ content: WKWebView, _ port: Int) -> Bool {
        guard let url = content.url else { return false }
        return url.scheme == "http" && url.host == "borrowed.test" && url.port == port
            && url.path == "/new" && url.query == nil && url.fragment == nil && url.user == nil && url.password == nil
    }
    func request(slot: String, ticket: String, port: Int, token: String, root: URL,
                 controller: BrowserViewController, window: NSWindow,
                 identity: @escaping () -> Bool, available: @escaping () -> Bool,
                 revoked: @escaping () -> Bool, send: @escaping ([String: Any]) -> Void) {
        let content = controller.webView
        func refuse(_ reason: String) { send(["event":"qa_native_proof", "ticket":ticket, "slot":slot, "status":"refused", "reason":reason, "snapshot_taken":false]) }
        guard let directory = directory(root, port: port, token: token), origin(content, port), identity() else { refuse("scope"); return }
        if slot == "revoked" {
            guard revoked() else { refuse("not_revoked"); return }
            send(["event":"qa_native_proof", "ticket":ticket, "slot":slot, "status":"revoked", "snapshot_taken":false]); return
        }
        guard (slot == "before" && attempts == 0) || (slot == "after" && attempts == 1 && completed == 1) else { refuse("frequency"); return }
        let issued = ProcessInfo.processInfo.systemUptime
        func eligible() -> Bool {
            !self.taking && identity() && available() && !revoked()
                && controller.webView === content && content.window === window && window.isVisible
                && !content.isLoading && self.origin(content, port)
                && ProcessInfo.processInfo.systemUptime - issued >= 0
                && ProcessInfo.processInfo.systemUptime - issued <= 2
                && (self.previous == nil || (self.previous === content && self.previousTicket == ticket))
        }
        guard eligible() else { refuse("eligibility"); return }
        attempts += 1; taking = true
        content.evaluateJavaScript("({body:document.body.innerText.trim(),nonce:document.documentElement.getAttribute('data-khor-qa-proof')})") { text, error in
            self.taking = false
            guard error == nil, let document = text as? [String: Any], document["body"] as? String == "NEW PAGE", document["nonce"] as? String == token, eligible() else { refuse("document"); return }
            self.taking = true
            content.takeSnapshot(with: nil) { image, error in
                self.taking = false
                guard error == nil, eligible(), let image = image, let tiff = image.tiffRepresentation,
                      let bitmap = NSBitmapImageRep(data: tiff), bitmap.pixelsWide > 0, bitmap.pixelsWide <= 2048,
                      bitmap.pixelsHigh > 0, bitmap.pixelsHigh <= 2048,
                      let png = bitmap.representation(using: .png, properties: [:]), png.count <= 8 * 1024 * 1024 else { refuse("snapshot_unavailable"); return }
                let name = "qa-native-proof-" + slot + ".png"
                let fd = openat(directory.fileDescriptor, name, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
                guard fd >= 0 else { refuse("output"); return }
                let output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
                do { try output.write(contentsOf: png); try output.close() } catch { refuse("output"); return }
                guard eligible() else { refuse("expired"); return }
                self.previous = content; self.previousTicket = ticket; self.completed += 1
                send(["event":"qa_native_proof", "ticket":ticket, "slot":slot, "status":"captured",
                      "width":bitmap.pixelsWide, "height":bitmap.pixelsHigh, "same_instance":true,
                      "same_generation":true, "body_verified":true])
            }
        }
    }
}
#endif
