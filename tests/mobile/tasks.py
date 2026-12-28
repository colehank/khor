#!/usr/bin/env python3
"""A mobile client creates and revisits an explicit Task on a real QUIC gateway."""
import argparse
import errno
import json
import socket
from pathlib import Path
import sys

sys.dont_write_bytecode = True
from transport import Bridge, Request, devices, run, wait_for


def unused_address():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()


def released(address):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        try:
            probe.bind(address)
        except OSError as error:
            if error.errno == errno.EADDRINUSE:
                return False
            raise
        return True


def verify(binary, parent, leased=False, expiry=False):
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

        if leased:
            # Observe the bound UDP port directly. No test-only transport
            # introspection and no credentials are added to the wire protocol.
            address = unused_address()
            pinned = dict(choice, bind="%s:%s" % address)
            launch["epoch"] = bridge.task_epoch()
            assert launch["epoch"] > 0
            info = task("info", selected=pinned)
            assert not released(address)
            assert task("info", selected=pinned) == info
            assert not released(address)
            bridge.task_reset()
            assert launch["epoch"] != bridge.task_epoch()
            wait_for(lambda: released(address))
            task("submit", store=info["store"], request="old-epoch",
                 goal="never submitted", expected=-2)
            lookup = source.parent / "lookup.json"
            lookup.write_text(json.dumps(dict(op="lookup", request="old-epoch")))
            lookup.chmod(0o600)
            result = run(binary / "khor-task", "call", launch["store"], choice["bind"],
                         choice["node"], choice["hint"], lookup)
            assert result["state"] == "confirmed" and result.get("value") is None
            launch["epoch"] = bridge.task_epoch()
            assert task("info", selected=pinned) == info
            task("info", selected=dict(choice, actor=choice["node"]), expected=-1)
            wait_for(lambda: released(address))
            # Changing the selected resource or pairing generation evicts a
            # parked channel even if the remote public key stayed the same.
            assert task("info", selected=pinned) == info
            route = binary / "khor-route"
            run(route, "revoke", launch["store"], choice["node"])
            task("info", selected=pinned, expected=-7)
            wait_for(lambda: released(address))
            run(route, "pair", launch["store"], choice["node"])
            assert task("info", selected=pinned) == info
            assert task("info", selected=dict(choice, write=False)) == info
            wait_for(lambda: released(address))
            if expiry:
                assert task("info", selected=pinned) == info
                assert not released(address)
                wait_for(lambda: released(address), timeout=17)
                # The lifecycle epoch stays current after idle expiry.
                assert launch["epoch"] == bridge.task_epoch()
                # Retire more transports than the eight-slot runtime budget.
                # A leaked slot would eventually reject the next operation.
                for _ in range(10):
                    assert task("info", selected=pinned) == info
                    bridge.task_reset()
                    wait_for(lambda: released(address))
                    launch["epoch"] = bridge.task_epoch()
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
            end = bridge.act(view, "file", offset=16384)["value"]
            assert bytes(chunk["bytes"] + end["bytes"]) == source.read_bytes()
            assert end["revision"] == chunk["revision"]
            bridge.act(view, "file", offset=end["length"] + 1, expected=-9)
            # A refused file must not repurpose or revoke the Task authority.
            assert bridge.act(view, "read", cursor=0)["kind"] == "output"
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
            bridge.act(view, "file", offset=0, expected=-9)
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
        if leased:
            assert task("info", selected=pinned)["store"] == store
            denied = task("inspect", selected=pinned, task=ref)
            assert denied["terminal_denied"] and denied["binding"] is None
            wait_for(lambda: released(address))
            bridge.task_reset()
        print(json.dumps(dict(task="confirmed", leased=leased, revisions=2, gateway_restart="manual_same_shell",
                              side_effects=1, file_read=True, old_file_after_restart="denied",
                              stale="blocked", revoked="blocked")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("bin", "root"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--expiry", action="store_true", help="also observe real 12-second idle release")
    args = parser.parse_args()
    verify(args.bin.resolve(), args.root.resolve())
    verify(args.bin.resolve(), args.root.resolve(), leased=True, expiry=args.expiry)
