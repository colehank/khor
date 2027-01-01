import UIKit

/// Mount with a host-provided session. An unattached view grants no access.
final class TerminalController: UIViewController {
    let session: TerminalSession
    let canvas = TerminalCanvas()
    let input = TerminalInput()
    private let status = UILabel()
    private lazy var tap = UITapGestureRecognizer(target: self, action: #selector(focus(_:)))
    private var remoteStatus = RemoteStatus.idle
    private let unsentMessage = "这一笔未送出，后续输入已暂停。系统不会补发，请确认后自行检查并修正命令。"
    private let retryActionID = UIAction.Identifier("terminal.retry")
    private let retry = UIButton(type: .system)
    var onRetry: (() -> Void)?
    var onBindingChanged: (() -> Void)?
    private let controls = UIStackView()
    private let stack = UIStackView()
    private var controlHeight: NSLayoutConstraint!
    private var geometry: CGSize?
    private var redrawScheduled = false
    private var dark: Bool { traitCollection.userInterfaceStyle == .dark }

    init(session: TerminalSession) {
        self.session = session
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        stack.axis = .vertical
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        // Keep a layout slot while the backing image is hidden. This lets
        // the first resize reach the host before any PTY output arrives.
        let viewport = UIView()
        canvas.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        canvas.frame = viewport.bounds
        viewport.addSubview(canvas)
        let header = UIStackView(arrangedSubviews: [status, retry])
        retry.isHidden = true
        retry.setContentCompressionResistancePriority(.required, for: .horizontal)
        for item in [header, viewport, controls] { stack.addArrangedSubview(item) }
        status.numberOfLines = 0
        status.setContentHuggingPriority(.required, for: .vertical)
        status.setContentCompressionResistancePriority(.required, for: .vertical)
        controls.addArrangedSubview(input)
        let keyboard = view.keyboardLayoutGuide
        controlHeight = controls.heightAnchor.constraint(equalToConstant: 0)
        controlHeight.priority = .defaultHigh
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            stack.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            stack.bottomAnchor.constraint(equalTo: keyboard.topAnchor),
            controlHeight
        ])
        canvas.addGestureRecognizer(tap)
        canvas.onScroll = { [weak self] lines in self?.scroll(lines) }
        input.onCommit = { [weak self] binding, bytes in self?.send(bytes, binding) }
        session.onReset = { [weak self] in self?.reset() }
        session.onFrameChanged = { [weak self] in self?.scheduleRedraw() }
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self,
                                 UITraitVerticalSizeClass.self]) { (controller: TerminalController, _) in
            controller.applyTheme()
        }
        applyTheme()
        reset()
    }

    private func applyTheme() {
        let theme = khor_mobile_theme(dark ? 1 : 0, traitCollection.verticalSizeClass == .compact ? 1 : 0)
        view.backgroundColor = UIColor(token: theme.canvas)
        view.tintColor = UIColor(token: theme.accent)
        stack.spacing = CGFloat(theme.gap)
        controls.spacing = CGFloat(theme.gap)
        controlHeight.constant = CGFloat(theme.pane_head)
        canvas.configure(theme)
        status.textColor = UIColor(token: theme.muted)
        status.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(
            for: .systemFont(ofSize: CGFloat(theme.caption)))
        input.font = .monospacedSystemFont(ofSize: CGFloat(theme.body), weight: .regular)
        input.textColor = UIColor(token: theme.ink)
        input.backgroundColor = UIColor(token: theme.fill)
        geometry = nil
        view.setNeedsLayout()
        scheduleRedraw()
    }

    func displayStatus(_ next: RemoteStatus) {
        remoteStatus = next
        let correction = next == .ready && session.active && session.state == .ready(.control)
            ? session.inputCorrection : nil
        retry.isHidden = correction == nil && (!next.canRetry || session.state == .suspended)
        retry.setTitle(correction == nil ? (next == .unknown ? "核实" : "重试") : "我来检查修正", for: .normal)
        retry.removeAction(identifiedBy: retryActionID, for: .touchUpInside)
        if let correction {
            retry.addAction(UIAction(identifier: retryActionID) { [weak self] _ in
                guard let self, self.remoteStatus == .ready, self.session.active,
                      self.session.inputCorrection == correction,
                      self.session.binding == correction.binding else { return }
                do {
                    try self.session.acknowledgeInputLoss(correction)
                    self.input.reset(for: correction.binding, preservingTerminalMode: true)
                    self.displayStatus(.ready)
                } catch { /* A retired callback cannot change the current view. */ }
            }, for: .touchUpInside)
        } else {
            retry.addAction(UIAction(identifier: retryActionID) { [weak self] _ in self?.onRetry?() }, for: .touchUpInside)
        }
        input.isEditable = session.state == .ready(.control) && session.inputCorrection == nil
        guard session.state != .suspended else { return }
        switch next {
        case .idle: break
        case .opening: status.text = "正在连接终端…"
        case .verifying: status.text = "正在核实输入结果…"
        case .unknown: status.text = "输入结果待核实，已暂停输入"
        case .unavailable: status.text = "连接暂不可用"
        case .refused: status.text = "终端请求未获准"
        case .inputRefused: status.text = "输入未获确认，重试只恢复连接"
        case .outdated: status.text = "任务版本或终端已变化，请返回任务重新确认"
        case .revoked: status.text = "终端授权已失效"
        case .exited: status.text = "终端已退出"
        case .ready:
            if case .ready(let access) = session.state {
                status.text = access == .control && session.inputCorrection != nil
                    ? unsentMessage : (access == .control ? "终端" : "终端 · 只读")
            }
        }
    }

    private func reset() {
        // Do not finish a gesture begun on a previous binding.
        tap.isEnabled = false
        tap.isEnabled = session.state == .ready(.control)
        onBindingChanged?()
        if onRetry == nil || session.state != .reconnecting { canvas.clear() }
        geometry = nil
        for button in controls.arrangedSubviews.dropFirst() { button.removeFromSuperview() }
        let writable = session.state == .ready(.control)
        input.reset(for: writable ? session.binding : nil)
        input.isHidden = !writable
        controls.isHidden = false
        switch session.state {
        case .detached: status.text = "终端未连接"
        case .suspended: status.text = "终端已暂停"
        case .reconnecting: status.text = "正在重新验证连接…"
        case .ready(.observe): status.text = "终端 · 只读"
        case .ready(.control): status.text = "终端"
        }
        displayStatus(remoteStatus)
        if let current = session.binding, case .ready = session.state {
            if writable {
                addKey("Esc", label: "退出键", binding: current) { Data([27]) }
                addKey("Tab", label: "制表键", binding: current) { Data([9]) }
                for (title, suffix) in [("↑", "A"), ("↓", "B"), ("←", "D"), ("→", "C")] {
                    addKey(title, label: title, binding: current) { [weak self] in
                        let mode = self?.canvas.viewport?.applicationCursor == true ? "O" : "["
                        return Data(("\u{1b}" + mode + suffix).utf8)
                    }
                }
            }
            let bottom = UIButton(type: .system, primaryAction: UIAction(
                title: "到底部", image: UIImage(systemName: "arrow.down.to.line")
            ) { [weak self] _ in
                if self?.session.binding == current { self?.scroll(nil) }
            })
            bottom.setTitle(nil, for: .normal)
            bottom.accessibilityLabel = "回到底部"
            controls.addArrangedSubview(bottom)
            scheduleRedraw()
        } else {
            controls.isHidden = true
        }
        view.setNeedsLayout()
    }

    private func addKey(_ title: String, label: String, binding: TerminalBinding,
                        bytes: @escaping @MainActor () -> Data) {
        let button = UIButton(type: .system, primaryAction: UIAction(title: title) { [weak self] _ in
#if KHOR_DEVICE_QA
            DeviceQA.inputTiming.committed { self?.send(bytes(), binding) }
#else
            self?.send(bytes(), binding)
#endif
        })
        button.accessibilityLabel = label
        button.setContentCompressionResistancePriority(.required, for: .horizontal)
        controls.addArrangedSubview(button)
    }

    @objc private func focus(_ gesture: UITapGestureRecognizer) {
        guard session.state == .ready(.control), let binding = session.binding else { return }
        let point = gesture.location(in: canvas)
        let cell = canvas.cellSize
        if let frame = canvas.viewport, cell.width > 0, cell.height > 0,
           point.x >= 0, point.y >= 0,
           point.x < CGFloat(frame.columns) * cell.width, point.y < CGFloat(frame.lines) * cell.height,
           let bytes = session.primaryClick(column: UInt32(point.x / cell.width),
                                            row: UInt32(point.y / cell.height),
                                            generation: frame.generation, for: binding) {
            send(bytes, binding)
            return
        }
        input.becomeFirstResponder()
    }

    private func send(_ bytes: Data, _ binding: TerminalBinding) {
        guard binding == session.binding, session.state == .ready(.control) else { return }
        do {
            try session.send(bytes, for: binding)
        } catch TerminalError.inputQueueFull, TerminalError.inputTooLarge {
            if binding == session.binding {
                status.text = unsentMessage
                displayStatus(remoteStatus)
            }
        } catch {
            if binding == session.binding { status.text = "输入未发送，请检查连接或缩短粘贴内容" }
        }
    }

    func scroll(_ delta: Int32?) {
        guard let binding = session.binding else { return }
        do { try session.scroll(lines: delta, for: binding) }
        catch { status.text = "暂时无法滚动" }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard let binding = session.binding, case .ready = session.state,
              canvas.cellSize.width > 0, canvas.cellSize.height > 0 else { return }
        let columns = min(512, Int(canvas.bounds.width / canvas.cellSize.width))
        let lines = min(256, Int(canvas.bounds.height / canvas.cellSize.height))
        let next = CGSize(width: columns, height: lines)
        guard columns >= 2, lines >= 1, geometry != next else { return }
        do {
            try session.resize(columns: UInt32(columns), lines: UInt32(lines), for: binding)
            geometry = next
        } catch {
            if binding == session.binding { status.text = "无法同步终端尺寸" }
        }
    }

    /// Capture once per main-loop turn, even if the transport delivers many chunks.
    private func scheduleRedraw() {
        guard !redrawScheduled else { return }
        redrawScheduled = true
        DispatchQueue.main.async { [weak self] in self?.refresh() }
    }

    func refresh() {
        redrawScheduled = false
        guard let binding = session.binding, case .ready = session.state else { return }
        do {
            let scale = canvas.traitCollection.displayScale
            try session.setCellPixels(UInt32(min(127, max(1, (canvas.cellSize.width * scale).rounded()))),
                                      UInt32(min(255, max(1, (canvas.cellSize.height * scale).rounded()))),
                                      for: binding)
            let viewport = try session.frame(for: binding, dark: dark, previous: canvas.viewport)
            canvas.display(viewport)
#if KHOR_DEVICE_QA
            if DeviceQA.inputTiming.presented(binding) { DeviceQA.inputTimingChanged() }
#endif
            input.bracketedPaste = viewport.bracketedPaste
        } catch {
            canvas.clear()
            status.text = "终端画面暂不可用"
        }
    }
}
