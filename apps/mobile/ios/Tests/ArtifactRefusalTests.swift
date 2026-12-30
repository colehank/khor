#if KHOR_ARTIFACT_REFUSAL_TEST && KHOR_DETACHED_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
private func artifactWait(_ path: URL) async throws {
    for _ in 0..<400 {
        if FileManager.default.fileExists(atPath: path.path) { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

@MainActor
private func artifactIdle(_ page: TaskArtifacts) async throws {
    for _ in 0..<400 {
        if page.idle { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

/// Only the real Host supplies success/unknown/denied. Files are one-way
/// synchronization; this test, not the controller, evaluates the native page.
@MainActor
func runArtifactRefusal(_ page: TaskArtifacts, selection: Selection,
                        original: TaskView, docs: URL) async throws {
    // Exercise the production failure boundary, not a Python approximation.
    for code in [KHOR_TRANSPORT_UNAVAILABLE, KHOR_TRANSPORT_UNCONFIRMED,
                 KHOR_TRANSPORT_BUSY, KHOR_TRANSPORT_MALFORMED] {
        guard !TaskArtifacts.invalidatesArtifacts(TerminalError.rejected(code))
        else { throw TerminalError.invalidFrame }
    }
    guard !TaskArtifacts.invalidatesArtifacts(TerminalError.disconnected),
          !TaskArtifacts.invalidatesArtifacts(TerminalError.invalidFrame),
          TaskArtifacts.invalidatesArtifacts(TerminalError.staleBinding) else { throw TerminalError.invalidFrame }
    for code in [KHOR_TRANSPORT_REJECTED, KHOR_TRANSPORT_STALE,
                 KHOR_TRANSPORT_REVOKED, KHOR_TRANSPORT_STALE_TASK] {
        guard TaskArtifacts.invalidatesArtifacts(TerminalError.rejected(code))
        else { throw TerminalError.invalidFrame }
    }
    let rows = page.artifacts
    guard rows.count == 2, page.pending == nil, page.result == nil,
          page.navigationController?.topViewController === page else {
        throw TerminalError.staleBinding
    }
    let directory = TaskDirectory()
    let entries = try await directory.entries(for: selection)
    guard entries.count == 2, let other = entries.first(where: {
        $0.reference != original.entry.reference && $0.attempt == nil
    }) else { throw TerminalError.staleBinding }
    let unrelated = try await directory.inspect(selection, entry: other)
    guard unrelated.phase == .draft, unrelated.receipt == nil else { throw TerminalError.staleBinding }

    try Data().write(to: docs.appendingPathComponent("artifact-page-ready"), options: .atomic)
    try await artifactWait(docs.appendingPathComponent("artifact-exchange-unavailable"))
    page.refresh()
    try await artifactIdle(page)
    // The gateway is actually stopped. An exchange error must retain this
    // original page and cannot erase an independent Task or its local journal.
    guard page.artifacts == rows, page.pending == nil, page.result == nil,
          page.navigationController?.topViewController === page,
          try await directory.entries(for: selection) == entries else {
        throw TerminalError.staleBinding
    }
    try Data().write(to: docs.appendingPathComponent("artifact-exchange-retained"), options: .atomic)
    try await artifactWait(docs.appendingPathComponent("artifact-exchange-restored"))
    page.refresh()
    try await artifactIdle(page)
    guard page.artifacts == rows,
          try await directory.inspect(selection, entry: other) == unrelated else {
        throw TerminalError.staleBinding
    }
    try Data().write(to: docs.appendingPathComponent("artifact-refusal-ready"), options: .atomic)
    try await artifactWait(docs.appendingPathComponent("artifact-progress-denied"))
    page.refresh()
    try await artifactIdle(page)
    // Only the product catch clears this page after the actual refusal.
    // No local blanking by this test, no synthetic denial or replacement Task.
    guard page.artifacts.isEmpty, page.pending == nil, page.result == nil,
          page.navigationController?.topViewController === page,
          try await directory.entries(for: selection) == entries,
          try await directory.inspect(selection, entry: other) == unrelated else {
        throw TerminalError.staleBinding
    }
    try Data().write(to: docs.appendingPathComponent("artifact-refusal-cleared"), options: .atomic)
}
#endif
