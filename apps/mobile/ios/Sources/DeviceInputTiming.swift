#if KHOR_DEVICE_QA
import Foundation

/// Scalars only, one process monotonic clock. Never inspects input/output Data.
/// A frame after remote bytes is a candidate observation, NOT causal key echo.
@MainActor
final class DeviceInputTiming {
    struct Commit { let began, admitted: UInt64 }
    enum State: String, Codable, Sendable { case waiting, confirmed, unknown, interrupted }
    struct Row: Codable, Sendable {
        let commits: Int
        let commit_first_us, commit_last_us, enqueue_first_us, enqueue_last_us, pump_begin_us: UInt64
        var input_return_us: UInt64?
        var confirmed_us: UInt64?
        var read_begin_us: UInt64?
        var read_end_us: UInt64?
        var vt_feed_us: UInt64?
        var frame_applied_us: UInt64?
        var shared_read_batches = 0
        var state = State.waiting
    }
    struct Snapshot: Encodable, Sendable {
        let clock = "process_monotonic_relative_us"
        let output_causality = "unproven"
        let presentation = "main_thread_vt_frame_not_pixels"
        let rows: [Row]
        let evicted, unobserved_commits, rejected_commits, discarded_commits, interrupted_presentations: UInt64
    }
    struct ReadTicket { fileprivate let binding: TerminalBinding; fileprivate let batches: [UUID]; fileprivate let began: UInt64 }
    private struct Entry { let batch: UUID; let binding: TerminalBinding; var row: Row }
    private let clock: @MainActor () -> UInt64
    private var entries: [Entry] = []
    private var currentCommit: UInt64?
    private var accepted = false
    private var pending: ReadTicket?
    private var evicted: UInt64 = 0
    private var unobserved: UInt64 = 0
    private var rejected: UInt64 = 0
    private var discarded: UInt64 = 0
    private var interrupted: UInt64 = 0
    init(clock: @escaping @MainActor () -> UInt64) { self.clock = clock }
    private func increment(_ value: inout UInt64) { if value != UInt64.max { value += 1 } }

    /// Called synchronously at the actual UIKit commit callback boundary.
    func committed(_ action: () -> Void) {
        let previous = currentCommit, priorAccepted = accepted
        currentCommit = clock(); accepted = false
        defer {
            if !accepted { increment(&rejected) }
            currentCommit = previous; accepted = priorAccepted
        }
        action()
    }
    func admitted() -> Commit? {
        guard let began = currentCommit else { increment(&unobserved); return nil }
        accepted = true
        return Commit(began: began, admitted: clock())
    }
    func discardedCommits(_ count: Int) {
        for _ in 0..<count { increment(&discarded) }
    }
    func dispatch(_ commits: [Commit], batch: UUID, binding: TerminalBinding) {
        guard let first = commits.first, let last = commits.last else { return }
        if entries.count == 48 { entries.removeFirst(); increment(&evicted) }
        entries.append(Entry(batch: batch, binding: binding,
            row: Row(commits: commits.count, commit_first_us: first.began, commit_last_us: last.began,
                     enqueue_first_us: first.admitted, enqueue_last_us: last.admitted, pump_begin_us: clock())))
    }
    private func change(_ batch: UUID, _ action: (inout Row) -> Void) {
        if let index = entries.firstIndex(where: { $0.batch == batch }) { action(&entries[index].row) }
    }
    func returned(_ batch: UUID) {
        let now = clock(); change(batch) { if $0.input_return_us == nil { $0.input_return_us = now } }
    }
    func confirmed(_ batch: UUID) {
        let now = clock(); change(batch) {
            guard $0.state != .interrupted else { return }
            if $0.confirmed_us == nil { $0.confirmed_us = now }; $0.state = .confirmed
        }
    }
    func unknown(_ batch: UUID) {
        change(batch) { if $0.state != .interrupted { $0.state = .unknown } }
    }
    func readBegan(_ binding: TerminalBinding) -> ReadTicket {
        ReadTicket(binding: binding, batches: entries.filter {
            $0.binding == binding && $0.row.read_begin_us == nil && $0.row.state != .interrupted
        }.map(\.batch), began: clock())
    }
    /// Only after validation and actual VT feed of nonempty fresh remote bytes.
    func fed(_ ticket: ReadTicket, readEnded: UInt64) {
        let now = clock()
        let live = entries.filter { ticket.batches.contains($0.batch) && $0.binding == ticket.binding && $0.row.state != .interrupted }.map(\.batch)
        guard !live.isEmpty else { return }
        if pending != nil { increment(&interrupted) }
        for batch in live {
            change(batch) {
                $0.read_begin_us = ticket.began; $0.read_end_us = readEnded
                $0.vt_feed_us = now; $0.shared_read_batches = live.count
            }
        }
        pending = ReadTicket(binding: ticket.binding, batches: live, began: now)
    }
    /// Called after frame() + canvas.display() on MainActor, not draw/pixels.
    func presented(_ binding: TerminalBinding) -> Bool {
        guard let ticket = pending, ticket.binding == binding else { return false }
        pending = nil
        let now = clock()
        for batch in ticket.batches { change(batch) { if $0.state != .interrupted { $0.frame_applied_us = now } } }
        return true
    }
    func localViewportChange(_ binding: TerminalBinding) {
        if pending?.binding == binding { pending = nil; increment(&interrupted) }
    }
    func interrupt(_ binding: TerminalBinding) {
        localViewportChange(binding)
        for index in entries.indices where entries[index].binding == binding && entries[index].row.frame_applied_us == nil {
            entries[index].row.state = .interrupted
        }
    }
    func snapshot() -> Snapshot {
        Snapshot(rows: entries.map(\.row), evicted: evicted, unobserved_commits: unobserved,
                 rejected_commits: rejected, discarded_commits: discarded, interrupted_presentations: interrupted)
    }
#if KHOR_REMOTE_TEST && targetEnvironment(simulator)
    static func checkBoundaries() throws {
        var now: UInt64 = 1
        let timing = DeviceInputTiming(clock: { now })
        let original = TerminalBinding(authority: 1), other = TerminalBinding(authority: 1)
        let batch = UUID()
        if let _ = timing.admitted() { throw TerminalError.invalidFrame }
        timing.committed {
            now = 2
            guard let commit = timing.admitted() else { return }
            now = 3; timing.dispatch([commit], batch: batch, binding: original)
        }
        now = 4; timing.returned(batch)
        now = 5; timing.confirmed(batch)
        now = 6; let empty = timing.readBegan(original)
        // Empty/failed Reads never call fed; an unrelated refresh is no sample.
        _ = timing.presented(original)
        guard timing.snapshot().rows.first?.frame_applied_us == nil else { throw TerminalError.invalidFrame }
        now = 7; timing.fed(empty, readEnded: 7)
        _ = timing.presented(other)
        guard timing.snapshot().rows.first?.frame_applied_us == nil else { throw TerminalError.invalidFrame }
        now = 8; timing.presented(original)
        guard let row = timing.snapshot().rows.first, row.commit_first_us == 1,
              row.enqueue_first_us == 2, row.pump_begin_us == 3, row.input_return_us == 4,
              row.confirmed_us == 5, row.read_begin_us == 6, row.read_end_us == 7,
              row.vt_feed_us == 7, row.frame_applied_us == 8 else { throw TerminalError.invalidFrame }
        now = 9; timing.presented(original)
        guard timing.snapshot().rows.first?.frame_applied_us == 8 else { throw TerminalError.invalidFrame }
        let interrupted = DeviceInputTiming(clock: { now })
        let first = UUID(), second = UUID()
        for id in [first, second] {
            interrupted.committed {
                if let commit = interrupted.admitted() { interrupted.dispatch([commit], batch: id, binding: original) }
            }
        }
        let read = interrupted.readBegan(original)
        interrupted.fed(read, readEnded: now)
        interrupted.localViewportChange(original)
        _ = interrupted.presented(original)
        guard interrupted.snapshot().rows.allSatisfy({ $0.frame_applied_us == nil && $0.shared_read_batches == 2 }),
              interrupted.snapshot().interrupted_presentations == 1 else { throw TerminalError.invalidFrame }
        interrupted.interrupt(original)
        interrupted.confirmed(first)
        guard interrupted.snapshot().rows.allSatisfy({ $0.state == .interrupted && $0.confirmed_us == nil })
        else { throw TerminalError.invalidFrame }
        let capped = DeviceInputTiming(clock: { now })
        for _ in 0..<49 {
            capped.committed {
                if let commit = capped.admitted() { capped.dispatch([commit], batch: UUID(), binding: original) }
            }
        }
        guard capped.snapshot().rows.count == 48, capped.snapshot().evicted == 1 else { throw TerminalError.invalidFrame }
    }
#endif

}
#endif
