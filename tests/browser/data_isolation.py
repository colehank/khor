#!/usr/bin/env python3
"""Real same-domain WK store checks through a controlled authenticated proxy.

This checks the production BrowserViewController, not the GPUI selection UI.
Local cookies use the public store API, without a local DNS/network request.
"""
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
sys.dont_write_bytecode = True
from proxy_probe import Handler, Proxy


def main(args):
    assert __debug__ and sys.platform == 'darwin'
    os.umask(0o077)
    assert args.root.is_dir() and not args.root.is_symlink()
    private = args.root.stat()
    assert private.st_uid == os.getuid() and not private.st_mode & 0o077
    root = Path(tempfile.mkdtemp(prefix='stores-', dir=args.root))
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            assert self.path == '/marker' and self.headers.get('Proxy-Authorization') is None
            target.cookies.append(self.headers.get('Cookie', ''))
            body = b'<html><body>same domain isolated store</body></html>'
            self.send_response(200); self.send_header('Content-Type', 'text/html')
            self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
        def log_message(self, *_): pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target); target.cookies = []
    proxy = Proxy(('127.0.0.1', 0), Handler)
    proxy.target, proxy.target_host, proxy.dial_host, proxy.kind = target.server_port, 'borrowed.test', '127.0.0.1', 'http'
    username, password = secrets.token_hex(16), secrets.token_hex(32)
    proxy.authorization = b'Basic ' + base64.b64encode((username + ':' + password).encode())
    proxy.requests = proxy.authorized = proxy.errors = proxy.accepted = 0; proxy.methods = []
    proxy.slots = threading.BoundedSemaphore(8)
    for server in (target, proxy): threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        rules = root/'rules'; rules.mkdir(mode=0o700)
        config = root/'private.json'; config.write_text(json.dumps(dict(targetPort=target.server_port,
            proxyPort=proxy.server_address[1], username=username, password=password, rules=str(rules))))
        result = subprocess.run([str(args.probe), str(config)], capture_output=True, text=True, timeout=22)
        assert result.returncode == 0, 'private native fixture failed'
        value = json.loads(result.stdout)
        value.update(target_gets=len(target.cookies), authorized_connects=proxy.authorized,
            cookie_positive_requests=sum('isolated_sentinel=borrowed-only' in cookie for cookie in target.cookies),
            fresh_profile_cookie_absent=bool(target.cookies and target.cookies[-1] == ''))
        (root/'observed.json').write_text(json.dumps(value)); print(json.dumps(value), flush=True)
        assert value['passed'] and len(target.cookies) == 3 and proxy.authorized >= 3, value
        assert all('isolated_sentinel=borrowed-only' in cookie for cookie in target.cookies[:2]) and target.cookies[2] == '', value
    finally:
        if (root/'private.json').exists(): (root/'private.json').unlink()
        for server in (proxy, target): server.shutdown(); server.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(); parser.add_argument('--probe', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True)
    main(parser.parse_args())
