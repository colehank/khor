#!/usr/bin/env python3
"""Actual private Host lease -> Noq -> fixed TCP -> native view, with ephemeral identities.

Run on macOS with an explicitly built khor-route and native component fixture.
Credentials cross only anonymous pipes. This is a controlled integration fixture,
not the product shell, a physical network switch, or arbitrary-page isolation.
"""
import argparse
import http.client
import http.server
import json
import os
from pathlib import Path
import socket
import selectors
import stat
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode = True


class Target(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.gets += 1
        assert self.headers.get('Proxy-Authorization') is None
        body = b'isolated-proxy-marker'
        self.send_response(200); self.send_header('Content-Length', str(len(body)))
        self.send_header('Content-Type', 'text/plain'); self.end_headers(); self.wfile.write(body)
    def log_message(self, *_): pass


class Server(http.server.ThreadingHTTPServer):
    def get_request(self):
        stream, address = super().get_request(); self.accepts += 1
        return stream, address


def verify(route, probe, root, helper=None):
    assert sys.platform == 'darwin', 'requires the actual native WebKit component'
    info = root.lstat(); assert stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077
    assert len(os.fsencode(root)) < 65, 'choose a short private root for the macOS Unix socket'
    os.umask(0o077)
    lab = Path(tempfile.mkdtemp(prefix='host-view-', dir=root))
    children = []; logs = []
    target = Server(('127.0.0.1', 0), Target); target.gets = target.accepts = 0
    threading.Thread(target=target.serve_forever, daemon=True).start()
    def run(*args):
        result = subprocess.run([str(route), *map(str, args)], capture_output=True, text=True, timeout=30)
        assert result.returncode == 0, 'isolated route command failed; no input or credentials logged'
        return json.loads(result.stdout)
    def serve(command, directory):
        log = (lab / (directory.name + '-stderr.log')).open('w'); logs.append(log)
        child = subprocess.Popen([str(route), command, str(directory), '127.0.0.1:0'], stdout=subprocess.PIPE, stderr=log, text=True)
        children.append(child)
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            assert selector.select(10), 'isolated Host startup deadline'
        ready = json.loads(child.stdout.readline()); assert child.poll() is None
        return child, ready
    def lease(selected):
        directory = lab / 'a'; path = directory / 'browser.sock'
        info = path.lstat(); assert stat.S_ISSOCK(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077
        stream = socket.socket(socket.AF_UNIX); stream.settimeout(8); stream.connect(str(path))
        payload = json.dumps(selected).encode()
        stream.sendall(b'POST /browser/lease HTTP/1.1\r\nHost: local\r\nConnection: upgrade\r\nUpgrade: khor-browser-view-v1\r\nContent-Length: ' + str(len(payload)).encode() + b'\r\n\r\n' + payload)
        response = http.client.HTTPResponse(stream); response.begin()
        if response.status != 101:
            assert response.status == 403, 'unexpected management response; not a confirmed denial'
            response.close(); stream.close(); return None
        line = response.fp.readline(2049); assert len(line) <= 2048 and line.endswith(b'\n')
        value = json.loads(line)
        return stream, response, value
    def render(active, name):
        _, _, ready = active; credential = ready['credentials']
        assert credential['authority'] == f'borrowed.test:{target.server_port}'
        host, port = credential['address'].rsplit(':', 1); assert host == '127.0.0.1'
        rules = lab / (name + '-rules'); rules.mkdir(mode=0o700)
        config = dict(mode='borrowed', targetHost='borrowed.test', targetPort=target.server_port,
                      proxyPort=int(port), username=credential['username'], password=credential['password'],
                      scheme='http', ruleStore=str(rules), snapshotPath=str(lab / (name + '.png')))
        before = target.gets
        result = subprocess.run([str(probe), '-'], input=json.dumps(config), capture_output=True, text=True, timeout=20)
        assert result.returncode == 0, 'native fixture failed; its private input is not logged'
        value = json.loads(result.stdout)
        assert value.get('loaded') and value.get('rendered_ink_pixels', 0) > 100, value
        assert target.gets == before + 1
        return {k: value[k] for k in ('loaded', 'rendered_ink_pixels', 'width', 'height')}
    def render_helper(active):
        rules = lab / 'helper-rules'; rules.mkdir(mode=0o700)
        selected = dict(action='mount', mode='borrowed', url=f'http://borrowed.test:{target.server_port}/marker',
                        ticket='native-helper-fixture.1', proxy=active[2]['credentials'], scope=active[2]['scope'], rulesDirectory=str(rules))
        child = subprocess.Popen([str(helper)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        before = target.gets
        try:
            child.stdin.write(json.dumps(selected).encode()+b'\n'); child.stdin.flush()
            pending = bytearray(); until = time.monotonic()+20; loaded = False
            with selectors.DefaultSelector() as selector:
                selector.register(child.stdout, selectors.EVENT_READ)
                while time.monotonic() < until and not loaded:
                    if b'\n' not in pending:
                        assert selector.select(max(0, until-time.monotonic())), 'native helper deadline'
                        block = os.read(child.stdout.fileno(), 4096); assert block, 'native helper exited before content'
                        pending.extend(block); assert len(pending) <= 20480
                    if b'\n' in pending:
                        line, _, pending = pending.partition(b'\n'); value = json.loads(line)
                        assert value.get('ticket') == selected['ticket']
                        assert value['event'] not in ('navigation_error','exit_unconfirmed','site_error')
                        loaded = value['event'] == 'loaded'
            assert loaded and target.gets == before+1
            child.stdin.close(); child.wait(timeout=5)
            assert child.returncode == 0
            return dict(loaded=True, actual_helper=True, reaped_on_pipe_close=True)
        finally:
            if child.poll() is None: child.kill(); child.wait(timeout=5)
    def close(active):
        stream, response, _ = active; response.close(); stream.close()
    try:
        a, c = lab / 'a', lab / 'c'
        aid = run('init', a)['id']; cid = run('init', c)['id']
        run('pair', a, cid); run('pair', c, aid)
        exit = run('publish-exit', c, 'native-fixture', f'127.0.0.1:{target.server_port}')
        cproc, cr = serve('serve', c); aproc, ar = serve('serve-browser', a)
        assert cr['id'] == cid and ar['id'] == aid
        selected = dict(exit=exit, hint=cr['addresses'][0], authority=f'borrowed.test:{target.server_port}', original_scope=None)
        assert lease(selected) is None
        assert target.accepts == target.gets == 0
        run('grant-exit', c, exit['resource'], aid, aid, 60000)
        active = lease(selected); assert active is not None
        original = active[2]['scope']; selected['original_scope'] = original
        first = render(active, 'first'); close(active)
        assert aproc.poll() is None and cproc.poll() is None
        assert run('id', a)['id'] == aid
        resumed = lease(selected); assert resumed is not None
        assert resumed[2]['scope'] == original; close(resumed)
        assert target.gets == 1, 'read-only reconnection sent a business request'
        run('grant-exit', c, exit['resource'], aid, aid, 0)
        run('grant-exit', c, exit['resource'], aid, aid, 60000)
        assert lease(selected) is None
        assert target.gets == 1
        selected['original_scope'] = None
        fresh = lease(selected); assert fresh is not None and fresh[2]['scope'] != original
        second = render_helper(fresh) if helper else render(fresh, 'explicit-new-selection'); close(fresh)
        assert target.gets == 2
        print(json.dumps(dict(actual_private_hosts=True, actual_native_component=True,
                             first=first, explicit_new_selection=second, target_gets=target.gets,
                             no_business_on_denial_or_reconnect=True, credentials_only_anonymous_pipe=True,
                             physical_network_switch_tested=False)), flush=True)
    finally:
        for child in children:
            if child.poll() is None:
                child.send_signal(2)
                try: child.wait(timeout=5)
                except subprocess.TimeoutExpired: child.kill(); child.wait(timeout=5)
        for log in logs: log.close()
        target.shutdown(); target.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(); parser.add_argument('--route', type=Path, required=True)
    parser.add_argument('--probe', type=Path, required=True); parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--helper', type=Path)
    args = parser.parse_args(); verify(args.route.resolve(), args.probe.resolve(), args.root.resolve(), args.helper.resolve() if args.helper else None)
