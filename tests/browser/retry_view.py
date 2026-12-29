#!/usr/bin/env python3
"""Actual WebKit reconnect, private proxy credentials, retained document and bounded cleanup.

Build retry_view.swift with OriginPolicy.swift + BrowserView.swift as main.swift.
Only the dedicated QA child and self-hosted loopback HTTP/proxy sockets are used.
"""
import argparse
import base64
import http.server
import json
import os
from pathlib import Path
import secrets
import selectors
import subprocess
import sys
import threading
sys.dont_write_bytecode = True
from proxy_probe import Proxy, Handler


def verify(binary, root):
    assert sys.platform == 'darwin'
    info = root.lstat()
    assert root.is_dir() and not root.is_symlink() and info.st_uid == os.getuid() and info.st_mode & 0o077 == 0
    stalled = threading.Event(); release = threading.Event(); old_finished = threading.Event()
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.server.invalid_request |= self.path not in ('/page', '/refresh') or self.headers.get('Proxy-Authorization') is not None
            if self.path == '/refresh':
                self.server.refreshes += 1
                self.server.cookie_preserved = self.headers.get('Cookie') == 'qa_session=preserved'
                body = b'original-page'
                self.send_response(200); self.send_header('Content-Type', 'text/plain')
                self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body); return
            with self.server.guard:
                self.server.gets += 1; number = self.server.gets
            assert number <= 3, 'unexpected request replay'
            if number == 2:
                stalled.set(); assert release.wait(20), 'old request release deadline'
            body = b'original-page' if number == 1 else b'replacement-page' if number == 3 else b'stale-page'
            try:
                self.send_response(200); self.send_header('Content-Type', 'text/plain')
                if number == 1: self.send_header('Set-Cookie', 'qa_session=preserved; Path=/')
                self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                self.server.invalid_request |= number != 2
            finally:
                if number == 2: old_finished.set()
        def do_POST(self):
            with self.server.guard: self.server.posts += 1
            self.send_error(405)
        def log_message(self, *_): pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    target.gets = target.posts = target.refreshes = 0; target.cookie_preserved = False; target.invalid_request = False; target.guard = threading.Lock()
    threading.Thread(target=target.serve_forever, daemon=True).start()
    proxies = []
    def proxy():
        p = Proxy(('127.0.0.1', 0), Handler)
        p.target = target.server_port; p.target_host = 'borrowed.test'; p.dial_host = '127.0.0.1'; p.kind = 'http'
        user, password = secrets.token_hex(16), secrets.token_hex(32)
        p.username, p.password = user.encode(), password.encode()
        p.authorization = b'Basic ' + base64.b64encode((user + ':' + password).encode())
        p.requests = p.authorized = p.errors = p.accepted = 0; p.methods = []; p.slots = threading.BoundedSemaphore(8)
        threading.Thread(target=p.serve_forever, daemon=True).start(); proxies.append(p)
        return dict(address=f'127.0.0.1:{p.server_address[1]}', authority=f'borrowed.test:{target.server_port}', username=user, password=password)
    rules = root/'rules'; rules.mkdir(mode=0o700)
    configuration = dict(url=f'http://borrowed.test:{target.server_port}/page', proxy=proxy(), replacement=proxy(), rules=str(rules))
    child = subprocess.Popen([str(binary)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
    stages = []
    def stage(wanted):
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            assert selector.select(12), f'native stage deadline: {wanted}'
        value = json.loads(child.stdout.readline()); assert value == dict(stage=wanted), value
        stages.append(wanted)
    def command(value): child.stdin.write(value+'\n'); child.stdin.flush()
    try:
        child.stdin.write(json.dumps(configuration)+'\n'); child.stdin.flush()
        stage('original_loaded'); command('refresh'); stage('refreshed')
        command('stall'); stage('retained_stall')
        assert stalled.wait(8), 'stalled HTTP request never actually reached target'
        command('retry'); stage('retained_retry'); stage('replacement_loaded')
        release.set(); assert old_finished.wait(3), 'old response completion deadline'
        command('inspect'); stage('inspected')
        command('boundary'); stage('authority_rejected')
        command('close'); stage('closed'); assert child.wait(timeout=5) == 0
        assert target.refreshes == 1 and target.cookie_preserved
        assert target.gets == 3 and target.posts == 0 and not target.invalid_request and all(p.authorized > 0 for p in proxies)
        assert all(set(p.methods) <= {'CONNECT'} for p in proxies)
        return dict(passed=True, stages=stages, target_gets=target.gets+target.refreshes, ordinary_refresh_cookie_preserved=True, proxy_count=2, no_post=True)
    finally:
        release.set()
        if child.poll() is None: child.kill(); child.wait(timeout=5)
        child.stdin.close(); child.stdout.close()
        for p in proxies: p.shutdown(); p.server_close()
        target.shutdown(); target.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(); parser.add_argument('--binary', type=Path, required=True); parser.add_argument('--root', type=Path, required=True)
    args = parser.parse_args(); print(json.dumps(verify(args.binary, args.root)))
