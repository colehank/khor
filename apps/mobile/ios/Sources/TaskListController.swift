import UIKit
import Network

/// Every mutating operation comes from a tap on the selected target.
/// A foreground refresh can recover the local index, never submit or bind.
final class TaskListController: UITableViewController, UINavigationControllerDelegate {
    private let directory = TaskDirectory()
    private var pathMonitor: NWPathMonitor?
    private var networkPath: NWPath?
    private var epoch = UUID()
    private var job: Task<Void, Never>?
    private var foreground = false
    private var message = ""
    private var routeEpoch: UInt64?
    private weak var deliveryDialog: UIAlertController?
    private(set) var choices: [TaskRoute]?
    private var selected: Selection?
    private var chosen: Selection?
    private(set) weak var picker: DevicePicker?
    private(set) weak var artifactPage: TaskArtifacts?
    private(set) var targets: [Selection] = []
    private(set) var entries: [TaskEntry] = []
    private(set) var current: TaskView?
    private(set) var terminal: TerminalController?
    private(set) var link: RemoteTransport?
    private(set) var preview: FilePreview?
    private var ready: Bool { foreground && job == nil && terminal == nil }
    var idle: Bool { job == nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "任务"
        navigationItem.backButtonTitle = "任务"
        navigationItem.rightBarButtonItem = UIBarButtonItem(primaryAction: UIAction(
            title: "执行设备", image: UIImage(systemName: "desktopcomputer")) { [weak self] _ in
                self?.manageDevices()
            })
        applyTheme()
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitVerticalSizeClass.self]) {
            (controller: TaskListController, _) in controller.applyTheme()
        }
    }

    private func applyTheme() {
        let theme = khor_mobile_theme(traitCollection.userInterfaceStyle == .dark ? 1 : 0,
                                      traitCollection.verticalSizeClass == .compact ? 1 : 0)
        navigationController?.view.tintColor = UIColor(token: theme.accent)
        let bar = UINavigationBarAppearance()
        bar.configureWithDefaultBackground()
        bar.titleTextAttributes = [.foregroundColor: UIColor(token: theme.ink)]
        navigationController?.navigationBar.standardAppearance = bar
        navigationController?.navigationBar.scrollEdgeAppearance = bar
        tableView.backgroundColor = UIColor(token: theme.canvas)
    }

    private func watchPath() {
        guard pathMonitor == nil else { return }
        let monitor = NWPathMonitor()
        pathMonitor = monitor
        monitor.pathUpdateHandler = { [weak self, weak monitor] path in
            Task { @MainActor in
                guard let self, let monitor, self.pathMonitor === monitor, self.foreground else { return }
                // Include the first foreground snapshot and same-interface family
                // changes. iroh/netwatch coalesces and compares native state;
                // this hint neither redials nor adds another business recovery.
                khor_transport_network_changed()
                if let previous = self.networkPath, previous != path {
                    khor_transport_task_reset()
                    self.clearChoices()
                    self.tableView.reloadData()
                }
                self.networkPath = path
            }
        }
        monitor.start(queue: DispatchQueue(label: "dev.khor.task.path"))
    }

    func active(_ value: Bool) {
        foreground = value
        artifactPage?.setActive(value)
        if !value {
            pathMonitor?.cancel()
            pathMonitor = nil
            networkPath = nil
            khor_transport_task_reset()
            clearChoices()
            epoch = UUID()
            job?.cancel()
            job = nil
            picker?.setActive(false)
            link?.sceneInactive()
            terminal?.session.setActive(false)
            clearPreview()
            navigationController?.view.isHidden = true
        } else {
            watchPath()
            navigationController?.view.isHidden = false
            if let picker { picker.setActive(true) }
            else if let terminal {
                link?.sceneActive()
                terminal.session.setActive(true)
                if link?.status == .unavailable { link?.retry() }
            } else { loadLocalProfiles() }
        }
    }

    private func loadLocalProfiles() {
        perform("正在读取设备…") { list in
            let options = try await list.directory.profiles()
            guard !Task.isCancelled else { return }
            list.targets = options
            if let chosen = list.chosen { list.targets.insert(chosen, at: 0) }
            if let selected = list.selected, list.targets.contains(selected) {
                return
            }
            list.selected = nil
            list.current = nil
            list.entries = []
        }
    }

    private func perform(_ label: String, _ action: @escaping @MainActor (TaskListController) async throws -> Void) {
        guard ready else { return }
        let id = UUID()
        epoch = id
        clearChoices()
        message = label
        job = Task { [weak self] in
            guard let self, self.epoch == id else { return }
            var outcome: String
            do {
                try await action(self)
                outcome = ""
            } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_REJECTED {
                outcome = "未获授权，请在执行设备上确认权限"
            } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_STALE_TASK {
                outcome = "任务或终端已变化，请重新选择"
            } catch TerminalError.invalidFrame {
                outcome = "无法读取任务信息，请检查设备配置或输入"
            } catch {
                outcome = "暂时无法确认结果，点任务可重新查询"
            }
            guard self.epoch == id else { return }
            if let selected = self.selected {
                do {
                    let entries = try await self.directory.entries(for: selected)
                    if self.epoch == id { self.entries = entries }
                } catch {
                    if outcome.isEmpty { outcome = "暂时无法读取本机的任务记录" }
                }
            }
            guard self.epoch == id else { return }
            self.message = outcome
            self.job = nil
            self.tableView.reloadData()
        }
        tableView.reloadData()
    }

    func manageDevices() {
        guard ready, picker == nil, navigationController?.topViewController === self else { return }
        khor_transport_task_reset()
        clearChoices()
        let screen = DevicePicker(style: .insetGrouped)
        picker = screen
        screen.onRemove = { [weak self, weak screen] node in
            guard let self, let screen, self.picker === screen else { return }
            self.targets.removeAll { $0.node == node }
            if self.chosen?.node == node { self.chosen = nil }
            if self.selected?.node == node {
                self.selected = nil
                self.current = nil
                self.entries = []
            }
            self.tableView.reloadData()
        }
        screen.onSelect = { [weak self, weak screen] target in
            guard let self, let screen, self.picker === screen, self.ready,
                  self.navigationController?.topViewController === screen else { return }
            self.targets.removeAll { $0 == self.chosen }
            self.chosen = target
            self.targets.insert(target, at: 0)
            self.navigationController?.popViewController(animated: true)
            self.choose(target)
        }
        navigationController?.pushViewController(screen, animated: true)
    }

    func choose(_ target: Selection) {
        guard ready, targets.contains(target) else { return }
        if selected != target { khor_transport_task_reset() }
        selected = target
        current = nil
        entries = []
        perform("正在读取任务…") { _ in }
    }

    func create(_ goal: String) {
        guard ready, let selected else { return }
        current = nil
        perform("正在创建任务…") { list in
            let result = try await list.directory.create(selected, goal: goal)
            if !Task.isCancelled { list.current = result }
        }
    }

    func inspect(_ entry: TaskEntry) {
        guard ready, let selected else { return }
        perform("正在核实任务…") { list in
            do {
                let result = try await list.directory.inspect(selected, entry: entry)
                if !Task.isCancelled { list.current = result }
            } catch TerminalError.rejected(let code) where code == KHOR_TRANSPORT_REJECTED
                    || code == KHOR_TRANSPORT_STALE_TASK || code == KHOR_TRANSPORT_REVOKED {
                try Task.checkCancellation()
                throw TerminalError.rejected(code)
            }
        }
    }

    func showArtifacts() {
        guard ready, let target = selected, let view = current, view.canContinueArtifacts,
              navigationController?.topViewController === self else { return }
        let page = TaskArtifacts(directory: directory, target: target, task: view)
        artifactPage = page
        navigationController?.pushViewController(page, animated: true)
    }

    private func find(store: String, id: String) {
        guard ready, let selected else { return }
        current = nil
        perform("正在查询任务…") { list in
            let result = try await list.directory.find(selected, store: store, id: id)
            if !Task.isCancelled { list.current = result }
        }
    }

    func bind() {
        guard ready, let selected, let view = current, !view.terminalDenied,
              view.binding == nil, view.entry.attempt == nil, view.phase == .draft, selected.write else { return }
        current = nil
        perform("正在绑定终端…") { list in
            let result = try await list.directory.bind(selected, view: view)
            if !Task.isCancelled { list.current = result }
        }
    }

    func open() {
        guard ready, var choice = selected, let current, let binding = current.binding,
              current.entry.matches(choice), binding.revision == current.revision else { return }
        clearChoices()
        choice.task = binding
        let transport = RemoteTransport(client: RemoteClient(selected: choice))
        guard let session = try? TerminalSession(transport: transport) else {
            message = "暂时无法打开终端"
            tableView.reloadData()
            return
        }
        let screen = TerminalController(session: session)
        screen.title = current.entry.label
        screen.onRetry = { [weak transport] in transport?.retry() }
        if choice.file != nil {
            screen.navigationItem.rightBarButtonItem = UIBarButtonItem(primaryAction:
                UIAction(title: "文件", image: UIImage(systemName: "doc.text")) { [weak self, weak screen] _ in
                    guard let self, let screen, self.terminal === screen else { return }
                    self.readFile()
                })
            screen.navigationItem.rightBarButtonItem?.isEnabled = false
        }
        screen.onBindingChanged = { [weak self, weak screen] in
            guard let self, let screen, self.terminal === screen else { return }
            self.clearPreview()
            if case .ready = screen.session.state { screen.navigationItem.rightBarButtonItem?.isEnabled = true }
            else { screen.navigationItem.rightBarButtonItem?.isEnabled = false }
        }
        transport.onStatus = { [weak screen] status in screen?.displayStatus(status) }
        link = transport
        terminal = screen
        navigationController?.pushViewController(screen, animated: true)
        transport.start(session)
    }

    func navigationController(_ navigationController: UINavigationController,
                              didShow viewController: UIViewController, animated: Bool) {
        if viewController === self {
            picker?.setActive(false)
            picker = nil
            if terminal != nil { releaseTerminal() }
        }
    }

    func releaseTerminal() {
        clearPreview()
        link?.stop()
        terminal?.session.detach()
        terminal = nil
        link = nil
        current = nil
        tableView.reloadData()
    }

    @discardableResult
    func readFile() -> FilePreview? {
        guard foreground, let terminal, let link, let target = selected?.file,
              let binding = terminal.session.binding, case .ready = terminal.session.state,
              terminal.presentedViewController == nil, preview == nil else { return nil }
        terminal.view.endEditing(true)
        let sheet = FilePreview()
        preview = sheet
        sheet.title = target.resource
        sheet.onDismiss = { [weak self, weak sheet] in
            if self?.preview === sheet { self?.preview = nil }
        }
        terminal.present(UINavigationController(rootViewController: sheet), animated: true)
        Task { [weak self, weak sheet] in
            guard let sheet, self?.preview === sheet else { return }
            let response: Result<RemoteFile, Error>
            do { response = .success(try await link.readFile(offset: 0, for: binding)) }
            catch { response = .failure(error) }
            guard self?.preview === sheet, self?.terminal === terminal,
                  self?.link === link, terminal.session.binding == binding,
                  case .ready = terminal.session.state else { return }
            sheet.complete(response)
        }
        return sheet
    }

    private func clearPreview() {
        preview?.clear()
        preview?.navigationController?.dismiss(animated: false)
        preview = nil
    }

    private func clearChoices() {
        deliveryDialog?.dismiss(animated: false)
        deliveryDialog = nil
        choices = nil
        routeEpoch = nil
    }

    private var canPrepare: Bool {
        guard let selected, let current else { return false }
        return current.canPrepare(on: selected)
    }

    func prepareDelivery() {
        guard ready, canPrepare, let selected, let view = current else { return }
        let network = khor_transport_task_epoch()
        perform("正在核对任务和出口…") { list in
            let routes = try await list.directory.routes(selected, view: view)
            guard !Task.isCancelled, list.current == view, list.selected == selected,
                  network == khor_transport_task_epoch() else { throw TerminalError.staleBinding }
            list.choices = routes
            list.routeEpoch = network
        }
    }

    func deliver(_ route: TaskRoute, path: String) {
        guard ready, canPrepare, let selected, let view = current, choices?.contains(route) == true,
              let network = routeEpoch, network == khor_transport_task_epoch() else { return }
        guard TaskDirectory.validPath(path) else {
            message = "请填写以 / 开头的相对路径，特殊字符需编码"
            tableView.reloadData()
            return
        }
        current = nil
        perform("正在提交任务，断线后可查询原请求…") { list in
            let result = try await list.directory.execute(selected, view: view, route: route,
                                                           path: path, epoch: network)
            if !Task.isCancelled { list.current = result }
        }
    }

    private func confirmDelivery(_ route: TaskRoute) {
        guard ready, canPrepare, let target = selected, let view = current,
              let network = routeEpoch, network == khor_transport_task_epoch() else { return }
        let detail = "执行设备 " + target.node + "\n经 " + route.resource + " → " + route.exit.resource
            + "\n出口设备 " + route.exit.node + "\n固定目标 " + route.exit.target
            + "\n新版本会保留原目标，执行一次 GET 并保存响应和状态报告。原终端留在第 1 版。"
        let dialog = UIAlertController(title: "由执行设备继续任务", message: detail, preferredStyle: .alert)
        dialog.addTextField {
            $0.placeholder = "/path"
            $0.autocorrectionType = .no
            $0.autocapitalizationType = .none
            $0.keyboardType = .URL
        }
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        dialog.addAction(UIAlertAction(title: "创建版本并执行", style: .default) { [weak self, weak dialog] _ in
            guard let self, let dialog, self.deliveryDialog === dialog, self.current == view,
                  self.selected == target, self.routeEpoch == network,
                  let path = dialog.textFields?.first?.text else { return }
            self.deliveryDialog = nil
            self.deliver(route, path: path)
        })
        deliveryDialog = dialog
        present(dialog, animated: true)
    }

    private func ask(new: Bool) {
        guard ready, let selected else { return }
        let dialog = UIAlertController(title: new ? "新建任务" : "打开任务",
            message: "执行设备 " + selected.node, preferredStyle: .alert)
        dialog.addTextField { $0.placeholder = new ? "要完成什么？" : "任务存储代号" }
        if !new { dialog.addTextField { $0.placeholder = "任务 ID" } }
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        dialog.addAction(UIAlertAction(title: new ? "创建" : "查询", style: .default) { [weak self, weak dialog] _ in
            guard let self, self.selected == selected, let fields = dialog?.textFields,
                  let text = fields.first?.text else { return }
            if new { self.create(text) }
            else if let id = fields.last?.text { self.find(store: text, id: id) }
        })
        present(dialog, animated: true)
    }

    override func numberOfSections(in tableView: UITableView) -> Int { selected == nil ? 1 : 3 }

    override func tableView(_ tableView: UITableView, titleForHeaderInSection section: Int) -> String? {
        switch section {
        case 0: return "执行设备与终端"
        case 1: return current == nil ? nil : "选中的任务"
        default: return "此设备上的任务"
        }
    }

    override func tableView(_ tableView: UITableView, titleForFooterInSection section: Int) -> String? {
        guard section == 0 else { return nil }
        if !message.isEmpty { return message }
        if targets.isEmpty { return "先添加执行设备，再选择已授权的终端" }
        return nil
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        if section == 0 { return max(1, targets.count) }
        if section == 1 {
            guard current != nil else { return 0 }
            if current?.canContinueArtifacts == true { return 2 }
            return canPrepare ? 2 + (choices?.count ?? 0) : 1
        }
        return 2 + entries.count
    }

    override func tableView(_ tableView: UITableView, cellForRowAt path: IndexPath) -> UITableViewCell {
        let cell = UITableViewCell(style: .subtitle, reuseIdentifier: nil)
        var content = cell.defaultContentConfiguration()
        if path.section == 0 && targets.isEmpty {
            content.text = "添加执行设备"
            content.image = UIImage(systemName: "plus")
        } else if path.section == 0 {
            let target = targets[path.row]
            content.text = target.node
            content.textProperties.lineBreakMode = .byTruncatingMiddle
            content.textProperties.numberOfLines = 1
            content.secondaryText = (target.write ? "请求控制 · " : "只读 · ") + target.session
            content.secondaryTextProperties.numberOfLines = 1
            content.secondaryTextProperties.lineBreakMode = .byTruncatingMiddle
            if selected == target { cell.accessoryType = .checkmark }
        } else if path.section == 1 && path.row == 1 && current?.canContinueArtifacts == true {
            content.text = "查看原任务成果"
            content.secondaryText = "保留同一执行与版本，准备前另行明确确认"
            content.image = UIImage(systemName: "doc.text")
            cell.accessoryType = .disclosureIndicator
        } else if path.section == 1 && path.row == 1 {
            content.text = choices == nil ? "选择执行出口" : "刷新执行出口"
            content.secondaryText = choices?.isEmpty == true ? "当前没有授权的出口" : "新建版本，交给执行设备获取 HTTP 响应"
            content.image = UIImage(systemName: "arrow.triangle.branch")
        } else if path.section == 1 && path.row > 1, let choices {
            let route = choices[path.row - 2]
            content.text = route.resource + " → " + route.exit.resource
            content.secondaryText = route.exit.target
            cell.accessoryType = .disclosureIndicator
        } else if path.section == 1, let current {
            content.text = current.entry.label
            var state = "版本 " + String(current.revision) + " · " + current.phase.label
            if let run = current.latestRun, run.label != current.phase.label { state += " · " + run.label }
            let action: String
            if let delivery = current.deliveryLabel { action = delivery }
            else if current.phase != .draft && current.binding == nil { action = "点此刷新" }
            else if current.terminalDenied { action = "终端未获授权" }
            else if current.binding != nil { action = "打开终端" }
            else { action = selected?.write == true ? "绑定所选终端" : "尚未绑定" }
            content.secondaryText = state + " · " + action
            content.secondaryTextProperties.numberOfLines = 0
            if current.deliveryLabel == nil && !current.terminalDenied
                && (current.binding != nil || current.phase == .draft && selected?.write == true) {
                cell.accessoryType = .disclosureIndicator
            }
        } else if path.row < 2 {
            content.text = path.row == 0 ? "新建任务" : "按 ID 打开"
            content.image = UIImage(systemName: path.row == 0 ? "plus" : "magnifyingglass")
        } else {
            let entry = entries[path.row - 2]
            content.text = entry.label
            if let attempt = entry.attempt {
                content.secondaryText = "查询原操作 " + String(attempt.operation)
            } else {
                content.secondaryText = entry.reference?.task ?? "待核实，点此查询原请求"
            }
            content.secondaryTextProperties.numberOfLines = 1
            content.secondaryTextProperties.lineBreakMode = .byTruncatingMiddle
        }
        cell.contentConfiguration = content
        cell.isUserInteractionEnabled = ready
        return cell
    }

    override func tableView(_ tableView: UITableView, didSelectRowAt path: IndexPath) {
        tableView.deselectRow(at: path, animated: false)
        if path.section == 0 && targets.isEmpty { manageDevices() }
        else if path.section == 0 { choose(targets[path.row]) }
        else if path.section == 1 {
            if path.row == 1 && current?.canContinueArtifacts == true { showArtifacts() }
            else if path.row == 1 { prepareDelivery() }
            else if path.row > 1, let choices, choices.indices.contains(path.row - 2) {
                confirmDelivery(choices[path.row - 2])
            } else if let current, current.terminalDenied || current.deliveryLabel != nil
                || (current.phase != .draft && current.binding == nil) { inspect(current.entry) }
            else if current?.binding != nil { open() } else { bind() }
        } else if path.row < 2 { ask(new: path.row == 0) }
        else { inspect(entries[path.row - 2]) }
    }
}

/// A bounded, in-memory text preview of the separately selected file grant.
final class FilePreview: UIViewController {
    enum Outcome: String { case loading, content, denied, unavailable, retired }
    private(set) var outcome = Outcome.loading
    let text = UITextView()
    var onDismiss: (() -> Void)?

    override func loadView() {
        text.isEditable = false
        text.font = .preferredFont(forTextStyle: .body)
        text.text = outcome == .loading ? "正在读取文件…" : nil
        view = text
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .done,
            primaryAction: UIAction { [weak self] _ in self?.dismiss(animated: true) })
    }

    func complete(_ response: Result<RemoteFile, Error>) {
        guard outcome == .loading else { return }
        loadViewIfNeeded()
        switch response {
        case .success(let chunk):
            outcome = .content
            let body = String(decoding: chunk.bytes, as: UTF8.self)
            text.text = chunk.eof ? body : body + "\n\n仅显示文件开头"
        case .failure(TerminalError.rejected(let code)) where code == KHOR_TRANSPORT_FILE_DENIED:
            outcome = .denied
            text.text = "执行设备拒绝了文件读取，请检查文件版本和授权"
        case .failure:
            outcome = .unavailable
            text.text = "暂时无法读取文件，请稍后重试"
        }
    }

    func clear() {
        outcome = .retired
        text.text = nil
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        clear()
        onDismiss?()
    }
}
