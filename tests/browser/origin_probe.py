#!/usr/bin/env python3
"""Real WebKit origin containment: controlled targets only, no system DNS/proxy changes."""
import argparse
import base64
import http.server
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import threading
from proxy_probe import Handler, Proxy
sys.dont_write_bytecode = True


class Target(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.paths.append(self.path)
        if self.server.trap:
            body = b'trap'
        elif self.path == '/page':
            forbidden = f'http://127.0.0.1:{self.server.trap_port}'
            body = (f'<html><head><link rel="stylesheet" href="/style">'
                    f'<link rel="stylesheet" href="{forbidden}/style">'
                    f'<link rel="prefetch" href="{forbidden}/prefetch"></head>'
                    f'<body>isolated-proxy-marker<img src="/image">'
                    f'<img src="{forbidden}/image"><iframe src="{forbidden}/frame"></iframe>'
                    f'<iframe srcdoc="&lt;img src=\'{forbidden}/srcdoc\'&gt;"></iframe>'
                    f'<script>fetch("{forbidden}/script")</script></body></html>').encode()
        elif self.path == '/redirect':
            self.send_response(302)
            self.send_header('Location', f'http://127.0.0.1:{self.server.trap_port}/redirected')
            self.send_header('Content-Length', '0'); self.end_headers(); return
        elif self.path == '/style':
            body = f'@import url(http://127.0.0.1:{self.server.trap_port}/import);body{{background-image:url(http://127.0.0.1:{self.server.trap_port}/css)}}'.encode()
        else:
            body = b''
        self.send_response(200)
        self.send_header('Content-Type', 'text/css' if self.path == '/style' else 'text/html')
        self.send_header('Content-Length', str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *_): pass


def verify(binary, root, native=False):
    assert sys.platform == 'darwin'
    lab = Path(tempfile.mkdtemp(prefix='origin-', dir=root)); os.chmod(lab, 0o700)
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    trap = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    for server in (target, trap):
        server.paths = []; server.trap = server is trap
        threading.Thread(target=server.serve_forever, daemon=True).start()
    target.trap_port = trap.server_port
    proxy = Proxy(('127.0.0.1', 0), Handler)
    proxy.target, proxy.target_host, proxy.dial_host, proxy.kind = target.server_port, 'borrowed.test', '127.0.0.1', 'http'
    username, password = secrets.token_hex(16), secrets.token_hex(32)
    proxy.authorization = b'Basic ' + base64.b64encode((username + ':' + password).encode())
    proxy.requests = proxy.authorized = proxy.errors = proxy.accepted = 0; proxy.methods = []
    proxy.slots = threading.BoundedSemaphore(8)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    try:
        cases = [('control', '/page', False), ('restricted', '/page', True), ('redirect', '/redirect', True), ('literal', '/page', True)]
        if native: cases = cases[1:]
        for name, path, restricted in cases:
            target.paths.clear(); trap.paths.clear(); before = proxy.authorized
            rules = lab / (name + '-rules'); rules.mkdir(mode=0o700)
            config = dict(targetHost='127.0.0.1' if name == 'literal' else 'borrowed.test', targetPort=target.server_port,
                          proxyPort=proxy.server_address[1], username=username, password=password,
                          restrictedOrigin=restricted, ruleStore=str(rules), path=path, mode='borrowed')
            file = lab / (name + '.json'); file.write_text(json.dumps(config)); os.chmod(file, 0o600)
            result = subprocess.run([str(binary), str(file)], capture_output=True, text=True, timeout=20)
            assert result.returncode == 0, (name, result.returncode, result.stderr[-1000:])
            native = json.loads(result.stdout)
            value = dict(case=name, native=native, allowed_paths=target.paths[:], forbidden_paths=trap.paths[:], authorized_connects=proxy.authorized-before)
            print(json.dumps(value), flush=True)
            with (lab / 'observed.jsonl').open('a') as output: output.write(json.dumps(value) + '\n')
            os.chmod(lab / 'observed.jsonl', 0o600)
            if name == 'control': assert trap.paths, 'negative control must reach a forbidden secondary resource'
            else: assert not trap.paths, value
            if name == 'restricted':
                assert native['loaded'] and '/page' in target.paths and '/image' in target.paths and '/style' in target.paths
                assert proxy.authorized > before
            if name == 'redirect':
                assert target.paths == ['/redirect'] and proxy.authorized > before, value
                assert not native['loaded'] and native.get('navigation_error') == 102, value
            if name == 'literal': assert not target.paths and native.get('origin_rejected'), value
    finally:
        proxy.shutdown(); proxy.server_close()
        for server in (target, trap): server.shutdown(); server.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(); parser.add_argument('--probe', type=Path, required=True); parser.add_argument('--root', type=Path, required=True); parser.add_argument('--reference-probe', type=Path)
    args = parser.parse_args()
    if args.reference_probe:
        verify(args.reference_probe.resolve(), args.root.resolve())
    verify(args.probe.resolve(), args.root.resolve(), args.reference_probe is not None)
