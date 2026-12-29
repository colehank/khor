#!/usr/bin/env python3
"""Real startup receipt publication pause/error; never modifies the product."""
import argparse
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time
from startup_barrier import read_ready, release_receipt

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')

parser = argparse.ArgumentParser(description=__doc__)
for key in ['peer', 'node', 'host', 'relay', 'udp-gate', 'fsync-gate', 'root']:
    parser.add_argument('--' + key, required=True, type=Path)
parser.add_argument('--verify', type=Path, default=Path(__file__).with_name('verify.py'))
parser.add_argument('--mode', choices=['pause', 'error', 'timeout', 'revoke'], default='pause')
parser.add_argument('--family', choices=['ipv4', 'ipv6'], default='ipv6')
parser.add_argument('--direction', choices=['cold-server', 'cold-client'], default='cold-server')
parser.add_argument('--expect', choices=['success', 'initial-unknown', 'unconfirmed', 'rejected'], default='success')
parser.add_argument('--hold-ms', type=int, default=120)
args = parser.parse_args()
assert 20 <= args.hold_ms <= 4000
os.umask(0o077)
root = args.root.resolve(); root.mkdir(mode=0o700)
gate = root/'publication'; release = Path(str(gate)+'.release')
wrapper = root/'host'
wrapper.write_text('#!/bin/sh\nexport LD_PRELOAD='+shlex.quote(str(args.fsync_gate.resolve()))+
                   '\nexport KHOR_TEST_GATE='+shlex.quote(str(gate))+
                   '\nexport KHOR_TEST_GATE_MODE='+('publish-error' if args.mode=='error' else 'publish-pause')+
                   '\nexport KHOR_TEST_GATE_SESSION="$1"\nexec '+shlex.quote(str(args.host.resolve()))+' "$@"\n')
wrapper.chmod(0o700)

# For a fixed older script, insert an observation only; retain its exact assert.
# Helpers continue to resolve from that script's own checkout, not from HOME.
verify = args.verify.resolve(); source = verify.read_text()
needle = "before,_=act(client,{'op':'input','request':'1','bytes':list(command)});assert before['ok'] and before['value']['state']=='delivered'"
baseline = needle in source
if baseline:
    assert source.count(needle) == 1
    observed = "before,_=act(client,{'op':'input','request':'1','bytes':list(command)});(root/'initial-input-observation.json').write_text(json.dumps({'ok':before['ok'],'state':before['value'].get('state') if isinstance(before['value'],dict) else 'other'}));assert before['ok'] and before['value']['state']=='delivered'"
    local = root/'baseline-verify.py'; local.write_text(source.replace(needle, observed))
else:
    local = verify
environment = dict(os.environ, PYTHONPATH=os.pathsep.join([str(verify.parent),str(Path(__file__).resolve().parent)]))
command = [sys.executable, '-B', '-S', str(local)]
command += [str(args.peer.resolve()), str(args.node.resolve()), str(wrapper), str(args.relay.resolve()), str(args.udp_gate.resolve())]
command += [str(root/'logs'), str(root/'runtime'), args.direction, 'startup-receipt']
if args.family=='ipv6': command.append('ipv6')
synchronized = args.mode=='revoke' and not baseline
parent_fds=[]; child_fds=[]
if synchronized:
    notify_read,notify_write=os.pipe()
    release_read,release_write=os.pipe()
    parent_fds=[notify_read,release_write];child_fds=[notify_write,release_read]
    command.append(f'startup-revoke-fds={notify_write},{release_read}')
started = time.monotonic(); entered = observed = released = None; revoked = False
receipt_ready=False; receipt_at=revoked_at=None;fixture_error=None
with (root/'case.log').open('wb') as output:
    process = subprocess.Popen(command, stdout=output, stderr=subprocess.STDOUT, env=environment,pass_fds=child_fds)
    for fd in child_fds:os.close(fd)
    try:
        while True:
            now = time.monotonic()
            if entered is None and Path(str(gate)+'.entered').exists(): entered = now
            observation = root/'logs/initial-input-observation.json'
            if observed is None:
                try: observed = json.loads(observation.read_text())
                except (FileNotFoundError,json.JSONDecodeError): pass
            if synchronized and not receipt_ready and read_ready(notify_read):
                receipt_ready=True;receipt_at=time.monotonic()
            effect_ready=False
            if args.mode=='revoke':
                try: effect=(root/'runtime/counter').read_bytes()
                except FileNotFoundError: effect=None
                if effect is not None:
                    assert effect in (b'',b'X'), 'startup input effect was repeated'
                    effect_ready=effect==b'X'
            if (observed is not None and entered is not None and args.mode=='revoke' and not revoked
                    and effect_ready and (not synchronized or receipt_ready)):
                assert observed.get('ok') is True and observed.get('state')=='unknown'
                caller=json.loads(subprocess.check_output([str(args.peer.resolve()),'id',str(root/'runtime/caller')]))['id']
                sessions=list((root/'runtime/runtime/sessions').iterdir())
                assert len(sessions)==1
                subprocess.run([str(args.peer.resolve()),'revoke-terminal',str(root/'runtime/server'),caller,sessions[0].name],check=True,capture_output=True,timeout=5)
                revoked=True;revoked_at=time.monotonic()
            now=time.monotonic()
            if (entered is not None and observed is not None and released is None and args.mode!='timeout'
                    and (args.mode!='revoke' or revoked) and now-entered >= args.hold_ms/1000):
                if synchronized:
                    release_receipt(release_write,ready=receipt_ready,entered=entered is not None,
                                    initial=observed,revoked=revoked)
                release.touch(); released = time.monotonic()
            if process.poll() is not None: break
            if now-started > 30: raise TimeoutError('isolated receipt fixture exceeded total bound')
            time.sleep(.002)
        code = process.wait()
    except Exception as error:
        fixture_error=error
    finally:
        release.touch()
        if process.poll() is None:
            process.terminate()
            try: process.wait(timeout=10)
            except subprocess.TimeoutExpired: process.kill(); process.wait(timeout=3)
        for fd in parent_fds:os.close(fd)
    code=process.returncode
# Preserve failed prerequisites too: a missing first reply, denied Input and
# delivered Input are different outcomes, never synthetic unknown receipts.
prerequisites=dict(exit=code,fixture_error=type(fixture_error).__name__ if fixture_error else None,
                   publication_entered=entered is not None,
                   initial_observation=observed,revoked=revoked,receipt_captured=receipt_ready,
                   publication_entered_ms=(entered-started)*1000 if entered else None,
                   receipt_captured_ms=(receipt_at-started)*1000 if receipt_at else None,
                   revoked_ms=(revoked_at-started)*1000 if revoked_at else None,
                   publication_expired=Path(str(gate)+'.expired').exists())
try:
    child_failure=json.loads((root/'logs/failure.json').read_text())
except FileNotFoundError:
    child_failure=None
if child_failure is not None:
    prerequisites.update(child_phase=child_failure.get('phase'),child_error=child_failure.get('error'))
try:
    dispatch_observation=json.loads((root/'logs/dispatch-observation.json').read_text())
except FileNotFoundError:
    dispatch_observation=None
if dispatch_observation is not None:prerequisites['dispatch']=dispatch_observation
(root/'startup-prerequisites.json').write_text(json.dumps(prerequisites,indent=2)+'\n')
if fixture_error is not None:raise fixture_error
assert entered is not None and isinstance(observed,dict) and observed.get('ok') is True and observed.get('state')=='unknown', 'real unknown receipt was not observed; inspect startup-prerequisites.json'
assert not prerequisites['publication_expired'], 'publication barrier expired'
if dispatch_observation is not None:
    assert not dispatch_observation.get('gate_errors'), 'typed IPC barrier failed; inspect startup-prerequisites.json'
report = {'mode':args.mode,'family':args.family,'direction':args.direction,'exit':code,
          'initial_input_ok':True,'initial_input_state':'unknown','baseline_assert_unchanged':baseline,
          'publication_pause_ms':(released-entered)*1000 if released is not None else None,
          'receipt_captured':receipt_ready,'revoked_before_release':revoked_at is not None and released is not None and revoked_at<released}
if args.expect=='success':
    assert code==0, 'original recovery assertions failed after receipt confirmation'
    confirmation=json.loads((root/'logs/startup-confirmation.json').read_text())
    assert confirmation['startup_input_submissions']==1 and confirmation['initial_receipt_queries']>0
    assert confirmation['initial_confirmation_ms']<5000
    dispatch=json.loads((root/'logs/dispatch-observation.json').read_text())
    assert dispatch['input_dispatches']==1, 'input was replayed'
    report.update(confirmation,actual_input_dispatches=dispatch['input_dispatches'])
    recovery=json.loads((root/'logs/results.json').read_text())[0]
    assert recovery['passed'] and recovery['backup_unprepared_before_fault']
    assert recovery['original_response_ms']<5000
    report['original_recovery_ms']=recovery['original_response_ms']
else:
    failure=json.loads((root/'logs/failure.json').read_text())
    assert code!=0
    assert all(x==0 for x in failure['udp_drops']), 'fault was injected before confirmation'
    if args.expect=='initial-unknown':
        assert baseline and failure['phase']=='input_reply'
    elif args.expect=='unconfirmed':
        assert failure['phase']=='input_confirmation' and failure['error']=='TimeoutError'
        assert 4900<=failure['initial_confirmation_ms']<5500
        assert failure['startup_input_submissions']==1
        dispatch=json.loads((root/'logs/dispatch-observation.json').read_text())
        assert dispatch['input_dispatches']==1
        report['actual_input_dispatches']=dispatch['input_dispatches']
    else:
        assert failure['phase']=='input_confirmation' and failure['error']=='AssertionError'
        assert revoked and failure['startup_input_submissions']==1
        dispatch=json.loads((root/'logs/dispatch-observation.json').read_text())
        assert dispatch['input_dispatches']==1
        report['actual_input_dispatches']=dispatch['input_dispatches']
    report.update(failure_phase=failure['phase'],failure_type=failure['error'])
assert (root/'runtime/counter').read_bytes()==b'X'
(root/'result.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report))
