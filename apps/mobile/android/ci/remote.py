"""Ephemeral 16 KiB AVD to Linux loopback using real policy, PTY and Task RPCs."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager

sys.dont_write_bytecode = True
for suite in ("mobile", "tasks"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tests" / suite))
from transport import devices, run
from approval import verify

PACKAGE = "dev.khor.rebuild.terminal.remote"
ACTIVITY = "dev.khor.rebuild.terminal.RemoteProbeActivity"


def adb(*args, data=None, check=True):
    result = subprocess.run(["adb", *args], input=data, capture_output=True, timeout=25, check=check)
    return result.stdout.decode().strip() if not result.returncode else ""


def send(name, value="ok"):
    assert re.fullmatch("[a-z]+", name)
    # All dynamic bytes travel via stdin, never interpolated into the command.
    adb("shell", "-T", f"run-as {PACKAGE} sh -c 'cat > files/new && mv files/new files/{name}'",
        data=value.encode())


def wait(expected):
    deadline = time.monotonic() + 40
    stage = "launch"
    while time.monotonic() < deadline:
        phase = adb("shell", "run-as", PACKAGE, "cat", "files/phase", check=False)
        if phase == expected:
            print("Android:", phase, flush=True)
            return
        if re.fullmatch(r"[a-z-]{1,32}(?:-[0-9]{1,2})?", phase):
            stage = phase
        if stage.startswith("failed-"):
            break
        time.sleep(0.25)
    print(f"::error::Android expected {expected}, last phase {stage}", flush=True)
    raise RuntimeError("probe failed")


@contextmanager
def isolated(apk, mode):
    assert PACKAGE not in adb("shell", "pm", "list", "packages", PACKAGE)
    adb("install", "-t", str(apk))
    try:
        adb("shell", "run-as", PACKAGE, "mkdir", "-p", "files")
        send("mode", mode)
        adb("shell", "am", "start", "-W", "-n", f"{PACKAGE}/{ACTIVITY}")
        wait("identity")
        actor = adb("shell", "run-as", PACKAGE, "cat", "files/actor")
        assert re.fullmatch("[0-9a-f]{64}", actor)
        yield actor
        wait("passed")
    finally:
        adb("uninstall", PACKAGE)


def connect(node, hint):
    address, port = hint.rsplit(":", 1)
    assert address == "127.0.0.1" and 0 < int(port) < 65536
    assert re.fullmatch("[0-9a-f]{64}", node)
    send("peer", json.dumps(dict(node=node, port=int(port))))


def task(binary, apk, parent):
    with devices(binary, parent, tasks=True, payload=b"Android task preview\n") as fixture:
        launch, lab, session, _, source, restart = fixture
        peer, home = binary / "khor-peer", source.parent / "b"
        selection = launch["selection"]
        with isolated(apk, "task") as actor:
            assert actor not in (selection["actor"], selection["node"])
            run(peer, "pair", home, actor)
            connect(selection["node"], selection["hint"])
            wait("empty")
            run(peer, "grant-terminal", home, lab.root, actor, session["id"], "write")
            run(peer, "grant-resource", home, "file", "document", actor, 60000)
            send("granted")
            wait("suspended")
            marker = lab.root / "android-result"
            assert marker.read_bytes() == b"X"
            restart()
            send("restarted")
            wait("resumed")
            history = lab.call({"History": {"session": session["id"]}})["session"]
            assert history["shell_pid"] == session["shell_pid"]
            run(peer, "revoke-terminal", home, actor, session["id"])
            send("revoked")
        assert marker.read_bytes() == b"X"
    print("Linux PTY reaped, same Task and shell PID, one input, file grant expired, revoke denied.")


def approval(binary, apk, parent):
    route = binary / "khor-route"

    def review(home, node, hint, ok, prepare):
        manifest = prepare("independent-android")["id"]
        with isolated(apk, "review") as actor:
            assert actor != node
            run(route, "pair", home, actor)
            scope = dict(device=actor, manifest=manifest)

            def grant(seconds):
                ok(dict(scope, op="grant_approver", ttl_seconds=seconds), True)

            def request():
                return ok(dict(scope, op="request_approval"), True)["request"]

            def status(rid):
                return ok(dict(scope, op="review_status", request=rid), True)

            grant(90)
            connect(node, hint)
            wait("empty")
            original = request()
            send("requested")
            wait("pending")
            assert status(original)["outcome"]["state"] == "pending"
            send("checked")
            wait("declined")
            assert status(original)["outcome"] == {"state": "declined"}
            grant(0)
            grant(90)
            fresh = request()
            assert fresh != original
            send("reissued")
            wait("approved")
            outcome = status(fresh)
            assert outcome["applicable"] and outcome["outcome"]["state"] == "approved"
            assert ok(dict(op="approval", decision=outcome["outcome"]["decision"]), True)["applicable"]
            grant(0)
            send("revoked")

    verify(route, binary / "khor-task", parent, inspect_inbox=review)


def main(binary, apk):
    if not __debug__ or any(os.environ.get(key) != value for key, value in {
        "KHOR_HOSTED_ENV": "github-hosted", "RUNNER_OS": "Linux",
        "GITHUB_REPOSITORY": "colehank/khor", "GITHUB_REF": "refs/heads/feat/rebuild-p45-android",
        "GITHUB_EVENT_NAME": "push", "ANDROID_SERIAL": "emulator-5554",
    }.items()):
        raise RuntimeError("hosted isolated job required")
    assert adb("emu", "avd", "name").splitlines()[0] == "KhorIsolated"
    assert adb("shell", "getconf", "PAGE_SIZE") == "16384"
    with tempfile.TemporaryDirectory(prefix="p45-") as name:
        parent = Path(name)
        task(binary, apk, parent)
        approval(binary, apk, parent)


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
    except Exception as failure:
        # Existing lab helpers can include response bodies in assertions.
        # Report only the failing source location and exception type.
        trace = failure.__traceback__
        while trace.tb_next:
            trace = trace.tb_next
        print("::error::Android lab", type(failure).__name__,
              Path(trace.tb_frame.f_code.co_filename).name, trace.tb_lineno)
        sys.exit(1)
