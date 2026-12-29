#!/usr/bin/env python3
"""Real PTY recovery matrix, with bounded and isolated fault processes."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time


def failure_context(directory):
    """Fixed scalar fields only; never publish stderr, IDs, addresses or bytes."""
    try:
        value = json.loads((directory / 'failure.json').read_text())
    except (OSError, ValueError):
        return {'record_available': False}
    if not isinstance(value, dict):
        return {'record_available': False}
    result = {'record_available': True}
    for key in ['control_pongs', 'dropped_relay_data_frames', 'main_restored_ms', 'fresh_direct_ms', 'native_report_ms', 'fault_evidence_ms', 'relay_drop_before', 'control_pongs_before', 'initial_receipt_queries', 'initial_confirmation_ms', 'startup_input_submissions']:
        item = value.get(key)
        if type(item) in (int, float) and 0 <= item < 2**64:
            result[key] = item
    for key in ['native_report_observed', 'fresh_direct_status', 'initial_input_ok']:
        if type(value.get(key)) is bool:
            result[key] = value[key]
    allowed = {
        'error': {'AssertionError', 'TimeoutError', 'RuntimeError', 'BrokenPipeError', 'OSError', 'ValueError', 'KeyError', 'IndexError', 'FileNotFoundError', 'PermissionError', 'SystemExit', 'OtherError'},
        'phase': {'verify_bootstrap', 'setup', 'session_created', 'paired', 'status', 'attach_reply', 'attached', 'input_reply', 'input_confirmation', 'effect_wait', 'input_delivered', 'backup_prepare', 'backup_fault', 'backup_wait_report', 'backup_wait_evidence', 'backup_restore', 'backup_status', 'backup_read', 'backup_receipt'},
        'initial_input_state': {'unknown', 'delivered', 'expired', 'not_accepted', 'intent_bound'},
    }
    for key, choices in allowed.items():
        if isinstance(value.get(key), str) and value[key] in choices:
            result[key] = value[key]
    drops = value.get('udp_drops')
    if isinstance(drops, list) and len(drops) <= 3 and all(type(x) is int and 0 <= x < 2**64 for x in drops):
        result['udp_drops'] = drops
    paths = value.get('known_paths')
    if isinstance(paths, list):
        result['paths'] = [{'kind': p['kind'], 'selected': p['selected'], 'rx_datagrams': p['rx_datagrams']}
            for p in paths[:16] if isinstance(p, dict) and isinstance(p.get('kind'), str) and p['kind'] in {'ip', 'relay', 'peer_relay', 'other'}
            and type(p.get('selected')) is bool and type(p.get('rx_datagrams')) is int and 0 <= p['rx_datagrams'] < 2**64]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['peer', 'node', 'host', 'relay', 'gate', 'logs', 'runtimes']:
        parser.add_argument('--' + name, required=True, type=Path)
    parser.add_argument('--group', choices=['all', 'single', 'repeated'], default='all')
    args = parser.parse_args()
    os.umask(0o077)
    args.logs.mkdir(mode=0o700)
    args.runtimes.mkdir(mode=0o700)
    cases = []
    if args.group != 'repeated':
        for family in ['ipv4', 'ipv6']:
            for direction in ['unprepared-server', 'unprepared-client']:
                cases.extend([(direction, family, False), (direction, family, True)])
            for direction in ['relay-to-direct', 'server-only-return', 'client-only-return',
                              'backup-dead', 'both-dead-final', 'high-rtt-healthy',
                              'final-reply', 'cold-server', 'cold-client', 'boundary-server', 'boundary-client']:
                cases.append((direction, family, False))
    if args.group != 'single':
        cases.extend((direction, family, False)
                     for direction in ['repeat-server', 'repeat-client']
                     for family in ['ipv4', 'ipv6'])

    def run(case):
        direction, family, early = case
        name = direction + '-' + family + ('-early' if early else '')
        command = [sys.executable, '-B', '-S', str(Path(__file__).with_name('case_runner.py')), str(args.logs / (name + '.bootstrap.json')), str(Path(__file__).with_name('verify.py'))]
        command += [str(getattr(args, key).resolve()) for key in ['peer', 'node', 'host', 'relay', 'gate']]
        command += [str((args.logs / name).resolve()), str((args.runtimes / name).resolve()), direction, 'wan']
        command += ['ipv6'] if family == 'ipv6' else []
        command += ['early'] if early else []
        started = time.monotonic()
        with (args.logs / (name + '.log')).open('wb') as output:
            try:
                process = subprocess.Popen(command, stdout=output, stderr=subprocess.STDOUT,
                                           start_new_session=True)
            except OSError:
                record={'case':name,'exit':-1,'seconds':round(time.monotonic()-started,3),
                        'failure':{'record_available':False,'phase':'child_launch','error':'OSError'}}
                print(json.dumps(record),flush=True)
                return record
            try:
                result = process.wait(timeout=160)
            except subprocess.TimeoutExpired:
                # Preserve the fixture's finally cleanup, then bound shutdown.
                os.killpg(process.pid, signal.SIGINT)
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait(timeout=5)
                result = -1
        record = {'case': name, 'exit': result, 'seconds': round(time.monotonic() - started, 3)}
        if result:
            record['failure'] = failure_context(args.logs / name)
            if not record['failure']['record_available']:
                bootstrap=args.logs / (name + '.bootstrap.json')
                try:
                    evidence=json.loads(bootstrap.read_text())
                except (OSError,ValueError):evidence={}
                record['failure']['phase']='child_exit_without_record'
                if evidence.get('phase') in {'verify_bootstrap','fixture_cleanup','setup','session_created','status','attach_reply','attached','input_reply','input_confirmation','effect_wait','input_delivered','backup_prepare','backup_fault','backup_wait_report','backup_wait_evidence','backup_restore','backup_status','backup_read','backup_receipt'}:record['failure']['phase']=evidence['phase']
                if evidence.get('error') in {'AssertionError','TimeoutError','RuntimeError','BrokenPipeError','OSError','ValueError','KeyError','IndexError','FileNotFoundError','PermissionError','SystemExit','OtherError'}:
                    record['failure']['error']=evidence['error']
        print(json.dumps(record), flush=True)
        return record

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(run, cases))
    (args.logs / 'summary.json').write_text(json.dumps(results, indent=2) + '\n')
    if any(row['exit'] for row in results):
        raise SystemExit('real PTY recovery matrix failed; inspect per-case logs')


if __name__ == '__main__':
    main()
