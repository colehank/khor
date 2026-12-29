// Metadata-only selection of windows belonging to an explicitly supplied QA PID.
// Run on the QA Mac: swift owned_window.swift PID
import Foundation
import CoreGraphics
let args = CommandLine.arguments
 guard args.count == 2, let pid = Int32(args[1]), pid > 0 else { fatalError("explicit owned PID required") }
let rows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let owned = rows.filter { ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid }
let result = owned.compactMap { row -> [String: Any]? in
    guard let id = row[kCGWindowNumber as String], let bounds = row[kCGWindowBounds as String] else { return nil }
    return ["window": id, "bounds": bounds, "layer": row[kCGWindowLayer as String] ?? -1]
}
let data = try JSONSerialization.data(withJSONObject: result, options: [.sortedKeys])
print(String(decoding: data, as: UTF8.self))
