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
import stat
import subprocess
import sys
import threading
sys.dont_write_bytecode = True
from proxy_probe import Proxy, Handler


def confirm_late_release(sent):
    assert sent is True, 'late_response_cancelled_before_server_release_not_proven'


def proof_image(path):
    info=path.lstat()
    assert not path.is_symlink() and stat.S_ISREG(info.st_mode) and info.st_mode & 0o777 == 0o600
    assert 100 < info.st_size <= 8*1024*1024
    assert path.read_bytes().startswith(b'\x89PNG\r\n\x1a\n')


def confirm_viewport(row):
    assert set(row)=={'stage','same_view','mounted','before_y','after_y'}, 'viewport_fields'
    assert row['stage']=='retained_position' and row['same_view'] is True and row['mounted'] is True, 'viewport_identity'
    assert all(type(row[k]) is int and 0<row[k]<=10000 for k in ('before_y','after_y')), 'viewport_position_missing'
    assert row['before_y']==row['after_y'], 'viewport_position_changed'


def confirm_partial_setup(prefix_sent, suffix_released, gets):
    assert prefix_sent is True and suffix_released is False and type(gets) is int and gets==1, 'partial_setup_not_held'


def confirm_partial_viewport(row):
    assert set(row)=={'stage','same_view','mounted','before_y','after_y','loading_before_stop'}, 'partial_fields'
    assert row['stage']=='retained_partial_position' and row['loading_before_stop'] is True, 'partial_not_loading'
    confirm_viewport(dict((k,v) for k,v in dict(row,stage='retained_position').items() if k!='loading_before_stop'))


def verify(binary, root, native_proof=False, viewport=False, partial_viewport=False):
    assert sys.platform == 'darwin'
    assert not (partial_viewport and native_proof), 'separate_component_runs_required'
    viewport = viewport or partial_viewport
    info = root.lstat()
    assert root.is_dir() and not root.is_symlink() and info.st_uid == os.getuid() and info.st_mode & 0o077 == 0
    prefix_sent = threading.Event(); suffix_release = threading.Event(); partial_finished = threading.Event()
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
            if viewport and number==1: body=b'<html><body style="min-height:2000px">original-page</body></html>'
            try:
                # One sendall-backed write: separate header/body writes can
                # observe a peer close in between and must not certify release.
                headers = b'HTTP/1.0 200 OK\r\nContent-Type: ' + (b'text/html' if viewport and number==1 else b'text/plain') + b'\r\n'
                if number == 1: headers += b'Set-Cookie: qa_session=preserved; Path=/\r\n'
                tail = b''
                if partial_viewport and number==1:
                    body=b'<html><body style="min-height:2000px">original-page<!--'+b'x'*8192+b'-->'
                    tail=b'</body></html>'
                packet = headers + b'Content-Length: ' + str(len(body)+len(tail)).encode('ascii') + b'\r\n\r\n' + body
                written = self.wfile.write(packet)
                assert written == len(packet), 'synthetic_response_short_write'
                self.wfile.flush()
                if partial_viewport and number==1:
                    prefix_sent.set()
                    assert suffix_release.wait(20), 'partial_suffix_release_deadline'
                    self.wfile.write(tail); self.wfile.flush()
                if number == 2: self.server.old_response_sent = True
            except (BrokenPipeError, ConnectionResetError):
                self.server.invalid_request |= number != 2 and not (partial_viewport and number==1)
            finally:
                if partial_viewport and number==1:partial_finished.set()
                if number == 2: old_finished.set()
        def do_POST(self):
            with self.server.guard: self.server.posts += 1
            self.send_error(405)
        def log_message(self, *_): pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    target.old_response_sent = False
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
    configuration = dict(url=f'http://borrowed.test:{target.server_port}/page', proxy=proxy(), replacement=proxy(), rules=str(rules),partialViewport=partial_viewport)
    child = subprocess.Popen([str(binary)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
    stages = []
    def stage(wanted):
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            assert selector.select(12), f'native stage deadline: {wanted}'
        value = json.loads(child.stdout.readline())
        if wanted=='retained_position':confirm_viewport(value)
        elif wanted=='retained_partial_position':confirm_partial_viewport(value)
        else:assert value==dict(stage=wanted), value
        stages.append(wanted)
        return value
    def command(value): child.stdin.write(value+'\n'); child.stdin.flush()
    try:
        child.stdin.write(json.dumps(configuration)+'\n'); child.stdin.flush()
        stage('original_partial_ready' if partial_viewport else 'original_loaded')
        if partial_viewport:confirm_partial_setup(prefix_sent.is_set(), suffix_release.is_set(), target.gets)
        if viewport:
            assert target.gets==1 and target.refreshes==0
            command('retain-position'); stage('retained_partial_position' if partial_viewport else 'retained_position')
            if partial_viewport:
                assert not suffix_release.is_set(), 'suffix_released_before_retention'
                suffix_release.set(); assert partial_finished.wait(3), 'partial_handler_cleanup_deadline'
            assert target.gets==1 and target.refreshes==0 and target.posts==0, 'retention_replayed_request'
        command('refresh'); stage('refreshed')
        command('stall'); stage('retained_stall')
        assert stalled.wait(8), 'stalled HTTP request never actually reached target'
        command('retry'); stage('retained_retry'); stage('replacement_loaded')
        if native_proof:
            command('proof-controls'); stage('proof_controls_rejected')
            command('proof-before'); stage('snapshot_before')
        release.set(); assert old_finished.wait(3), 'old response completion deadline'
        if native_proof:
            confirm_late_release(target.old_response_sent)
        command('inspect'); stage('inspected')
        if native_proof:
            command('proof-after'); stage('snapshot_after')
            for name in ('before','after'):
                image=rules/('qa-native-proof-'+name+'.png')
                proof_image(image)
            command('proof-revoke'); stage('proof_revoked_rejected')

        command('boundary'); stage('authority_rejected')
        command('close'); stage('closed'); assert child.wait(timeout=5) == 0
        assert target.refreshes == 1 and target.cookie_preserved
        assert target.gets == 3 and target.posts == 0 and not target.invalid_request and all(p.authorized > 0 for p in proxies)
        assert all(set(p.methods) <= {'CONNECT'} for p in proxies)
        return dict(passed=True, retained_viewport='same_view_scroll_y' if viewport else None, partial_document=partial_viewport, native_component_only=True, gpui_full_window_verified=False, native_pixels='two_same_view_snapshots' if native_proof else None, late_response_sent=target.old_response_sent, stages=stages, target_gets=target.gets+target.refreshes, ordinary_refresh_cookie_preserved=True, proxy_count=2, no_post=True)
    finally:
        suffix_release.set()
        release.set()
        if child.poll() is None: child.kill(); child.wait(timeout=5)
        child.stdin.close(); child.stdout.close()
        for p in proxies: p.shutdown(); p.server_close()
        target.shutdown(); target.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(); parser.add_argument('--binary', type=Path, required=True); parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--native-proof',action='store_true')
    parser.add_argument('--viewport',action='store_true')
    parser.add_argument('--partial-viewport',action='store_true')
    args = parser.parse_args(); print(json.dumps(verify(args.binary, args.root, args.native_proof, args.viewport, args.partial_viewport)))
