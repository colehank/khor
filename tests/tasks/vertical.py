#!/usr/bin/env python3
"""One real Task binding reconnects to its original selected PTY; no input replay."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "routing"))
from terminal import Lab, act, receive, wait_for
from egress import run, serve


def verify(task_bin, peer, route, node, host, parent):
    root = Path(tempfile.mkdtemp(prefix="vertical-", dir=parent)); root.chmod(0o700)
    lab = Lab(root / "runtime", node, host)
    clients, services = [], []
    serial = 0
    try:
        process = lab.start(); lab.ready()
        a, b = root / "a", root / "b"
        aid, bid = [run(peer, "init", path)["id"] for path in (a, b)]
        run(peer, "pair", a, bid); run(peer, "pair", b, aid)
        run(task_bin, "init", b)
        service, address = serve(task_bin, b, root, runtime=lab.root); services.append(service)
        def rpc(action):
            nonlocal serial
            serial += 1
            file = root / ("action-" + str(serial) + ".json")
            file.write_text(json.dumps(action)); file.chmod(0o600)
            return run(task_bin, "call", a, "127.0.0.1:0", bid, address, file)
        def confirmed(action):
            reply = rpc(action)
            assert reply["state"] == "confirmed", reply
            return reply["value"]
        generation = confirmed({"op":"info"})["identity"]["generation"]
        task = confirmed({"op":"submit", "store":generation, "request":"original-task", "definition":{
            "goal":"retain the original Shell and its exact file", "criteria":["resume without duplicate input"],
            "execution":{"node":bid, "capability":"terminal"}}})["progress"]["task"]
        session = lab.create("task-shell", args=["-i"])
        run(peer, "grant-terminal", b, lab.root, aid, session["id"], "write")
        binding = {"task":task, "revision":1, "node":bid, "session":session["id"], "generation":session["generation"]}
        assert confirmed({"op":"bind_session", "binding":binding}) == binding
        assert confirmed({"op":"bind_session", "binding":binding}) == binding
        for changed in ({"generation":"stale-generation"}, {"node":aid}):
            assert rpc({"op":"bind_session", "binding":dict(binding, **changed)})["state"] == "denied"
        def view(mode="resume", attachment="task-view"):
            client = subprocess.Popen([str(task_bin), "terminal", str(a), "127.0.0.1:0", bid, address,
                json.dumps(task), attachment, mode], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=(root / ("client-" + str(len(clients)) + ".stderr")).open("w"), text=True)
            clients.append(client)
            return client, receive(client)
        first, attached = view("write")
        assert attached["ok"] and attached["value"]["session"]["shell_pid"] == session["shell_pid"], attached
        assert attached["value"]["task_context"] == binding and attached["value"]["recovery"] == "attached"
        command = b"printf X >> task-artifact; printf 'TASK_READY\\n'\n"
        assert act(first, {"op":"input", "request":"100", "bytes":list(command)})["ok"]
        wait_for(lambda: (lab.root / "task-artifact").read_bytes() == b"X")
        first.kill(); first.wait(timeout=5)
        recovery_start = time.monotonic()
        process.terminate(); process.wait(timeout=5)
        lab.start(); lab.ready()
        service.terminate(); service.wait(timeout=5)
        service, rebound = serve(task_bin, b, root, bind=address, runtime=lab.root); services.append(service)
        assert rebound == address
        assert confirmed({"op":"lookup", "request":"original-task"})["task"] == task
        assert confirmed({"op":"session", "task":task}) == binding
        second, attached = view()
        assert attached["ok"] and attached["value"]["session"]["shell_pid"] == session["shell_pid"], attached
        recovery_ms = (time.monotonic() - recovery_start) * 1000
        assert attached["value"]["task_context"] == binding and attached["value"]["recovery"] == "resumed"
        assert act(second, {"op":"receipt", "request":"100"})["value"]["state"] == "delivered"
        # Concurrent observation uses distinct controllers, preserving request framing.
        readers = [view("read", "reader-" + str(i)) for i in range(8)]
        assert all(reply["ok"] for _, reply in readers)
        read_round_ms = []
        for i in range(32):
            payload = ("printf Y >> task-artifact; printf '%01024d\\n' " + str(i) + "\n").encode()
            assert act(second, {"op":"input", "request":str(101+i), "bytes":list(payload)})["ok"]
            read_start = time.monotonic()
            with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
                replies = list(pool.map(lambda pair: act(pair[0], {"op":"read", "cursor":0}), readers))
            read_round_ms.append((time.monotonic() - read_start)*1000)
            assert all(reply["ok"] for reply in replies)
        wait_for(lambda: (lab.root / "task-artifact").read_bytes() == b"X" + b"Y"*32)
        run(peer, "publish-resource", b, "file", "task-artifact", lab.root / "task-artifact")
        run(peer, "grant-resource", b, "file", "task-artifact", aid, 60000)
        entries = run(route, "catalog", a, "127.0.0.1:0", bid, address)["entries"]
        file_generation = next(e["generation"] for e in entries if e["resource"] == "task-artifact")
        artifact = run(route, "file", a, "127.0.0.1:0", bid, address, "task-artifact", file_generation, 0)
        assert artifact["node"] == binding["node"] and artifact["eof"]
        assert bytes(artifact["bytes"]) == b"X" + b"Y"*32
        run(peer, "revoke-terminal", b, aid, session["id"])
        assert rpc({"op":"session", "task":task})["state"] == "denied"
        assert not act(second, {"op":"input", "request":"999", "bytes":list(b"printf Z >> task-artifact\n")})["ok"]
        assert (lab.root / "task-artifact").read_bytes() == b"X" + b"Y"*32
        run(peer, "grant-terminal", b, lab.root, aid, session["id"], "read")
        assert confirmed({"op":"session", "task":task}) == binding
        assert rpc({"op":"session", "task":task, "write":True})["state"] == "denied"
        denied_client, denied_view = view("resume")
        assert denied_view["state"] == "denied"
        denied_client.wait(timeout=5)
        readonly, observed = view("read", "readonly-after-change")
        assert observed["ok"] and act(readonly, {"op":"read", "cursor":0})["ok"]
        readonly.stdin.write(json.dumps({"op":"input", "request":"1000", "bytes":list(b"printf Z >> task-artifact\n")}) + "\n")
        readonly.stdin.flush()
        assert readonly.wait(timeout=10) != 0
        assert "view is not writable" in (root / ("client-" + str(len(clients)-1) + ".stderr")).read_text()
        assert (lab.root / "task-artifact").read_bytes() == b"X" + b"Y"*32
        report = {"passed":True, "task":task, "binding":binding, "same_shell_pid":session["shell_pid"],
            "recovery_ms":recovery_ms, "parallel_read_round_max_ms":max(read_round_ms), "file_revision":artifact["revision"], "node_and_gateway_restart":True, "inputs_once":33, "readers":8, "revoked":"denied",
            "scope":"real CLI and PTY; desktop rendering and physical-device network switching not measured"}
        (root / "result.json").write_text(json.dumps(report)+"\n"); print(json.dumps(report))
    finally:
        for child in clients + services:
            if child.poll() is None: child.terminate()
        for child in clients + services: child.wait(timeout=10)
        lab.cleanup()


if __name__ == "__main__":
    if not __debug__: raise RuntimeError("run acceptance without -O")
    parser = argparse.ArgumentParser()
    for name in ("task", "peer", "route", "node", "host", "parent"): parser.add_argument("--"+name, type=Path, required=True)
    args = parser.parse_args()
    verify(*[getattr(args, name).resolve() for name in ("task", "peer", "route", "node", "host", "parent")])
