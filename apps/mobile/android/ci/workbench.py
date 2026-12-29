"""Exercise only the disposable Android UI variant. No app storage access."""
import os
from pathlib import Path
import re
import sys
import tempfile
import time
import xml.etree.ElementTree as ET

sys.dont_write_bytecode = True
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


def visible(predicate):
    until = time.monotonic() + 20
    while time.monotonic() < until:
        result = [row for row in snapshot() if predicate(row)]
        if result:
            return result
        time.sleep(0.15)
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


def enter(values):
    for index, value in enumerate(values):
        controls = visible(lambda node: node["class"] == "android.widget.EditText")
        tap(controls[index])
        text(value)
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
        press("公共中继")
        enter([selection["node"], "invalid"])
        visible(lambda n: n["text"] == "请核对 HTTPS 中继地址")
        press("直连")
        enter([selection["node"], local[1] + ":0", "10.0.2.2:" + port])
        visible(lambda n: n["text"] == selection["node"])
        press("确认配对")
        mark("choose-granted-resources")
        run(peer, "grant-terminal", home, lab.root, actor, session["id"], "write")
        run(peer, "grant-resource", home, "file", "document", actor, 120000)
        press("终端和文件")
        press("控制  " + session["id"])
        press("文件  document")
        press("查看任务")
        mark("create-and-bind")
        press("新建任务")
        enter(["android-ui-test"])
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
    mark("passed")


def main(binary, apk):
    if not __debug__ or any(os.environ.get(key) != value for key, value in {
        "KHOR_HOSTED_ENV": "github-hosted", "RUNNER_OS": "Linux",
        "GITHUB_REPOSITORY": "colehank/khor", "GITHUB_REF": "refs/heads/feat/rebuild-p45-android",
        "GITHUB_EVENT_NAME": "push", "ANDROID_SERIAL": "emulator-5554",
    }.items()):
        raise RuntimeError("hosted isolated job required")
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
