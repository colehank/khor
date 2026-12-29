#!/usr/bin/env python3
"""Check explicit candidate verification, a fresh device, grants and removal."""
import argparse
import json
from pathlib import Path
import sys

sys.dont_write_bytecode = True
from transport import Bridge, Request, devices, run


def verify(binary, parent):
    bridge = Bridge(binary)
    with devices(binary, parent, tasks=True) as (launch, lab, session, _, source, _):
        store = source.parent / "phone"
        b = source.parent / "b"
        peer = binary / "khor-peer"
        node = launch["selection"]["node"]
        actor = None

        def call(op, expected=0, **fields):
            if actor and op not in ("identity", "initialize"):
                fields.setdefault("actor", actor)
            request = dict(version=1, store=str(store), action=dict(op=op, **fields))
            reply = bridge.directory(Request.packet(request))
            assert reply.code == expected, (op, reply.code)
            if expected:
                assert reply.length == 0 and not any(reply.data)
                return
            return json.loads(bytes(reply.data[:reply.length]))

        assert call("identity") == {"actor": None} and not store.exists()
        actor = call("initialize")["actor"]
        assert actor and actor != node
        call("initialize", -1)
        assert call("identity") == {"actor": actor}
        args = {key: launch["selection"][key] for key in ("bind", "hint", "node")}
        call("catalog", -1, **args)
        call("preview", -7, **args)
        assert call("peers", offset=0)["ids"] == []
        run(peer, "pair", b, actor)
        first = call("preview", **args)
        assert 0 < first["seconds"] <= 60
        call("catalog", -1, **args)
        call("cancel", node=node, proposal=first["proposal"])
        call("confirm", -1, node=node, proposal=first["proposal"])
        second = call("preview", **args)["proposal"]
        pick = call("preview", **args)["proposal"]
        call("confirm", -1, node=node, proposal=second)
        call("confirm", -1, node=launch["selection"]["actor"], proposal=pick)
        call("confirm", -1, actor=node, node=node, proposal=pick)
        assert call("peers", offset=0)["ids"] == []
        assert call("confirm", node=node, proposal=pick)["paired"]
        call("confirm", -1, node=node, proposal=pick)
        assert call("peers", offset=0)["ids"] == [node]
        assert call("catalog", **args)["entries"] == []
        run(peer, "grant-terminal", b, lab.root, actor, session["id"], "write")
        run(peer, "grant-resource", b, "file", "document", actor, 60000)
        result = call("catalog", **args)
        assert result["sourcesConfirmed"] and result["next"] is None
        entries = {(e["kind"], e["capability"]): e for e in result["entries"]}
        assert set(entries) == {("session", "input"), ("session", "view"), ("file", "read")}
        shell = entries["session", "input"]
        assert shell["resource"] == session["id"] and shell["inputReady"]
        assert shell["generation"] == session["generation"] and shell["availability"] == "available"
        assert entries["file", "read"]["resource"] == "document"
        assert str(source) not in json.dumps(result)
        run(peer, "revoke-terminal", b, actor, session["id"])
        assert [e["kind"] for e in call("catalog", **args)["entries"]] == ["file"]
        assert not call("remove", node=node)["paired"]
        assert call("peers", offset=0)["ids"] == []
        call("catalog", -1, **args)
        call("confirm", -1, node=node, proposal=pick)
        assert call("identity") == {"actor": actor}
        print(json.dumps(dict(device_created=True, candidate_only_no_rights=True, cancelled=True,
                              replacement_protected=True, active_grants=3, removed=True)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("bin", "root"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    verify(args.bin.resolve(), args.root.resolve())
