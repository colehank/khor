// On-demand content helper. Private bounded stdin/stdout; no page bridge or credentials on argv.
import AppKit
import Darwin
import Foundation

struct BrowserCommand: Decodable {
    let action: String
    let ticket: String?
    let mode: String?
    let url: URL?
    let proxy: BrowserProxyConfiguration?
    let scope: String?
    let rulesDirectory: String?
    let exitLabel: String?
#if KHOR_NATIVE_PROOF
    let proofSlot: String?
    let proofPort: Int?
    let proofToken: String?
#endif
}

// All pipe I/O is nonblocking on one serial queue. At most one input command is
// handed to AppKit at a time; neither a stalled parent nor events can grow memory.
final class BrowserPipe {
    private let queue = DispatchQueue(label: "browser.private-pipe")
    private let lock = NSLock()
    private var reserved = 0
    private var input = Data()
    private var output: [Data] = []
    private var offset = 0
    private var finishing = false
    private var writing = false
    private var reader: DispatchSourceRead!
    private var writer: DispatchSourceWrite!
    private var deadline: DispatchSourceTimer!
    var receive: ((BrowserCommand) -> Void)?

    init() {
        _ = Darwin.signal(SIGPIPE, SIG_IGN)
        guard fcntl(STDIN_FILENO, F_SETFL, fcntl(STDIN_FILENO, F_GETFL) | O_NONBLOCK) == 0,
              fcntl(STDOUT_FILENO, F_SETFL, fcntl(STDOUT_FILENO, F_GETFL) | O_NONBLOCK) == 0 else { exit(2) }
        reader = DispatchSource.makeReadSource(fileDescriptor: STDIN_FILENO, queue: queue)
        writer = DispatchSource.makeWriteSource(fileDescriptor: STDOUT_FILENO, queue: queue)
        deadline = DispatchSource.makeTimerSource(queue: queue)
        deadline.setEventHandler { exit(2) }
        deadline.schedule(deadline: .distantFuture); deadline.resume()
        reader.setEventHandler { [weak self] in self?.read() }
        writer.setEventHandler { [weak self] in self?.flush() }
    }
    func start() { reader.resume() }
    func send(_ object: [String: Any]) {
        guard var bytes = try? JSONSerialization.data(withJSONObject: object), bytes.count <= 16384 else { exit(2) }
        bytes.append(10)
        let record = bytes
        lock.lock(); reserved += bytes.count
        let allowed = reserved <= 65536; lock.unlock()
        guard allowed else { exit(2) }
        queue.async {
            self.output.append(record)
            if !self.writing {
                self.writing = true
                self.deadline.schedule(deadline: .now() + 5)
                self.writer.resume()
            }
        }
    }
    func finish() { queue.async { self.finishing = true; self.flush() } }
    private func flush() {
        while let first = output.first {
            let count = first.withUnsafeBytes { bytes in
                Darwin.write(STDOUT_FILENO, bytes.baseAddress!.advanced(by: offset), first.count - offset)
            }
            if count < 0 {
                if errno == EAGAIN || errno == EINTR { return }; exit(2)
            }
            guard count > 0 else { exit(2) }; offset += count
            if offset == first.count {
                lock.lock(); reserved -= first.count; lock.unlock()
                output.removeFirst(); offset = 0
            }
        }
        if finishing { exit(0) }
        if writing { writing = false; writer.suspend(); deadline.schedule(deadline: .distantFuture) }
    }
    private func read() {
        if let newline = input.firstIndex(of: 10) {
            guard newline <= 16384, let command = try? JSONDecoder().decode(BrowserCommand.self, from: input.prefix(upTo: newline)) else { exit(2) }
            input.removeSubrange(...newline)
            reader.suspend()
            DispatchQueue.main.async {
                self.receive?(command)
                self.queue.async { self.reader.resume(); self.read() }
            }
            return
        }
        var bytes = [UInt8](repeating: 0, count: 4096)
        let count = Darwin.read(STDIN_FILENO, &bytes, bytes.count)
        if count == 0 { DispatchQueue.main.async { NSApplication.shared.terminate(nil) }; return }
        if count < 0 { if errno == EAGAIN || errno == EINTR { return }; exit(2) }
        input.append(contentsOf: bytes.prefix(count))
        guard input.count <= 20480 else { exit(2) }
        read()
    }
}

@available(macOS 14.0, *)
final class BrowserOwner: NSObject, NSWindowDelegate {
    private let pipe: BrowserPipe
    private var controller: BrowserViewController?
    private var window: NSWindow?
    private var binding: String?
    private var ticket = ""
    private var active = false
    private var source = ""
    private var exitLabel = ""
#if KHOR_NATIVE_PROOF
    private let proof = BrowserQAProof()
    private var proofRoot: URL?
    private var proofReady = false
    private var proofResponse = false
    private var proofRevoked = false
#endif
    private func title(_ status: String? = nil) {
        window?.title = ([status, source, exitLabel, "Khor"].compactMap { $0 }.filter { !$0.isEmpty }).joined(separator: " · ")
    }
    init(_ pipe: BrowserPipe) { self.pipe = pipe }
    func command(_ command: BrowserCommand) {
        do {
            switch command.action {
            case "mount":
                guard let mode = command.mode, let url = command.url, let next = command.ticket,
                      let path = command.rulesDirectory, path.hasPrefix("/") else { exit(2) }
                let directory = URL(fileURLWithPath: path, isDirectory: true)
                let selected: BrowserSelection
                let key: String
                if mode == "borrowed", let proxy = command.proxy, let scope = command.scope, !scope.isEmpty, scope.utf8.count <= 256 {
                    let origin = try BrowserOrigin(url: url, authority: proxy.authority)
                    key = "borrowed:\(scope):\(origin.scheme):\(origin.host):\(origin.port)"
                    selected = .borrowed(url, proxy)
                } else if mode == "local", command.proxy == nil, command.scope == nil {
                    key = "local"; selected = .local(url)
                } else { exit(2) }
                guard binding == nil || binding == key else { exit(2) }
                let label = command.exitLabel ?? (mode == "local" ? "这台设备" : "已授权出口")
                guard label.utf8.count <= 256, !label.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { exit(2) }
                exitLabel = label; source = url.host ?? "网页"
                binding = key; controller?.close(); ticket = next
                controller = try BrowserViewController(selection: selected, ticket: next, rulesDirectory: directory) { [weak self] in self?.event($0) }
                active = true
#if KHOR_NATIVE_PROOF
                proofRoot = directory; proofReady = false; proofResponse = false; proofRevoked = false
#endif
                if window == nil {
                    window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
                    window?.isReleasedWhenClosed = false; window?.delegate = self
                }
                let size = window?.contentLayoutRect.size ?? NSSize(width: 800, height: 600)
                window?.contentViewController = controller; window?.setContentSize(size)
                window?.contentView?.layoutSubtreeIfNeeded()
                title(); window?.orderFront(nil); controller?.start()
            case "reconnect":
                guard command.mode == "borrowed", let controller = controller,
                      let url = command.url, let next = command.ticket,
                      let proxy = command.proxy, let scope = command.scope else { exit(2) }
                let origin = try BrowserOrigin(url: url, authority: proxy.authority)
                let key = "borrowed:\(scope):\(origin.scheme):\(origin.host):\(origin.port)"
                guard binding == key else { exit(2) }
                ticket = next; active = true
#if KHOR_NATIVE_PROOF
                proofReady = false; proofResponse = false; proofRevoked = false
#endif
                try controller.reconnect(to: url, ticket: next, proxy: proxy)
            case "navigate":
                guard active else { return }
                guard let controller = controller, let url = command.url, let next = command.ticket else { exit(2) }
                try controller.navigate(to: url, ticket: next); ticket = next
#if KHOR_NATIVE_PROOF
                proofReady = false; proofResponse = false; proofRevoked = false
#endif
#if KHOR_NATIVE_PROOF
            case "qa_native_proof":
                guard let controller = controller, let window = window, let root = proofRoot,
                      let slot = command.proofSlot, let port = command.proofPort, let token = command.proofToken,
                      command.ticket == ticket else { return }
                let captured = ticket
                proof.request(slot: slot, ticket: captured, port: port, token: token, root: root,
                              controller: controller, window: window,
                              identity: { [weak self, weak controller, weak window] in
                                  guard let self = self, let controller = controller, let window = window else { return false }
                                  return self.controller === controller && self.window === window && self.ticket == captured
                              }, available: { [weak self] in self?.active == true && self?.proofReady == true && self?.proofResponse == true },
                              revoked: { [weak self] in self?.proofRevoked == true }, send: { [weak self] in self?.pipe.send($0) })
#endif
            case "transport_lost":
                guard command.ticket == ticket else { return }; active = false
#if KHOR_NATIVE_PROOF
                proofRevoked = true; proofReady = false
#endif
                controller?.transportLost()
            case "focus":
                guard command.ticket == ticket else { return }
                window?.makeKeyAndOrderFront(nil); NSApplication.shared.activate(ignoringOtherApps: true)
            case "close":
                controller?.close(); controller = nil; pipe.finish()
            default: exit(2)
            }
        } catch { exit(2) }
    }
    private func event(_ event: BrowserViewEvent) {
        switch event {
        case .location(let observed, _), .loading(let observed), .responseStarted(let observed), .loaded(let observed),
             .emptyDocument(let observed), .siteError(let observed, _), .navigationError(let observed, _),
             .navigationRequested(let observed, _), .exitUnconfirmed(let observed), .closed(let observed):
            guard observed == ticket else { return }
        }
        switch event {
        case .closed: break
        case .exitUnconfirmed: active = false
        default: guard active else { return }
        }
#if KHOR_NATIVE_PROOF
        switch event {
        case .loading: proofReady = false; proofResponse = false
        case .responseStarted: proofResponse = true
        case .loaded: proofReady = true
        case .exitUnconfirmed, .closed: proofRevoked = true; proofReady = false
        case .siteError, .navigationError: proofReady = false
        default: break
        }
#endif
        let value: [String: Any]
        switch event {
        case .location(let ticket, let url): source = url.host ?? "网页"; title(); value = ["event": "location", "ticket": ticket, "url": url.absoluteString]
        case .loading(let ticket): value = ["event": "loading", "ticket": ticket]
        case .responseStarted(let ticket): value = ["event": "response_started", "ticket": ticket]
        case .loaded(let ticket): title(); value = ["event": "loaded", "ticket": ticket]
        case .emptyDocument(let ticket): title("没有文字内容"); value = ["event": "empty_document", "ticket": ticket]
        case .siteError(let ticket, let code): title("站点返回 \(code)"); value = ["event": "site_error", "ticket": ticket, "code": code]
        case .navigationError(let ticket, let code): title("网页未载入"); value = ["event": "navigation_error", "ticket": ticket, "code": code]
        case .navigationRequested(let ticket, let url): value = ["event": "navigation_requested", "ticket": ticket, "url": url.absoluteString]
        case .exitUnconfirmed(let ticket): title("出口未确认"); value = ["event": "exit_unconfirmed", "ticket": ticket]
        case .closed(let ticket): value = ["event": "closed", "ticket": ticket]
        }
        pipe.send(value)
    }
    func windowWillClose(_ notification: Notification) { controller?.close(); controller = nil; pipe.finish() }
}

guard CommandLine.arguments.count == 1, #available(macOS 14.0, *) else { exit(2) }
let application = NSApplication.shared
application.setActivationPolicy(.accessory)
let parentPID = getppid()
guard parentPID > 1 else { exit(2) }
let parentExit = DispatchSource.makeProcessSource(identifier: parentPID, eventMask: .exit, queue: DispatchQueue.global())
parentExit.setEventHandler { exit(0) }; parentExit.resume()
let pipe = BrowserPipe()
let owner = BrowserOwner(pipe)
pipe.receive = { owner.command($0) }; pipe.start()
application.run()
