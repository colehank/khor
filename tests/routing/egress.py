#!/usr/bin/env python3
"""Three private device identities and a controlled loopback HTTP target."""
import argparse
import http.server
import json
import os
from pathlib import Path
import selectors
import subprocess
import tempfile
import threading


def run(binary, *args, ok=True):
    result = subprocess.run([str(binary), *map(str, args)], capture_output=True, text=True, timeout=15)
    assert (result.returncode == 0) == ok, (args[0], result.stdout, result.stderr)
    return json.loads(result.stdout) if ok else None


def serve(binary, store, root, bind="127.0.0.1:0", runtime=None, env=None):
    command = [str(binary), "serve", str(store), bind]
    if runtime is not None:
        command.append(str(runtime))
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=(root / (store.name + ".log")).open("w"), text=True, env=env)
    ready = selectors.DefaultSelector()
    ready.register(process.stdout, selectors.EVENT_READ)
    assert ready.select(10), "routing service not ready"
    return process, json.loads(process.stdout.readline())["addresses"][0]


def verify(binary, root):
    root = Path(tempfile.mkdtemp(prefix="egress-", dir=root))
    os.chmod(root, 0o700)
    counts = []
    class Target(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def do_GET(self):
            counts.append(self.path)
            if self.path == "/max-chunked":
                self.send_response(200)
                self.send_header("Transfer-Encoding", "chunked")
                self.end_headers()
                for _ in range(8):
                    self.wfile.write(b"1000\r\n" + b"\xff" * 4096 + b"\r\n")
                    self.wfile.flush()
                self.wfile.write(b"0\r\n\r\n")
                self.wfile.flush()
                return
            data = b"\xff" * (32768 if self.path == "/max" else 32769) if self.path in ("/max", "/over") else b"through-explicit-exit"
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        def log_message(self, *_):
            pass
    target = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Target)
    worker = threading.Thread(target=target.serve_forever, daemon=True)
    worker.start()
    a, b, c = [root / name for name in ("a", "b", "c")]
    aid, bid, cid = [run(binary, "init", store)["id"] for store in (a, b, c)]
    for store, peer in [(a, bid), (b, aid), (b, cid), (c, bid)]:
        run(binary, "pair", store, peer)
    destination = "127.0.0.1:" + str(target.server_port)
    exit_info = run(binary, "publish-exit", c, "exit", destination)
    processes = []
    try:
        cp, caddr = serve(binary, c, root)
        processes.append(cp)
        route = run(binary, "publish-route", b, "chosen", cid, caddr, "exit", exit_info["generation"], destination)
        bp, baddr = serve(binary, b, root)
        processes.append(bp)
        run(binary, "grant-route", b, "chosen", aid, 60000)
        run(binary, "grant-exit", c, "exit", bid, bid, 60000)
        choices = run(binary, "routes", a, "127.0.0.1:0", bid, baddr)
        assert choices == [route]
        request = root / "request.json"
        def call(sequence, command="fetch", path="/controlled"):
            request.write_text(json.dumps({"route": route, "request": sequence, "path": path}))
            os.chmod(request, 0o600)
            return run(binary, command, a, "127.0.0.1:0", bid, baddr, request)
        denied_delegate = call(1)
        assert denied_delegate["state"] == "unknown" and not counts, denied_delegate
        run(binary, "grant-exit", c, "exit", bid, aid, 60000)
        result = call(2)
        assert result["state"] == "complete", result
        assert bytes(result["response"]["bytes"]) == b"through-explicit-exit"
        assert counts == ["/controlled"]
        assert call(2, "receipt") == result and counts == ["/controlled"]
        assert call(2) == result and counts == ["/controlled"]
        maximum = call(3, path="/max")
        assert maximum["state"] == "complete" and maximum["response"]["bytes"] == [255] * 32768, maximum["state"]
        assert call(3, "receipt", "/max") == maximum
        over = call(4, path="/over")
        assert over["state"] == "unknown" and over["response"] is None
        assert call(4, "receipt", "/over")["state"] == "unknown"
        assert call(4, path="/over")["state"] == "unknown"
        assert counts == ["/controlled", "/max", "/over"]
        segmented = call(5, path="/max-chunked")
        assert segmented["state"] == "complete" and segmented["response"]["bytes"] == [255] * 32768
        assert call(5,"receipt","/max-chunked") == segmented
        run(binary, "grant-route", b, "chosen", bid, 60000)
        request.write_text(json.dumps({"route": route, "request": 1, "path": "/local-owner"}))
        local = run(binary, "local-fetch", b, "127.0.0.1:0", request)
        assert local["state"] == "complete" and local["actor"] == bid
        assert run(binary, "local-receipt", b, "127.0.0.1:0", request) == local
        assert counts == ["/controlled", "/max", "/over", "/max-chunked", "/local-owner"]
        run(binary, "grant-route", b, "chosen", aid, 0)
        assert call(6)["state"] == "denied" and len(counts) == 5
        print(json.dumps({"roles": 3, "target_gets": len(counts), "self_only_not_delegated": True, "same_id_not_replayed": True, "revoked": True}))
    finally:
        for process in processes:
            process.terminate()
        for process in processes:
            process.wait(timeout=10)
        target.shutdown()
        target.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--route", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    args = parser.parse_args()
    verify(args.route.resolve(), args.root.resolve())
