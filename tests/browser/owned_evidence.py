#!/usr/bin/env python3
"""Explicit PID resource/state evidence. No process inventory or process signalling."""
import argparse
import json
from pathlib import Path
import subprocess
import time

FIELDS = ('status', 'notice', 'active_exit', 'pending_exit', 'barrier', 'page', 'client')


def parse_sample(text, marker):
    fields = text.strip().split(None, 9)
    if len(fields) != 10 or marker not in fields[9]:
        raise ValueError('owned process identity not confirmed')
    # ps: RSS, CPU, five lstart fields, PID, PPID, command.
    return dict(rss_kib=int(fields[0]), cpu_percent=float(fields[1]),
                fingerprint=' '.join(fields[2:7]), pid=int(fields[7]), ppid=int(fields[8]))


def state(report):
    browser = report.get('browser') or {}
    return {key: browser.get(key) for key in FIELDS}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--owned', action='append', required=True, help='PID:absolute-run-marker (repeat for Host, desktop, helper)')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    specs = []
    for value in args.owned:
        pid, marker = value.split(':', 1)
        if not pid.isdecimal() or not marker.startswith('/') or len(marker) < 12:
            parser.error('explicit PID and absolute exclusive run marker required')
        specs.append((int(pid), marker))
    samples = []
    for pid, marker in specs:
        snapshots = []
        for _ in range(2):
            result = subprocess.run(['ps', '-ww', '-p', str(pid), '-o', 'rss=,pcpu=,lstart=,pid=,ppid=,command='], capture_output=True, text=True, check=True, timeout=3)
            snapshots.append(parse_sample(result.stdout, marker))
        if snapshots[0]['fingerprint'] != snapshots[1]['fingerprint']:
            raise RuntimeError('PID identity changed during sample')
        samples.append(snapshots[-1])
    evidence = dict(monotonic_seconds=time.monotonic(), state=state(json.loads(args.report.read_text())),
                    owned_processes=samples, confirmed_rss_kib=sum(p['rss_kib'] for p in samples),
                    complete=False, reason='Explicit owned PID subset only; WebKit XPC attribution and unlisted descendants unconfirmed. RSS sum is not unique physical memory.')
    with args.output.open('x') as output:
        json.dump(evidence, output, ensure_ascii=False, indent=2)


if __name__ == '__main__':
    main()
