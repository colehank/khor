#!/usr/bin/env python3
"""Role-local physical-device fixture; only public metadata crosses between machines.

Use init on A, provider on C, then consumer on A. All state directories and
identities are exclusive. Network configuration must explicitly select relay_only.
No system proxy, hosts, trust store or external HTTP target is changed.
"""
import argparse
import http.client
import http.server
import json
import os
from pathlib import Path
import selectors
import signal
import socket
import stat
import subprocess
import sys
import threading
import time
sys.dont_write_bytecode = True


def private(path):
    m = path.lstat()
    assert m.st_uid == os.getuid() and not m.st_mode & 0o077 and not stat.S_ISLNK(m.st_mode)
    return m


def read(path):
    m = private(path); assert stat.S_ISREG(m.st_mode) and m.st_size <= 16384
    return json.loads(path.read_text())


def main(args):
    assert stat.S_ISDIR(private(args.root).st_mode)
    os.umask(0o077)
    network = read(args.network)
    assert network['mode'] == 'relay_only' and network.get('relay_url')
    data = args.root / 'data'
    prefix = [str(args.route), '--network', str(args.network)]
    def run(*command):
        result = subprocess.run([*prefix, *map(str, command)], capture_output=True, text=True, timeout=20)
        assert result.returncode == 0, 'isolated CLI failed; business writes are never replayed'
        return json.loads(result.stdout)
    def serve(command):
        log = (args.root / 'host-stderr.log').open('w')
        child = subprocess.Popen([*prefix, command, str(data), 'relay'], stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(child.stdout, selectors.EVENT_READ)
                assert selector.select(10), 'Host ready deadline'
            line = child.stdout.readline(); assert line, 'Host exited before ready; inspect its private stderr'
            ready = json.loads(line); assert child.poll() is None
            return child, ready, log
        except BaseException:
            child.kill(); child.wait(timeout=5); log.close(); raise
    def stop(child, log):
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            try: child.wait(timeout=5)
            except subprocess.TimeoutExpired: child.kill(); child.wait(timeout=5)
        log.close()
    if args.command == 'init':
        assert not data.exists(), 'use a fresh exclusive identity directory'
        return run('init', data)
    identity = run('id', data)['id']
    if args.command == 'provider':
        class Target(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                assert self.path == '/marker' and self.headers.get('Proxy-Authorization') is None
                server.gets += 1
                (args.root / 'target-count.json').write_text(json.dumps(dict(gets=server.gets)))
                body = b'isolated-proxy-marker'
                self.send_response(200); self.send_header('Content-Length', str(len(body)))
                self.send_header('Content-Type', 'text/plain'); self.end_headers(); self.wfile.write(body)
            def log_message(self, *_): pass
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target); server.gets = 0
        (args.root / 'target-count.json').write_text('{"gets":0}')
        threading.Thread(target=server.serve_forever, daemon=True).start()
        run('pair', data, args.accessor)
        exit_info = run('publish-exit', data, 'native-fixture', f'127.0.0.1:{server.server_port}')
        child, ready, log = serve('serve')
        try:
            run('grant-exit', data, exit_info['resource'], args.accessor, args.accessor, 600000)
            manifest = dict(exit=exit_info, hint='relay', authority=f'borrowed.test:{server.server_port}', original_scope=None)
            (args.root / 'manifest.json').write_text(json.dumps(manifest))
            print(json.dumps(dict(ready=True, identity=identity, mode=network['mode'], target_loopback_only=True)), flush=True)
            stopped = threading.Event()
            signal.signal(signal.SIGTERM, lambda *_: stopped.set())
            signal.signal(signal.SIGINT, lambda *_: stopped.set())
            if args.control:
                # Only this fixture's Popen is signalled. These fixed controls
                # never change routes, system networking or another process.
                assert sys.platform == 'linux'
                with selectors.DefaultSelector() as selector:
                    selector.register(sys.stdin, selectors.EVENT_READ)
                    deadline = time.monotonic() + 900
                    while not stopped.is_set() and time.monotonic() < deadline:
                        if not selector.select(1): continue
                        command = sys.stdin.readline(64).strip()
                        if not command or command == 'stop': break
                        assert child.poll() is None
                        if command == 'pause':
                            child.send_signal(signal.SIGSTOP)
                            _, state = os.waitpid(child.pid, os.WUNTRACED)
                            assert os.WIFSTOPPED(state)
                        elif command == 'resume': child.send_signal(signal.SIGCONT)
                        elif command in ('revoke', 'grant'):
                            run('grant-exit', data, exit_info['resource'], args.accessor, args.accessor,
                                0 if command == 'revoke' else 600000)
                        else: assert command == 'status', 'unsupported fixed provider control'
                        print(json.dumps(dict(control=command, gets=server.gets, same_host=True,
                                              child_alive=child.poll() is None)), flush=True)
            else: stopped.wait()
            return dict(gets=server.gets)
        finally:
            if args.control and child.poll() is None: child.send_signal(signal.SIGCONT)
            stop(child, log); server.shutdown(); server.server_close()
    assert sys.platform == 'darwin', 'consumer requires real macOS WebKit'
    assert len(os.fsencode(data)) < 85, 'choose a short private root for the Unix socket'
    selected = read(args.manifest)
    if args.original:
        selected['original_scope'] = read(args.original)['scope']
    run('pair', data, selected['exit']['node'])
    child, ready, log = serve('serve-browser')
    stream = None; response = None
    try:
        start = time.monotonic()
        path = data / 'browser.sock'; assert stat.S_ISSOCK(private(path).st_mode)
        stream = socket.socket(socket.AF_UNIX); stream.settimeout(8); stream.connect(str(path))
        payload = json.dumps(selected).encode()
        stream.sendall(b'POST /browser/lease HTTP/1.1\r\nHost: local\r\nConnection: upgrade\r\nUpgrade: khor-browser-view-v1\r\nContent-Length: '+str(len(payload)).encode()+b'\r\n\r\n'+payload)
        response = http.client.HTTPResponse(stream); response.begin()
        if args.denied:
            assert response.status == 403, 'expected explicit original-scope denial'
            return dict(denied=True, mode=network['mode'], prepare_ms=round((time.monotonic()-start)*1000), no_native_navigation=True)
        assert response.status == 101, 'original exit unconfirmed; do not retry a business load'
        line = response.fp.readline(2049); assert len(line) <= 2048 and line.endswith(b'\n')
        lease = json.loads(line); credentials = lease['credentials']
        assert credentials['authority'] == selected['authority']
        host, port = credentials['address'].rsplit(':',1); assert host == '127.0.0.1'
        if args.prepare_only:
            assert args.original and lease['scope'] == selected['original_scope']
            return dict(prepared=True, original_scope=True, mode=network['mode'], no_native_navigation=True,
                        prepare_ms=round((time.monotonic()-start)*1000))
        (args.root / 'selection.json').write_text(json.dumps(dict(scope=lease['scope'])))
        prepared = time.monotonic()
        rules = args.root / ('rules-'+str(time.monotonic_ns())); rules.mkdir(mode=0o700)
        target_port = int(selected['authority'].rsplit(':',1)[1])
        config = dict(mode='borrowed', targetHost='borrowed.test', targetPort=target_port,
                      proxyPort=int(port), username=credentials['username'], password=credentials['password'],
                      scheme='http', ruleStore=str(rules), snapshotPath=str(args.root/'native.png'))
        result = subprocess.run([str(args.probe), '-'], input=json.dumps(config), capture_output=True, text=True, timeout=25)
        assert result.returncode == 0, 'native child failed; private configuration is not logged'
        visible = json.loads(result.stdout)
        assert visible.get('loaded') and visible.get('rendered_ink_pixels',0) > 100, visible
        assert child.poll() is None and ready['id'] == identity
        return dict(loaded=True, identity=identity, mode=network['mode'], relay_placeholder=True,
                    prepare_ms=round((prepared-start)*1000), native_ms=round((time.monotonic()-prepared)*1000),
                    rendered_ink_pixels=visible['rendered_ink_pixels'], physical_network_switch_tested=False)
    finally:
        if response: response.close()
        if stream: stream.close()
        stop(child, log)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--route', type=Path, required=True); parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--network', type=Path, required=True)
    commands = parser.add_subparsers(dest='command', required=True); commands.add_parser('init')
    command = commands.add_parser('provider'); command.add_argument('--accessor', required=True)
    command.add_argument('--control', action='store_true', help='bounded Linux fixture stdin controls')
    command = commands.add_parser('consumer'); command.add_argument('--manifest', type=Path, required=True)
    command.add_argument('--probe', type=Path, required=True); command.add_argument('--original', type=Path)
    command.add_argument('--denied', action='store_true')
    command.add_argument('--prepare-only', action='store_true')
    args = parser.parse_args()
    try: print(json.dumps(main(args)), flush=True)
    except Exception:
        import traceback
        traceback.print_exc(); sys.exit(1)
