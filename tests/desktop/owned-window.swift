// Only metadata for the explicitly supplied test process leaves this helper.
import Foundation
import CoreGraphics
let pid = Int32(CommandLine.arguments[1])!
let entries = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let owned = entries.filter { ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0 }
let main = owned.max { left, right in
    let a = left[kCGWindowBounds as String] as? [String: NSNumber] ?? [:]
    let b = right[kCGWindowBounds as String] as? [String: NSNumber] ?? [:]
    return (a["Width"]?.doubleValue ?? 0) * (a["Height"]?.doubleValue ?? 0) < (b["Width"]?.doubleValue ?? 0) * (b["Height"]?.doubleValue ?? 0)
}
guard let window = main, let id = window[kCGWindowNumber as String] as? NSNumber else { exit(3) }
let bounds = window[kCGWindowBounds as String] as? [String: NSNumber] ?? [:]
let data = try JSONSerialization.data(withJSONObject: ["pid": pid, "window_id": id, "width": bounds["Width"] ?? 0, "height": bounds["Height"] ?? 0])
print(String(data: data, encoding: .utf8)!)
