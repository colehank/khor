import UIKit

struct ReviewQuery: Encodable {
    let op: String
    var after: String?
    var manifest: String?
    var request: String?
    var approve: Bool?
}

struct ReviewPage: Decodable {
    let state: String
    let entry: ReviewEntry?
}

struct ReviewEntry: Decodable, Equatable {
    struct Artifact: Decodable, Equatable {
        let task: TaskRef
        let artifact, version: String
    }
    struct Target: Decodable, Equatable {
        let node, resource, generation, capability: String
    }
    struct Outcome: Decodable, Equatable {
        let state: String
        let decision: String?
    }
    let request, manifest, content_digest, operation: String
    let revision, byte_len, until, checked_at: UInt64
    let artifact: Artifact
    let target: Target
    let applicable: Bool
    let outcome: Outcome

    var status: String {
        switch outcome.state {
        case "pending": return applicable ? "等待你审批" : "已失效"
        case "approved": return applicable ? "已批准 · 执行结果另行确认" : "曾批准 · 已失效"
        case "declined": return "已拒绝"
        default: return "状态待核实"
        }
    }
}

/// This view never submits on appear, reconnect, refresh or foreground.
/// Only the paired Task authority may decide whether the review still applies.
@MainActor
final class ApprovalInbox: UITableViewController {
    private let directory: DeviceDirectory
    private let actor: String
    private let route: DeviceRoute
    private var job: Task<Void, Never>?
    private var expiry: Task<Void, Never>?
    private var session = UUID()
    private var active = false
    private var message = ""
    private var deadline: ContinuousClock.Instant?
    private var after: String?
    private var check: ReviewQuery?
    private var submitted = Set<String>()
    private(set) var entry: ReviewEntry?
    private(set) var state = ""
    var idle: Bool { job == nil }
    var actionable: Bool {
        guard active, idle, state == "confirmed", let entry, entry.applicable,
              entry.outcome.state == "pending", entry.target.capability == "fixture_publish",
              let deadline, ContinuousClock.now < deadline else { return false }
        return !submitted.contains(entry.request)
    }

    init(directory: DeviceDirectory, actor: String, route: DeviceRoute) {
        self.directory = directory
        self.actor = actor
        self.route = route
        super.init(style: .insetGrouped)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "审批"
        applyTheme()
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitVerticalSizeClass.self]) {
            (controller: ApprovalInbox, _) in controller.applyTheme()
        }
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .refresh,
            primaryAction: UIAction { [weak self] _ in self?.refresh() })
        setActive(true)
    }

    private func applyTheme() {
        let theme = khor_mobile_theme(traitCollection.userInterfaceStyle == .dark ? 1 : 0,
                                      traitCollection.verticalSizeClass == .compact ? 1 : 0)
        tableView.backgroundColor = UIColor(token: theme.canvas)
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isMovingFromParent || navigationController == nil { setActive(false) }
    }

    func setActive(_ value: Bool) {
        active = value
        if value {
            refresh()
        } else {
            session = UUID()
            job?.cancel()
            job = nil
            clear()
            update("", "")
        }
    }

    private func clear() {
        expiry?.cancel()
        expiry = nil
        entry = nil
        deadline = nil
        presentedViewController?.dismiss(animated: false)
    }

    func refresh() {
        guard active, idle else { return }
        fetch(check ?? ReviewQuery(op: "inbox", after: after))
    }

    func page(after id: String?) {
        guard active, idle else { return }
        clear()
        check = nil
        after = id
        refresh()
    }

    private func update(_ state: String, _ message: String) {
        self.state = state
        self.message = message
        navigationItem.rightBarButtonItem?.isEnabled = active && idle
        rows = contents()
        tableView.reloadData()
    }

    private func fetch(_ query: ReviewQuery) {
        let key = UUID()
        session = key
        let began = ContinuousClock.now
        job = Task { [weak self, directory, actor, route] in
            do {
                let reply = try await directory.review(actor, route: route, query: query)
                guard let self, self.session == key else { return }
                self.job = nil
                self.apply(reply, began: began)
            } catch {
                guard let self, self.session == key else { return }
                self.job = nil
                if case TerminalError.rejected(let code) = error, code == KHOR_TRANSPORT_REJECTED {
                    self.clear()
                    self.update("denied", "设备配对已失效")
                } else {
                    self.update("unknown", "连接暂时中断，刷新仅核实原请求")
                }
            }
        }
        update("loading", query.op == "answer" ? "正在提交决定…" : "正在核实审批…")
    }

    private func apply(_ reply: ReviewPage, began: ContinuousClock.Instant) {
        switch reply.state {
        case "denied":
            clear()
            update("denied", "权限已失效或请求已更换")
        case "unsupported":
            clear()
            update("unsupported", "对端未启用审批收件箱，请更新或初始化对端")
        case "rejected":
            clear()
            update("rejected", "请求已变化，刷新核实原决定")
        case "confirmed":
            clear()
            guard let item = reply.entry else {
                update("confirmed", after == nil ? "暂无审批请求" : "已到最后一项")
                return
            }
            check = ReviewQuery(op: "status", manifest: item.manifest, request: item.request)
            // Only the server's clock decides grant validity. Use a conservative
            // monotonic local cutoff to hide a card while offline.
            guard item.until > item.checked_at, item.until - item.checked_at <= 3600 else {
                update("expired", "审批已过期")
                return
            }
            let end = began.advanced(by: .seconds(Int(item.until - item.checked_at)))
            guard ContinuousClock.now < end else {
                update("expired", "请刷新核实审批期限")
                return
            }
            deadline = end
            entry = item
            expiry = Task { [weak self] in
                try? await Task.sleep(until: end, clock: .continuous)
                guard !Task.isCancelled, let self, self.deadline == end else { return }
                self.clear()
                self.update("expired", "审批期限已到，请刷新核实")
            }
            let waiting = item.outcome.state == "pending" && submitted.contains(item.request)
            update("confirmed", waiting ? "尚未确认，刷新仅核实原请求" : item.status)
        default:
            update("unknown", "暂时无法确认，刷新仅核实原请求")
        }
    }

    private func prompt(_ item: ReviewEntry, approve: Bool) {
        guard actionable, item == entry else { return }
        let title = approve ? "批准本次隔离测试发布？" : "拒绝本次请求？"
        let alert = UIAlertController(title: title,
            message: "仅限当前版本和目标。此操作不会发起发布。\n\(item.content_digest)",
            preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "取消", style: .cancel))
        let current = session
        alert.addAction(UIAlertAction(title: approve ? "批准" : "拒绝", style: .default) {
            [weak self] _ in
            guard let self, current == self.session else { return }
            self.confirm(item, approve: approve)
        })
        present(alert, animated: true)
    }

    func confirm(_ item: ReviewEntry, approve: Bool) {
        guard actionable, item == entry, submitted.insert(item.request).inserted else { return }
        fetch(ReviewQuery(op: "answer", manifest: item.manifest, request: item.request, approve: approve))
    }

    private struct Row {
        let title: String
        var detail: String?
        var action: ((ApprovalInbox) -> Void)?
    }
    private var rows: [Row] = []
    private func contents() -> [Row] {
        var result = [Row(title: message)]
        if let item = entry {
            let end = Date(timeIntervalSince1970: TimeInterval(item.until))
            result += [
                Row(title: "隔离测试发布", detail: "只记录你的决定，不会自动发布"),
                Row(title: "任务 · 版本 \(item.revision)", detail: item.artifact.task.task),
                Row(title: "审批截止", detail: end.formatted(date: .abbreviated, time: .standard)),
                Row(title: "目标 · \(item.target.resource)", detail: item.target.node),
                Row(title: "目标代次", detail: item.target.generation),
                Row(title: "产物 SHA-256 · \(item.byte_len) 字节", detail: item.content_digest),
                Row(title: "产物版本", detail: item.artifact.version),
                Row(title: "任务权威设备", detail: item.artifact.task.node),
                Row(title: "操作", detail: item.operation),
                Row(title: "审批请求", detail: item.request)
            ]
            if actionable {
                result.append(Row(title: "批准") { $0.prompt(item, approve: true) })
                result.append(Row(title: "拒绝") { $0.prompt(item, approve: false) })
            }
            result.append(Row(title: "下一项") { $0.page(after: item.manifest) })
        }
        if after != nil || check != nil {
            result.append(Row(title: "返回第一项") { $0.page(after: nil) })
        }
        return result
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int { rows.count }
    override func tableView(_ tableView: UITableView, cellForRowAt path: IndexPath) -> UITableViewCell {
        let row = rows[path.row]
        let cell = UITableViewCell(style: .subtitle, reuseIdentifier: nil)
        var config = cell.defaultContentConfiguration()
        config.text = row.title
        config.secondaryText = row.detail
        config.textProperties.numberOfLines = 0
        config.secondaryTextProperties.numberOfLines = 0
        config.secondaryTextProperties.lineBreakMode = .byCharWrapping
        if row.action != nil {
            config.textProperties.color = view.tintColor
            cell.accessibilityTraits.insert(.button)
        } else { cell.selectionStyle = .none }
        cell.contentConfiguration = config
        return cell
    }

    override func tableView(_ tableView: UITableView, didSelectRowAt path: IndexPath) {
        tableView.deselectRow(at: path, animated: true)
        guard active, idle, rows.indices.contains(path.row) else { return }
        rows[path.row].action?(self)
    }
}
