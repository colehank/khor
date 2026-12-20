#!/usr/bin/env python3
"""macOS-only native proxy credential/fail-closed probe. Proxy sockets are loopback; target is an explicitly bound local interface."""
import argparse
import base64
import http.server
import ipaddress
import json
import os
from pathlib import Path
import secrets
import select
import socket
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode = True


class Target(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.gets += 1
        self.server.proxy_auth_leaked |= self.headers.get("Proxy-Authorization") is not None
        body = b'isolated-proxy-marker'
        self.send_response(200)
        self.send_header('Content-Type', 'text/plain')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *_):
        pass


class Handler(socketserver.BaseRequestHandler):
    def take(self, length):
        result = b''
        while len(result) < length:
            data = self.request.recv(length - len(result))
            if not data: raise OSError('closed probe')
            result += data
        return result
    def socks(self):
        version, length = self.take(2); methods = self.take(length)
        if version != 5 or 2 not in methods:
            self.request.sendall(bytes([5, 255])); return False
        self.request.sendall(bytes([5, 2]))
        version, length = self.take(2); username = self.take(length)
        password = self.take(self.take(1)[0])
        allowed = version == 1 and username == self.server.username and password == self.server.password
        self.request.sendall(bytes([1, 0 if allowed else 1]))
        if not allowed: return False
        version, command, reserved, kind = self.take(4)
        if kind == 1: host = socket.inet_ntop(socket.AF_INET, self.take(4))
        elif kind == 3: host = self.take(self.take(1)[0]).decode('ascii')
        else: return False
        port = int.from_bytes(self.take(2), 'big'); self.server.requests += 1
        if (version, command, reserved, host, port) != (5, 1, 0, self.server.target_host, self.server.target): return False
        self.request.sendall(bytes([5, 0, 0, 1, 127, 0, 0, 1, 0, 0])); return True
    def handle(self):
        if not self.server.slots.acquire(blocking=False):
            return
        try:
            self.server.accepted += 1
            self.request.settimeout(4)
            if self.server.kind == 'socks5':
                if not self.socks(): return
            else:
                header = b''
                while b'\r\n\r\n' not in header and len(header) < 8192:
                    part = self.request.recv(1)
                    if not part:
                        return
                    header += part
                lines = header.split(b'\r\n')
                first = lines[0].split()
                self.server.methods.append(first[0].decode('ascii', errors='replace')[:16] if first else 'empty')
                wanted = f'CONNECT {self.server.target_host}:{self.server.target} HTTP/1.1'.encode()
                if lines[0] != wanted:
                    self.request.sendall(b'HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
                    return
                auth = [line.split(b':', 1)[1].strip() for line in lines[1:] if line.lower().startswith(b'proxy-authorization:')]
                self.server.requests += 1
                if auth != [self.server.authorization]:
                    self.request.sendall(b'HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm="isolated-khor-probe"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
                    return
            self.server.authorized += 1
            with socket.create_connection((self.server.dial_host, self.server.target), timeout=4) as remote:
                if self.server.kind == 'http':
                    self.request.sendall(b'HTTP/1.1 200 Connection Established\r\n\r\n')
                readers = [self.request, remote]
                until = time.monotonic() + 15
                while readers and time.monotonic() < until:
                    ready, _, _ = select.select(readers, [], [], .25)
                    for source in ready:
                        other = remote if source is self.request else self.request
                        data = source.recv(4096)
                        if data:
                            other.sendall(data)
                        else:
                            readers.remove(source)
                            try:
                                other.shutdown(socket.SHUT_WR)
                            except OSError:
                                pass
        except (OSError, ValueError):
            self.server.errors += 1
        finally:
            self.server.slots.release()


class Proxy(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
    request_queue_size = 8


def verify(binary, root, scheme, target_host, proxy_kind, listen_host, snapshot=False):
    assert sys.platform == 'darwin', 'requires actual macOS WebKit'
    lab = Path(tempfile.mkdtemp(prefix='probe-', dir=root))
    os.chmod(lab, 0o700)
    target = http.server.ThreadingHTTPServer((listen_host, 0), Target)
    certificate = None
    if scheme == 'https':
        config = lab / 'certificate.cnf'
        try:
            ipaddress.ip_address(target_host); target_san = 'IP:' + target_host
        except ValueError:
            target_san = 'DNS:' + target_host
        config.write_text('[req]\ndistinguished_name=dn\nx509_extensions=extensions\nprompt=no\n[dn]\nCN=127.0.0.1\n[extensions]\nsubjectAltName=IP:' + listen_host + ',' + target_san + '\n')
        cert, key = lab / 'fixture.crt', lab / 'fixture.key'
        subprocess.run(['/usr/bin/openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-config', str(config), '-keyout', str(key), '-out', str(cert)], check=True, capture_output=True)
        os.chmod(key, 0o600)
        certificate = base64.b64encode(ssl.PEM_cert_to_DER_cert(cert.read_text())).decode()
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        target.socket = context.wrap_socket(target.socket, server_side=True)
    target.gets = 0
    target.proxy_auth_leaked = False
    threading.Thread(target=target.serve_forever, daemon=True).start()
    proxy = Proxy(('127.0.0.1', 0), Handler)
    proxy.target = target.server_port
    proxy.target_host = target_host
    proxy.dial_host = listen_host
    proxy.kind = proxy_kind
    username, password = secrets.token_hex(16), secrets.token_hex(32)
    proxy.username, proxy.password = username.encode(), password.encode()
    proxy.authorization = b'Basic ' + base64.b64encode((username + ':' + password).encode())
    proxy.requests = proxy.authorized = proxy.errors = proxy.accepted = 0
    proxy.methods = []
    proxy.slots = threading.BoundedSemaphore(8)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    results = []
    try:
        for name in ('local', 'authorized', 'wrong_credential', 'missing_credential', 'proxy_stopped'):
            before_gets, before_auth = target.gets, proxy.authorized
            config = {'proxyKind': proxy_kind, 'targetHost': target_host, 'targetPort': target.server_port, 'scheme': scheme, 'proxy_kind': proxy_kind, 'certificateDERBase64': certificate}
            rules = lab / (name + '-rules'); rules.mkdir(mode=0o700)
            config.update(mode='local' if name == 'local' else 'borrowed', ruleStore=str(rules))
            if name == 'authorized' and snapshot: config['snapshotPath'] = str(lab / 'authorized.png')
            if name == 'local':
                config['targetHost'] = listen_host
            if name != 'local':
                config['proxyPort'] = proxy.server_address[1]
            if name in ('authorized', 'wrong_credential', 'proxy_stopped'):
                config.update(username=username, password=password if name != 'wrong_credential' else 'wrong')
            if name == 'proxy_stopped':
                proxy.shutdown(); proxy.server_close()
            path = lab / (name + '.json')
            path.write_text(json.dumps(config)); os.chmod(path, 0o600)
            result = subprocess.run([str(binary), str(path)], capture_output=True, text=True, timeout=20)
            assert result.returncode == 0, (name, result.returncode)
            value = json.loads(result.stdout)
            gets, authorized = target.gets - before_gets, proxy.authorized - before_auth
            observation = {'case': name, 'native': value, 'target_gets': gets, 'authorized_connects': authorized, 'proxy_accepted': proxy.accepted, 'proxy_requests': proxy.requests, 'proxy_errors': proxy.errors, 'methods': proxy.methods[:16]}
            record = lab / 'observed.jsonl'
            with record.open('a') as output: output.write(json.dumps(observation) + '\n')
            os.chmod(record, 0o600)
            print(json.dumps(observation), flush=True)
            if snapshot and name == 'authorized':
                assert value.get('rendered_ink_pixels', 0) > 100 and value.get('width', 0) > 0 and value.get('height', 0) > 0, value
                assert (lab / 'authorized.png').is_file()
            assert not target.proxy_auth_leaked, 'proxy credentials reached the controlled target'
            positive = name in ('local', 'authorized')
            assert value['loaded'] == positive, (name, value)
            assert gets == (1 if positive else 0), (name, gets)
            assert authorized >= 1 if name == 'authorized' else authorized == 0, (name, authorized)
            results.append({'case': name, 'loaded': value['loaded'], 'target_gets': gets, 'authorized_connects': authorized})
        print(json.dumps({'actual_native_webkit': True, 'scheme': scheme, 'proxy_kind': proxy_kind, 'rendering_not_tested': not snapshot, 'cases': results}))
    finally:
        if results and results[-1]['case'] == 'proxy_stopped':
            pass
        else:
            proxy.shutdown(); proxy.server_close()
        target.shutdown(); target.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--probe', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--scheme', choices=('http', 'https'), default='http')
    parser.add_argument('--target-host', default='127.0.0.1', help='must be an address assigned to this test machine')
    parser.add_argument('--proxy-kind', choices=('http', 'socks5'), default='http')
    parser.add_argument('--listen-host', default='127.0.0.1')
    parser.add_argument('--snapshot', action='store_true')
    args = parser.parse_args()
    verify(args.probe.resolve(), args.root.resolve(), args.scheme, args.target_host, args.proxy_kind, args.listen_host, args.snapshot)
