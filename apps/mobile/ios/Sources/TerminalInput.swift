import UIKit

/// UIKit manages marked text, selection and composition. Emit only commits.
final class TerminalInput: UITextView, UITextViewDelegate {
    private var binding: TerminalBinding?
    private var resetting = false
    var onCommit: ((TerminalBinding, Data) -> Void)?
    var bracketedPaste = false

    override init(frame: CGRect, textContainer: NSTextContainer?) {
        super.init(frame: frame, textContainer: textContainer)
        delegate = self
        accessibilityLabel = "终端输入"
        autocorrectionType = .no
        autocapitalizationType = .none
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        spellCheckingType = .no
        writingToolsBehavior = .none
        isEditable = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    func reset(for fresh: TerminalBinding?, preservingTerminalMode: Bool = false) {
        let retainedPaste = preservingTerminalMode && fresh != nil && binding == fresh && bracketedPaste
        binding = nil
        resetting = true
        resignFirstResponder()
        super.unmarkText()
        text = ""
        undoManager?.removeAllActions(withTarget: self)
        isEditable = fresh != nil
        bracketedPaste = retainedPaste
        binding = fresh
        resetting = false
    }

    func textViewDidChange(_ textView: UITextView) { flushCommit() }

    override func unmarkText() {
        super.unmarkText()
        flushCommit()
    }

    override func deleteBackward() {
        if text.isEmpty && markedTextRange == nil {
            if let binding { emit(binding, Data([0x7f])) }
        } else {
            super.deleteBackward()
        }
    }

    override func paste(_ sender: Any?) {
        guard let binding, markedTextRange == nil, let value = UIPasteboard.general.string else { return }
        let payload = bracketedPaste ? "\u{1b}[200~" + value + "\u{1b}[201~" : value
        emit(binding, Data(payload.utf8))
    }

    private func emit(_ binding: TerminalBinding, _ bytes: Data) {
#if KHOR_DEVICE_QA
        DeviceQA.inputTiming.committed { onCommit?(binding, bytes) }
#else
        onCommit?(binding, bytes)
#endif
    }

    private func flushCommit() {
        guard !resetting, let binding, markedTextRange == nil, !text.isEmpty else { return }
        let committed = text.replacingOccurrences(of: "\n", with: "\r")
        resetting = true
        text = ""
        resetting = false
        emit(binding, Data(committed.utf8))
    }
}
