#!/usr/bin/env python3
"""Real in-flight revoke/expiry, restart, and lost replies; no business retry."""
import argparse
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode = True
from egress import run, serve


def verify(binary, parent):
    root = Path(tempfile.mkdtemp(prefix="limits-", dir=parent))
    os.chmod(root, 0o700)
    counts, events = [], {}
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            start, closed, release = events.setdefault(self.path, (threading.Event(), threading.Event(), threading.Event()))
            start.set()
            try:
                if self.path.startswith("/lost/"):
                    assert release.wait(8)
                self.send_response(200)
                self.send_header("Content-Length", "200")
                self.end_headers()
                for _ in range(200):
                    self.wfile.write(b"x")
                    self.wfile.flush()
                    if not self.path.startswith("/fast/"):
                        time.sleep(.03)
            except (BrokenPipeError, ConnectionResetError):
                pass
            finally:
                closed.set()
        def log_message(self, *_):
            pass
    target = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Target)
    target.daemon_threads = True
    threading.Thread(target=target.serve_forever, daemon=True).start()
    a, b, c = [root / name for name in ("a", "b", "c")]
    aid, bid, cid = [run(binary, "init", store)["id"] for store in (a, b, c)]
    for store, peer in [(a,bid),(b,aid),(b,cid),(c,bid)]:
        run(binary,"pair",store,peer)
    destination = "127.0.0.1:" + str(target.server_port)
    exit_info = run(binary,"publish-exit",c,"exit",destination)
    processes = []
    clients = []
    try:
        cp,caddr = serve(binary,c,root)
        processes.append(cp)
        route = run(binary,"publish-route",b,"route",cid,caddr,"exit",exit_info["generation"],destination)
        bp,baddr = serve(binary,b,root)
        processes.append(bp)
        def grants(bttl=60000, cttl=60000):
            run(binary,"grant-route",b,"route",aid,bttl)
            run(binary,"grant-exit",c,"exit",bid,aid,cttl)
        grants()
        def request(sequence,path):
            path_file = root / (str(sequence)+".json")
            path_file.write_text(json.dumps({"route":route,"request":sequence,"path":path}))
            os.chmod(path_file,0o600)
            return path_file
        def call(sequence,path,command="fetch"):
            return run(binary,command,a,"127.0.0.1:0",bid,baddr,request(sequence,path))
        def begin(sequence,path):
            event = (threading.Event(),threading.Event(),threading.Event())
            events[path] = event
            process = subprocess.Popen([str(binary),"fetch",str(a),"127.0.0.1:0",bid,baddr,str(request(sequence,path))],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            clients.append(process)
            assert event[0].wait(5), ("target was not reached",path)
            return process,event
        samples = []
        for sequence,mode in enumerate(("c-revoke","b-revoke","c-expire","b-expire"),10):
            grants(1500 if mode == "b-expire" else 60000,1500 if mode == "c-expire" else 60000)
            process,event = begin(sequence,"/stream/"+str(sequence))
            started = time.monotonic()
            if mode.endswith("revoke"):
                if mode.startswith("c"):
                    run(binary,"grant-exit",c,"exit",bid,aid,0)
                else:
                    run(binary,"grant-route",b,"route",aid,0)
            stdout,stderr = process.communicate(timeout=4)
            assert process.returncode == 0, stderr
            result = json.loads(stdout)
            assert result["state"] in ("unknown","denied") and result["response"] is None, result
            assert event[1].wait(2), "revoked TCP stream remained open"
            samples.append({"mode":mode,"closed_ms":round((time.monotonic()-started)*1000)})
        grants()
        process,event = begin(20,"/lost/20")
        process.kill()
        process.communicate(timeout=5)
        event[2].set()
        result = call(20,"/lost/20","receipt")
        assert result["state"] in ("unknown","complete"), result
        again = call(20,"/lost/20")
        assert again["state"] in ("unknown","complete") and counts.count("/lost/20") == 1
        # Stop only our C. The pinned destination is never replaced or tried locally.
        cp.terminate(); cp.wait(timeout=5)
        before = len(counts)
        assert call(21,"/fast/21")["state"] == "unknown" and len(counts) == before
        cp,caddr2 = serve(binary,c,root,caddr)
        processes.append(cp)
        assert caddr2 == caddr
        grants()
        restored = call(22,"/fast/22")
        assert restored["state"] == "complete" and counts.count("/fast/22") == 1, restored
        bp.terminate(); bp.wait(timeout=5)
        bp,baddr2 = serve(binary,b,root,baddr)
        processes.append(bp)
        assert baddr2 == baddr
        denied = call(23,"/fast/23")
        assert denied["state"] == "denied" and "/fast/23" not in counts
        grants()
        assert call(22,"/fast/22","receipt")["state"] == "denied"
        assert call(22,"/fast/22")["state"] == "unknown" and counts.count("/fast/22") == 1
        assert call(24,"/fast/24")["state"] == "complete"
        for sequence in range(30,48):
            assert call(sequence,"/fast/"+str(sequence))["state"] == "complete"
        before = len(counts)
        assert call(24,"/fast/24","receipt")["state"] == "retired"
        assert call(24,"/fast/24")["state"] == "retired" and len(counts) == before
        assert call(48,"/fast/48")["state"] == "complete"
        print(json.dumps({"active":samples,"lost_reply_target_gets":counts.count("/lost/20"),"same_identity_restart":True,"no_fallback":True,"regranted_old_body":False,"retention":16,"new_request_after_retirement":True}))
    finally:
        for event in events.values():
            event[2].set()
        for process in clients + processes:
            if process.poll() is None:
                process.terminate()
        for process in clients + processes:
            process.wait(timeout=10)
        target.shutdown(); target.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--route",type=Path,required=True)
    parser.add_argument("--root",type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.root.resolve())
