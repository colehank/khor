#!/usr/bin/env python3
"""Four actual borrowed flows cannot consume an unrelated selected PTY's work."""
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
from terminal import act, receive, Lab, wait_for


def sample(pid):
    values = {}
    for line in Path('/proc/'+str(pid)+'/status').read_text().splitlines():
        if line.startswith(('VmRSS:','VmHWM:','Threads:')):
            key,value,*_ = line.split(); values[key[:-1]] = int(value)
    return values


def children(pid):
    return {int(child) for thread in Path('/proc/'+str(pid)+'/task').iterdir() for child in (thread/'children').read_text().split()}


def verify(binary,peer,node,host,parent):
    root = Path(tempfile.mkdtemp(prefix='pressure-',dir=parent)); root.chmod(0o700)
    lab = Lab(root/'runtime',node,host)
    counts,events = [],{}
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path); events[self.path].set()
            self.send_response(200); self.send_header('Content-Length','200'); self.end_headers()
            try:
                for _ in range(200):
                    self.wfile.write(b'x'); self.wfile.flush(); time.sleep(.03)
            except (BrokenPipeError,ConnectionResetError): pass
        def log_message(self,*_): pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1',0),Target); target.daemon_threads = True
    threading.Thread(target=target.serve_forever,daemon=True).start()
    processes,services = [],[]
    stopped = threading.Event(); sampler = None
    try:
        np = lab.start(); lab.ready(); session = lab.create('pressure-shell',args=['-i'])
        initial_children = children(np.pid)
        a,b,c = [root/name for name in ('a','b','c')]
        aid,bid,cid = [run(binary,'init',store)['id'] for store in (a,b,c)]
        for store,identity in ((a,bid),(b,aid),(b,cid),(c,bid)): run(binary,'pair',store,identity)
        destination = '127.0.0.1:'+str(target.server_port)
        exit_info = run(binary,'publish-exit',c,'exit',destination)
        cp,caddr = serve(binary,c,root); services.append(cp)
        route = run(binary,'publish-route',b,'route',cid,caddr,'exit',exit_info['generation'],destination)
        bp,baddr = serve(binary,b,root,runtime=lab.root); services.append(bp)
        run(binary,'grant-route',b,'route',aid,60000); run(binary,'grant-exit',c,'exit',bid,aid,60000)
        run(peer,'grant-terminal',b,lab.root,aid,session['id'],'write')
        cold = sample(bp.pid); peak = dict(cold)
        def observe():
            while not stopped.wait(.005):
                for key,value in sample(bp.pid).items(): peak[key] = max(peak.get(key,0),value)
        sampler = threading.Thread(target=observe); sampler.start()
        for sequence in range(1,5):
            path = '/hold/'+str(sequence); events[path] = threading.Event()
            request = root/(str(sequence)+'.json'); request.write_text(json.dumps({'route':route,'request':sequence,'path':path})); request.chmod(0o600)
            process = subprocess.Popen([str(binary),'fetch',str(a),'127.0.0.1:0',bid,baddr,str(request)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            processes.append(process)
            assert events[path].wait(4),'actual flow not started'
        assert len(counts) == 4
        request = root/'overload.json'; request.write_text(json.dumps({'route':route,'request':5,'path':'/unaccepted'})); request.chmod(0o600)
        assert run(binary,'fetch',a,'127.0.0.1:0',bid,baddr,request)['state'] == 'denied'
        view = subprocess.Popen([str(binary),'terminal',str(a),'127.0.0.1:0',bid,baddr,session['id'],session['generation'],'pressure-view','write'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        processes.append(view)
        attached = receive(view)
        assert attached['ok'] and attached['value']['session']['shell_pid'] == session['shell_pid']
        started = time.monotonic()
        reply = act(view,{'op':'input','request':'100','bytes':list(b'printf X >> pressure-effect\n')})
        assert reply['ok'],reply
        if reply['value'].get('state') == 'unknown':
            wait_for(lambda: act(view,{'op':'receipt','request':'100'})['value'].get('state') == 'delivered')
        wait_for(lambda: (lab.root/'pressure-effect').read_bytes() == b'X')
        assert act(view,{'op':'read','cursor':0})['ok']
        input_ms = round((time.monotonic()-started)*1000)
        assert children(np.pid) == initial_children and session['host_pid'] in initial_children
        run(binary,'grant-route',b,'route',aid,0)
        for process in processes[:4]:
            stdout,stderr = process.communicate(timeout=8)
            assert process.returncode == 0,stderr
            assert json.loads(stdout)['state'] == 'unknown'
        assert len(counts) == 4 and (lab.root/'pressure-effect').read_bytes() == b'X'
        stopped.set(); sampler.join()
        print(json.dumps({'actual_flows':len(counts),'fifth':'denied','terminal_input_ms':input_ms,'terminal_side_effects':1,'node_children_unchanged':True,'cold_host':cold,'sampled_and_hwm_peak':peak,'sample_interval_ms':5}))
    finally:
        stopped.set()
        if sampler is not None: sampler.join()
        for process in processes+services:
            if process.poll() is None: process.terminate()
        for process in processes+services: process.wait(timeout=10)
        target.shutdown(); target.server_close(); lab.cleanup()


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    for name in ('route','peer','node','host','root'): parser.add_argument('--'+name,type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.peer.resolve(),args.node.resolve(),args.host.resolve(),args.root.resolve())
