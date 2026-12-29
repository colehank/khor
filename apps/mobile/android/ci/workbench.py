"""Exercise only the disposable Android UI variant. No app storage access."""
import os
import json
from pathlib import Path
import re
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

sys.dont_write_bytecode = True
from hosted import require_hosted
from remote import adb, devices, run

PACKAGE = "dev.khor.rebuild.mobile.smoke"
ACTIVITY = "dev.khor.rebuild.terminal.WorkbenchActivity"
TREE = "/data/local/tmp/khor-mobile-test.xml"
stage = "initial"


def mark(name):
    global stage
    stage = name
    print("Android UI:", stage, flush=True)


def snapshot():
    adb("shell", "uiautomator", "dump", TREE)
    try:
        document = ET.fromstring(adb("exec-out", "cat", TREE))
        return [node.attrib for node in document.iter("node") if node.get("package") == PACKAGE]
    finally:
        adb("shell", "rm", "-f", TREE)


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


def launch():
    adb("shell", "am", "start", "-W", "-n", f"{PACKAGE}/{ACTIVITY}")


def exercise(binary, root):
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
        mark("copy-ordinary-reference")
        press("复制任务引用")
        # Read through a foreground system paste, not privileged clipboard APIs.
        adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("新建任务")
        field = visible(lambda n: n["class"] == "android.widget.EditText")[0]
        tap(field)
        adb("shell", "input", "keyevent", "KEYCODE_PASTE")
        pasted = visible(lambda n: n["class"] == "android.widget.EditText" and n["text"].startswith("{"))[0]["text"]
        reference = json.loads(pasted)
        assert set(reference) == {"node", "store", "task"}
        assert reference["node"] == selection["node"]
        assert all(isinstance(value, str) and value for value in reference.values())
        if keyboard_visible():
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("取消")
        mark("reference-expiration")
        time.sleep(61)
        press("新建任务")
        tap(visible(lambda n: n["class"] == "android.widget.EditText")[0])
        adb("shell", "input", "keyevent", "KEYCODE_PASTE")
        assert all(not item["text"] for item in edits(snapshot()))
        if keyboard_visible():
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("取消")
        press("android-ui-test")
        press("复制任务引用")
        press("复制任务引用")  # Replaces the process's one pending cleanup.
        adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("新建任务")
        tap(visible(lambda n: n["class"] == "android.widget.EditText")[0])
        # Recopy the same text through a user edit control. It must lose the
        # app's private descriptor marker even though the body is identical.
        adb("shell", "input", "keyevent", "KEYCODE_PASTE")
        visible(lambda n: n["class"] == "android.widget.EditText" and n["text"] == pasted)
        adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
        adb("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_C")
        if keyboard_visible():
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("取消")
        time.sleep(61)
        press("新建任务")
        tap(visible(lambda n: n["class"] == "android.widget.EditText")[0])
        adb("shell", "input", "keyevent", "KEYCODE_PASTE")
        visible(lambda n: n["class"] == "android.widget.EditText" and n["text"] == pasted)
        if keyboard_visible():
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
        press("取消")
        press("android-ui-test")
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


def main(binary, apk):
    require_hosted()
    if os.environ.get("ANDROID_SERIAL") != "emulator-5554":
        raise RuntimeError("isolated emulator required")
    assert adb("emu", "avd", "name").splitlines()[0] == "KhorIsolated"
    assert adb("shell", "getconf", "PAGE_SIZE") == "16384"
    assert PACKAGE not in adb("shell", "pm", "list", "packages", PACKAGE)
    adb("install", "-t", str(apk))
    try:
        with tempfile.TemporaryDirectory(prefix="p45-") as name:
            exercise(binary, Path(name))
    finally:
        adb("uninstall", PACKAGE)


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
    except Exception as failure:
        trace = failure.__traceback__
        while trace.tb_next:
            trace = trace.tb_next
        print("::error::UI check", stage, type(failure).__name__,
              Path(trace.tb_frame.f_code.co_filename).name, trace.tb_lineno)
        sys.exit(1)
