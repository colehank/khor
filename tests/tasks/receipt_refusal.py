#!/usr/bin/env python3
"""Actual three-Host receipt refusal and private Relay outage regressions.

Only fixture effects are published to a private loopback HTTP service. An
unanswered operation is never submitted again; only its original receipt is read.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import selectors
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
sys.dont_write_bytecode = True
from delegation import Lab, BODY, wait


class Relay:
    def __init__(self, binary, root):
        self.binary, self.root = binary, root
        self.token = root/'relay.token'; self.token.write_text(secrets.token_hex(32)); os.chmod(self.token,0o600)
        self.process = None
        try:self.url = self.start()
        except BaseException:self.close();raise
        self.network = root/'network.json'
        self.network.write_text(json.dumps(dict(mode='relay_only',relay_url=self.url,token_file='relay.token')))
        os.chmod(self.network,0o600)
    def message(self):
        with selectors.DefaultSelector() as selector:
            selector.register(self.process.stdout,selectors.EVENT_READ)
            assert selector.select(10),'private Relay deadline'
        return json.loads(self.process.stdout.readline())
    def start(self, bind='127.0.0.1:0'):
        self.process = subprocess.Popen([str(self.binary),'http',str(self.token),bind],stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,stderr=(self.root/'relay.log').open('ab'))
        ready=self.message(); assert ready['native_version']=='1.7.0'
        return ready['relay_url']
    def offline(self):
        self.process.kill(); self.process.wait(timeout=5)
    def resume(self):
        assert self.start(urllib.parse.urlparse(self.url).netloc)==self.url
        def active():
            self.process.stdin.write(b'stats\n'); self.process.stdin.flush()
            return self.message()['active']>=2
        wait(active,'original Hosts did not re-register',15)
    def close(self):
        if self.process is not None and self.process.poll() is None:
            self.process.terminate()
            try:self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:self.process.kill();self.process.wait(timeout=5)
        self.token.unlink(missing_ok=True)


def verify(args, case):
    root=Path(tempfile.mkdtemp(prefix='receipt-',dir=args.root));os.chmod(root,0o700)
    relay=Relay(args.relay,root) if case!='online' else None
    lab=None
    try:
        lab=Lab.__new__(Lab)
        lab.__init__(args.route,args.task,root,network=relay.network if relay else None)
        manifest,decision=lab.new('original-receipt');operation=manifest['binding']['operation']
        committed,answer=threading.Event(),threading.Event()
        lab.publisher.rules[operation]={'committed':committed,'after':answer}
        assert lab.dispatch(manifest,decision)['applied']
        assert committed.wait(15),'original effect did not commit'
        assert lab.publisher.posts(operation)==lab.publisher.count()==1
        hosts=(lab.bp.pid,lab.cp.pid)
        if relay:relay.offline()
        revoked=case!='transient'
        started=time.monotonic()
        if revoked:lab.delegate({'op':'revoke_executor','manifest':manifest['id']},'c')
        answer.set()
        if relay:
            # This silence exceeds one request deadline. I/O failure alone must
            # retain the original job, not classify it as withdrawn authority.
            time.sleep(6.3)
            assert lab.status(manifest,'b')['phase']=='working','network silence must remain uncertain'
            relay.resume()
        resumed=time.monotonic()
        wanted='needs_reconciliation' if revoked else 'complete'
        def phase():
            value=lab.status(manifest,'b')
            assert value['phase'] in ('pending','working',wanted),value['phase']
            return value if value['phase']==wanted else None
        budget=8 if revoked else 20
        try: result=wait(phase,'receipt did not reach '+wanted,budget)
        except AssertionError:
            print(json.dumps(dict(case=case,phase=lab.status(manifest,'b')['phase'],
                elapsed_ms=round((time.monotonic()-resumed)*1000),original_posts=lab.publisher.posts(operation))),flush=True)
            raise
        elapsed=round((time.monotonic()-resumed)*1000)
        assert (lab.bp.pid,lab.cp.pid)==hosts and lab.bp.poll() is None and lab.cp.poll() is None
        assert lab.status(manifest)['phase']==wanted
        if revoked:
            assert lab.reconcile(manifest)['phase']=='needs_reconciliation'
            lab.executor(manifest,True)
            result=lab.reconcile(manifest)
        assert result['phase']=='complete' and result['receipt']['content_digest']==hashlib.sha256(BODY).hexdigest()
        assert lab.publisher.body(operation)==BODY and lab.publisher.posts(operation)==lab.publisher.count()==1
        assert lab.gets==['/artifact']
        assert not lab.dispatch(manifest,decision)['applied']
        assert lab.publisher.posts(operation)==1
        if case=='online':
            # One manifest's refusal cannot poison another authorized scope.
            other,approval=lab.new('unrelated-current-scope')
            assert lab.dispatch(other,approval)['applied'];lab.finish(other)
            assert lab.publisher.posts(other['binding']['operation'])==1 and lab.publisher.posts(operation)==1
            assert lab.gets==['/artifact','/artifact']
        return dict(case=case,settled_ms=elapsed,total_ms=round((time.monotonic()-started)*1000),
            initial_phase=wanted,original_posts=1,original_effects=1,exact_bytes=len(BODY),
            same_hosts=True,original_receipt_only=True,unrelated_scope=case=='online')
    finally:
        if lab:lab.close()
        if relay:relay.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for key in ('route','task','relay','root'):parser.add_argument('--'+key,type=Path,required=True)
    parser.add_argument('--case',choices=('online','revoked','transient','all'),default='all')
    args=parser.parse_args();os.umask(0o077)
    assert args.root.is_dir() and not args.root.is_symlink() and args.root.stat().st_uid==os.getuid() and not args.root.stat().st_mode&0o077
    try:
        cases=('online','revoked','transient') if args.case=='all' else (args.case,)
        for case in cases:print(json.dumps(verify(args,case)),flush=True)
    except Exception:
        import traceback
        traceback.print_exc();sys.exit(1)
