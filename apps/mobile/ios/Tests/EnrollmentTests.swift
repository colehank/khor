#if KHOR_ENROLL_TEST && targetEnvironment(simulator)
import UIKit

@MainActor
private func waitFor(_ ready: () -> Bool) async throws {
    for _ in 0..<500 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw TerminalError.disconnected
}

/// Simulator-only. A new app, one test device, no imported selection, no
/// personal store. The harness supplies public addressing information only.
@MainActor
func runEnrollmentTests(_ list: TaskListController) async {
    let args = CommandLine.arguments
    guard args.count >= 3, args[args.count - 2] == "--enroll-fixture" else { return }
    let root = URL.documentsDirectory
    let result = root.appendingPathComponent("enrollment-result")
    var step = "clean installation"
    do {
        let setup = root.appendingPathComponent("lab-once")
        guard try String(contentsOf: setup, encoding: .utf8) == args.last,
              !FileManager.default.fileExists(atPath: URL.applicationSupportDirectory
                .appendingPathComponent("device").path) else { throw TerminalError.staleBinding }
        try FileManager.default.removeItem(at: setup)
        #if KHOR_ENROLL_RELAY_LAB
        // Pin independently supplied lab identity and origin before disclosing
        // even the ephemeral actor to the isolated test controller.
        let pin = root.appendingPathComponent("expected-relay.json")
        let expected = try JSONDecoder().decode(DeviceRoute.self, from: Data(contentsOf: pin))
        try FileManager.default.removeItem(at: pin)
        guard let origin = expected.publicRelay,
              DeviceRoute.publicRoute(node: expected.node, origin: origin) == expected else {
            throw TerminalError.staleBinding
        }
        #endif
        try await waitFor { list.idle }
        guard list.targets.isEmpty else { throw TerminalError.staleBinding }
        step = "create public identity"
        list.manageDevices()
        try await waitFor {
            list.picker?.viewIfLoaded?.window?.isKeyWindow == true && list.picker?.transitionCoordinator == nil &&
                list.picker?.idle == true && list.picker?.loaded == true
        }
        guard let picker = list.picker, picker.actorID == nil else { throw TerminalError.staleBinding }
        picker.loadIdentity(create: true)
        try await waitFor { picker.idle }
        guard let actor = picker.actorID, picker.peers.isEmpty else { throw TerminalError.staleBinding }
        try Data(actor.utf8).write(to: root.appendingPathComponent("actor"), options: .atomic)
        let path = root.appendingPathComponent("peer.json")
        try await waitFor { FileManager.default.fileExists(atPath: path.path) }
        let route = try JSONDecoder().decode(DeviceRoute.self, from: Data(contentsOf: path))
        #if KHOR_ENROLL_RELAY_LAB
        guard route == expected, !FileManager.default.fileExists(atPath: URL.applicationSupportDirectory
            .appendingPathComponent("device/network.json").path) else { throw TerminalError.staleBinding }
        #else
        guard route.bind == "127.0.0.1:0", route.hint.hasPrefix("127.0.0.1:"), route.publicRelay == nil else {
            throw TerminalError.staleBinding
        }
        #endif
        step = "interrupted preview"
        picker.preview(route)
        try await waitFor { picker.idle }
        guard let former = picker.pending, picker.peers.isEmpty else { throw TerminalError.staleBinding }
        list.active(false)
        list.active(true)
        try await waitFor { picker.idle }
        guard picker.pending == nil, picker.peers.isEmpty else { throw TerminalError.staleBinding }
        step = "verify and confirm"
        picker.preview(route)
        try await waitFor { picker.idle }
        picker.confirm(former.value.proposal)
        guard let current = picker.pending, picker.peers.isEmpty,
              current.value.proposal != former.value.proposal else { throw TerminalError.staleBinding }
        picker.confirm(current.value.proposal)
        try await waitFor { picker.idle }
        guard picker.peers == [route.node], picker.catalog == nil else { throw TerminalError.staleBinding }
        step = "configured locators are not direct mode"
        guard DevicePicker.explicitMode(for: DeviceRoute(node: route.node, bind: "native-auto", hint: "native-auto")) == nil,
              DevicePicker.explicitMode(for: DeviceRoute(node: route.node, bind: "relay", hint: "relay")) == nil,
              DevicePicker.explicitMode(for: route) == (route.publicRelay == nil ? .direct : .relay)
        else { throw TerminalError.invalidFrame }
        step = "failed approvals cannot replace confirmed route"
        // An intentionally invalid local address never contacts an external
        // endpoint. Opening this real inbox must not remember an unchecked hint.
        picker.approvals(DeviceRoute(node: route.node, bind: "invalid", hint: "invalid"))
        try await waitFor { picker.inbox?.viewIfLoaded?.window?.isKeyWindow == true
            && picker.inbox?.transitionCoordinator == nil && picker.inbox?.idle == true }
        guard picker.inbox?.entry == nil, picker.inbox?.actionable == false else { throw TerminalError.invalidFrame }
        picker.navigationController?.popViewController(animated: false)
        try await waitFor { picker.navigationController?.topViewController === picker }
        step = "confirmed route remains editable"
        // The actual paired-device row must reuse only the route just confirmed
        // in this Picker. It still opens editable fields, not an auto-connect.
        picker.tableView(picker.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitFor { picker.presentedViewController is UIAlertController
            && picker.presentedViewController?.transitionCoordinator == nil }
        guard let dialog = picker.presentedViewController as? UIAlertController,
              dialog.title == "访问已配对设备", let fields = dialog.textFields,
              fields.first?.text == route.node,
              fields.count == (route.publicRelay == nil ? 3 : 2),
              fields[1].isEnabled, dialog.actions.contains(where: { $0.title == "取消" })
        else { throw TerminalError.invalidFrame }
        if let origin = route.publicRelay {
            guard fields[1].text == origin else { throw TerminalError.invalidFrame }
        } else {
            guard fields[1].text == route.bind, fields[2].text == route.hint,
                  fields[2].isEnabled else { throw TerminalError.invalidFrame }
        }
        guard dialog.actions.contains(where: { $0.title == "更换连接方式" }) else { throw TerminalError.invalidFrame }
        dialog.dismiss(animated: false)
        guard picker.catalog == nil else { throw TerminalError.invalidFrame }
        step = "explicit mode never falls back"
        // Invoke the production mode chooser's selected-mode action. No new
        // request is submitted by opening or cancelling these editable fields.
        picker.editConnection(route.node, mode: route.publicRelay == nil ? .relay : .direct)
        try await waitFor { picker.presentedViewController is UIAlertController
            && picker.presentedViewController?.transitionCoordinator == nil }
        guard let changed = picker.presentedViewController as? UIAlertController,
              changed.title == "访问已配对设备", let changedFields = changed.textFields,
              changedFields.dropFirst().allSatisfy({ ($0.text ?? "").isEmpty }) else { throw TerminalError.invalidFrame }
        changed.dismiss(animated: false)
        picker.tableView(picker.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitFor { picker.presentedViewController is UIAlertController
            && picker.presentedViewController?.transitionCoordinator == nil }
        guard let noFallback = picker.presentedViewController as? UIAlertController,
              noFallback.title == "选择连接方式", picker.catalog == nil else { throw TerminalError.invalidFrame }
        noFallback.dismiss(animated: false)
        step = "configured success is not an explicit default"
        picker.inspect(route, mode: .configured)
        try await waitFor { picker.idle }
        guard picker.catalog?.resources.isEmpty == true else { throw TerminalError.invalidFrame }
        picker.tableView(picker.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitFor { picker.presentedViewController is UIAlertController
            && picker.presentedViewController?.transitionCoordinator == nil }
        guard let configured = picker.presentedViewController as? UIAlertController,
              configured.title == "选择连接方式" else { throw TerminalError.invalidFrame }
        configured.dismiss(animated: false)
        step = "pairing without grants"
        picker.inspect(route)
        try await waitFor { picker.idle }
        guard picker.catalog?.resources.isEmpty == true, picker.shell == nil else { throw TerminalError.staleBinding }
        try Data().write(to: root.appendingPathComponent("grant"), options: .atomic)
        try await waitFor { FileManager.default.fileExists(atPath: root.appendingPathComponent("granted").path) }
        step = "live directory"
        picker.inspect(route)
        try await waitFor { picker.idle }
        guard let catalog = picker.catalog, let writer = catalog.resources.first(where: { $0.capability == "input" }),
              let observer = catalog.resources.first(where: { $0.capability == "view" }),
              let file = catalog.resources.first(where: { $0.kind == "file" }),
              writer.selectable, observer.selectable, file.selectable, picker.shell == nil, picker.document == nil
        else { throw TerminalError.staleBinding }
        step = "explicit relay envelope"
        guard let relay = DeviceRoute.publicRoute(node: route.node, origin: "https://relay.example"),
              DeviceRoute.publicRoute(node: route.node, origin: "http://relay.example") == nil,
              DeviceRoute.publicRoute(node: route.node, origin: "https://relay.example/?token=hidden") == nil
        else { throw TerminalError.staleBinding }
        let choice = try DeviceCatalog(route: relay, resources: catalog.resources, sourcesConfirmed: true)
            .choose(actor: actor, session: writer, file: file)
        let encoded = try JSONEncoder().encode(Launch(choice))
        guard let launch = try JSONSerialization.jsonObject(with: encoded) as? [String: Any],
              launch["public_relay"] as? String == relay.publicRelay,
              let selectedRoute = launch["selection"] as? [String: Any],
              selectedRoute["publicRelay"] == nil, selectedRoute["public_relay"] == nil,
              selectedRoute["bind"] as? String == "relay", selectedRoute["hint"] as? String == "relay",
              try JSONDecoder().decode(Selection.self, from: JSONEncoder().encode(choice)).publicRelay == nil
        else { throw TerminalError.staleBinding }
        step = "explicit native auto envelope"
        guard let native = DeviceRoute.publicRoute(node: route.node, origin: "https://relay.example", automatic: true),
              native.bind == "native-auto", native.hint == "native-auto",
              native.publicRelayMode == .nativeAutoDirectRelay, native != relay,
              DeviceRoute.publicRoute(node: route.node, origin: "http://relay.example", automatic: true) == nil
        else { throw TerminalError.staleBinding }
        let nativeChoice = try DeviceCatalog(route: native, resources: catalog.resources, sourcesConfirmed: true)
            .choose(actor: actor, session: writer, file: file)
        guard let nativeLaunch = try JSONSerialization.jsonObject(with: JSONEncoder().encode(Launch(nativeChoice))) as? [String: Any],
              nativeLaunch["public_relay_mode"] as? String == "native_auto_direct_relay",
              nativeLaunch["public_relay"] as? String == native.publicRelay,
              launch["public_relay_mode"] == nil,
              let nativeSelection = nativeLaunch["selection"] as? [String: Any],
              nativeSelection["publicRelayMode"] == nil, nativeSelection["public_relay_mode"] == nil,
              nativeSelection["bind"] as? String == "native-auto", nativeSelection["hint"] as? String == "native-auto"
        else { throw TerminalError.staleBinding }
        // A serialized invitation/locator must not carry the local network choice.
        var imported = nativeSelection
        imported["publicRelay"] = "https://relay.example"
        imported["publicRelayMode"] = "native_auto_direct_relay"
        imported["public_relay_mode"] = "native_auto_direct_relay"
        let decoded = try JSONDecoder().decode(Selection.self, from: JSONSerialization.data(withJSONObject: imported))
        guard decoded.publicRelay == nil, decoded.publicRelayMode == nil,
              try JSONDecoder().decode(DeviceRoute.self, from: JSONEncoder().encode(native)).publicRelayMode == nil
        else { throw TerminalError.staleBinding }
        picker.pick(observer)
        picker.pick(writer)
        picker.pick(file)
        picker.pick(file)
        guard picker.shell == writer, picker.document == nil else { throw TerminalError.staleBinding }
        picker.pick(file)
        picker.view.layoutIfNeeded()
        try Data().write(to: root.appendingPathComponent("picker.ready"), options: .atomic)
        try await waitFor { FileManager.default.fileExists(atPath: root.appendingPathComponent("captured").path) }
        picker.useSelection()
        try await waitFor { list.picker == nil && list.idle }
        guard let selected = list.targets.first, selected.actor == actor, selected.node == route.node,
              selected.session == writer.resource, selected.generation == writer.generation,
              selected.publicRelay == route.publicRelay,
              selected.write, selected.file?.resource == file.resource else { throw TerminalError.staleBinding }
        step = "task"
        list.create("核实设备配对")
        try await waitFor { list.idle }
        guard list.current?.revision == 1 else { throw TerminalError.staleBinding }
        list.bind()
        try await waitFor { list.idle }
        guard list.current?.binding?.session == writer.resource else { throw TerminalError.staleBinding }
        step = "open"
        list.open()
        try await waitFor {
            list.terminal?.session.state == .ready(.control) && list.terminal?.transitionCoordinator == nil
        }
        step = "file"
        list.readFile()
        try await waitFor {
            list.preview?.text.text == "Khor enrolled preview\n" && list.preview?.transitionCoordinator == nil
        }
        step = "withdraw"
        try Data().write(to: root.appendingPathComponent("withdraw"), options: .atomic)
        try await waitFor { list.link?.status == .revoked }
        guard list.preview == nil, list.terminal?.session.binding == nil else { throw TerminalError.staleBinding }
        try await waitFor { list.terminal?.presentedViewController == nil }
        list.navigationController?.popViewController(animated: false)
        try await waitFor { list.terminal == nil }
        step = "task without terminal authority"
        guard let saved = list.entries.first else { throw TerminalError.staleBinding }
        list.inspect(saved)
        try await waitFor { list.idle }
        guard list.current?.terminalDenied == true, list.current?.binding == nil,
              list.current?.phase == .draft, list.current?.latestRun == nil else { throw TerminalError.staleBinding }
        list.bind()
        list.open()
        guard list.idle, list.terminal == nil else { throw TerminalError.staleBinding }
        step = "revisit visible"
        list.manageDevices()
        try await waitFor {
            list.picker?.viewIfLoaded?.window?.isKeyWindow == true && list.picker?.transitionCoordinator == nil &&
                list.picker?.idle == true && list.picker?.loaded == true
        }
        step = "revisit identity"
        guard let next = list.picker, next.actorID == actor, next.peers == [route.node]
        else { throw TerminalError.staleBinding }
        step = "fresh picker has no stale route"
        next.tableView(next.tableView, didSelectRowAt: IndexPath(row: 0, section: 1))
        try await waitFor { next.presentedViewController is UIAlertController
            && next.presentedViewController?.transitionCoordinator == nil }
        guard let fresh = next.presentedViewController as? UIAlertController,
              fresh.title == "选择连接方式" else { throw TerminalError.invalidFrame }
        fresh.dismiss(animated: false)
        step = "revisit inspect"
        next.inspect(route)
        try await waitFor { next.idle }
        guard let latest = next.catalog else { throw TerminalError.disconnected }
        step = "revisit revoked terminal"
        guard !latest.resources.contains(where: { $0.kind == "session" })
        else { throw TerminalError.staleBinding }
        step = "remove"
        next.remove(route.node)
        try await waitFor { next.idle }
        guard next.peers.isEmpty, next.catalog == nil, list.targets.isEmpty,
              list.current == nil, list.entries.isEmpty else { throw TerminalError.staleBinding }
        try Data("PASS".utf8).write(to: result, options: .atomic)
    } catch {
        try? Data(("FAIL " + step).utf8).write(to: result, options: .atomic)
    }
}
#endif
