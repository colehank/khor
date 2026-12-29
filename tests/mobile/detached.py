"""Mobile GET delivery across four ephemeral actors. No published endpoints."""
import argparse
import base64
from contextlib import contextmanager
import http.server
import json
import os
from pathlib import Path
import sys
import threading
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from transport import BIND, Bridge, Request, devices, run, serve

BODY = b"Isolated mobile delivery\n"


@contextmanager
def resources(binary, source, selection, *, interrupted=False, task_exit=False):
    """Independent fixed exit and progress reader, no user data or shared keys."""
    route = binary / "khor-route"
    root = source.parent
    executor, exit_dir, reader = root / "b", root / "exit", root / "reader"
    node = selection["node"]
    exit_id, viewer = (run(route, "init", path)["id"] for path in (exit_dir, reader))
    assert len({selection["actor"], node, exit_id, viewer}) == 4
    for home, target in [(executor, exit_id), (exit_dir, node), (executor, viewer), (reader, node)]:
        run(route, "pair", home, target)
    entered, release, calls = threading.Event(), threading.Event(), []

    class Fixed(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            calls.append(self.path)
            entered.set()
            if self.path != "/detached" or not release.wait(12):
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(BODY)))
            self.end_headers()
            self.wfile.write(BODY[:1] if interrupted else BODY)
            self.wfile.flush()
            self.close_connection = True

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixed)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    exit_host = None
    try:
        target = f"127.0.0.1:{server.server_port}"
        published = run(route, "publish-exit", exit_dir, "lab-exit", target)
        # Only the explicit creator fixture needs an actual owner Task admin
        # endpoint. Initialize before its Host starts; route-only Hosts cannot
        # acquire this runtime capability from a later database initialization.
        gateway = binary / "khor-task" if task_exit else route
        if task_exit:
            run(gateway, "init", exit_dir)
        exit_host, hint = serve(gateway, exit_dir, root)
        choice = run(route, "publish-route", executor, "mobile-run", exit_id, hint,
                     "lab-exit", published["generation"], target)
        run(route, "grant-route", executor, "mobile-run", selection["actor"], 120000)
        run(route, "grant-exit", exit_dir, "lab-exit", node, selection["actor"], 120000)
        yield choice, entered, release, calls, reader, viewer
    finally:
        release.set()
        server.shutdown()
        server.server_close()
        if exit_host is not None:
            exit_host.terminate()
            exit_host.wait(timeout=10)


def withdraw_source(action, reference, probe=None):
    """One irreversible source-policy withdrawal, bracketed by inert checks."""
    if probe is not None:
        probe(True)
    action("body_access", admin=True, reference=reference, allowed=False)
    if probe is not None:
        probe(False)


def check_reader(binary, source, selection, accepted, reader, viewer, release, *, interrupted=False, completed_probe=None, source_probe=None):
    task, run_id = accepted["task"], accepted["run"]
    assert task["node"] == selection["node"]
    assert accepted["binding"] == dict(task=task, node=selection["node"], revision=1,
                                        session=selection["session"], generation=selection["generation"])
    client = binary / "khor-task"
    details = (reader, BIND, selection["node"], selection["hint"])
    home = source.parent / "b"

    def action(op, admin=False, expected="confirmed", **fields):
        path = source.parent / (uuid4().hex + ".json")
        with path.open("x") as data:
            os.fchmod(data.fileno(), 0o600)
            json.dump(dict(op=op, **fields), data)
        if admin:
            result = run(client, "admin", home, path)
            assert result["state"] == expected, op
            return result["value"] if expected == "confirmed" else result
        return run(client, "call", *details, path)

    # The simulator was terminated or its transport retired. Keep the HTTP
    # endpoint blocked until a second actor sees the same Run in progress.
    assert action("inspect", task=task)["state"] == "denied"
    action("progress_access", admin=True, task=task, allowed=True)
    active = action("inspect", task=task)["value"]
    assert active["revision"] == 2 and active["phase"] == "running"
    current = active["latest_run"]
    assert current["id"] == run_id and current["phase"] == "working"
    assert current["operation"] == str(accepted["attempt"]["operation"])
    assert current["executor"] == task["node"] and not current["artifacts"]
    release.set()

    end = time.monotonic() + 10
    while True:
        observed = action("run", task=task, run=run_id)["value"]
        if observed["phase"] == ("needs_reconciliation" if interrupted else "completed"):
            break
        assert time.monotonic() < end and observed["phase"] == "working", "completion missing"
        time.sleep(.05)
    assert observed["id"] == run_id and observed["operation"] == current["operation"]
    if interrupted:
        assert not observed["artifacts"]
        assert action("inspect", task=task)["value"]["phase"] == "needs_reconciliation"
        assert action("reconcile", task=task, run=run_id)["state"] == "denied"
        action("progress_access", admin=True, task=task, allowed=False)
        assert action("inspect", task=task)["state"] == "denied"
        action("progress_access", admin=True, task=task, allowed=True)
        return
    assert len(observed["artifacts"]) == 2
    artifact = observed["artifacts"][0]
    assert artifact["run"] == run_id and artifact["task_revision"] == 2
    assert artifact["input_version"] == current["input_version"]
    assert artifact["kind"] == "http_response" and artifact["byte_len"] == len(BODY)
    reference = artifact["reference"]
    assert action("body", reference=reference)["state"] == "denied"
    action("body_grant", admin=True, reference=reference, device=viewer, ttl_seconds=30)
    evidence = run(client, "result", *details, json.dumps(task), run_id, "0")
    assert evidence["run"]["value"] == observed
    assert base64.b64decode(evidence["body"]["value"]["bytes_base64"]) == BODY
    if completed_probe is not None:
        completed_probe(action, task, observed, artifact)
        assert action("run", task=task, run=run_id)["value"] == observed
    # A read grant does not imply control or authority to replace the input.
    assert action("revise", task=task, revision=2, request="reader-edit",
                  definition={"goal": "viewer"})["state"] == "denied"
    withdraw_source(action, reference, source_probe)
    assert action("body", reference=reference)["state"] == "denied"
    assert action("inspect", task=task)["value"]["phase"] == "results_available"
    action("progress_access", admin=True, task=task, allowed=False)
    assert action("inspect", task=task)["state"] == "denied"
    action("progress_access", admin=True, task=task, allowed=True)


def verify(binary, parent, *, interrupted=False, completed_probe=None, recovered_probe=None, source_probe=None, created_probe=None):
    if interrupted and any(probe is not None for probe in (completed_probe, recovered_probe, source_probe, created_probe)):
        raise ValueError("completed probe requires the successful-delivery scenario")
    bridge = Bridge(binary)
    with devices(binary, parent, tasks=True) as (launch, _, _, permit, source, _):
        selection = launch["selection"]
        permit()

        def call(op, expected=0, **fields):
            payload = dict(launch=dict(launch, epoch=bridge.task_epoch()), action=dict(op=op, **fields))
            page = bridge.task(Request.packet(payload))
            assert page.code == expected, (op, fields.get("command", {}).get("kind"), page.code)
            if expected:
                assert page.length == 0
                return None
            return json.loads(bytes(page.data[:page.length]))

        with resources(binary, source, selection, interrupted=interrupted) as (choice, entered, release, calls, reader, viewer):
            store = call("info")["store"]
            origin = uuid4().hex
            goal = "isolated delivery"
            task = call("submit", request=origin, goal=goal, store=store)["task"]
            if created_probe is not None: created_probe(task, origin)
            binding = call("bind", task=task, revision=1)["binding"]
            draft = dict(task=task, revision=1, origin=origin)
            options = dict(kind="choices", draft=draft, offset=0)
            result = call("detached", command=options)
            assert result["detached"]["choices"] == [choice] and result["binding"] == binding
            attempt = dict(revision=2, request=uuid4().hex, operation=100)
            start = dict(kind="start", draft=draft, attempt=attempt, goal=goal, route=choice, path="/detached")
            call("detached", -1, command=dict(start, path="//alternate"))
            call("detached", -1, command=dict(start, draft=dict(draft, origin="another-draft")))
            call("detached", -1, command=dict(start, route=dict(choice, generation="another-route")))
            call("detached", -1, command=dict(start, attempt=dict(attempt, operation=0)))
            permit(False)
            call("detached", -1, command=start)
            assert not calls and call("inspect", task=task)["revision"] == 1
            permit()
            start["attempt"] = attempt = dict(revision=2, request=uuid4().hex, operation=101)
            # Drop the response, do not start again. The caller knows only
            # its pre-written request, operation and original draft.
            call("detached", command=start)
            bridge.task_reset()
            assert entered.wait(5)
            query = dict(kind="receipt", task=task, attempt=attempt)
            result = call("detached", command=query)
            receipt = result["detached"]["receipt"]
            assert result["binding"] is None and result["revision"] == 2
            assert receipt["phase"] == "working"
            bridge.task_reset()
            def completed(action, ref, observed, artifact):
                if completed_probe is not None:
                    completed_probe(action, ref, observed, artifact, choice)
                if recovered_probe is not None:
                    # Resume by the original receipt while source authority is
                    # still current. Destructive body_access follows in reader.
                    recovered = call("detached", command=query)
                    assert recovered["binding"] is None and recovered["phase"] == "results_available"
                    assert recovered["detached"]["receipt"] == dict(receipt, phase="completed", artifacts=2)
                    recovered_probe(call, recovered, source, launch, query)
            check_reader(binary, source, selection,
                         dict(task=task, binding=binding, attempt=attempt, run=receipt["id"]),
                         reader, viewer, release, interrupted=interrupted,
                         completed_probe=completed if completed_probe or recovered_probe else None,
                         source_probe=source_probe)
            call("detached", -8, command=start)  # stale draft rejected before mutation
            call("detached", -8, command=dict(query, attempt=dict(attempt, operation=102)))
            missing = call("detached", command=dict(query, attempt=dict(attempt, request=uuid4().hex)))
            assert missing["detached"]["receipt"] is None
            permit(False)
            final = call("detached", command=query)
            assert final["binding"] is None
            if interrupted:
                assert final["phase"] == "needs_reconciliation"
                assert final["detached"]["receipt"] == dict(receipt, phase="needs_reconciliation", artifacts=0)
            else:
                assert final["phase"] == "results_available"
                assert final["detached"]["receipt"] == dict(receipt, phase="completed", artifacts=2)
            assert calls == ["/detached"]
            bridge.task_reset()
            print(json.dumps(dict(actors=4, gets=1, original_request=True, unknown_not_substituted=True,
                                  stale_edit_denied=True, viewer_write_denied=True, phase=final["phase"],
                                  delivery_verified=not interrupted)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("parent", type=Path)
    args = parser.parse_args()
    verify(args.binary.resolve(), args.parent.resolve())
    verify(args.binary.resolve(), args.parent.resolve(), interrupted=True)
