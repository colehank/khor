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
        command = [sys.executable, '-S', str(Path(__file__).with_name('verify.py'))]
        command += [str(getattr(args, key).resolve()) for key in ['peer', 'node', 'host', 'relay', 'gate']]
        command += [str((args.logs / name).resolve()), str((args.runtimes / name).resolve()), direction, 'wan']
        command += ['ipv6'] if family == 'ipv6' else []
        command += ['early'] if early else []
        started = time.monotonic()
        with (args.logs / (name + '.log')).open('wb') as output:
            process = subprocess.Popen(command, stdout=output, stderr=subprocess.STDOUT,
                                       start_new_session=True)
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
        print(json.dumps(record), flush=True)
        return record

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(run, cases))
    (args.logs / 'summary.json').write_text(json.dumps(results, indent=2) + '\n')
    if any(row['exit'] for row in results):
        raise SystemExit('real PTY recovery matrix failed; inspect per-case logs')


if __name__ == '__main__':
    main()
