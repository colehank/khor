#!/usr/bin/env python3
"""Revoke at exact journal IO boundaries in a private, test-only Host process."""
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


def verify(binary, interposer, parent):
    root = Path(tempfile.mkdtemp(prefix="release-",dir=parent))
    os.chmod(root,0o700)
    counts = []
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            data = b"\xff"*32768 if self.path == "/reconcile" else b"x"
            self.send_response(200); self.send_header("Content-Length",str(len(data))); self.end_headers(); self.wfile.write(data)
        def log_message(self,*_):
            pass
    target = http.server.ThreadingHTTPServer(("127.0.0.1",0),Target)
    threading.Thread(target=target.serve_forever,daemon=True).start()
    results = []
    try:
        for mode in ("complete","receipt","reconcile"):
            case = root/mode; case.mkdir(mode=0o700)
            a,b,c = [case/name for name in ("a","b","c")]
            aid,bid,cid = [run(binary,"init",store)["id"] for store in (a,b,c)]
            for store,peer in ((a,bid),(b,aid),(b,cid),(c,bid)):
                run(binary,"pair",store,peer)
            destination = "127.0.0.1:"+str(target.server_port)
            exit_info = run(binary,"publish-exit",c,"exit",destination)
            cp,caddr = serve(binary,c,case)
            bp = client = None
            gate = case/"gate"
            try:
                route = run(binary,"publish-route",b,"route",cid,caddr,"exit",exit_info["generation"],destination)
                env = os.environ.copy()
                env.update(LD_PRELOAD=str(interposer),KHOR_ROUTE_TEST_ROOT=str(b),KHOR_ROUTE_TEST_GATE=str(gate),KHOR_ROUTE_TEST_MODE="complete" if mode == "reconcile" else mode)
                bp,baddr = serve(binary,b,case,env=env)
                run(binary,"grant-route",b,"route",aid,60000)
                run(binary,"grant-exit",c,"exit",bid,aid,60000)
                request = case/"request.json"
                request.write_text(json.dumps({"route":route,"request":1,"path":"/"+mode})); request.chmod(0o600)
                command = [str(binary),"fetch",str(a),"127.0.0.1:0",bid,baddr,str(request)]
                if mode == "receipt":
                    assert run(binary,*command[1:])["state"] == "complete"
                    command[1] = "receipt"
                Path(str(gate)+".armed").touch(mode=0o600)
                started = time.monotonic()
                client = subprocess.Popen(command,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
                deadline = time.monotonic()+5
                while not Path(str(gate)+".entered").exists():
                    assert time.monotonic()<deadline,"journal boundary not reached"
                    time.sleep(.01)
                if mode == "reconcile":
                    # The first response cannot finish within 5s. Only one read-only
                    # original-ID query can recover the already completed result.
                    stdout,stderr = client.communicate(timeout=8)
                    assert client.returncode == 0,stderr
                    outcome = json.loads(stdout)
                    elapsed = time.monotonic()-started
                    assert 4.8 <= elapsed < 8 and outcome["state"] == "complete",(elapsed,outcome["state"])
                    assert outcome["response"]["bytes"] == [255]*32768 and counts.count("/reconcile") == 1
                    Path(str(gate)+".release").touch(mode=0o600)
                    results.append({"boundary":mode,"target_gets":1,"completed_by_original_receipt":True,"elapsed_ms":round(elapsed*1000)})
                    continue
                run(binary,"grant-route",b,"route",aid,0)
                Path(str(gate)+".release").touch(mode=0o600)
                stdout,stderr = client.communicate(timeout=5)
                assert client.returncode == 0,stderr
                outcome = json.loads(stdout)
                assert outcome["state"] in ("unknown","denied") and outcome["response"] is None,outcome
                assert run(binary,"receipt",a,"127.0.0.1:0",bid,baddr,request)["state"] == "denied"
                run(binary,"grant-route",b,"route",aid,60000)
                restored = run(binary,"receipt",a,"127.0.0.1:0",bid,baddr,request)
                assert restored["state"] == "denied" and restored["response"] is None,restored
                assert run(binary,"fetch",a,"127.0.0.1:0",bid,baddr,request)["state"] == "unknown"
                assert counts.count("/"+mode) == 1
                results.append({"boundary":mode,"revoked_body":False,"regranted_old_body":False,"target_gets":1})
            finally:
                Path(str(gate)+".release").touch(mode=0o600)
                for process in (client,bp,cp):
                    if process is not None and process.poll() is None:
                        process.terminate()
                for process in (client,bp,cp):
                    if process is not None:
                        process.wait(timeout=10)
        print(json.dumps({"release_boundaries":results}))
    finally:
        target.shutdown(); target.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--route",type=Path,required=True)
    parser.add_argument("--interposer",type=Path,required=True)
    parser.add_argument("--root",type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.interposer.resolve(),args.root.resolve())
