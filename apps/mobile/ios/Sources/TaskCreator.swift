import UIKit

struct CreatorOriginal: Codable, Equatable {
    let task: TaskRef
    let origin, run: String
    let attempt: RunAttempt
}
struct CreatorTarget: Codable, Equatable {
    let node, resource, generation, capability: String
}
struct CreatorArtifact: Decodable, Equatable {
    let reference: Reference
    let run, input_version, kind: String
    let task_revision, byte_len: UInt64

    struct Reference: Codable, Equatable {
        let task: TaskRef
        let artifact, version: String
    }
}
struct CreatorSelection: Codable, Equatable {
    let original: CreatorOriginal
    let artifact: CreatorArtifact.Reference
    let input_version: String
    let target: CreatorTarget
    let request: String
}
struct CreatorCommand: Encodable {
    let kind: String
    var original: CreatorOriginal?
    var offset: Int?
    var selection: CreatorSelection?
    var confirmed: Bool?
}
struct CreatorAction: Encodable {
    let op = "creator"
    let command: CreatorCommand
}
struct CreatorEnvelope: Encodable {
    let launch: Launch
    let action: CreatorAction
}
struct CreatorResponse: Decodable {
    let store: String
    let task: TaskRef
    let revision: UInt64
    let creator: CreatorPage
}
struct CreatorPage: Decodable {
    let run: String
    let artifacts: [CreatorArtifact]
    let next: Int?
    let manifest: ManifestStatus?
    let applied: Bool?

    struct ManifestStatus: Decodable {
        let applicable: Bool
        let manifest: Manifest
    }
    struct Manifest: Decodable {
        let id: String
        let binding: Binding
    }
    struct Binding: Decodable {
        let task: TaskRef
        let revision: UInt64
        let artifact: CreatorArtifact.Reference
        let input_version: String
        let target: CreatorTarget
    }
}
extension TaskView {
    var canContinueArtifacts: Bool {
        entry.createdHere == true && entry.attempt != nil && entry.reference != nil
            && receipt?.phase == .completed && latestRun == .completed
            && revision == entry.attempt?.revision && receipt?.revision == revision
    }
}

/// A separate read/confirmation page. Its errors cannot replace the parent
/// Task, current terminal, local Shell, or another selected device's state.
@MainActor
final class TaskArtifacts: UITableViewController {
    private let directory: TaskDirectory
    private let target: Selection
    private let task: TaskView
    private var active = false
    private var token = UUID()
    private var job: Task<Void, Never>?
    private var message = ""
    private var observedEpoch: UInt64?
    private(set) var artifacts = [CreatorArtifact]()
    private(set) var pending: CreatorSelection?
    private(set) var result: CreatorPage?
    var idle: Bool { job == nil }
    #if KHOR_CREATOR_TEST && KHOR_DETACHED_TEST && targetEnvironment(simulator)
    // Set only by the isolated synthetic owner Configure acceptance harness.
    // Production builds contain neither this input nor an adapter target form.
    var syntheticTarget: CreatorTarget?
    private var acceptanceConfirmation: (() -> Void)?
    #endif

    init(directory: TaskDirectory, target: Selection, task: TaskView) {
        self.directory = directory
        self.target = target
        self.task = task
        super.init(style: .insetGrouped)
    }
    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "任务成果"
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .refresh,
            primaryAction: UIAction { [weak self] _ in self?.refresh() })
        applyTheme()
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitVerticalSizeClass.self]) {
            (controller: TaskArtifacts, _) in controller.applyTheme()
        }
    }
    private func applyTheme() {
        let theme = khor_mobile_theme(traitCollection.userInterfaceStyle == .dark ? 1 : 0,
                                      traitCollection.verticalSizeClass == .compact ? 1 : 0)
        tableView.backgroundColor = UIColor(token: theme.canvas)
    }
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        setActive(true)
    }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isMovingFromParent || navigationController == nil { setActive(false) }
    }
    func setActive(_ value: Bool) {
        active = value
        if value { refresh() }
        else {
            token = UUID()
            job?.cancel()
            job = nil
            observedEpoch = nil
            presentedViewController?.dismiss(animated: false)
            tableView.reloadData()
        }
    }
    // A failed exchange is not evidence of withdrawal. Only an explicit
    // refusal or a retired local scope invalidates this page's protected data.
    static func invalidatesArtifacts(_ error: Error) -> Bool {
        switch error {
        case TerminalError.staleBinding: return true
        case TerminalError.rejected(let code):
            return code == KHOR_TRANSPORT_REJECTED || code == KHOR_TRANSPORT_STALE
                || code == KHOR_TRANSPORT_REVOKED || code == KHOR_TRANSPORT_STALE_TASK
        default: return false
        }
    }

    private func perform(_ action: @escaping @MainActor (TaskArtifacts, UInt64) async throws -> Void) {
        guard active, idle else { return }
        let key = UUID()
        token = key
        let epoch = khor_transport_task_epoch()
        message = "正在核实原任务成果…"
        job = Task { [weak self] in
            guard let self else { return }
            do {
                try await action(self, epoch)
                guard self.token == key, !Task.isCancelled else { return }
                try self.fence(epoch)
                self.observedEpoch = epoch
                self.message = ""
            } catch {
                guard self.token == key, !Task.isCancelled else { return }
                self.observedEpoch = nil
                if epoch != khor_transport_task_epoch() || Self.invalidatesArtifacts(error) {
                    self.artifacts = []
                    self.pending = nil
                    self.result = nil
                    self.presentedViewController?.dismiss(animated: false)
                    #if KHOR_CREATOR_TEST && KHOR_DETACHED_TEST && targetEnvironment(simulator)
                    self.acceptanceConfirmation = nil
                    #endif
                    self.message = "原成果已不可用或权限已失效，已移除本页内容。请刷新重新核实。"
                } else {
                    self.message = "暂时无法确认原成果或权限，请刷新核实。已有任务和会话保持不变。"
                }
            }
            guard self.token == key else { return }
            self.job = nil
            self.tableView.reloadData()
        }
        tableView.reloadData()
    }
    private func fence(_ epoch: UInt64) throws {
        try Task.checkCancellation()
        guard active, epoch == khor_transport_task_epoch() else { throw TerminalError.staleBinding }
    }
    func refresh() {
        perform { page, epoch in
            let pending = try await page.directory.creatorPending(page.target, view: page.task)
            let artifacts = try await page.directory.creatorChoices(page.target, view: page.task)
            let result = if let pending {
                try await page.directory.creatorLookup(page.target, view: page.task, selection: pending)
            } else { Optional<CreatorPage>.none }
            try page.fence(epoch)
            page.pending = pending
            page.artifacts = artifacts
            page.result = result
        }
    }
    private func select(_ artifact: CreatorArtifact) {
        guard active, idle, observedEpoch == khor_transport_task_epoch(), pending == nil,
              artifacts.contains(artifact) else { return }
        #if KHOR_CREATOR_TEST && KHOR_DETACHED_TEST && targetEnvironment(simulator)
        if let destination = syntheticTarget {
            confirm(artifact, destination: destination)
            return
        }
        #endif
        let dialog = UIAlertController(title: "尚无可准备的目标",
            message: "已核实此任务的原成果。当前版本没有可发现的发布目标；不会借用执行出口或授予新权限。",
            preferredStyle: .alert)
        dialog.addAction(UIAlertAction(title: "好", style: .cancel))
        present(dialog, animated: true)
    }
    #if KHOR_CREATOR_TEST && KHOR_DETACHED_TEST && targetEnvironment(simulator)
    private func confirm(_ artifact: CreatorArtifact, destination: CreatorTarget) {
        let epoch = khor_transport_task_epoch()
        let key = token
        let dialog = UIAlertController(title: "准备合成验收成果",
            message: "仅合成验收目标 · " + destination.resource + "\n设备 " + destination.node
                + "\n版本 " + String(artifact.task_revision) + "\n成果 " + artifact.reference.artifact
                + "\n仅准备清单，另一个已授权的人仍须独立审批。不会发布。", preferredStyle: .alert)
        dialog.addAction(UIAlertAction(title: "取消", style: .cancel))
        let action: () -> Void = { [weak self] in
            guard let self, self.active, self.idle, self.token == key,
                  self.observedEpoch == epoch, epoch == khor_transport_task_epoch(),
                  self.pending == nil, self.artifacts.contains(artifact) else { return }
            self.perform { page, epoch in
                do {
                    let result = try await page.directory.creatorPrepare(page.target, view: page.task,
                        artifact: artifact, destination: destination, epoch: epoch)
                    try page.fence(epoch)
                    page.result = result
                } catch {
                    // The original selection was journaled before the ABI.
                    // Refresh can only look it up, never prepare again.
                    let pending = try await page.directory.creatorPending(page.target, view: page.task)
                    try page.fence(epoch)
                    page.pending = pending
                    throw error
                }
                let pending = try await page.directory.creatorPending(page.target, view: page.task)
                try page.fence(epoch)
                page.pending = pending
            }
        }
        acceptanceConfirmation = action
        dialog.addAction(UIAlertAction(title: "确认准备", style: .default) { _ in action() })
        present(dialog, animated: true)
    }

    // The isolated Simulator driver invokes the exact primary action only
    // after checking that the real artifact tap opened its confirmation.
    func acceptSyntheticConfirmation() throws {
        guard active, idle, let dialog = presentedViewController as? UIAlertController,
              dialog.title == "准备合成验收成果", dialog.actions.count == 2,
              dialog.actions.last?.title == "确认准备", let action = acceptanceConfirmation
        else { throw TerminalError.staleBinding }
        acceptanceConfirmation = nil
        dialog.dismiss(animated: false)
        action()
    }
    #endif
    override func numberOfSections(in tableView: UITableView) -> Int { 2 }
    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        section == 0 ? 1 : max(1, artifacts.count)
    }
    override func tableView(_ tableView: UITableView, titleForHeaderInSection section: Int) -> String? {
        section == 0 ? "原任务与执行" : "已完成的成果"
    }
    override func tableView(_ tableView: UITableView, titleForFooterInSection section: Int) -> String? {
        guard section == 1 else { return nil }
        if !message.isEmpty { return message }
        if let status = result?.manifest {
            return status.applicable ? "原清单已准备。审批与发布仍是独立步骤。"
                : "原清单已失效，不会重发准备或恢复旧权限。"
        }
        if pending != nil { return "准备结果尚未确认。刷新仅查询原请求，不会重新准备。" }
        return "只列原执行的成果，不读取正文或打开终端。当前没有生产发布目标。"
    }
    override func tableView(_ tableView: UITableView, cellForRowAt path: IndexPath) -> UITableViewCell {
        let cell = UITableViewCell(style: .subtitle, reuseIdentifier: nil)
        var content = cell.defaultContentConfiguration()
        if path.section == 0 {
            content.text = task.entry.label
            content.secondaryText = task.deliveryLabel
        } else if artifacts.isEmpty {
            content.text = idle ? "尚未读取成果" : "正在读取原成果…"
        } else {
            let artifact = artifacts[path.row]
            content.text = artifact.kind == "http_response" ? "HTTP 响应" : "文本报告"
            content.secondaryText = artifact.reference.artifact + "\n版本 " + String(artifact.task_revision)
                + " · " + String(artifact.byte_len) + " 字节\n" + artifact.reference.version
        }
        content.secondaryTextProperties.numberOfLines = 0
        cell.contentConfiguration = content
        cell.isUserInteractionEnabled = path.section == 1 && !artifacts.isEmpty && active && idle
            && pending == nil && observedEpoch == khor_transport_task_epoch()
        return cell
    }
    override func tableView(_ tableView: UITableView, didSelectRowAt path: IndexPath) {
        tableView.deselectRow(at: path, animated: false)
        guard path.section == 1, artifacts.indices.contains(path.row) else { return }
        select(artifacts[path.row])
    }
}
