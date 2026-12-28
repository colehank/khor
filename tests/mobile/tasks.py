#!/usr/bin/env python3
"""A mobile client creates and revisits an explicit Task on a real QUIC gateway."""
import argparse
import json
from pathlib import Path
import sys

sys.dont_write_bytecode = True
from transport import Bridge, Request, devices, run, wait_for


def verify(binary, parent):
    bridge = Bridge(binary)
    with devices(binary, parent, tasks=True) as (launch, lab, session, permit, source, restart):
        choice = launch["selection"]

        def task(op, expected=0, selected=choice, **args):
            request = dict(launch=dict(launch, selection=selected), action=dict(op=op, **args))
            response = bridge.task(Request.packet(request))
            assert response.code == expected, (op, response.code)
            if not expected:
                return json.loads(bytes(response.data[:response.length]))
            assert response.length == 0 and not any(response.data)

        def open_view(binding, expected=0):
            view = bridge.open(Request.packet(dict(launch, selection=dict(choice, task=binding))))
            assert view.code == expected, (view.code, expected)
            return view

        store = task("info")["store"]
        args = dict(store=store, request="mobile-once")
        submitted = task("submit", goal="A private mobile task", **args)
        ref = submitted["task"]
        assert submitted["binding"] is None and submitted["revision"] == 1
        assert submitted["phase"] == "draft" and submitted["latest_run"] is None
        assert not submitted["terminal_denied"]
        assert task("lookup", **args) == submitted
        task("bind", task=ref, revision=1, expected=-1)
        task("inspect", task=dict(ref, node=choice["actor"]), expected=-1)
        permit()
        bound = task("bind", task=ref, revision=1)
        binding = bound["binding"]
        assert task("inspect", task=ref) == bound
        open_view(dict(binding, session="another"), expected=-8)
        view = open_view(binding)
        try:
            command = list(b"printf X >> task-side-effect\n")
            receipt = bridge.act(view, "input", bytes=command)
            wait_for(lambda: (lab.root / "task-side-effect").read_bytes() == b"X")
            wait_for(lambda: bridge.act(view, "receipt", request=receipt["request"])["delivered"])
            chunk = bridge.act(view, "file", offset=0)["value"]
            assert bytes(chunk["bytes"]) == source.read_bytes()[:16384]
            bridge.act(view, "suspend")
            restart()
            # Restart destroys the old server's writer epoch. Automatic reconnect
            # cannot claim a fresh epoch. Explicitly reopen the same task below.
            bridge.act(view, "reconnect", bind=choice["bind"], hint=choice["hint"], expected=-7)
        finally:
            assert bridge.close(view.handle) == 0

        assert task("lookup", **args) == bound
        view = open_view(binding)
        try:
            # Temporary catalog grants expire with the gateway. The separately
            # authorized terminal must still work, without reviving the file.
            bridge.act(view, "file", offset=0, expected=-7)
            bridge.act(view, "read", cursor=0)
            assert lab.call({"History": {"session": session["id"]}})["session"]["shell_pid"] == session["shell_pid"]
            action = source.parent / "revise.json"
            action.write_text(json.dumps(dict(op="revise", task=ref, request="new-head",
                                              revision=1, definition=dict(goal="new revision",
                                              execution=dict(node=choice["node"], capability="terminal")))))
            action.chmod(0o600)
            revised = run(binary / "khor-task", "call", launch["store"], choice["bind"],
                          choice["node"], choice["hint"], action)
            assert revised["state"] == "confirmed", revised["state"]
            bridge.act(view, "input", bytes=command, expected=-8)
            bridge.act(view, "read", cursor=0, expected=-1)
        finally:
            assert bridge.close(view.handle) == 0
        open_view(binding, expected=-8)
        current = task("inspect", task=ref)
        assert current["revision"] == 2 and current["binding"] is None
        task("bind", task=ref, revision=1, expected=-8)
        active = task("bind", task=ref, revision=2)
        view = open_view(active["binding"])
        try:
            permit(False)
            bridge.act(view, "input", bytes=command, expected=-5)
            bridge.act(view, "file", offset=0, expected=-1)
        finally:
            assert bridge.close(view.handle) == 0
        denied = task("inspect", task=ref)
        assert denied["terminal_denied"] and denied["binding"] is None
        assert denied["task"] == ref and denied["revision"] == 2 and denied["phase"] == "draft"
        assert session["id"] not in json.dumps(denied)
        task("bind", task=ref, revision=2, expected=-1)
        open_view(active["binding"], expected=-1)
        assert (lab.root / "task-side-effect").read_bytes() == b"X"
        print(json.dumps(dict(task="confirmed", revisions=2, gateway_restart="manual_same_shell",
                              side_effects=1, file_read=True, old_file_after_restart="unavailable",
                              stale="blocked", revoked="blocked")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("bin", "root"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    verify(args.bin.resolve(), args.root.resolve())
