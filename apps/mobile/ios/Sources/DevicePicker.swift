import UIKit

/// Pairing and resource selection are separate user actions. A candidate
/// never appears in the trusted list until the local confirmation succeeds.
final class DevicePicker: UITableViewController {
    var onSelect: ((Selection) -> Void)?
    var onRemove: ((String) -> Void)?
    private let directory = DeviceDirectory()
    private let history = TaskDirectory()
    private(set) var deliveries: [TaskEntry]?
    private(set) var delivery: TaskView?
    private(set) weak var inbox: ApprovalInbox?
    private(set) weak var artifactPage: TaskArtifacts?

    private var epoch = UUID()
    private var job: Task<Void, Never>?
    private var expiry: Task<Void, Never>?
    private var active = false
    private(set) var loaded = false
    private lazy var refreshButton = UIBarButtonItem(systemItem: .refresh,
        primaryAction: UIAction { [weak self] _ in
            guard let self else { return }
            if let route = self.catalog?.route { self.inspect(route, mode: self.catalogMode ?? .configured) }
            else { self.loadIdentity() }
        })
    private lazy var useButton = UIBarButtonItem(systemItem: .done,
        primaryAction: UIAction { [weak self] _ in self?.useSelection() })
    private(set) var actorID: String?
    private(set) var peers: [String] = []
    private(set) var pending: (route: DeviceRoute, value: PairProposal, mode: RouteMode?)?
    private(set) var catalog: DeviceCatalog?
    private(set) var shell: DeviceResource?
    private(set) var document: DeviceResource?
    private var message = ""
    private struct RememberedRoute { let route: DeviceRoute; let mode: RouteMode }
    private var routes: [String: RememberedRoute] = [:]
    private var catalogMode: RouteMode?
    var idle: Bool { job == nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "执行设备"
        applyTheme()
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitVerticalSizeClass.self]) {
            (controller: DevicePicker, _) in controller.applyTheme()
        }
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
        inbox?.setActive(value)
        artifactPage?.setActive(value)
        if value {
            loadIdentity()
        } else {
            epoch = UUID()
            job?.cancel()
            job = nil
            cancelProposal()
            routes.removeAll()
            clearCatalog()
            presentedViewController?.dismiss(animated: false)
        }
    }

    private func clearCatalog() {
        catalogMode = nil
        catalog = nil
        deliveries = nil
        delivery = nil
        shell = nil
        document = nil
    }

    private func refresh() {
        refreshButton.isEnabled = active && idle && pending == nil
        useButton.isEnabled = active && idle && shell != nil
        navigationItem.rightBarButtonItems = shell == nil ? [refreshButton] : [useButton, refreshButton]
        sections = rows()
        tableView.reloadData()
    }

    private func perform(_ label: String, action: @escaping @MainActor (DevicePicker) async throws -> Void) {
        guard active, idle else { return }
        let key = UUID()
        epoch = key
        message = label
        job = Task { [weak self] in
            guard let self, self.epoch == key else { return }
            do {
                try await action(self)
                guard self.epoch == key else { return }
                self.message = ""
            } catch {
                guard self.epoch == key else { return }
                if case TerminalError.rejected(let code) = error, code == KHOR_TRANSPORT_REJECTED {
                    self.message = "操作未获准，核对设备 ID、配对和网络设置"
                } else {
                    self.message = "暂时无法核实，检查连接或在执行设备上确认配对"
                }
            }
            self.job = nil
            self.refresh()
        }
        refresh()
    }

    func loadIdentity(create: Bool = false) {
        guard idle, active, pending == nil, !create || (loaded && actorID == nil) else { return }
        clearCatalog()
        routes.removeAll()
        loaded = false
        actorID = nil
        peers = []
        perform(create ? "正在创建身份…" : "正在读取设备…") { picker in
            let actor = try await picker.directory.identity(create: create)
            let nodes = if let actor { try await picker.directory.peers(actor) } else { [String]() }
            try Task.checkCancellation()
            picker.actorID = actor
            picker.peers = nodes
            picker.loaded = true
        }
    }

    func preview(_ route: DeviceRoute, mode: RouteMode? = nil) {
        guard active, idle, let actorID, pending == nil, !peers.contains(route.node) else { return }
        let chosenMode = mode ?? Self.explicitMode(for: route)
        clearCatalog()
        perform("正在验证执行设备…") { picker in
            let result = try await picker.directory.preview(actorID, route: route)
            if Task.isCancelled {
                picker.discard(actorID, node: route.node, proposal: result.proposal)
                return
            }
            picker.pending = (route, result, chosenMode)
            picker.expiry = Task { [weak picker] in
                try? await Task.sleep(for: .seconds(min(result.seconds, 60)))
                guard !Task.isCancelled, picker?.pending?.value.proposal == result.proposal else { return }
                picker?.cancelProposal()
            }
        }
    }

    private func discard(_ actor: String, node: String, proposal: UInt64) {
        Task { [directory] in try? await directory.cancel(actor, node: node, proposal: proposal) }
    }

    func cancelProposal() {
        expiry?.cancel()
        expiry = nil
        if let actorID, let pending {
            discard(actorID, node: pending.route.node, proposal: pending.value.proposal)
        }
        pending = nil
        refresh()
    }

    func confirm(_ proposal: UInt64) {
        guard active, idle, let actorID, let current = pending, current.value.proposal == proposal else { return }
        pending = nil
        expiry?.cancel()
        let route = current.route
        perform("正在配对…") { picker in
            try await picker.directory.confirm(actorID, node: route.node, proposal: proposal)
            try Task.checkCancellation()
            picker.rememberVerified(route, mode: current.mode)
            picker.peers.append(route.node)
        }
    }

    func remove(_ node: String) {
        guard active, idle, let actorID, peers.contains(node), pending == nil else { return }
        routes[node] = nil
        clearCatalog()
        perform("正在移除配对…") { picker in
            try await picker.directory.remove(actorID, node: node)
            try Task.checkCancellation()
            picker.routes[node] = nil
            picker.peers.removeAll { $0 == node }
            picker.onRemove?(node)
        }
    }

    func inspect(_ route: DeviceRoute, mode: RouteMode? = nil) {
        guard active, idle, let actorID, peers.contains(route.node), pending == nil else { return }
        let chosenMode = mode ?? Self.explicitMode(for: route)
        routes[route.node] = nil
        clearCatalog()
        perform("正在读取授权目录…") { picker in
            let snapshot = try await picker.directory.inspect(actorID, route: route)
            try Task.checkCancellation()
            picker.rememberVerified(route, mode: chosenMode)
            picker.catalogMode = chosenMode
            picker.catalog = snapshot
        }
    }

    func loadDeliveries() {
        guard active, idle, let actorID, let route = catalog?.route,
              peers.contains(route.node), pending == nil else { return }
        perform("正在读取本机请求记录…") { picker in
            let records = try await picker.history.deliveries(actor: actorID, route: route)
            try Task.checkCancellation()
            picker.deliveries = records
            picker.delivery = nil
        }
    }

    func checkDelivery(_ entry: TaskEntry) {
        guard active, idle, let actorID, let route = catalog?.route, peers.contains(route.node),
              deliveries?.contains(entry) == true, pending == nil else { return }
        perform("正在按原请求核实进度…") { picker in
            do {
                let result = try await picker.history.recovery(actor: actorID, route: route, entry: entry)
                try Task.checkCancellation()
                picker.delivery = result
            } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_REJECTED
                    || code == KHOR_TRANSPORT_STALE_TASK || code == KHOR_TRANSPORT_REVOKED {
                try Task.checkCancellation()
                throw TerminalError.rejected(code)
            }
        }
    }

    func showArtifacts() {
        guard active, idle, let actorID, let route = catalog?.route,
              peers.contains(route.node), let delivery, delivery.canContinueArtifacts,
              navigationController?.topViewController === self else { return }
        let entry = delivery.entry
        let target = Selection(actor: actorID, node: route.node, session: entry.session,
            generation: entry.generation, attachment: UUID().uuidString.lowercased(), write: false,
            bind: route.bind, hint: route.hint, file: nil,
            publicRelay: route.publicRelay, publicRelayMode: route.publicRelayMode)
        let page = TaskArtifacts(directory: history, target: target, task: delivery)
        artifactPage = page
        navigationController?.pushViewController(page, animated: true)
    }

    static func referenceText(expected: TaskView, verified: TaskView, actor: String, node: String) throws -> String {
        guard verified.entry.actor == actor, verified.entry.node == node,
              expected.entry.reference == verified.entry.reference,
              expected.entry.request == verified.entry.request,
              let ref = verified.entry.reference, ref.node == node else { throw TerminalError.staleBinding }
        let body = try JSONEncoder().encode(ref)
        guard let text = String(data: body, encoding: .utf8) else { throw TerminalError.invalidFrame }
        return text + (verified.receipt.map { "\n" + $0.id } ?? "")
    }

    func copyReference(_ view: TaskView) {
        guard active, idle, pending == nil, delivery == view, let actorID,
              let route = catalog?.route, peers.contains(route.node),
              view.entry.actor == actorID, view.entry.node == route.node else { return }
        perform("正在核实任务引用…") { picker in
            // Recheck live authorization on click; a historical displayed row
            // is never sufficient permission to export a reference.
            let verified = try await picker.history.recovery(actor: actorID, route: route, entry: view.entry)
            try Task.checkCancellation()
            guard picker.active, picker.actorID == actorID, picker.catalog?.route == route,
                  picker.delivery == view, let ref = verified.entry.reference,
                  ref.node == route.node else { throw TerminalError.staleBinding }
            let text = try Self.referenceText(expected: view, verified: verified, actor: actorID, node: route.node)
            UIPasteboard.general.setItems([["public.utf8-plain-text": text]],
                options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(60)])
            picker.delivery = verified
        }
    }

    func pick(_ entry: DeviceResource) {
        guard active, idle, entry.selectable, catalog?.resources.contains(entry) == true else { return }
        if entry.kind == "file" { document = document == entry ? nil : entry }
        else { shell = entry }
        refresh()
    }

    func useSelection() {
        guard active, idle, let actorID, let shell, let catalog,
              let choice = try? catalog.choose(actor: actorID, session: shell, file: document)
        else { return }
        onSelect?(choice)
    }

    func approvals(_ route: DeviceRoute) {
        guard active, idle, let actorID, pending == nil, peers.contains(route.node),
              navigationController?.topViewController === self else { return }
        let screen = ApprovalInbox(directory: directory, actor: actorID, route: route)
        inbox = screen
        navigationController?.pushViewController(screen, animated: true)
    }

    enum RouteMode {
        case direct, relay, automatic, configured

        var publicRelay: Bool { self == .relay || self == .automatic }

        var instructions: String {
            switch self {
            case .direct: "填写本机 IP:0 和执行设备 IP:端口"
            case .relay: "仅使用你指定的 HTTPS 中继。中继能看到连接地址和流量大小。请勿输入密钥。"
            case .automatic: "自动尝试直连，必要时使用指定的 HTTPS 中继。中继能看到连接地址和流量大小。请勿输入密钥。"
            case .configured: "沿用已配置的网络策略。仅中继时两个地址均填 relay，直连时填写本机 IP:0 和执行设备 IP:端口。"
            }
        }
    }

    // Only explicit validated addressing has an inferable mode. Configured
    // policy is carried separately and never converted into a direct hint.
    static func explicitMode(for route: DeviceRoute) -> RouteMode? {
        if let origin = route.publicRelay {
            let automatic = route.publicRelayMode == .nativeAutoDirectRelay
            guard DeviceRoute.publicRoute(node: route.node, origin: origin, automatic: automatic) == route
            else { return nil }
            return automatic ? .automatic : .relay
        }
        guard !route.bind.isEmpty, !route.hint.isEmpty,
              ![route.bind, route.hint].contains(where: { ["relay", "native-auto"].contains($0) })
        else { return nil }
        return .direct
    }

    private func rememberVerified(_ route: DeviceRoute, mode: RouteMode?) {
        guard let mode, mode != .configured, Self.explicitMode(for: route) == mode else {
            routes[route.node] = nil
            return
        }
        routes[route.node] = RememberedRoute(route: route, mode: mode)
    }

    private func routePrompt(_ node: String? = nil, chooseMode: Bool = false) {
        let path = URL.applicationSupportDirectory.appendingPathComponent("device/network.json")
        if FileManager.default.fileExists(atPath: path.path) {
            if let node { routes[node] = nil }
            routeFields(node, mode: .configured)
            return
        }
        if !chooseMode, let node, let saved = routes[node] {
            routeFields(node, mode: saved.mode)
            return
        }
        let dialog = UIAlertController(title: "选择连接方式", message: nil, preferredStyle: .alert)
        dialog.addAction(UIAlertAction(title: "直连", style: .default) { [weak self] _ in
            self?.editConnection(node, mode: .direct)
        })
        dialog.addAction(UIAlertAction(title: "自动直连与中继", style: .default) { [weak self] _ in
            self?.editConnection(node, mode: .automatic)
        })
        dialog.addAction(UIAlertAction(title: "公共中继", style: .default) { [weak self] _ in
            self?.editConnection(node, mode: .relay)
        })
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        present(dialog, animated: true)
    }

    // The mode chooser calls this same action. Once the user explicitly picks
    // another mode, a failed/cancelled form cannot fall back to the old route.
    func editConnection(_ node: String?, mode: RouteMode) {
        guard active, idle, pending == nil else { return }
        if let node {
            guard actorID != nil, peers.contains(node) else { return }
            routes[node] = nil
        }
        routeFields(node, mode: mode)
    }

    private func routeFields(_ node: String?, mode: RouteMode) {
        guard active, idle, pending == nil else { return }
        let dialog = UIAlertController(title: node == nil ? "配对执行设备" : "访问已配对设备",
            message: mode.instructions, preferredStyle: .alert)
        let saved = node.flatMap { routes[$0]?.route }
        var fields: [(String, String?)] = [("执行设备 ID", node)]
        if mode.publicRelay {
            fields.append(("https:// 中继地址", saved?.publicRelay))
        } else {
            let prior = saved?.publicRelay == nil ? saved : nil
            fields.append(("本机地址", prior?.bind))
            fields.append(("对端地址", prior?.hint))
        }
        for (label, value) in fields {
            dialog.addTextField { text in
                text.placeholder = label
                text.accessibilityLabel = label
                text.text = value
                text.isEnabled = label != "执行设备 ID" || node == nil
                text.autocorrectionType = .no
                text.autocapitalizationType = .none
                text.keyboardType = mode.publicRelay && label != "执行设备 ID" ? .URL : .asciiCapable
            }
        }
        let submit: @MainActor (Bool) -> Void = { [weak self, weak dialog] review in
            guard let self, self.active, let text = dialog?.textFields, text.count == fields.count else { return }
            let values = text.map { ($0.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
            let id = node ?? values[0]
            let route: DeviceRoute?
            if mode.publicRelay {
                route = DeviceRoute.publicRoute(node: id, origin: values[1], automatic: mode == .automatic)
            } else if id.isEmpty || values[1].isEmpty || values[2].isEmpty ||
                        (mode == .direct && values.dropFirst().contains(where: { ["relay", "native-auto"].contains($0) })) {
                route = nil
            } else {
                route = DeviceRoute(node: id, bind: values[1], hint: values[2])
            }
            guard let route else {
                self.message = "请检查执行设备 ID 和连接地址"
                self.refresh()
                return
            }
            if node == nil { self.preview(route, mode: mode) }
            else if review { self.approvals(route) }
            else { self.inspect(route, mode: mode) }
        }
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        dialog.addAction(UIAlertAction(title: node == nil ? "验证" : "终端和文件", style: .default) { _ in
            submit(false)
        })
        if let node {
            dialog.addAction(UIAlertAction(title: "查看审批", style: .default) { _ in submit(true) })
            if mode != .configured {
                dialog.addAction(UIAlertAction(title: "更换连接方式", style: .default) { [weak self] _ in
                    self?.routePrompt(node, chooseMode: true)
                })
            }
        }
        present(dialog, animated: true)
    }

    private func confirmRemoval(_ node: String) {
        let dialog = UIAlertController(title: "从本机移除配对？", message: node, preferredStyle: .alert)
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        dialog.addAction(UIAlertAction(title: "移除", style: .destructive) { [weak self] _ in self?.remove(node) })
        present(dialog, animated: true)
    }

    private struct Row {
        let title: String
        var detail: String?
        var image: String?
        var checked = false
        var action: ((DevicePicker) -> Void)?
    }
    private var sections: [(String, [Row])] = []

    private func rows() -> [(String, [Row])] {
        guard loaded else { return [(message, [])] }
        guard let actorID else {
            return [("本机尚未设置设备身份", [Row(title: "创建设备身份", image: "iphone") {
                $0.loadIdentity(create: true)
            }])]
        }
        var result = [("本机公开 ID", [Row(title: actorID, detail: "点按复制，在执行设备上配对", image: "doc.on.doc") { _ in
            UIPasteboard.general.setItems([["public.utf8-plain-text": actorID]],
                options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(60)])
        }])]
        if let pending {
            let id = pending.value.proposal
            let via = pending.route.publicRelay.map { "中继 \($0)\n" } ?? ""
            result.append(("核对执行设备 ID · 60 秒内确认", [
                Row(title: pending.route.node, detail: via + "配对后仍需对端单独授予资源权限"),
                Row(title: "确认配对", image: "checkmark") { $0.confirm(id) },
                Row(title: "取消") { $0.cancelProposal() }
            ]))
            return result
        }
        var nodes = peers.map { node in
            Row(title: node, detail: "查看审批、终端和文件", image: "desktopcomputer",
                checked: catalog?.route.node == node) { $0.routePrompt(node) }
        }
        nodes.append(Row(title: "添加执行设备", image: "plus") { $0.routePrompt() })
        result.append(("已配对", nodes))
        guard let catalog else { return result }
        for (kind, label) in [("session", "终端"), ("file", "可选文件")] {
            var rows = catalog.resources.filter { $0.kind == kind }.map { entry in
                var status = entry.capability == "input" ? "控制" : "只读"
                if !entry.selectable {
                    status += entry.writerAttached == true ? " · 已有控制端" : " · 暂不可用"
                }
                let row = Row(title: kind == "file" ? entry.resource : status,
                    detail: kind == "file" ? status : entry.resource,
                    image: kind == "file" ? "doc.text" : "terminal",
                    checked: entry == shell || entry == document,
                    action: entry.selectable ? { $0.pick(entry) } : nil)
                return row
            }
            if rows.isEmpty {
                rows.append(Row(title: kind == "file" && !catalog.sourcesConfirmed ? "文件状态待核实" : "暂无授权"))
            }
            result.append((label, rows))
        }
        var tasks = [Row(title: "查看已提交任务", detail: "只查询进度，无需终端权限",
                         image: "list.bullet.rectangle") { $0.loadDeliveries() }]
        if let deliveries {
            if deliveries.isEmpty { tasks.append(Row(title: "本机尚无提交记录")) }
            for entry in deliveries {
                let confirmed = delivery.flatMap { $0.entry == entry ? $0 : nil }
                tasks.append(Row(title: confirmed?.entry.label ?? entry.label,
                    detail: confirmed?.deliveryLabel ?? "点此核实当前进度",
                    image: "arrow.clockwise") { $0.checkDelivery(entry) })
            }
        }
        if delivery?.canContinueArtifacts == true {
            tasks.append(Row(title: "查看原任务成果", detail: "同一执行与版本，不要求恢复终端权限",
                image: "doc.text") { $0.showArtifacts() })
        }
        if let delivery, delivery.entry.reference != nil {
            tasks.append(Row(title: delivery.receipt == nil ? "复制任务引用" : "复制任务引用与执行编号",
                detail: "只复制引用，不授予访问。仅本机剪贴板保留 60 秒。",
                image: "doc.on.doc") { $0.copyReference(delivery) })
        }
        result.append(("任务", tasks))
        return result
    }

    override func numberOfSections(in tableView: UITableView) -> Int { sections.count }
    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        sections[section].1.count
    }
    override func tableView(_ tableView: UITableView, titleForHeaderInSection section: Int) -> String? {
        sections[section].0
    }
    override func tableView(_ tableView: UITableView, titleForFooterInSection section: Int) -> String? {
        loaded && !message.isEmpty && section == 0 ? message : nil
    }
    override func tableView(_ tableView: UITableView, cellForRowAt path: IndexPath) -> UITableViewCell {
        let row = sections[path.section].1[path.row]
        let cell = UITableViewCell(style: .subtitle, reuseIdentifier: nil)
        var config = cell.defaultContentConfiguration()
        config.text = row.title
        config.textProperties.numberOfLines = pending != nil && path.section == 1 ? 0 : 1
        config.textProperties.lineBreakMode = config.textProperties.numberOfLines == 0 ? .byCharWrapping : .byTruncatingMiddle
        config.secondaryText = row.detail
        config.secondaryTextProperties.numberOfLines = path.section == 2 ? 1 : 0
        if path.section == 2 { config.secondaryTextProperties.lineBreakMode = .byTruncatingMiddle }
        config.image = row.image.flatMap { UIImage(systemName: $0) }
        cell.contentConfiguration = config
        cell.isUserInteractionEnabled = idle && row.action != nil
        cell.accessoryType = row.checked ? .checkmark : .none
        return cell
    }
    override func tableView(_ tableView: UITableView, didSelectRowAt path: IndexPath) {
        tableView.deselectRow(at: path, animated: true)
        guard idle, active else { return }
        sections[path.section].1[path.row].action?(self)
    }

    override func tableView(_ tableView: UITableView,
                            trailingSwipeActionsConfigurationForRowAt path: IndexPath) -> UISwipeActionsConfiguration? {
        guard path.section == 1, pending == nil, peers.indices.contains(path.row), idle else { return nil }
        let node = peers[path.row]
        let action = UIContextualAction(style: .destructive, title: "移除") { [weak self] _, _, finish in
            finish(false)
            self?.confirmRemoval(node)
        }
        return UISwipeActionsConfiguration(actions: [action])
    }
}
