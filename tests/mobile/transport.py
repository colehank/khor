#!/usr/bin/env python3
"""Exercise the mobile ABI with independent device stores and a real Shell over QUIC."""
import argparse
from contextlib import contextmanager
import ctypes as c
import json
import os
from pathlib import Path
import sys
import tempfile

sys.dont_write_bytecode = True
for suite in ("runtime", "routing"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / suite))
from verify import Lab, wait_for, wire
from egress import run, serve

if not __debug__:
    raise RuntimeError("fixture requires assertions")

BIND = "127.0.0.1:0"


def exited(pid):
    assert isinstance(pid, int) and pid > 1
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def session_end_key(session):
    # Private fixture ledger only; never printed or used as product authority.
    return (session['id'], session['generation'], session['shell_pid'], session['host_pid'])


def end_session(lab, session):
    """Record only the actual successful End of this owned process generation."""
    key = session_end_key(session)
    if not any(session_end_key(owned) == key for owned in lab.sessions):
        raise RuntimeError('end target is not owned')
    ended = getattr(lab, '_mobile_ended_sessions', set())
    if key in ended:
        raise RuntimeError('owned End already confirmed')
    reply = lab.call({'End': lab.target(session)})
    if reply != 'ending':
        raise RuntimeError('owned End reply unconfirmed')
    ended.add(key)
    lab._mobile_ended_sessions = ended
    return reply


def finish_sessions(lab):
    # End acknowledges the kill request. The host still drains the PTY and
    # publishes final.json. Keep the Node alive to reap it before deleting the
    # fixture, and require both processes to be gone on macOS as well as Linux.
    for session in lab.sessions:
        final = lab.root / "sessions" / session["id"] / "final.json"
        ended = getattr(lab, '_mobile_ended_sessions', set())
        if not final.is_file() and session_end_key(session) not in ended:
            end_session(lab, session)
        wait_for(final.is_file)
        for key in ("shell_pid", "host_pid"):
            wait_for(lambda: exited(session[key]))
    lab.sessions.clear()
    if hasattr(lab, '_mobile_ended_sessions'):
        lab._mobile_ended_sessions.clear()


@contextmanager
def devices(binary, parent, app_store=None, tasks=False, payload=None, observe_gateway=None):
    """Provision only disposable test identities. Refuse to reuse an existing store."""
    with tempfile.TemporaryDirectory(prefix="m-", dir=parent) as name:
        root = Path(name)
        lab = Lab(root / "rt", binary / "khor-node", binary / "khor-session-host")
        route, peer = binary / "khor-route", binary / "khor-peer"
        service = None
        try:
            lab.start()
            lab.ready()
            create = dict(request="mobile-terminal", cwd=str(lab.root), program="/bin/sh", args=["-i"])
            created = wire(lab.endpoint(), {"Create": create})
            if created["ok"]:
                session = created["value"]
            else:
                # A cold platform launch may outlive the first request. Reconcile
                # the same creation, never issue a second Create.
                query = {"CreateReceipt": {"request": create["request"]}}
                assert created["value"].get("reconcile") == query
                session = wait_for(lambda: lab.call(query).get("session"))
            lab.sessions.append(session)
            a, b = app_store or root / "a", root / "b"
            assert not a.exists() and not a.is_symlink()
            aid, bid = [run(route, "init", store)["id"] for store in (a, b)]
            run(route, "pair", a, bid)
            run(route, "pair", b, aid)
            source = root / "file"
            source.write_bytes(payload if payload is not None else bytes(range(256)) * 80)
            run(peer, "publish-resource", b, "file", "document", source)
            gateway = binary / "khor-task" if tasks else route
            if tasks:
                run(gateway, "init", b)
            service, hint = serve(gateway, b, root, runtime=lab.root)
            if observe_gateway is not None:
                observe_gateway(service)
            run(peer, "grant-resource", b, "file", "document", aid, 60000)
            entries = run(route, "catalog", a, BIND, bid, hint)["entries"]
            generation = next(e["generation"] for e in entries if e["resource"] == "document")
            selection = dict(actor=aid, node=bid, session=session["id"],
                             generation=session["generation"], attachment="mobile-view",
                             write=True, bind=BIND, hint=hint,
                             file=dict(resource="document", generation=generation))

            def permit(granted=True):
                if granted:
                    run(peer, "grant-terminal", b, lab.root, aid, session["id"], "write")
                else:
                    run(peer, "revoke-terminal", b, aid, session["id"])

            def restart():
                nonlocal service
                service.terminate()
                service.wait(timeout=10)
                service, address = serve(gateway, b, root, bind=hint, runtime=lab.root)
                if observe_gateway is not None:
                    observe_gateway(service)
                assert address == hint

            parts = (dict(version=1, store=str(a), network=False, selection=selection),
                     lab, session, permit, source)
            yield parts + (restart,) if tasks else parts
        finally:
            if service is not None:
                if service.poll() is None:
                    service.terminate()
                service.wait(timeout=10)
            try:
                finish_sessions(lab)
            finally:
                lab.cleanup()


class Request(c.Structure):
    _fields_ = [("length", c.c_uint32), ("data", c.c_uint8 * 8192)]

    @staticmethod
    def packet(value):
        body = json.dumps(value, separators=(",", ":")).encode()
        packet = Request()
        packet.length = len(body)
        packet.data[:len(body)] = body
        return packet


class Reply(c.Structure):
    _fields_ = [("code", c.c_int32), ("length", c.c_uint32), ("handle", c.c_uint64),
                ("route", c.c_uint64), ("sequence", c.c_uint64), ("pending", c.c_uint64)]


class Page(c.Structure):
    _fields_ = [("code", c.c_int32), ("length", c.c_uint32), ("data", c.c_uint8 * 4096)]


class Bridge:
    def __init__(self, binary):
        extension = ".dylib" if sys.platform == "darwin" else ".so"
        library = c.CDLL(str(binary / ("libkhor_mobile_transport" + extension)))
        for method, args, result in (
            ("directory", [Request], Page),
            ("task", [Request], Page),
            ("task_epoch", [], c.c_uint64),
            ("task_reset", [], None),
            ("open", [Request], Reply),
            ("call", [c.c_uint64, c.c_uint64, Request], Reply),
            ("page", [c.c_uint64, c.c_uint64, c.c_uint64, c.c_uint32], Page),
            ("close", [c.c_uint64], c.c_int32),
        ):
            function = getattr(library, "khor_transport_" + method)
            function.argtypes, function.restype = args, result
            setattr(self, method, function)

    def act(self, view, op, expected=0, **kwargs):
        reply = self.call(view.handle, view.route, Request.packet(dict(op=op, **kwargs)))
        assert reply.code == expected, (op, reply.code)
        if expected:
            assert not reply.length
            return None
        assert reply.handle == view.handle
        view.route, view.sequence = reply.route, reply.sequence
        body = bytearray()
        for index in range((reply.length + 4095) // 4096):
            page = self.page(view.handle, view.route, view.sequence, index)
            assert page.code == 0
            body.extend(page.data[:page.length])
        assert len(body) == reply.length
        return json.loads(body)


def verify(binary, parent):
    bridge = Bridge(binary)
    with devices(binary, parent) as (launch, lab, session, permit, source):
        selection = launch["selection"]
        assert bridge.open(Request.packet(launch)).code == -1  # pairing alone
        permit()
        wrong = dict(launch, selection=dict(selection, actor=selection["node"]))
        assert bridge.open(Request.packet(wrong)).code == -1
        lab.input(session, 99, "printf BASE\n")
        view = bridge.open(Request.packet(launch))
        assert view.code == 0, view.code

        def act(op, **kwargs):
            return bridge.act(view, op, **kwargs)

        try:
            first = act("file", offset=0)["value"]
            assert bytes(first["bytes"]) == source.read_bytes()[:16384]
            old_route, old_page = view.route, view.sequence
            payload = list(b"printf X >> side-effect; printf 'MOBILE_%s\\n' READY\n")
            # Lose the native callback without replaying the operation.
            bridge.call(view.handle, view.route, Request.packet(dict(op="input", bytes=payload)))
            wait_for(lambda: (lab.root / "side-effect").read_bytes() == b"X")
            assert act("suspend")["kind"] == "suspended"
            assert bridge.page(view.handle, old_route, old_page, 0).code == -2
            act("read", cursor=0, expected=-1)
            act("reconnect", bind=BIND, hint="not-an-address", expected=-7)
            assert act("reconnect", bind=BIND, hint=selection["hint"])["write"]
            assert bridge.call(view.handle, old_route, Request.packet(dict(op="read", cursor=0))).code == -2
            assert act("receipt", request=100)["delivered"]
            act("receipt", request=101, expected=-1)
            act("input", request=100, bytes=payload, expected=-4)
            output = act("read", cursor=0)["value"]
            assert b"MOBILE_READY" in bytes(output["bytes"])
            assert act("read", cursor=output["next"])["kind"] == "output"
            assert lab.call({"History": {"session": session["id"]}})["session"]["shell_pid"] == session["shell_pid"]
            assert (lab.root / "side-effect").read_bytes() == b"X"
            second = act("file", offset=16384)["value"]
            assert bytes(first["bytes"] + second["bytes"]) == source.read_bytes()
            source.write_bytes(b"changed")
            act("file", offset=0, expected=-9)
            act("suspend")
            permit(False)
            permit()
            act("reconnect", bind=BIND, hint=selection["hint"], expected=-5)
            act("read", cursor=0, expected=-1)
        finally:
            assert bridge.close(view.handle) == 0
            assert bridge.close(view.handle) == -2

        for _ in range(10):
            read_only = dict(launch, selection=dict(selection, write=False))
            view = bridge.open(Request.packet(read_only))
            assert view.code == 0
            try:
                act("read", cursor=0)
                act("input", bytes=[65], expected=-1)
                assert act("detach")["kind"] == "detached"
                act("read", cursor=0, expected=-1)
            finally:
                assert bridge.close(view.handle) == 0
            assert bridge.page(view.handle, view.route, view.sequence, 0).code == -2
        view = bridge.open(Request.packet(launch))
        assert view.code == 0
        try:
            receipt = act("input", bytes=list(b"printf AFTER_REOPEN\n"))
            assert receipt["request"] == 101
            wait_for(lambda: act("receipt", request=101)["delivered"])
            assert act("detach")["kind"] == "detached"
            act("read", cursor=0, expected=-1)
        finally:
            assert bridge.close(view.handle) == 0
        print(json.dumps(dict(transport="authenticated loopback QUIC", receipts=1,
                              side_effects=1, file_bytes=20480, same_pid=True,
                              replaced_grant="denied", retired_route="denied", releases=12)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("bin", "root"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    verify(args.bin.resolve(), args.root.resolve())
