#if KHOR_DETACHED_TEST && targetEnvironment(simulator)
import UIKit

private struct Pin: Decodable {
    let nonce, phase: String
    let selection: Selection
    let route: TaskRoute
    var creator_target: CreatorTarget?
}

private struct Acceptance: Codable {
    let task: TaskRef
    let binding: TaskBinding
    let attempt: RunAttempt
    let run: String
}

@MainActor
private func waitUntil(_ ready: () -> Bool) async throws {
    for _ in 0..<800 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

/// Runs only on a new disposable simulator. The operator independently pins
/// the ephemeral actor, selected PTY, exact route and one-shot launch.
@MainActor
func runDetachedTests(_ list: TaskListController) async {
    let args = CommandLine.arguments
    guard args.count >= 3, args[args.count - 2] == "--detached-fixture" else { return }
    let docs = URL.documentsDirectory
    let result = docs.appendingPathComponent("detached-result")
    let acceptance = docs.appendingPathComponent("accepted.json")
    var step = "pin"
    do {
        let path = docs.appendingPathComponent("detached-once.json")
        let pin = try JSONDecoder().decode(Pin.self, from: Data(contentsOf: path))
        guard pin.nonce.count >= 32, pin.nonce == args.last,
              pin.selection.write, pin.selection.node == pin.route.node,
              pin.selection.actor != pin.selection.node,
              pin.route.resource == "mobile-run", pin.route.exit.resource == "lab-exit",
              pin.route.exit.target.hasPrefix("127.0.0.1:"),
              pin.selection.attachment == "mobile-view"
        else { throw TerminalError.staleBinding }
        try FileManager.default.removeItem(at: path)
        switch pin.phase {
        case "submit":
            step = "fresh"
            try await waitUntil { list.idle && list.targets == [pin.selection] }
            list.choose(pin.selection)
            try await waitUntil { list.idle }
            guard list.entries.isEmpty, !FileManager.default.fileExists(atPath: acceptance.path)
            else { throw TerminalError.staleBinding }
            #if KHOR_ARTIFACT_REFUSAL_TEST
            // A separate native-created no-Run Task must survive refusal of
            // the original artifact page. It starts no second HTTP operation.
            list.create("Unrelated synthetic task")
            try await waitUntil { list.idle }
            guard list.current?.entry.reference != nil, list.entries.count == 1
            else { throw TerminalError.staleBinding }
            #endif
            list.create("Check the isolated service")
            try await waitUntil { list.idle }
            step = "bound"
            list.bind()
            try await waitUntil { list.idle }
            guard let bound = list.current, let original = bound.binding, original.revision == 1,
                  original.generation == pin.selection.generation, original.session == pin.selection.session
            else { throw TerminalError.staleBinding }
            step = "authorized route"
            list.prepareDelivery()
            try await waitUntil { list.idle }
            guard list.choices == [pin.route] else { throw TerminalError.staleBinding }
            // A lifecycle event invalidates the old confirmation.
            list.active(false)
            list.active(true)
            try await waitUntil { list.idle }
            list.deliver(pin.route, path: "/detached")
            guard list.idle, list.current == bound, list.choices == nil else { throw TerminalError.staleBinding }
            step = "preview invalidated"
            list.prepareDelivery()
            try await waitUntil { list.idle }
            list.deliver(pin.route, path: "//different-target")
            guard list.idle, list.current == bound, list.choices == [pin.route] else {
                throw TerminalError.staleBinding
            }
            step = "acknowledge"
            list.deliver(pin.route, path: "/detached")
            try await waitUntil { list.idle }
            guard let updated = list.current, updated.entry.reference == original.task,
                  updated.revision == 2, updated.binding == nil,
                  let attempt = updated.entry.attempt, let receipt = updated.receipt,
                  receipt.phase == .pending || receipt.phase == .working
            else { throw TerminalError.staleBinding }
            list.bind()
            list.open()
            list.deliver(pin.route, path: "/detached")
            guard list.idle, list.terminal == nil, list.current == updated else { throw TerminalError.staleBinding }
            try JSONEncoder().encode(Acceptance(task: original.task, binding: original, attempt: attempt,
                                                run: receipt.id)).write(to: acceptance, options: .atomic)
        case "lookup", "lookup-interrupted", "creator", "creator-status", "creator-withdrawn", "artifact-refusal":
            let interrupted = pin.phase == "lookup-interrupted"
            step = "recover"
            let prior = try JSONDecoder().decode(Acceptance.self, from: Data(contentsOf: acceptance))
            try await waitUntil { list.idle }
            guard list.targets.isEmpty else { throw TerminalError.staleBinding }
            list.manageDevices()
            try await waitUntil { list.picker?.idle == true && list.picker?.loaded == true }
            guard let picker = list.picker, picker.actorID == pin.selection.actor else {
                throw TerminalError.staleBinding
            }
            step = "revoked terminal"
            picker.inspect(DeviceRoute(node: pin.selection.node, bind: pin.selection.bind, hint: pin.selection.hint))
            try await waitUntil { picker.idle }
            guard let catalog = picker.catalog, !catalog.resources.contains(where: { $0.kind == "session" })
            else { throw TerminalError.staleBinding }
            step = "local receipt journal"
            picker.loadDeliveries()
            try await waitUntil { picker.idle }
            let entry: TaskEntry
            #if KHOR_ARTIFACT_REFUSAL_TEST
            guard picker.deliveries?.count == 2,
                  let selected = picker.deliveries?.first(where: { $0.reference == prior.task }),
                  picker.delivery == nil, selected.attempt == prior.attempt else { throw TerminalError.staleBinding }
            entry = selected
            #else
            guard picker.deliveries?.count == 1, let selected = picker.deliveries?.first,
                  picker.delivery == nil, selected.attempt == prior.attempt, selected.reference == prior.task
            else { throw TerminalError.staleBinding }
            entry = selected
            #endif
            step = "live receipt"
            picker.checkDelivery(entry)
            try await waitUntil { picker.idle }
            guard let current = picker.delivery, current.binding == nil, current.revision == 2,
                  picker.shell == nil, list.terminal == nil,
                  current.entry == entry, current.phase == (interrupted ? .reconcile : .results),
                  current.receipt?.id == prior.run, current.receipt?.phase == (interrupted ? .reconcile : .completed),
                  current.receipt?.artifacts == (interrupted ? 0 : 2)
            else { throw TerminalError.staleBinding }
            if !interrupted {
                step = "original artifact page without terminal authority"
                let table = picker.tableView!
                var row: IndexPath?
                for section in 0..<picker.numberOfSections(in: table) {
                    for index in 0..<picker.tableView(table, numberOfRowsInSection: section) {
                        let path = IndexPath(row: index, section: section)
                        let cell = picker.tableView(table, cellForRowAt: path)
                        if let content = cell.contentConfiguration as? UIListContentConfiguration,
                           content.text == "查看原任务成果" { row = path }
                    }
                }
                guard let row else { throw TerminalError.staleBinding }
                picker.tableView(table, didSelectRowAt: row)
                try await waitUntil { picker.artifactPage?.idle == true
                    && picker.artifactPage?.artifacts.count == 2 }
                guard let page = picker.artifactPage, picker.delivery == current,
                      (pin.phase.hasPrefix("creator") || page.pending == nil && page.result == nil), picker.shell == nil,
                      page.artifacts.allSatisfy({ $0.run == prior.run && $0.reference.task == prior.task
                        && $0.task_revision == prior.attempt.revision && $0.byte_len > 0 })
                else { throw TerminalError.staleBinding }
                #if KHOR_CREATOR_TEST
                if pin.phase.hasPrefix("creator") {
                    try await runCreatorContinuation(page, phase: pin.phase, target: pin.creator_target,
                        current: current, docs: docs)
                    break
                }
                #endif
                #if KHOR_ARTIFACT_REFUSAL_TEST
                if pin.phase == "artifact-refusal" {
                    step = "artifact refusal"
                    try await runArtifactRefusal(page, selection: pin.selection, original: current, docs: docs)
                    break
                }
                #endif
                let rows = page.artifacts
                khor_transport_task_reset()
                page.refresh()
                page.setActive(false)
                try await Task.sleep(for: .milliseconds(500))
                guard page.artifacts == rows, page.pending == nil, picker.delivery == current,
                      list.terminal == nil else { throw TerminalError.staleBinding }
                picker.navigationController?.popViewController(animated: false)
            }
            step = "copy verified Run reference"
            picker.copyReference(current)
            try await waitUntil { picker.idle }
            guard let copied = UIPasteboard.general.string else { throw TerminalError.invalidFrame }
            let lines = copied.components(separatedBy: "\n")
            guard lines.count == 2, lines[1] == current.receipt?.id,
                  try JSONDecoder().decode(TaskRef.self, from: Data(lines[0].utf8)) == current.entry.reference,
                  let fields = try JSONSerialization.jsonObject(with: Data(lines[0].utf8)) as? [String: String],
                  Set(fields.keys) == Set(["node", "store", "task"])
            else { throw TerminalError.staleBinding }
            step = "retire pending reference verification"
            UIPasteboard.general.string = "synthetic-new-clipboard"
            picker.copyReference(current)
            // Invalidate the actual in-flight permission lookup before its
            // MainActor continuation can publish a historical reference.
            picker.setActive(false)
            try await Task.sleep(for: .milliseconds(500))
            guard UIPasteboard.general.string == "synthetic-new-clipboard", picker.delivery == nil
            else { throw TerminalError.staleBinding }
        default:
            throw TerminalError.staleBinding
        }
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        try? Data("FAIL \(step)".utf8).write(to: result, options: .atomic)
    }
}
#if KHOR_CREATOR_TEST
private struct CreatorEvidence: Codable {
    let task: TaskRef
    let run, manifest, request: String
    let artifact: CreatorArtifact.Reference
    let target: CreatorTarget
    let applicable: Bool
}

@MainActor
private func runCreatorContinuation(_ page: TaskArtifacts, phase: String, target: CreatorTarget?,
                                    current: TaskView, docs: URL) async throws {
    guard let target, target.node != current.entry.node, target.capability == "fixture_publish",
          !target.resource.isEmpty, !target.generation.isEmpty,
          let artifact = page.artifacts.first, artifact.kind == "http_response"
    else { throw TerminalError.staleBinding }
    page.syntheticTarget = target
    if phase == "creator" {
        guard page.pending == nil, page.result == nil else { throw TerminalError.staleBinding }
        page.tableView(page.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitUntil { page.presentedViewController is UIAlertController }
        // A native lifecycle transition must invalidate this exact consent.
        page.setActive(false)
        do {
            try page.acceptSyntheticConfirmation()
            throw TerminalError.invalidFrame
        } catch TerminalError.staleBinding {}
        page.setActive(true)
        try await waitUntil { page.idle }
        try await waitUntil { page.presentedViewController == nil }
        guard page.pending == nil, page.result == nil else { throw TerminalError.staleBinding }
        page.tableView(page.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitUntil { page.presentedViewController is UIAlertController }
        try page.acceptSyntheticConfirmation()
        try await waitUntil { page.idle }
    }
    guard let pending = page.pending, let status = page.result?.manifest,
          pending.original.task == current.entry.reference, pending.original.run == current.receipt?.id,
          pending.original.attempt == current.entry.attempt, pending.artifact == artifact.reference,
          pending.input_version == artifact.input_version, pending.target == target,
          status.manifest.binding.task == pending.original.task,
          status.manifest.binding.artifact == pending.artifact,
          status.manifest.binding.revision == pending.original.attempt.revision,
          status.manifest.binding.input_version == pending.input_version,
          status.manifest.binding.target == target,
          status.applicable == (phase != "creator-withdrawn")
    else { throw TerminalError.staleBinding }
    let evidence = CreatorEvidence(task: pending.original.task, run: pending.original.run,
        manifest: status.manifest.id, request: pending.request, artifact: pending.artifact,
        target: pending.target, applicable: status.applicable)
    let path = docs.appendingPathComponent("creator-accepted.json")
    if phase != "creator" {
        let prior = try JSONDecoder().decode(CreatorEvidence.self, from: Data(contentsOf: path))
        guard prior.task == evidence.task, prior.run == evidence.run, prior.manifest == evidence.manifest,
              prior.request == evidence.request, prior.artifact == evidence.artifact, prior.target == evidence.target
        else { throw TerminalError.staleBinding }
    }
    try JSONEncoder().encode(evidence).write(to: path, options: [.atomic, .completeFileProtection])
}
#endif
#endif
