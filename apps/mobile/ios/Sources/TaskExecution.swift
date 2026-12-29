import Foundation

/// These values identify the one operation which may be queried. They confer
/// no access. The path, route, input body and terminal bytes are not journaled.
struct RunAttempt: Codable, Equatable {
    let request: String
    let revision, operation: UInt64
}

struct TaskRoute: Codable, Equatable {
    struct Exit: Codable, Equatable {
        let node, resource, generation, target: String
    }
    let node, resource, generation: String
    let exit: Exit
}

struct TaskReceipt: Decodable, Equatable {
    let id, operation: String
    let revision: UInt64
    let phase: RunPhase
    let artifacts: Int
}

struct ExecutionPage: Decodable {
    let choices: [TaskRoute]
    let next: Int?
    let receipt: TaskReceipt?
}

struct ExecutionCommand: Encodable {
    struct Draft: Encodable {
        let task: TaskRef
        let revision: UInt64
        let origin: String
    }
    let kind: String
    var draft: Draft?
    var offset: Int?
    var attempt: RunAttempt?
    var task: TaskRef?
    var goal: String?
    var route: TaskRoute?
    var path: String?
}

extension TaskView {
    func canPrepare(on target: Selection) -> Bool {
        entry.createdHere == true && entry.attempt == nil && entry.matches(target)
            && target.write && revision == 1 && phase == .draft && latestRun == nil
            && !terminalDenied && binding != nil
    }

    var deliveryLabel: String? {
        guard let attempt = entry.attempt else { return nil }
        guard let receipt else {
            return "操作 " + String(attempt.operation) + " · 尚未确认接单，点此核实"
        }
        let reason = receipt.phase == .reconcile ? "\n执行结果尚未确认，不会自动重发请求。" : ""
        return "操作 " + receipt.operation + " · 第 " + String(receipt.revision)
            + " 版 · " + receipt.phase.label + " · 成果 " + String(receipt.artifacts)
            + "\n执行记录 " + receipt.id + reason
    }
}
