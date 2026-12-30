#!/usr/bin/env python3
"""Normal GPUI single-page lifecycle: explicit desktop/helper subset, never XPC."""
import argparse
import http.server
import hashlib
import json
import math
import statistics
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import threading
import time
from owned_cost import baseline, gone, spec
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'runtime'))
from owned_process import stop_owned_process


class CheckError(RuntimeError):
    pass


def require(value, label):
    if not value:
        raise CheckError(label)


def private_json(path, value):
    with path.open('x') as output:
        json.dump(value, output, indent=2)


def digest(path):
    value = hashlib.sha256()
    with path.open('rb') as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            value.update(chunk)
    return value.hexdigest()


def helper_identity(browser, cache):
    require(browser.get('client') is True, 'helper_without_current_client')
    require((browser.get('page') or {}).get('content') == 'Ready', 'page_not_ready')
    value = browser.get('qa_native_process')
    require(isinstance(value, list) and len(value) == 2, 'missing_registered_helper')
    pid, marker = value
    require(type(pid) is int and pid > 1 and isinstance(marker, str), 'invalid_registered_helper')
    path = Path(marker)
    require(path.is_absolute() and os.path.normpath(marker) == marker and cache in path.parents
            and path.parts[-4:] == ('Browser.app', 'Contents', 'MacOS', 'khor-browser'),
            'helper_outside_own_cache')
    return pid, marker


def sample(sampler, output, specs, previous=None, closed=False):
    command = [sys.executable, '-BS', str(Path(__file__).with_name('owned_cost.py')),
               '--output', str(output)]
    for pid, marker in specs:
        spec(str(pid) + ':' + marker)
        command += ['--owned', str(pid) + ':' + marker]
    if closed:
        command += ['--closed']
    else:
        command += ['--sampler', str(sampler)]
    if previous is not None:
        command += ['--previous', str(previous)]
    result = subprocess.run(command, capture_output=True, text=True, timeout=30)
    require(result.returncode == 0, 'owned_subset_sample_unconfirmed')
    value = json.loads(output.read_text())
    require(value.get('complete') is False and value.get('subset_valid') is True,
            'invalid_subset_result')
    if closed:
        require(value.get('mode') == 'closed' and value.get('closed_subset_verified') is True,
                'helper_exit_unconfirmed')
    else:
        baseline(value, specs)
        if previous is not None:
            require(all(row.get('interval', {}).get('interval_ns', 0) >= 1_000_000_000
                        for row in value['owned']), 'interval_too_short')
    return value


def wait(read, predicate, label, seconds=10):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        try:
            value = read()
        except (OSError, ValueError):
            value = None
        if value is not None and predicate(value):
            return value
        time.sleep(.05)
    raise CheckError(label)


def distribution(values):
    require(bool(values) and all(type(v) in (int,float) and math.isfinite(v) and v>=0 for v in values),
            'invalid_interval_values')
    ordered=sorted(values)
    return dict(samples=len(values),minimum=ordered[0],p50=statistics.median(ordered),
                p95=ordered[min(len(ordered)-1,int(len(ordered)*.95))],maximum=ordered[-1])


def options(args):
    cycles=getattr(args,'cycles',1)
    stable=getattr(args,'stable_samples',None)
    stable=(3 if cycles>1 else 1) if stable is None else stable
    require(type(cycles) is int and 1<=cycles<=5,'cycles_outside_1_to_5')
    require(type(stable) is int and 1<=stable<=10 and (cycles==1 or stable>=3),
            'multi_cycle_requires_3_to_10_samples')
    require(math.isfinite(args.interval) and 1<=args.interval<=5,'interval_outside_1_to_5_seconds')
    return cycles,stable


def cycle_counts(index, before, after):
    require(before==index-1 and after==index,'normal_get_count_changed')


def run(args):
    require(sys.platform == 'darwin', 'macos_required')
    cycle_count,stable_samples=options(args)
    require(not args.root.exists(), 'evidence_root_already_exists')
    require(args.desktop.is_file() and args.sampler.is_file(), 'missing_built_program')
    os.umask(0o077)
    args.root.mkdir(mode=0o700)
    root = args.root.resolve()
    cache, report, commands = root / 'cache', root / 'gui.json', root / 'commands.json'
    absent, task = root / 'absent-node', root / 'selected.txt'
    task.write_text('ordinary browser cost task\n')
    serial, gui_pid, helper, child = 0, None, None, None
    logs = []
    phases, cleanup, identities, metrics = [], [], {}, {}
    result = dict(passed=False, complete=False, roles=['desktop', 'native_helper'],
                  webkit_xpc_attributed=False, physical_memory_reclaimed_proven=False,
                  interval_seconds=args.interval, phases=phases, measured_subset=metrics,
                  binary_sha256=dict(desktop=digest(args.desktop), sampler=digest(args.sampler)))
    if cycle_count>1 or stable_samples>1:
        result.update(cycles_requested=cycle_count,stable_interval_samples=stable_samples,cycles=[])
    requests = []

    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            require(self.path == '/normal', 'unexpected_synthetic_path')
            requests.append(1)
            body = b'ordinary owned browser cost page'
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        def log_message(self, *_):
            pass

    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    thread = threading.Thread(target=target.serve_forever, daemon=True)
    thread.start()
    original = None

    def state():
        value = json.loads(report.read_text())
        if original is not None:
            require(child.poll() is None, 'original_desktop_exited')
            require((value.get('active_task'), value.get('result')) == original, 'original_task_changed')
            require(value.get('pid') == gui_pid, 'desktop_identity_changed')
        return value

    def action(name, ack=True, **values):
        nonlocal serial
        serial += 1
        temporary = commands.with_suffix('.new')
        temporary.write_text(json.dumps(dict(serial=serial, browser_action=name, **values)))
        temporary.replace(commands)
        if ack:
            wait(state, lambda value: value.get('command_serial') == serial, 'action_unconfirmed')

    def pair(name, specs):
        start, end = root / (name + '-start.json'), root / (name + '-end.json')
        first = sample(args.sampler, start, specs)
        for row,(_,marker) in zip(first['owned'],specs):
            key,birth=(row['pid'],marker,0 if row['pid']==gui_pid else cycle_index),row['sample']['start_abstime']
            require(identities.get(key,birth)==birth,'process_replaced_between_phases')
            identities[key]=birth
        values=[];previous=start
        for index in range(1,stable_samples+1):
            time.sleep(args.interval)
            output=end if index==stable_samples else root/(name+'-interval-'+str(index)+'.json')
            last=sample(args.sampler,output,specs,previous)
            previous=output
            values.append(dict(footprint_bytes=last['owned'][0]['sample']['physical_bytes'],
                resident_bytes=last['owned'][0]['sample']['resident_bytes'],
                cpu_percent_one_core=last['owned'][0]['interval']['cpu_percent_one_core']))
            state()
        metrics[name]=values[-1].copy()
        if stable_samples>1:
            metrics[name]['interval_samples']=values
            metrics[name]['distributions']={key:distribution([v[key] for v in values]) for key in values[0]}
        phases.append(name)
        state()

    try:
        bundle = root / 'BrowserCostLab.app'
        executable = bundle / 'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True)
        executable.symlink_to(args.desktop)
        (bundle / 'Contents/Info.plist').write_bytes(plistlib.dumps(dict(
            CFBundleExecutable='khor-desktop', CFBundleIdentifier='org.khor.rebuild.browser.cost.lab',
            CFBundleName='Khor Browser Cost Lab', CFBundlePackageType='APPL', NSPrincipalClass='NSApplication')))
        logs = [(root / name).open('w') for name in ('gui.stdout', 'gui.stderr')]
        # Own the actual process handle, including startup failures. No launchd
        # process lookup or process inventory is needed to recover its PID.
        child = subprocess.Popen([str(executable), '--node-data', str(absent), '--browser-cache', str(cache),
                                  '--open-text', str(task), '--acceptance-report', str(report),
                                  '--acceptance-commands', str(commands)], stdin=subprocess.DEVNULL,
                                 stdout=logs[0], stderr=logs[1])
        initial = wait(state, lambda value: value.get('result') is not None, 'desktop_not_ready', 20)
        gui_pid = initial['pid']
        require(type(gui_pid) is int and gui_pid == child.pid and child.poll() is None, 'invalid_desktop_pid')
        original = (initial.get('active_task'), initial.get('result'))
        require(original[0] is not None, 'missing_original_task')
        desktop = (gui_pid, str(report))
        for cycle_index in range(1,cycle_count+1):
            def label(name):return name if cycle_count==1 else 'cycle-'+str(cycle_index).zfill(2)+'-'+name
            pair(label('before-open'), [desktop])
            require(not cache.exists() if cycle_index==1 else cache.is_dir() and not list(cache.iterdir()),
                    'renderer_or_cache_before_open')
            before_gets=len(requests)
            if cycle_index==1:action('show')
            wait(state, lambda value: (value.get('browser') or {}).get('manager') is False, 'local_mode_unconfirmed')
            action('url', url='http://127.0.0.1:' + str(target.server_port) + '/normal')
            action('local')
            action('open')
            ready = wait(state, lambda value: ((value.get('browser') or {}).get('page') or {}).get('content') == 'Ready',
                         'native_page_not_ready', 30)
            helper = helper_identity(ready['browser'], cache)
            require(helper[0] != gui_pid, 'helper_is_desktop')
            private_json(root / (label('owned-inputs')+'.json'), dict(desktop=desktop, helper=helper))
            pair(label('opened-desktop'), [desktop])
            pair(label('opened-helper'), [helper])
            require(helper_identity(state()['browser'], cache) == helper, 'original_helper_changed')
            cycle_counts(cycle_index,before_gets,len(requests))
            action('close')
            wait(state, lambda value: (value.get('browser') or {}).get('client') is False, 'last_view_not_closed')
            wait(lambda: gone(helper[0]), lambda value: value is True, 'helper_not_exited', 6)
            sample(args.sampler, root / (label('helper-closed')+'.json'), [helper], root / (label('opened-helper')+'-end.json'), True)
            phases.append(label('helper-closed'))
            pair(label('after-close-desktop'), [desktop])
            wait(lambda: list(cache.iterdir()), lambda value: not value, 'temporary_profile_not_removed', 6)
            require(not absent.exists(),'unexpected_node')
            cycle_counts(cycle_index,before_gets,len(requests))
            if 'cycles' in result:
                result['cycles'].append(dict(index=cycle_index,target_gets=1,original_task_retained=True,
                    original_desktop_retained=True,helper_exit_verified=True,cache_entries_after_close=0,
                    phases={key:metrics[label(key)] for key in ('before-open','opened-desktop','opened-helper','after-close-desktop')}))
        action('close_workspace', ack=False)
        require(child.wait(timeout=8) == 0, 'workspace_exit_not_clean')
        sample(args.sampler, root / 'desktop-closed.json', [desktop], root / (label('after-close-desktop')+'-end.json'), True)
        gui_pid = None
        phases.append('desktop-closed')
        result.update(passed=True, target_gets=cycle_count, original_task_retained=True,
                      desktop_footprint_delta_bytes=metrics[label('after-close-desktop')]['footprint_bytes'] - metrics['before-open' if cycle_count==1 else 'cycle-01-before-open']['footprint_bytes'],
                      normal_last_view_close=True, desktop_alive_after_view_close=True)
    except Exception as error:
        result['failure'] = str(error) if isinstance(error, CheckError) else type(error).__name__
    finally:
        if child is not None and child.poll() is None:
            # This is failed-run cleanup only, never a normal close witness.
            cleanup.append('forced_desktop_cleanup')
            try:
                child.terminate()
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    cleanup.append('desktop_reap_unconfirmed')
        for log in logs:
            log.close()
        if helper is not None and gone(helper[0]) is not True:
            try:
                wait(lambda: gone(helper[0]), lambda value: value is True, 'helper_cleanup_wait', 6)
            except CheckError:
                cleanup.append('forced_helper_cleanup')
                try:
                    # Existing cleanup checks only this registered PID and
                    # exclusive executable marker before sending any signal.
                    stop_owned_process(helper[0], helper[1], grace=0)
                except Exception as error:
                    cleanup.append(type(error).__name__)
        target.shutdown()
        target.server_close()
        thread.join(5)
        if thread.is_alive():
            cleanup.append('target_thread_not_exited')
        result['cleanup_errors'] = cleanup
        result['passed'] = result['passed'] and not cleanup
        private_json(root / 'result.json', result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('desktop', 'sampler', 'root'):
        parser.add_argument('--' + name, required=True, type=Path)
    parser.add_argument('--interval', type=float, default=1.0)
    parser.add_argument('--cycles',type=int,default=1)
    parser.add_argument('--stable-samples',type=int,help='interval samples per phase; default 1, or 3 for multi-cycle')
    args = parser.parse_args()
    for name in ('desktop', 'sampler', 'root'):
        setattr(args, name, getattr(args, name).absolute())
    try:
        require(__debug__, 'python_optimization_unsupported')
        result = run(args)
    except Exception as error:
        result = dict(passed=False, complete=False, failure=str(error) if isinstance(error, CheckError) else type(error).__name__)
    print(json.dumps(result))
    return 0 if result['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
