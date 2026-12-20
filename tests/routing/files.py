#!/usr/bin/env python3
"""Real authenticated QUIC file reads. All files/processes are private to --root."""
import argparse
import json
import os
from pathlib import Path
import selectors
import subprocess
import tempfile


def run(route, *args, ok=True):
    result = subprocess.run([str(route), *map(str, args)], text=True, capture_output=True, timeout=15)
    assert (result.returncode == 0) == ok, (args[0], result.stdout, result.stderr)
    return json.loads(result.stdout) if ok else None


def verify(route, peer, root):
    root = Path(tempfile.mkdtemp(prefix="files-", dir=root))
    os.chmod(root, 0o700)
    stores = [root / name for name in ("a", "b", "unauthorized")]
    a, b, denied = stores
    aid, bid, _ = [run(route, "init", store)["id"] for store in stores]
    run(route, "pair", a, bid)
    run(route, "pair", b, aid)
    source = root / "source"
    content = bytes(range(256)) * 129
    source.write_bytes(content)
    run(peer, "publish-resource", b, "file", "document", source)
    server = subprocess.Popen([str(route), "serve", str(b), "127.0.0.1:0"], text=True, stdout=subprocess.PIPE, stderr=(root / "server.log").open("w"))
    try:
        ready = selectors.DefaultSelector()
        ready.register(server.stdout, selectors.EVENT_READ)
        assert ready.select(10), "routing service did not become ready"
        address = json.loads(server.stdout.readline())["addresses"][0]
        run(peer, "grant-resource", b, "file", "document", aid, 60000)
        entries = run(route, "catalog", a, "127.0.0.1:0", bid, address)["entries"]
        generation = next(e["generation"] for e in entries if e["resource"] == "document")

        def read(offset=0, revision=None, **kw):
            args = ["file", a, "127.0.0.1:0", bid, address, "document", generation, offset]
            if revision is not None:
                args.append(revision)
            return run(route, *args, **kw)

        first = read()
        assert bytes(first["bytes"]) == content[:16384] and not first["eof"]
        assert len(first["revision"]) == 64 and first["length"] == len(content)
        read(1, ok=False)
        second = read(16384, first["revision"])
        last = read(32768, first["revision"])
        assert bytes(first["bytes"] + second["bytes"] + last["bytes"]) == content
        assert last["eof"] and first["node"] == bid
        assert read(len(content), first["revision"])["bytes"] == []
        read(len(content) + 1, first["revision"], ok=False)
        local = run(route, "local-file", b, "document", generation, 0)
        assert local["bytes"] == first["bytes"]
        run(route, "file", denied, "127.0.0.1:0", bid, address, "document", generation, 0, ok=False)
        run(route, "file", a, "127.0.0.1:0", bid, address, "document", "wrong-generation", 0, ok=False)
        run(peer, "grant-resource", b, "file", "document", aid, 0)
        read(ok=False)
        run(peer, "grant-resource", b, "file", "document", aid, 60000)
        assert read()["bytes"] == first["bytes"]
        source.write_bytes(b"changed")
        read(0, first["revision"], ok=False)
        assert bytes(read()["bytes"]) == b"changed"
        # Publication authorizes a provider path. A fresh read may select its new
        # regular file; continuing the original revision must fail closed.
        replacement = root / "regular-replacement"
        replacement.write_bytes(b"replacement")
        replacement.replace(source)
        read(0, first["revision"], ok=False)
        assert bytes(read()["bytes"]) == b"replacement"
        source.write_bytes(b"")
        empty = read()
        assert empty["length"] == 0 and empty["bytes"] == [] and empty["eof"]
        read(1, empty["revision"], ok=False)
        source.write_bytes(b"x" * 16384)
        exact = read()
        assert exact["eof"] and len(exact["bytes"]) == 16384
        assert read(16384, exact["revision"])["eof"]
        replacement = root / "replacement"
        replacement.write_bytes(b"secret")
        source.unlink()
        source.symlink_to(replacement)
        read(ok=False)
        source.unlink()
        source.write_bytes(content)
        run(peer, "publish-resource", b, "file", "document", source)
        read(ok=False)
        print(json.dumps({"file_chunks": 3, "actual_bytes": len(content), "local": True, "unauthorized": "denied", "revoked": "denied", "revision_changed": "denied", "symlink": "denied", "republished": "denied"}))
    finally:
        server.terminate()
        server.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--route", type=Path, required=True)
    parser.add_argument("--peer", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    args = parser.parse_args()
    verify(args.route.resolve(), args.peer.resolve(), args.root.resolve())
