#!/usr/bin/env python3
"""The selected real PTY survives view, gateway and Node replacement unchanged."""
import argparse
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time
sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"runtime"))
from verify import Lab, wait_for
from egress import run, serve


def receive(process):
    assert select.select([process.stdout],[],[],10)[0], "missing terminal reply"
    line = process.stdout.readline()
    assert line, "terminal closed without a reply"
    return json.loads(line)


def act(process,action):
    process.stdin.write(json.dumps(action)+"\n"); process.stdin.flush()
    return receive(process)


def verify(binary,peer,node,host,parent):
    root = Path(tempfile.mkdtemp(prefix="terminal-",dir=parent)); root.chmod(0o700)
    lab = Lab(root/"runtime",node,host)
    clients,services = [],[]
    try:
        node_process = lab.start(); lab.ready()
        session = lab.create("selected-terminal",args=["-i"])
        a,b = root/"a",root/"b"
        aid,bid = [run(binary,"init",store)["id"] for store in (a,b)]
        run(binary,"pair",a,bid); run(binary,"pair",b,aid)
        service,address = serve(binary,b,root,runtime=lab.root); services.append(service)
        run(peer,"grant-terminal",b,lab.root,aid,session["id"],"write")
        def view(mode="write",generation=None):
            process = subprocess.Popen([str(binary),"terminal",str(a),"127.0.0.1:0",bid,address,session["id"],generation or session["generation"],"original-view",mode],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=(root/(str(len(clients))+".stderr")).open("w"),text=True)
            clients.append(process)
            reply = receive(process)
            return process,reply
        first,attached = view()
        assert attached["ok"] and attached["value"]["session"]["shell_pid"] == session["shell_pid"]
        assert "grant" not in attached["value"]
        command = list(b"printf X >> side-effect; printf 'ROUTING_READY\\n'\n")
        reply = act(first,{"op":"input","request":"100","bytes":command})
        assert reply["ok"], reply
        if reply["value"].get("state") == "unknown":
            wait_for(lambda: act(first,{"op":"receipt","request":"100"})["value"].get("state") == "delivered")
        wait_for(lambda: (lab.root/"side-effect").read_bytes() == b"X")
        output = act(first,{"op":"read","cursor":0}); assert output["ok"]
        cursor = output["value"]["next"]
        first.kill(); first.wait(timeout=5)
        second,resumed = view("resume")
        assert resumed["ok"] and resumed["value"]["session"]["shell_pid"] == session["shell_pid"]
        assert act(second,{"op":"receipt","request":"100"})["value"]["state"] == "delivered"
        assert act(second,{"op":"read","cursor":cursor})["ok"]
        node_process.terminate(); node_process.wait(timeout=5)
        lab.start(); lab.ready()
        assert act(second,{"op":"read","cursor":cursor})["ok"]
        assert lab.call({"History":{"session":session["id"]}})["session"]["shell_pid"] == session["shell_pid"]
        service.terminate(); service.wait(timeout=5)
        second.terminate(); second.wait(timeout=5)
        service,address2 = serve(binary,b,root,bind=address,runtime=lab.root); services.append(service)
        assert address2 == address
        third,reconnected = view("resume")
        assert reconnected["ok"] and reconnected["value"]["session"]["shell_pid"] == session["shell_pid"]
        assert act(third,{"op":"receipt","request":"100"})["value"]["state"] == "delivered"
        assert (lab.root/"side-effect").read_bytes() == b"X"
        wrong,denied = view("read","wrong-generation")
        assert not denied["ok"]
        wrong.wait(timeout=5)
        run(peer,"revoke-terminal",b,aid,session["id"])
        denied = act(third,{"op":"read","cursor":0})
        assert not denied["ok"]
        assert (lab.root/"side-effect").read_bytes() == b"X"
        print(json.dumps({"same_shell_pid":True,"view_resume":True,"node_restart":True,"gateway_restart":True,"input_side_effects":1,"stale_generation":"denied","revoked":"denied"}))
    finally:
        for process in clients+services:
            if process.poll() is None: process.terminate()
        for process in clients+services: process.wait(timeout=10)
        lab.cleanup()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for argument in ("route","peer","node","host","root"):
        parser.add_argument("--"+argument,type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.peer.resolve(),args.node.resolve(),args.host.resolve(),args.root.resolve())
