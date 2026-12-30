#!/usr/bin/env python3
"""Real authenticated CLI pairs; only a newly created synthetic fixture root.

Usage: workspace_discovery.py PEER ROUTE NEW_ROOT [NODE HOST]
Optional NODE/HOST run real PTY operations through the same provider concurrently.
Run the same script against the pre-feature binary for RED (unknown command),
then the candidate for GREEN. Never supply an existing project directory.
"""
import concurrent.futures
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time
import threading

if not __debug__:
    raise RuntimeError('acceptance requires assertions')
if len(sys.argv) not in (4,6):raise RuntimeError('expected PEER ROUTE NEW_ROOT [NODE HOST]')
pty=None
if len(sys.argv)==6:
    from workspace_pty import WorkspacePTY
peer = str(Path(sys.argv[1]).resolve())
route = str(Path(sys.argv[2]).resolve())
root = Path(sys.argv[3]).resolve()
root.mkdir(mode=0o700)  # fail closed if anything already exists
os.umask(0o077)
children = []

def run(*args, success=True):
    reply = subprocess.run([peer, *map(str, args)], capture_output=True, timeout=15)
    assert (reply.returncode == 0) == success, (args[0], reply.returncode, reply.stderr.decode())
    return [json.loads(line) for line in reply.stdout.splitlines()]

def serve(data,runtime=None):
    log = (root / f'service-{len(children)}.stderr').open('wb')
    command=[route,'serve',str(data),'127.0.0.1:0']
    if runtime is not None:command.append(str(runtime))
    child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=log)
    log.close()
    children.append(child)
    assert select.select([child.stdout], [], [], 15)[0], 'service readiness timeout'
    return child, json.loads(child.stdout.readline())['addresses'][0]

def stop(child):
    if child.poll() is None:
        child.send_signal(signal.SIGINT)
        child.wait(timeout=15)

try:
    owner, visitor, other = [root / name for name in ('owner', 'visitor', 'other')]
    oid, vid, xid = [run('init', path)[0]['id'] for path in (owner, visitor, other)]
    for path, identity in ((owner, vid), (visitor, oid), (owner, xid), (other, oid)):
        run('pair', path, identity)
    workspace = root / 'workspace'
    workspace.mkdir()
    (workspace / 'visible.txt').write_text('CONTENTS-MUST-NOT-LEAVE-THE-PROVIDER')
    (workspace / 'folder').mkdir()
    (workspace / '.git').mkdir()
    (workspace / '.khor-edit-fixture').mkdir()
    (workspace / 'link').symlink_to('visible.txt')
    os.mkfifo(workspace / 'fifo')
    if len(sys.argv)==6:
        pty=WorkspacePTY(root/'terminal-fixture',Path(sys.argv[4]).resolve(),Path(sys.argv[5]).resolve())
        pty.start()
    service, address = serve(owner,runtime=None if pty is None else pty.lab.root)
    run('publish-resource', owner, 'workspace', 'fixture', workspace)
    run('grant-resource', owner, 'workspace', 'fixture', vid, 60000)
    catalog = run('catalog', visitor, '127.0.0.1:0', oid, address)[0]['reply']['entries']
    generation = next(entry['generation'] for entry in catalog if entry['kind'] == 'workspace')
    batch = 'not-enabled'

    listing_intervals=[];listing_lock=threading.Lock()
    def listing(success=True, data=visitor, selected_generation=None, selected_batch=None):
        started=time.monotonic_ns()
        value=run('workspace-list', data, '127.0.0.1:0', oid, address, 'fixture',
                   selected_generation or generation, selected_batch or batch, success=success)
        with listing_lock:listing_intervals.append((started,time.monotonic_ns()))
        return value

    listing(False)  # edit alone must never enumerate
    original_catalog = (owner / 'catalog.json').read_bytes()
    batch = run('workspace-discovery', owner, 'fixture', vid, 'on')[0]['batch']
    assert original_catalog == (owner / 'catalog.json').read_bytes()
    reply = listing()[0]
    assert reply['entries'] == [{'name': 'folder', 'kind': 'directory'}, {'name': 'visible.txt', 'kind': 'file'}]
    assert str(root) not in json.dumps(reply) and 'CONTENTS-MUST-NOT' not in json.dumps(reply)
    listing(False, data=other)
    listing(False, selected_generation='wrong-generation')
    listing(False, selected_batch='wrong-batch')
    # No path parameter is part of the protocol or CLI.
    run('workspace-list', visitor, '127.0.0.1:0', oid, address, 'fixture', generation, batch, '../', success=False)

    if pty is not None:pty.attach(route,peer,owner,visitor,oid,vid,address,run)
    with concurrent.futures.ThreadPoolExecutor(max_workers=5) as pool:
        terminal=pool.submit(pty.concurrent) if pty is not None else None
        assert all(result[0]['entries'] == reply['entries'] for result in pool.map(lambda _: listing(), range(12)))
        # Keep actual directory calls active while the finite PTY round finishes;
        # the old 12-call gate remains intact, never replaced by a sleeping task.
        if terminal is not None:
            for _ in range(32):
                if terminal.done():break
                assert listing()[0]['entries']==reply['entries']
            assert terminal.done(),'PTY overlap fixture did not finish within bounded directory calls'
            terminal.result()
            pty_evidence=pty.evidence(listing_intervals)
    run('workspace-discovery', owner, 'fixture', vid, 'off')
    listing(False)
    batch = run('workspace-discovery', owner, 'fixture', vid, 'on')[0]['batch']
    # Reissuing the same edit grant must invalidate the consent.
    run('grant-resource', owner, 'workspace', 'fixture', vid, 60000)
    listing(False)
    batch = run('workspace-discovery', owner, 'fixture', vid, 'on')[0]['batch']
    run('grant-resource', owner, 'workspace', 'fixture', vid, 0)
    directory_revoked_at=time.monotonic_ns()
    listing(False)
    if pty is not None:
        pty.turn('directory-revoked');pty.verify_original()
    run('grant-resource', owner, 'workspace', 'fixture', vid, 500)
    batch = run('workspace-discovery', owner, 'fixture', vid, 'on')[0]['batch']
    time.sleep(.6)
    listing(False)
    run('grant-resource', owner, 'workspace', 'fixture', vid, 60000)
    batch = run('workspace-discovery', owner, 'fixture', vid, 'on')[0]['batch']
    # A replacement at the same published path must not inherit enumeration.
    workspace.rename(root / 'original-workspace')
    workspace.mkdir()
    (workspace / 'REPLACEMENT-MUST-NOT-LEAK').write_text('fixture')
    listing(False)
    (workspace / 'REPLACEMENT-MUST-NOT-LEAK').unlink()
    workspace.rmdir()
    workspace.symlink_to(root / 'original-workspace', target_is_directory=True)
    listing(False)
    workspace.unlink()
    (root / 'original-workspace').rename(workspace)
    for number in range(65):
        (workspace / f'file-{number}').touch()
    listing(False)  # output budget fails the whole operation
    for number in range(65):
        (workspace / f'file-{number}').unlink()
    for number in range(257):
        (workspace / f'.khor-hidden-{number}').touch()
    listing(False)  # excluded entries still consume scan budget
    for number in range(257):
        (workspace / f'.khor-hidden-{number}').unlink()
    listing()
    if pty is not None:
        pty.verify_original()
        pty_evidence=pty.evidence(listing_intervals)
        pty_evidence.update(directory_revoked_at=directory_revoked_at,directory_revoked_denied=True,post_revoke_terminal_completed=True)
        assert all(event['interval'][0]>=directory_revoked_at for event in pty_evidence['operations'] if event['phase']=='directory-revoked')
        (root/'pty-overlap.json').write_text(json.dumps(pty_evidence,indent=2)+'\n')
    stop(service)
    service, address = serve(owner)
    listing(False)  # new gateway cannot inherit the old grant/consent
    run('workspace-discovery', owner, 'fixture', vid, 'off')
    if pty is not None:pty.verify_original()
    print(json.dumps({'passed': True, 'concurrent_terminal': pty is not None}))
finally:
    try:
        cleanup_errors=[]
        for child in reversed(children):
            try:stop(child)
            except Exception as error:
                cleanup_errors.append(type(error).__name__)
                try:
                    if child.poll() is None:child.kill()
                    child.wait(timeout=2)
                except Exception as cleanup_error:cleanup_errors.append(type(cleanup_error).__name__)
            finally:
                if child.stdout is not None:child.stdout.close()
        assert not cleanup_errors,'owned service cleanup required force'
    finally:
        if pty is not None:pty.cleanup()
