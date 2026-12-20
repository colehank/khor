#!/usr/bin/env python3
"""Old/new actual builds: both wire directions, original journal and rollback."""
import argparse
import http.server
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
sys.dont_write_bytecode = True
from egress import run, serve


def verify(binary, old, parent):
    root = Path(tempfile.mkdtemp(prefix="compatibility-",dir=parent)); root.chmod(0o700)
    counts = []
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            data = b"\xff" * 32768 if self.path == "/max" else b"legacy"
            self.send_response(200); self.send_header("Content-Length",str(len(data))); self.end_headers(); self.wfile.write(data)
        def log_message(self,*_): pass
    target = http.server.ThreadingHTTPServer(("127.0.0.1",0),Target)
    threading.Thread(target=target.serve_forever,daemon=True).start()
    a,b,c = [root/name for name in ("a","b","c")]
    aid,bid,cid = [run(old,"init",store)["id"] for store in (a,b,c)]
    for store,peer in ((a,bid),(b,aid),(b,cid),(c,bid)): run(old,"pair",store,peer)
    destination = "127.0.0.1:"+str(target.server_port)
    exit_info = run(old,"publish-exit",c,"exit",destination)
    processes = []
    try:
        cp,caddr = serve(old,c,root); processes.append(cp)
        route = run(old,"publish-route",b,"route",cid,caddr,"exit",exit_info["generation"],destination)
        bp,baddr = serve(old,b,root); processes.append(bp)
        run(old,"grant-route",b,"route",aid,60000)
        run(old,"grant-exit",c,"exit",bid,aid,60000)
        request = root/"request.json"
        def call(client,sequence,path,command="fetch"):
            request.write_text(json.dumps({"route":route,"request":sequence,"path":path})); request.chmod(0o600)
            return run(client,command,a,"127.0.0.1:0",bid,baddr,request)
        legacy = call(old,1,"/legacy")
        assert legacy["state"] == "complete"
        bp.terminate(); bp.wait(timeout=5)
        bp,address = serve(binary,b,root,baddr); processes.append(bp); assert address == baddr
        run(binary,"grant-route",b,"route",aid,60000)
        assert call(binary,1,"/legacy","receipt") == legacy
        assert call(binary,1,"/legacy") == legacy and counts == ["/legacy"]
        assert call(old,2,"/old-client")["state"] == "complete"
        maximum = call(binary,3,"/max")
        assert maximum["state"] == "complete" and maximum["response"]["bytes"] == [255]*32768
        assert call(old,3,"/max","receipt") == maximum
        bp.terminate(); bp.wait(timeout=5)
        bp,address = serve(old,b,root,baddr); processes.append(bp); assert address == baddr
        run(old,"grant-route",b,"route",aid,60000)
        assert call(old,3,"/max","receipt") == maximum
        assert call(binary,3,"/max","receipt") == maximum
        assert counts == ["/legacy","/old-client","/max"]
        print(json.dumps({"wire_directions":2,"old_cli_stdout":"unchanged byte array","legacy_journal":True,"rollback":True,"target_gets":3}))
    finally:
        for process in processes:
            if process.poll() is None: process.terminate()
        for process in processes: process.wait(timeout=10)
        target.shutdown(); target.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--route",type=Path,required=True)
    parser.add_argument("--old-route",type=Path,required=True)
    parser.add_argument("--root",type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.old_route.resolve(),args.root.resolve())
