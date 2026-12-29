#!/usr/bin/env python3
"""Real Host/QUIC/Relay/CONNECT outage matrix, no native renderer or HTTP replay."""
import argparse
import base64
import errno
import http.client
import json
import os
from pathlib import Path
import select
import signal
import socket
import socketserver
import subprocess
import sys
import threading
import time
from urllib.parse import urlparse
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'recovery'))
from relay_gate import RelayGate, header


def wait(check,seconds=5):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        if check(): return
        time.sleep(.02)
    raise TimeoutError('fixture_condition')


def lease(directory,selection):
    stream=socket.socket(socket.AF_UNIX); stream.settimeout(7)
    stream.connect(str(directory/'browser.sock'))
    body=json.dumps(selection).encode()
    stream.sendall(b'POST /browser/lease HTTP/1.1\r\nHost: local\r\nConnection: upgrade\r\nUpgrade: khor-browser-view-v1\r\nContent-Length: '+str(len(body)).encode()+b'\r\n\r\n'+body)
    reply=http.client.HTTPResponse(stream); reply.begin()
    if reply.status!=101:
        status=reply.status; reply.close(); stream.close(); return None,status
    line=reply.fp.readline(2049)
    assert len(line)<=2048 and line.endswith(b'\n')
    return (stream,reply,json.loads(line)),101


def connect(active):
    credentials=active[2]['credentials']
    host,port=credentials['address'].rsplit(':',1); assert host=='127.0.0.1'
    stream=socket.create_connection((host,int(port)),timeout=7)
    auth=base64.b64encode((credentials['username']+':'+credentials['password']).encode())
    stream.sendall(b'CONNECT '+credentials['authority'].encode()+b' HTTP/1.1\r\nHost: fixture\r\nProxy-Authorization: Basic '+auth+b'\r\n\r\n')
    assert header(stream).startswith(b'HTTP/1.1 200 ')
    return stream


def close_lease(active):
    if active:
        active[1].close(); active[0].close()


def validate_outcome(case,data,elapsed):
    if case=='no-path': assert not data and elapsed<=32
    else: assert data.endswith(b'marker') and elapsed<=30


def port_closed(address):
    host,port=address.rsplit(':',1)
    with socket.socket() as stream:
        stream.settimeout(.2)
        return stream.connect_ex((host,int(port))) == errno.ECONNREFUSED


def launch_owned(argv,log):
    # Relay and Hosts use stdin EOF as their normal stop command. Never inherit
    # a CI/WSL EOF; keep this anonymous pipe owned until explicit cleanup.
    return subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE,stderr=log)


def require_alive(children):
    if any(p.poll() is not None for p in children): raise RuntimeError('owned_child_exited')


def final_gets_valid(count):
    return count == 2


def one(route,relay_binary,root,case):
    root.mkdir(mode=0o700); children=[]; leases=[]; sockets=[]; ports=[]; opened_ports=set(); gate=RelayGate()
    result=dict(case=case,passed=False,phase='setup',complete=False,native_gui_tested=False)
    class Target(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.settimeout(7)
            request=header(self.request)
            assert request.startswith(b'GET /marker HTTP/1.1\r\n')
            assert b'proxy-authorization:' not in request.lower()
            server.gets+=1; server.received.set()
            if not server.release.wait(35): return
            self.request.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nmarker')
    class Server(socketserver.ThreadingTCPServer):
        daemon_threads=False
        block_on_close=True
    server=Server(('127.0.0.1',0),Target); server.gets=0
    server.received=threading.Event(); server.release=threading.Event()
    threading.Thread(target=server.serve_forever,daemon=True).start()
    def launch(argv):
        log=(root/('child-%d.stderr'%len(children))).open('wb')
        p=launch_owned(argv,log)
        log.close();children.append(p)
        assert select.select([p.stdout],[],[],12)[0], 'startup_deadline'
        line=p.stdout.readline()
        assert line,'child_closed_before_ready'
        ready=json.loads(line);require_alive(children)
        return p,ready
    def run(*command):
        require_alive(children)
        value=subprocess.run([str(route),'--network',str(config),*map(str,command)],capture_output=True,timeout=15)
        require_alive(children)
        assert value.returncode==0,'route_command_failed'
        return json.loads(value.stdout)
    try:
        token=root/'token'; token.write_text(os.urandom(24).hex()+'\n')
        relay,ready=launch([relay_binary,'http',token,'127.0.0.1:0',gate.url])
        address=urlparse(ready['listen_url']); gate.backend=(address.hostname,address.port)
        config=root/'network.json'; config.write_text(json.dumps(dict(mode='relay_only',relay_url=gate.url,token_file='token')))
        result['phase']='identity-and-publication'
        a,c=root/'a',root/'c'
        aid=run('init',a)['id']; cid=run('init',c)['id']
        run('pair',a,cid);run('pair',c,aid)
        published=run('publish-exit',c,'outage-fixture','127.0.0.1:%d'%server.server_address[1])
        result['phase']='provider-start'
        provider,_=launch([route,'--network',config,'serve',c,'relay'])
        result['phase']='consumer-start'
        consumer,_=launch([route,'--network',config,'serve-browser',a,'relay'])
        run('grant-exit',c,published['resource'],aid,aid,600000)
        selection=dict(exit=published,hint='relay',authority='borrowed.test:%d'%server.server_address[1],original_scope=None)
        result['phase']='initial-lease';require_alive(children)
        active,status=lease(a,selection);assert status==101
        leases.append(active);ports.append(active[2]['credentials']['address']); selection['original_scope']=active[2]['scope']
        stream=connect(active);sockets.append(stream)
        opened_ports.add(active[2]['credentials']['address']);require_alive(children)
        stream.sendall(b'GET /marker HTTP/1.1\r\nHost: borrowed.test\r\n\r\n')
        wait(lambda:(require_alive(children) is None) and server.received.is_set())
        result['phase']='fault'
        gate.probing=True;gate.drop_from=bytes.fromhex(cid)
        if case=='half-close': stream.shutdown(socket.SHUT_WR)
        dropped,pongs=gate.data_dropped,gate.control_pongs
        started=time.monotonic();server.release.set()
        wait(lambda:(require_alive(children) is None) and gate.data_dropped>dropped and gate.control_pongs>pongs)
        assert not select.select([stream],[],[],.2)[0], 'unexpected_response_during_fault'
        if case!='no-path':
            gate.drop_from=None
        stream.settimeout(32)
        data=b''
        while True:
            try:part=stream.recv(4096)
            except ConnectionResetError:
                result['original_terminal']='reset';break
            if not part:
                result['original_terminal']='eof';break
            data+=part
            assert len(data)<8192
        elapsed=time.monotonic()-started
        require_alive(children)
        validate_outcome(case,data,elapsed)
        assert server.gets==1 and provider.poll() is None and consumer.poll() is None
        result.update(original_gets=server.gets,fault_elapsed_ms=round(elapsed*1000,2),data_dropped=gate.data_dropped-dropped,control_pongs=gate.control_pongs-pongs,original_lease_preserved=True)
        result['phase']='manual-retry'
        gate.drop_from=None;close_lease(active);leases.remove(active)
        require_alive(children)
        replacement,status=lease(a,selection);assert status==101
        leases.append(replacement);ports.append(replacement[2]['credentials']['address']);assert replacement[2]['scope']==selection['original_scope']
        retry=connect(replacement);sockets.append(retry)
        opened_ports.add(replacement[2]['credentials']['address']);require_alive(children)
        retry.sendall(b'GET /marker HTTP/1.1\r\nHost: borrowed.test\r\n\r\n')
        retry.settimeout(7);reply=b''
        while True:
            part=retry.recv(4096)
            if not part:break
            reply+=part
        require_alive(children)
        assert reply.endswith(b'marker') and server.gets==2
        result['phase']='revoke'
        run('grant-exit',c,published['resource'],aid,aid,0)
        denied,status=lease(a,selection);assert denied is None and status==403
        assert server.gets==2
        result.update(passed=True,manual_retry_gets=1,revoked_denied=True,no_extra_target_gets=True,strict_relay_policy=True,phase='close')
    except Exception as error:
        result['error']=type(error).__name__
    finally:
        result['pre_cleanup_children']=[dict(index=i,returncode=p.poll()) for i,p in enumerate(children)]
        early=any(row['returncode'] is not None for row in result['pre_cleanup_children'])
        result['premature_child_exit']=early
        cleanup_errors=[]
        def cleanup(action):
            try: action()
            except Exception as error: cleanup_errors.append(type(error).__name__)
        for stream in sockets:cleanup(stream.close)
        for active in leases:cleanup(lambda active=active:close_lease(active))
        result['issued_proxy_ports']=len(ports)
        result['confirmed_open_proxy_ports']=len(opened_ports)
        result['lease_ports_closed']=None
        if ports and set(ports)==opened_ports and not early:
            try:
                wait(lambda:(require_alive(children) is None) and all(port_closed(address) for address in ports))
                result['lease_ports_closed']=True
            except Exception:
                result['lease_ports_closed']=False
        for p in children:
            def stop(p=p):
                # Close only pipes owned by launch_owned; no inherited stdin.
                if p.stdin is not None: p.stdin.close()
                if p.poll() is None:
                    p.send_signal(signal.SIGINT)
                    try:p.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        p.kill();p.wait(timeout=5);result['forced_cleanup']=True
                if p.stdout is not None:p.stdout.close()
            cleanup(stop)
        result['owned_children_reaped']=all(p.poll() is not None for p in children)
        cleanup(gate.close)
        server.release.set()
        cleanup(server.shutdown)
        cleanup(server.server_close) # non-daemon handlers are joined before final count
        result['final_target_gets']=server.gets
        result['final_get_count_valid']=final_gets_valid(server.gets)
        result['cleanup_errors']=cleanup_errors
        result['gate_errors']=len(gate.errors)
        result['passed'] &= (not early and result['owned_children_reaped'] and not gate.errors
                             and not result.get('forced_cleanup',False) and not cleanup_errors
                             and result['lease_ports_closed'] is True and result['final_get_count_valid'])
        (root/'result.json').write_text(json.dumps(result,indent=2))
    return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('route','relay','root'):parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args();os.umask(0o077)
    args.root=args.root.resolve();assert len(os.fsencode(args.root))<60
    args.root.mkdir(mode=0o700)
    rows=[one(args.route.resolve(),args.relay.resolve(),args.root/name,name) for name in ('one-way','half-close','no-path')]
    (args.root/'summary.json').write_text(json.dumps(rows,indent=2))
    return 0 if all(row['passed'] for row in rows) else 1


if __name__=='__main__': raise SystemExit(main())
