"""Exercise only the disposable Android UI variant. No app storage access."""
import os
import json
from pathlib import Path
import re
import sys
import subprocess
import shlex
import tempfile
import time
import xml.etree.ElementTree as ET

sys.dont_write_bytecode = True
from hosted import require_hosted
from preview_expiry import TTL_MS, classify, grant_deadline
from remote import adb, devices, run
from reference_check import COPY, COPIED, FAILED, source_ready, copy_result, target_field, validate_reference, unchanged_sentinel

PACKAGE = "dev.khor.rebuild.mobile.smoke"
ACTIVITY = "dev.khor.rebuild.terminal.WorkbenchActivity"
TREE = "/data/local/tmp/khor-mobile-test.xml"
stage = "initial"


def mark(name):
    global stage
    stage = name
    print("Android UI:", stage, flush=True)


class HierarchyObservationFailure(RuntimeError):
    """Fixed operation category only; never include command output or UI XML."""


def snapshot():
    operation = "hierarchy-dump"
    try:
        adb("shell", "uiautomator", "dump", TREE)
        operation = "hierarchy-read"
        raw = adb("exec-out", "cat", TREE)
        operation = "hierarchy-parse"
        document = ET.fromstring(raw)
        return [node.attrib for node in document.iter("node") if node.get("package") == PACKAGE]
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired, ET.ParseError):
        raise HierarchyObservationFailure(operation) from None
    finally:
        active_failure = sys.exc_info()[0] is not None
        try:
            adb("shell", "rm", "-f", TREE)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            if not active_failure:
                raise HierarchyObservationFailure("hierarchy-cleanup") from None


def edits(rows):
    return [row for row in rows if row["class"] == "android.widget.EditText"]


def keyboard_visible():
    # The AVD may have a hardware keyboard configured. Never send BACK to
    # dismiss a form if there isn't a software keyboard in front of it.
    state = adb("shell", "dumpsys", "input_method", check=False)
    return bool(re.search(r"\bmInputShown=true\b", state))


def diagnostic(rows):
    # No raw hierarchy, device address, typed value, selection or logs.
    known = {
        "选择连接方式": "route-picker", "配对执行设备": "form",
        "请核对执行设备 ID": "bad-id", "请核对连接地址": "bad-socket",
        "请核对 HTTPS 中继地址": "bad-origin", "正在核对设备身份": "dialing",
        "暂时无法核实，已保留当前页面": "unavailable",
        "网络暂时不可用，恢复后会重新核实": "offline",
        "授权或任务版本已变化，请重新核实": "forbidden-or-stale",
        "本次验证已失效": "expired", "确认配对": "verified", "正在配对": "pairing",
        "添加执行设备": "device-list", "移除配对": "paired",
        "无法验证设备，请核对设备 ID、地址和配对状态": "candidate-refused",
        "连接已变化，请重新核对设备": "network-changed",
        "连接繁忙，请稍后重新验证": "busy",
        "暂时联系不到执行设备，请核对网络和地址": "contact-failed",
        "暂无可用资源": "no-grants", "正在读取授权": "checking-grants",
        "绑定终端需要控制权限": "read-only", "终端授权已失效": "revoked",
        "打开终端": "bound", "终端和文件": "catalog", "继续": "continue",
        "创建结果待核实，请打开刚才的任务查询": "check-receipt",
        COPIED: "copy-confirmed", FAILED: "copy-failed",
        "正在创建任务": "task-creating", "正在核实任务引用": "copy-checking",
    }
    flags = sorted({known[r["text"]] for r in rows if r["text"] in known})
    windows = adb("shell", "dumpsys", "window", check=False).splitlines()
    fields = edits(rows)
    print("Android UI summary:", dict(
        owns_focus=any("mCurrentFocus=" in row and PACKAGE in row for row in windows),
        keyboard=keyboard_visible(), app_controls=len(rows),
        focused_fields=[i for i, r in enumerate(fields) if r["focused"] == "true"],
        input_sizes=[len(r["text"]) for r in fields],
        clickable=sum(r["clickable"] == "true" for r in rows), flags=flags,
    ), flush=True)


def visible(predicate):
    until = time.monotonic() + 20
    while time.monotonic() < until:
        rows = snapshot()
        result = [row for row in rows if predicate(row)]
        if result:
            return result
        time.sleep(0.15)
    diagnostic(rows)
    raise RuntimeError("expected UI control missing")


def tap(item):
    l, t, r, b = (int(x) for x in re.findall("[0-9]+", item["bounds"]))
    assert l < r and t < b
    adb("shell", "input", "tap", str((l + r) // 2), str((t + b) // 2))


def press(label):
    tap(visible(lambda node: node["text"] == label and node["clickable"] == "true")[0])


def text(value):
    assert re.fullmatch("[a-z0-9.:%-]+", value)
    adb("shell", "input", "text", value)


def enter(form, fields):
    # The AVD soft keyboard can move a dialog between taps. Find fields by
    # their actual labels, wait for focus and verify every character delivered
    # before the one submit. Never log the typed inputs.
    for index, (label, value) in enumerate(fields):
        def match(node):
            return node["class"] == "android.widget.EditText" and node["content-desc"] == label
        mark(f"{form}-field-{index}")
        item = visible(match)[0]
        if item["focused"] != "true":
            tap(item)
            visible(lambda n: match(n) and n["focused"] == "true")
        mark(f"{form}-input-{index}")
        text(value)
        visible(lambda n: match(n) and n["text"] == value)
        if keyboard_visible():
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
            visible(lambda n: match(n) and n["text"] == value)
    mark(f"{form}-submit")
    press("继续")


def reference_state(predicate):
    # The same existing UI observation budget; never repeats an action.
    until = time.monotonic() + 20
    while time.monotonic() < until:
        rows = snapshot()
        if predicate(rows):
            return rows
        time.sleep(0.15)
    diagnostic(rows)
    raise RuntimeError("reference UI stage not reached")


def copy_reference(name):
    mark(name + "-source")
    rows = reference_state(source_ready)
    if copy_result(rows) == "copied":
        # A fresh read-only rendering removes the previous acknowledgment.
        # This is not another Copy attempt and does not replace its pending timer.
        mark(name + "-clear-old-ack")
        press("刷新任务")
        reference_state(lambda rows: source_ready(rows) and copy_result(rows) != "copied")
    mark(name + "-tap")
    press(COPY)
    mark(name + "-await-ack")
    rows = reference_state(lambda rows: copy_result(rows) in ("copied", "failed"))
    assert copy_result(rows) == "copied", "reference copy was not confirmed"
    mark(name + "-acknowledged")


def open_paste_form(name):
    mark(name + "-leave-source")
    if keyboard_visible():
        adb("shell", "input", "keyevent", "KEYCODE_BACK")
        reference_state(source_ready)
    adb("shell", "input", "keyevent", "KEYCODE_BACK")
    press("新建任务")


def paste_once(name, node, expected=None, cleared=False):
    mark(name + "-field")
    field = visible(lambda n: n["class"] == "android.widget.EditText" and n["content-desc"] == "目标")[0]
    tap(field)
    # A nonempty unique sentinel distinguishes an empty clipboard from the
    # framework exposing the field's hint as its accessibility text.
    sentinel = "paste-marker-" + name
    text(sentinel)
    before = visible(lambda n: n["class"] == "android.widget.EditText" and n["text"] == sentinel)[0]["text"]
    adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
    mark(name + "-paste")
    adb("shell", "input", "keyevent", "KEYCODE_PASTE")
    if cleared:
        after = target_field(snapshot())["text"]
        assert unchanged_sentinel(before, after, sentinel), "reference cleanup not confirmed"
        return None
    pasted = visible(lambda n: n["class"] == "android.widget.EditText" and n["text"].startswith("{"))[0]["text"]
    return pasted, validate_reference(pasted, node, expected)


def close_paste_form():
    if keyboard_visible():
        adb("shell", "input", "keyevent", "KEYCODE_BACK")
    press("取消")


def launch():
    adb("shell", "am", "start", "-W", "-n", f"{PACKAGE}/{ACTIVITY}")


def reference_checks(node):
    copy_reference("copy-basic")
    open_paste_form("copy-basic")
    pasted, reference = paste_once("copy-basic", node)
    close_paste_form()
    press("android-ui-test")
    copy_reference("copy-expiry")
    mark("copy-expiry-wait")
    time.sleep(61)
    open_paste_form("copy-expiry")
    paste_once("copy-expiry", node, cleared=True)
    close_paste_form()
    press("android-ui-test")
    copy_reference("copy-replace-first")
    copy_reference("copy-replace-second")
    open_paste_form("copy-recopy")
    same, _ = paste_once("copy-recopy", node, expected=reference)
    assert same == pasted, "reference changed before user recopy"
    mark("copy-recopy-user-action")
    adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
    adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_C")
    close_paste_form()
    mark("copy-recopy-wait")
    time.sleep(61)
    press("新建任务")
    retained, _ = paste_once("copy-retained", node, expected=reference)
    assert retained == pasted, "user recopy was cleared or changed"
    close_paste_form()


def effect_once(lab, name, value):
    # One UI submission, never retried. Shell effects, not delivered receipts.
    tap(visible(lambda n: n["content-desc"] == "终端")[0])
    command = "printf " + value + " >> " + name
    adb("shell", "input", "text", shlex.quote(command.replace(" ", "%s")))
    adb("shell", "input", "keyevent", "KEYCODE_ENTER")
    for _ in range(80):
        path = lab.root / name
        if path.is_file():
            assert path.read_bytes() == value.encode(), "effect not exactly once"
            return
        time.sleep(0.15)
    raise RuntimeError("single Shell effect unconfirmed")


def open_preview_expiry(peer, home, actor, lab, session, source):
    # Replace the catalog-selection setup grant BEFORE the measured preview.
    # No grant, page, session or process mutation occurs during observation.
    run(peer, "grant-resource", home, "file", "document", actor, TTL_MS)
    catalog = home / "catalog.json"
    baseline = catalog.read_bytes()
    deadline = grant_deadline(baseline, actor, source)
    source_bytes = source.read_bytes()
    pid = adb("shell", "pidof", PACKAGE).strip()
    assert pid.isdecimal()
    wall, mono = time.time() * 1000, time.monotonic()
    assert wall < deadline
    press("预览 document")
    visible(lambda n: n["text"] == "Android UI preview")
    assert time.time() * 1000 < deadline, "preview was not live before expiry"
    mark("file-only-expiry-open")
    until = mono + (deadline - wall) / 1000 + 20
    while time.monotonic() < until:
        observed_ms = time.time() * 1000
        rows = snapshot()
        now, elapsed = time.time() * 1000, (time.monotonic() - mono) * 1000
        assert abs(now - wall - elapsed) <= 100, "clock changed during expiry"
        assert catalog.read_bytes() == baseline and source.read_bytes() == source_bytes
        assert adb("shell", "pidof", PACKAGE).strip() == pid, "app process changed"
        if classify(rows, observed_ms >= deadline,
                    crossed=observed_ms < deadline <= now):
            history = lab.call({"History": {"session": session["id"]}})["session"]
            assert all(history[key] == session[key] for key in ("id", "shell_pid", "host_pid"))
            mark("file-only-expiry-cleared-original-terminal")
            return
        time.sleep(0.15)
    raise RuntimeError("open preview did not clear after file expiry")


def exercise(binary, root, references_only=False):
    peer = binary / "khor-peer"
    with devices(binary, root, tasks=True, payload=b"Android UI preview") as fixture:
        launch_info, lab, session, _, source, _ = fixture
        selection = launch_info["selection"]
        host, port = selection["hint"].rsplit(":", 1)
        assert host == "127.0.0.1" and 0 < int(port) < 65536
        home = source.parent / "b"
        local = re.search(r"src (10\.0\.2\.\d+)", adb("shell", "ip", "route", "get", "10.0.2.2"))
        assert local
        mark("create-local-identity")
        launch()
        press("创建设备身份")
        actor = visible(lambda n: re.fullmatch("[a-f0-9]{64}", n["text"]))[0]["text"]
        assert actor not in (selection["actor"], selection["node"])
        mark("confirm-peer")
        run(peer, "pair", home, actor)
        press("添加执行设备")
        if not references_only:
            mark("public-choice")
            press("公共中继")
            enter("reject-origin", [("执行设备 ID", selection["node"]), ("HTTPS 中继地址", "invalid")])
            mark("origin-error")
            visible(lambda n: n["text"] == "请核对 HTTPS 中继地址")
        mark("direct-choice")
        press("直连")
        enter("direct", [("执行设备 ID", selection["node"]), ("本机地址", local[1] + ":0"),
                         ("对端地址", "10.0.2.2:" + port)])
        mark("verify-authenticated-peer")
        visible(lambda n: n["text"] == selection["node"] and n["class"] == "android.widget.TextView")
        mark("accept-authenticated-peer")
        press("确认配对")
        visible(lambda n: n["text"] == "移除配对")
        mark("choose-granted-resources")
        run(peer, "grant-terminal", home, lab.root, actor, session["id"], "write")
        run(peer, "grant-resource", home, "file", "document", actor, 120000)
        press("终端和文件")
        press("控制  " + session["id"])
        press("文件  document")
        press("查看任务")
        mark("create-and-bind")
        press("新建任务")
        enter("task-title", [("目标", "android-ui-test")])
        mark("reference-await-created-detail")
        reference_state(source_ready)
        mark("reference-created-detail")
        if references_only:
            mark("reference-bind-original")
            press("绑定当前终端")
            press("绑定")
            visible(lambda n: n["text"] == "打开终端")
            mark("reference-terminal-withdrawal")
            run(peer, "revoke-terminal", home, actor, session["id"])
            press("刷新任务")
            visible(lambda n: n["text"] == "当前任务仍可查看，终端权限已失效")
            reference_checks(selection["node"])
            mark("passed")
            return
        press("绑定当前终端")
        press("绑定")
        press("打开终端")
        mark("preview")
        press("预览 document")
        visible(lambda n: n["text"] == "Android UI preview")
        press("完成")
        mark("terminal-input")
        tap(visible(lambda n: n["content-desc"] == "终端")[0])
        text("touch%sx")
        adb("shell", "input", "keyevent", "KEYCODE_ENTER")
        for _ in range(80):
            if (lab.root / "x").is_file():
                break
            time.sleep(0.15)
        assert (lab.root / "x").is_file()
        effect_once(lab, "preview-x", "X")
        open_preview_expiry(peer, home, actor, lab, session, source)
        effect_once(lab, "preview-y", "Y")
        assert (lab.root / "preview-x").read_bytes() == b"X"
        assert (lab.root / "preview-y").read_bytes() == b"Y"
        mark("file-only-expiry-effects-once")
        # Separate fresh grant restores the ORIGINAL home/return and terminal
        # revocation coverage; it is not evidence of natural file expiry.
        run(peer, "grant-resource", home, "file", "document", actor, 120000)
        mark("home-and-return")
        adb("shell", "input", "keyevent", "KEYCODE_HOME")
        time.sleep(2)
        launch()
        visible(lambda n: n["content-desc"] == "终端")
        press("预览 document")
        visible(lambda n: n["text"] == "Android UI preview")
        mark("revoke-while-visible")
        run(peer, "revoke-terminal", home, actor, session["id"])
        visible(lambda n: n["text"] == "终端授权已失效")
        assert not any(n["text"] == "Android UI preview" or n["content-desc"] == "终端" for n in snapshot())
        press("返回")
        visible(lambda n: n["text"] == "当前任务仍可查看，终端权限已失效")
        assert any(n["text"] == "android-ui-test" for n in snapshot())
        history = lab.call({"History": {"session": session["id"]}})["session"]
        assert history["shell_pid"] == session["shell_pid"]
        assert (lab.root / "preview-x").read_bytes() == b"X"
        assert (lab.root / "preview-y").read_bytes() == b"Y"
        mark("recreate-workbench")
        pid = adb("shell", "pidof", PACKAGE).strip()
        assert pid.isdecimal()
        try:
            # Real configuration recreation on the isolated Pixel. The
            # selected task must not be restored as terminal authority.
            adb("shell", "wm", "user-rotation", "lock", "1")
            visible(lambda n: n["text"] == actor)
            rows = snapshot()
            w, h = (int(x) for x in re.findall("[0-9]+", rows[0]["bounds"])[2:])
            assert w > h and adb("shell", "pidof", PACKAGE).strip() == pid
            assert not any(r["text"] in ("Android UI preview", "android-ui-test")
                           or r["content-desc"] == "终端" for r in rows)
        finally:
            adb("shell", "wm", "user-rotation", "free")
        visible(lambda n: n["text"] == "添加执行设备")
    mark("passed")


def main(binary, apk, references_only=False):
    require_hosted()
    mark("references-mode" if references_only else "workbench-mode")
    if os.environ.get("ANDROID_SERIAL") != "emulator-5554":
        raise RuntimeError("isolated emulator required")
    assert adb("emu", "avd", "name").splitlines()[0] == "KhorIsolated"
    assert adb("shell", "getconf", "PAGE_SIZE") == "16384"
    assert PACKAGE not in adb("shell", "pm", "list", "packages", PACKAGE)
    adb("install", "-t", str(apk))
    try:
        with tempfile.TemporaryDirectory(prefix="p45-") as name:
            exercise(binary, Path(name), references_only)
    finally:
        adb("uninstall", PACKAGE)


if __name__ == "__main__":
    try:
        if sys.argv[3:] not in ([], ["--references-only"]):
            raise ValueError("unknown workbench mode")
        main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), bool(sys.argv[3:]))
    except Exception as failure:
        trace = failure.__traceback__
        while trace.tb_next:
            trace = trace.tb_next
        if isinstance(failure, HierarchyObservationFailure):
            print("Android UI observation:", str(failure), flush=True)
        print("::error::UI check", stage, type(failure).__name__,
              Path(trace.tb_frame.f_code.co_filename).name, trace.tb_lineno)
        sys.exit(1)
