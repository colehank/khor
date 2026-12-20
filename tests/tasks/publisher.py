#!/usr/bin/env python3
"""Isolated publishing fixture: real HTTP effects in SQLite, never a production service."""
import argparse
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import threading

DIGEST = re.compile(r'[0-9a-f]{64}')
MAX_BODY = 32768


class Publisher:
    def __init__(self, root, port=0):
        self.root = Path(root)
        assert not self.root.is_symlink()
        if self.root.exists():
            assert not any(self.root.iterdir()) or (self.root/'fixture-v1').is_file(), 'fixture needs its own directory'
        else:
            self.root.mkdir(mode=0o700, parents=True)
        os.chmod(self.root,0o700)
        marker = self.root/'fixture-v1'
        if not marker.exists(): marker.write_text('isolated HTTP publisher v1\n'); os.chmod(marker,0o600)
        database = self.root/'effects.sqlite'
        assert not database.is_symlink()
        self.db = sqlite3.connect(str(database),check_same_thread=False,isolation_level=None)
        os.chmod(database,0o600)
        self.db.execute('PRAGMA journal_mode=WAL')
        self.db.execute('PRAGMA synchronous=FULL')
        self.db.executescript('CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY,value TEXT NOT NULL);'
                             'CREATE TABLE IF NOT EXISTS effects (operation TEXT PRIMARY KEY,manifest TEXT,decision TEXT,digest TEXT,publication TEXT,body BLOB);'
                             'CREATE TABLE IF NOT EXISTS attempts (sequence INTEGER PRIMARY KEY,operation TEXT,length INTEGER);')
        value = self.db.execute("SELECT value FROM meta WHERE key='publisher'").fetchone()
        if value is None:
            # Public instance identity, not a bearer token or another authorization layer.
            self.publisher = secrets.token_hex(32)
            self.db.execute("INSERT INTO meta VALUES('publisher',?)",(self.publisher,))
        else: self.publisher = value[0]
        self.lock = threading.RLock()
        self.rules = {}
        self.source_gets = 0
        fixture = self
        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = 'HTTP/1.1'
            def setup(self):
                super().setup(); self.connection.settimeout(5)
            def send(self, code, payload):
                data = json.dumps(payload,separators=(',',':')).encode()
                self.send_response(code); self.send_header('Content-Length',str(len(data)))
                self.send_header('Connection','close'); self.end_headers()
                try: self.wfile.write(data)
                except (BrokenPipeError,ConnectionResetError): pass
                self.close_connection = True
            def header(self, name):
                values = self.headers.get_all(name) or []
                assert len(values)==1 and DIGEST.fullmatch(values[0]), 'invalid fixture binding'
                return values[0]
            def do_GET(self):
                if self.path=='/info':
                    self.send(200,{'publisher':fixture.publisher,'fixture_version':1});return
                if self.path=='/artifact':
                    with fixture.lock: fixture.source_gets+=1
                    data=b'\xff'*MAX_BODY
                    self.send_response(200);self.send_header('Content-Length',str(len(data)));self.send_header('Connection','close');self.end_headers()
                    try:self.wfile.write(data)
                    except (BrokenPipeError,ConnectionResetError):pass
                    self.close_connection=True;return
                if self.path=='/stats':
                    with fixture.lock:
                        rows=fixture.db.execute('SELECT operation,manifest,decision,digest,publication,body FROM effects ORDER BY operation').fetchall()
                        effects=[dict(operation=r[0],manifest=r[1],decision=r[2],content_digest=r[3],publication=r[4],bytes=len(r[5]),verified_sha256=hashlib.sha256(r[5]).hexdigest()) for r in rows]
                        payload={'fixture_version':1,'publisher':fixture.publisher,'source_gets':fixture.source_gets,'posts':fixture.posts(),'effects':effects}
                    self.send(200,payload);return
                if not self.path.startswith('/receipt/'):
                    self.send(404,{});return
                operation = self.path.removeprefix('/receipt/') if hasattr(str,'removeprefix') else self.path[len('/receipt/'):]
                try: assert DIGEST.fullmatch(operation) and self.header('x-khor-fixture')==fixture.publisher
                except AssertionError: self.send(403,{});return
                with fixture.lock: rule=fixture.rules.get(operation,{})
                entered,release=rule.get('receipt_entered'),rule.get('receipt_release')
                if entered: entered.set()
                if release and not release.wait(20): self.send(503,{});return
                with fixture.lock:
                    row = fixture.db.execute('SELECT manifest,decision,digest,publication FROM effects WHERE operation=?',(operation,)).fetchone()
                self.send(404,{}) if row is None else self.send(200,fixture.receipt(operation,row))
            def do_POST(self):
                if self.path!='/publish': self.send(404,{});return
                try:
                    assert self.header('x-khor-fixture')==fixture.publisher
                    operation,manifest,decision,digest = [self.header(name) for name in ('x-khor-operation','x-khor-manifest','x-khor-approval','x-khor-content-sha256')]
                    assert len(self.headers.get_all('Content-Length') or [])==1
                    length = int(self.headers['Content-Length']); assert 0<=length<=MAX_BODY
                except (AssertionError,ValueError): self.send(400,{});return
                body = self.rfile.read(length)
                with fixture.lock:
                    assert fixture.db.execute('SELECT count(*) FROM attempts').fetchone()[0]<1024
                    fixture.db.execute('INSERT INTO attempts(operation,length) VALUES(?,?)',(operation,len(body)))
                    rule = fixture.rules.get(operation,{})
                if len(body)!=length or hashlib.sha256(body).hexdigest()!=digest: self.send(400,{});return
                entered,release = rule.get('entered'),rule.get('release')
                if entered: entered.set()
                if release and not release.wait(20): self.send(503,{});return
                with fixture.lock:
                    fixture.db.execute('BEGIN IMMEDIATE')
                    try:
                        old = fixture.db.execute('SELECT manifest,decision,digest,publication,body FROM effects WHERE operation=?',(operation,)).fetchone()
                        if old:
                            assert old[:3]==(manifest,decision,digest) and old[4]==body, 'same operation changed content'
                            publication = old[3]
                        else:
                            assert fixture.db.execute('SELECT count(*) FROM effects').fetchone()[0]<256
                            publication = secrets.token_hex(32)
                            fixture.db.execute('INSERT INTO effects VALUES(?,?,?,?,?,?)',(operation,manifest,decision,digest,publication,body))
                        fixture.db.execute('COMMIT')
                    except BaseException:
                        fixture.db.execute('ROLLBACK');raise
                committed,after = rule.get('committed'),rule.get('after')
                if committed: committed.set()
                if after and not after.wait(20): self.send(503,{});return
                if rule.get('drop_reply'):
                    self.close_connection=True;return
                self.send(201,fixture.receipt(operation,(manifest,decision,digest,publication)))
            def log_message(self, *_): pass
        class Server(http.server.ThreadingHTTPServer):
            daemon_threads=False
            allow_reuse_address=True
            def __init__(self,*args):
                self.slots = threading.BoundedSemaphore(8)
                super().__init__(*args)
            def process_request(self,request,client_address):
                if not self.slots.acquire(blocking=False): self.shutdown_request(request);return
                try: super().process_request(request,client_address)
                except BaseException: self.slots.release();raise
            def process_request_thread(self,*args):
                try: super().process_request_thread(*args)
                finally: self.slots.release()
        self.server = Server(('127.0.0.1',port),Handler)
        self.thread = None
    def receipt(self, operation, row):
        return dict(operation=operation,manifest=row[0],decision=row[1],content_digest=row[2],publisher=self.publisher,publication=row[3])
    @property
    def address(self): return '127.0.0.1:'+str(self.server.server_port)
    def start(self):
        self.thread = threading.Thread(target=self.server.serve_forever,daemon=True);self.thread.start();return self
    def posts(self, operation=None):
        with self.lock:
            return self.db.execute('SELECT count(*) FROM attempts'+(' WHERE operation=?' if operation else ''),((operation,) if operation else ())).fetchone()[0]
    def body(self, operation):
        with self.lock:
            row = self.db.execute('SELECT body FROM effects WHERE operation=?',(operation,)).fetchone();return None if row is None else row[0]
    def count(self):
        with self.lock: return self.db.execute('SELECT count(*) FROM effects').fetchone()[0]
    def close(self):
        for rule in self.rules.values():
            for key in ('release','after','receipt_release'):
                if key in rule: rule[key].set()
        self.server.shutdown();self.server.server_close()
        if self.thread: self.thread.join(timeout=5)
        with self.lock: self.db.close()


if __name__=='__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--root',type=Path,required=True)
    parser.add_argument('--port',type=int,default=0)
    args = parser.parse_args()
    fixture = Publisher(args.root,args.port).start()
    print(json.dumps({'address':fixture.address,'publisher':fixture.publisher,'fixture_version':1}),flush=True)
    try: threading.Event().wait()
    except KeyboardInterrupt: pass
    finally: fixture.close()
