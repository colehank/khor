#!/usr/bin/env python3
"""Owned Linux PTY soak; existing Runtime deadlines, never replay an Input."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import threading
import time

from verify import Lab, wire, wait_for
from write_receipt import submit_once
from resources import metrics, quantiles


def effects(text, expected, shell_pid):
    rows = text.splitlines()
    want = [f'{n} {shell_pid}' for n in range(1, expected + 1)]
    if rows != want:
        raise AssertionError('effect order, count or original Shell differs')
    return len(rows)


def identity(pid):
    return (Path('/proc') / str(pid) / 'stat').read_text().split(') ', 1)[1].split()[19]


def trend(rows):
    """Keep PID epochs and phases separate; counters never cross a restart."""
    groups = {}
    for row in rows:
        if 'metrics' not in row:
            continue
        key = (row['phase'], row['role'], row['pid'], row['start_ticks'], row.get('window', 0))
        groups.setdefault(key, []).append(row)
    result = []
    for key, values in groups.items():
        values.sort(key=lambda v: v['elapsed_seconds'])
        xs = [v['elapsed_seconds'] for v in values]
        ys = [v['metrics']['pss_kib'] for v in values]
        xmean, ymean = sum(xs) / len(xs), sum(ys) / len(ys)
        denominator = sum((x - xmean) ** 2 for x in xs)
        slope = None if not denominator else sum((x - xmean) * (y - ymean) for x, y in zip(xs, ys)) / denominator
        first, last = values[0]['metrics'], values[-1]['metrics']
        result.append(dict(phase=key[0], role=key[1], pid=key[2], start_ticks=key[3],
            window=key[4], samples=len(values), seconds=xs[-1] - xs[0], pss_first_kib=ys[0], pss_last_kib=ys[-1],
            pss_min_kib=min(ys), pss_max_kib=max(ys), pss_slope_kib_per_second=slope,
            max_threads=max(v['metrics']['threads'] for v in values),
            max_fds=max(v['metrics']['fds'] for v in values),
            cpu_ticks_delta=last['cpu_ticks'] - first['cpu_ticks'],
            context_switches_net_delta=sum(last[k] - first[k] for k in ('voluntary_ctxt_switches', 'nonvoluntary_ctxt_switches'))))
    return result


class Sampler:
    def __init__(self, root, interval):
        self.root, self.interval = root, interval
        self.started = time.monotonic()
        self.phase = 'cold_idle'
        self.window = 0
        self.roles = {}
        self.lock = threading.Lock()
        self.stop = threading.Event()
        self.rows, self.failures = [], []
        self.thread = threading.Thread(target=self.run, name='owned-soak-metrics')

    def set_role(self, role, pid):
        # Caller holds lock during owned Node replacement; monitor never adopts
        # a stale PID during that replacement.
        self.roles[role] = (pid, identity(pid))

    def sample(self):
        with self.lock:
            now = time.monotonic() - self.started
            for role, (pid, start) in self.roles.items():
                row = dict(elapsed_seconds=now, phase=self.phase, window=self.window, role=role, pid=pid, start_ticks=start)
                try:
                    if identity(pid) != start:
                        raise RuntimeError('owned_pid_changed')
                    value = metrics(pid)
                    value['fds'] = len(list((Path('/proc') / str(pid) / 'fd').iterdir()))
                    if identity(pid) != start:
                        raise RuntimeError('owned_pid_changed')
                    row['metrics'] = value
                except (OSError, ValueError, RuntimeError):
                    row['error'] = 'owned_metrics_unavailable'
                    self.failures.append(dict(role=role, elapsed_seconds=now))
                self.rows.append(row)
            with (self.root / 'resources.jsonl').open('a') as output:
                for row in self.rows[self.published:]:
                    output.write(json.dumps(row) + '\n')
            self.published = len(self.rows)

    def run(self):
        while not self.stop.wait(self.interval):
            try:
                self.sample()
            except Exception:
                self.failures.append(dict(role='sampler', error='sampling_failed'))
                return

    def start(self):
        self.published = 0
        self.sample()
        self.thread.start()

    def finish(self):
        self.stop.set()
        self.thread.join(timeout=self.interval + 5)
        if self.thread.is_alive():
            raise RuntimeError('sampler_stop_unconfirmed')
        self.sample()


def pause(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        time.sleep(min(.25, end - time.monotonic()))


def command(sequence):
    return f"printf '%s %s\\n' '{sequence}' $$ >> effects.log; printf 'SOAK {sequence} %s\\n' $$\n"


def restart_node(lab, sampler, owner, session, sequence, binary):
    started = time.monotonic()
    with sampler.lock:
        old_pid = lab.endpoint()['pid']
        owner.terminate()
        owner.wait(timeout=4)
        if owner.stderr is not None:
            owner.stderr.close()
        replacement = lab.start(binary=str(binary.resolve()))
        lab.ready()
        sampler.set_role('node', replacement.pid)
    assert lab.endpoint()['pid'] != old_pid
    assert lab.call({'History': {'session': session['id']}})['session'] == session
    expected = dict(generation=session['generation'], state='delivered',
        digest=hashlib.sha256(command(sequence).encode()).hexdigest())
    assert lab.call({'Receipt': lab.target(session, request=str(sequence))}) == expected
    assert len(list((lab.root / 'sessions').iterdir())) == 1
    return replacement, dict(old_node_pid=old_pid, new_node_pid=replacement.pid,
        restart_ms=(time.monotonic() - started) * 1000, original_session=True, original_receipt=True)


def cycle(lab, session, sequence, effect_file, cursor, counts):
    started = time.monotonic()
    deadline = started + 8  # Existing submit_once confirmation/effect allowance.
    text = command(sequence)
    operation = {'Input': lab.target(session, request=str(sequence), bytes=list(text.encode()))}
    endpoint = lab.endpoint()
    counts['input_attempts'] += 1
    receipt = submit_once(lambda op, end: wire(endpoint, op, deadline=end), operation,
        lab.sessions.append, timeout=max(0, deadline - time.monotonic()))
    assert receipt['state'] == 'delivered'
    counts['confirmed_inputs'] += 1
    while True:
        if effect_file.exists():
            rows = effect_file.read_text()
            if rows.endswith('\n') and len(rows.splitlines()) >= sequence:
                effects(rows, sequence, session['shell_pid'])
                break
        if time.monotonic() >= deadline:
            raise TimeoutError('original_effect_deadline')
        pause(min(.02, deadline - time.monotonic()))
    if time.monotonic() >= deadline:
        raise TimeoutError('original_effect_deadline')
    confirmed_ms = (time.monotonic() - started) * 1000
    marker = f"SOAK {sequence} {session['shell_pid']}\r\n".encode()
    output_deadline = time.monotonic() + 8  # Existing until_text wait allowance.
    observed = b''
    reads = 0
    while reads < 8 or marker not in observed:
        counts['read_attempts'] += 1
        reply = wire(lab.endpoint(), {'Read': lab.target(session, cursor=cursor)}, deadline=output_deadline)
        assert reply['ok'] is True
        value = reply['value']
        data = bytes(value['bytes'])
        assert value['start'] == cursor and value['next'] == cursor + len(data) and not value['gap']
        assert not value['exited']
        cursor = value['next']
        observed = (observed + data)[-65536:]
        reads += 1
        counts['successful_reads'] += 1
        if time.monotonic() >= output_deadline:
            raise TimeoutError('original_output_deadline')
        if reads >= 8 and marker not in observed:
            pause(min(.02, output_deadline - time.monotonic()))
    return cursor, dict(sequence=sequence, confirmed_effect_ms=confirmed_ms,
        cycle_ms=(time.monotonic() - started) * 1000, reads=reads)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('node', 'host', 'root'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--alternate-node', type=Path, help='optional second real Node build; original Host/Shell stay alive')
    parser.add_argument('--duration-seconds', type=int, default=600)
    parser.add_argument('--input-interval-seconds', type=float, default=4)
    parser.add_argument('--sample-seconds', type=float, default=5)
    parser.add_argument('--pressure', choices=('exclusive', 'external-load', 'unspecified'), required=True)
    args = parser.parse_args()
    if platform.system() != 'Linux' or not __debug__:
        parser.error('requires Linux /proc and assertions')
    if args.duration_seconds < 600 or not 1 <= args.input_interval_seconds <= 4 or not 1 <= args.sample_seconds <= 5:
        parser.error('duration >=600; input interval 1..4; sample interval 1..5')
    os.umask(0o077)
    root = args.root.absolute()
    if root.exists() or root.is_symlink():
        parser.error('root must be absent')
    root.mkdir(mode=0o700)
    (root / 'home').mkdir(mode=0o700)
    (root / 'tmp').mkdir(mode=0o700)
    # Same isolation pattern as native.py; never import operator startup hooks.
    os.environ.clear()
    os.environ.update(HOME=str(root / 'home'), TMPDIR=str(root / 'tmp'), PATH='/usr/bin:/bin', LANG='C.UTF-8')
    binaries = {name: dict(sha256=hashlib.sha256(path.read_bytes()).hexdigest(), bytes=path.stat().st_size)
        for name, path in (('node', args.node), ('host', args.host))}
    if args.alternate_node:
        binaries['alternate_node'] = dict(sha256=hashlib.sha256(args.alternate_node.read_bytes()).hexdigest(), bytes=args.alternate_node.stat().st_size)
        if binaries['alternate_node']['sha256'] == binaries['node']['sha256']:
            parser.error('alternate Node must be a genuinely different real build')
    summary = dict(schema=1, passed=False, scope='owned Linux local Runtime PTY lifecycle and resource retention',
        duration_requested_seconds=args.duration_seconds, pressure=args.pressure, binaries=binaries,
        load_start=os.getloadavg(), cpu_count=os.cpu_count(), resource_budget_verdict='measurement_only_no_new_threshold',
        counts=dict(input_attempts=0, confirmed_inputs=0, successful_reads=0, read_attempts=0, restarts=0, idle_windows=0),
        failures=[], node_version_sequence=['primary'], alternate_node_requested=bool(args.alternate_node))
    summary['fixture_sha256'] = {name: hashlib.sha256((Path(__file__).parent / name).read_bytes()).hexdigest()
        for name in ('soak.py', 'verify.py', 'write_receipt.py', 'resources.py', 'fixture_cleanup.py')}
    summary['environment'] = 'fixture_local_home_tmp_and_fixed_path'
    lab = None
    sampler = None
    session = None
    primary = None
    stage = 'setup'
    operation_rows = []
    def interrupted(*_):
        raise RuntimeError('operator_interrupted')
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    try:
        lab = Lab(root / 'runtime', args.node, args.host)
        owner = lab.start()
        lab.ready()
        sampler = Sampler(root, args.sample_seconds)
        sampler.set_role('node', owner.pid)
        sampler.start()
        pause(10)
        session = lab.create('soak54-original')
        with sampler.lock:
            sampler.set_role('host', session['host_pid'])
            sampler.set_role('shell', session['shell_pid'])
            sampler.phase = 'active'
        current_version = 'primary'
        original = dict(session)
        (root / 'original-session.json').write_text(json.dumps(original) + '\n')
        cursor = 0
        started = time.monotonic()
        end = started + args.duration_seconds
        next_input = started
        sequence = 0
        stage = 'workload'
        while time.monotonic() < end - 60:
            pause(max(0, next_input - time.monotonic()))
            if time.monotonic() >= end - 60:
                break
            if sampler.failures:
                raise RuntimeError('resource_sampling_failed')
            sequence += 1
            cycle_started = time.monotonic()
            try:
                cursor, row = cycle(lab, session, sequence,
                    lab.root / 'effects.log', cursor, summary['counts'])
                row['passed'] = True
            except Exception as error:
                row = dict(sequence=sequence, passed=False, kind=type(error).__name__,
                    cycle_ms=(time.monotonic() - cycle_started) * 1000)
                with (root / 'operations.jsonl').open('a') as output:
                    output.write(json.dumps(row) + '\n')
                summary['failed_sequence'] = sequence
                raise
            row.update(elapsed_seconds=time.monotonic() - started, load=os.getloadavg())
            operation_rows.append(row)
            with (root / 'operations.jsonl').open('a') as output:
                output.write(json.dumps(row) + '\n')
            assert lab.call({'History': {'session': session['id']}})['session'] == original
            if sequence % 60 == 0:
                stage = 'node_restart'
                current_version = 'alternate' if args.alternate_node and current_version == 'primary' else 'primary'
                selected = args.alternate_node if current_version == 'alternate' else args.node
                owner, restarted = restart_node(lab, sampler, owner, original, sequence, selected)
                restarted.update(elapsed_seconds=time.monotonic() - started, node_version=current_version)
                with (root / 'restarts.jsonl').open('a') as output:
                    output.write(json.dumps(restarted) + '\n')
                summary['counts']['restarts'] += 1
                summary['node_version_sequence'].append(current_version)
                stage = 'workload'
            if sequence % 30 == 0:
                with sampler.lock:
                    sampler.phase = 'idle'
                    sampler.window += 1
                pause(min(15, max(0, end - 60 - time.monotonic())))
                summary['counts']['idle_windows'] += 1
                with sampler.lock:
                    sampler.phase = 'active'
            next_input = time.monotonic() + args.input_interval_seconds
        if args.alternate_node and current_version == 'alternate':
            stage = 'return_to_primary'
            owner, restarted = restart_node(lab, sampler, owner, original, sequence, args.node)
            restarted.update(elapsed_seconds=time.monotonic() - started, node_version='primary')
            with (root / 'restarts.jsonl').open('a') as output:
                output.write(json.dumps(restarted) + '\n')
            summary['counts']['restarts'] += 1
            summary['node_version_sequence'].append('primary')
            current_version = 'primary'
        stage = 'final_idle'
        with sampler.lock:
            sampler.phase = 'final_idle'
            sampler.window += 1
        pause(60)
        effects((lab.root / 'effects.log').read_text(), sequence, session['shell_pid'])
        assert lab.call({'History': {'session': session['id']}})['session'] == original
        assert summary['counts']['input_attempts'] == summary['counts']['confirmed_inputs'] == sequence
        assert summary['counts']['successful_reads'] == summary['counts']['read_attempts'] >= sequence * 8
        assert summary['counts']['restarts'] > 0 and summary['counts']['idle_windows'] > 0
        stage = 'end'
        with sampler.lock:
            lab.call({'End': lab.target(session)})
            final = lab.root / 'sessions' / session['id'] / 'final.json'
            wait_for(final.is_file)
            wait_for(lambda: not (Path('/proc') / str(session['host_pid'])).exists())
            wait_for(lambda: not (Path('/proc') / str(session['shell_pid'])).exists())
            sampler.roles.pop('host')
            sampler.roles.pop('shell')
            sampler.phase = 'post_end_idle'
            sampler.window += 1
        pause(15)
        summary['elapsed_seconds'] = time.monotonic() - started
        summary['original_session_unchanged'] = True
        summary['ordered_effects'] = sequence
        summary['original_host_shell_exited'] = True
        summary['node_version_round_trip'] = bool(args.alternate_node and 'alternate' in summary['node_version_sequence'] and summary['node_version_sequence'][-1] == 'primary')
    except Exception as error:
        primary = error
        summary['failures'].append(dict(stage=stage, kind=type(error).__name__))
    finally:
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        if sampler is not None:
            try:
                sampler.finish()
            except Exception as error:
                summary['failures'].append(dict(stage='sampler_cleanup', kind=type(error).__name__))
            summary['resource_trends'] = trend(sampler.rows)
            summary['sampling_failures'] = sampler.failures
            required = [('cold_idle', 'node'), ('final_idle', 'node'), ('final_idle', 'host'), ('final_idle', 'shell'), ('post_end_idle', 'node')]
            summary['idle_trends_complete'] = all(any(t['phase'] == phase and t['role'] == role and t['samples'] >= 2 and t['seconds'] > 0 for t in summary['resource_trends']) for phase, role in required)
            if not summary['idle_trends_complete']:
                summary['failures'].append(dict(stage='resource_sampling', kind='idle_trend_missing'))
            if sampler.failures:
                summary['failures'].append(dict(stage='resource_sampling', kind='incomplete_samples'))
        if lab is not None:
            try:
                lab.cleanup()
                cleanup = json.loads((lab.root / 'fixture-cleanup.json').read_text())
                summary['cleanup'] = cleanup
                if cleanup['failures'] or cleanup['confirmed'] != 1 or cleanup['ended'] != 1:
                    raise RuntimeError('cleanup_unconfirmed')
            except Exception as error:
                summary['failures'].append(dict(stage='owned_cleanup', kind=type(error).__name__))
        if operation_rows:
            summary['confirmed_effect_latency'] = dict(quantiles([r['confirmed_effect_ms'] / 1000 for r in operation_rows]), max_ms=max(r['confirmed_effect_ms'] for r in operation_rows))
        summary['load_end'] = os.getloadavg()
        summary['passed'] = not summary['failures'] and primary is None
        (root / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(dict(passed=summary['passed'], counts=summary['counts'],
        failure_stages=[row['stage'] for row in summary['failures']], resource_budget_verdict=summary['resource_budget_verdict'])))
    if not summary['passed']:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
