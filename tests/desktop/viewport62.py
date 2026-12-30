#!/usr/bin/env python3
"""BIN_DIR NEW_PRIVATE_ROOT; two independent normal groups in one owned window."""
import json
import os
from pathlib import Path
import plistlib
import select
import subprocess
import sys
import time
from viewport62_evidence import readonly, controller, right_endpoint
from views61_evidence import SessionFrames, require, view_ready
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'runtime'))
from owned_process import snapshot, stop_owned_process


def producer():
    # Exactly 79 ASCII columns, so both fixed edge labels fit the initial 80
    # columns without auto-wrap. No content from outside this fixture is read.
    line = 'VIEW62_LEFT_EDGE' + '-' * (79 - len('VIEW62_LEFT_EDGE') - len('VIEW62_RIGHT_EDGE')) + 'VIEW62_RIGHT_EDGE'
    for _ in range(20):
        print(line, flush=True)
    until = time.monotonic() + 90
    while time.monotonic() < until:
        if select.select([sys.stdin], [], [], .05)[0]:
            if not sys.stdin.readline(): return
            raise RuntimeError('unexpected_input_to_readonly_fixture')


def main():
    require(__debug__, 'run_without_python_optimization')
    bins, root = (Path(value).resolve() for value in sys.argv[1:])
    root.mkdir(mode=0o700); os.umask(0o077)
    (root / 'home').mkdir(); (root / 'tmp').mkdir()
    env = {'HOME': str(root / 'home'), 'TMPDIR': str(root / 'tmp'),
           'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'LANG': 'en_US.UTF-8'}
    runtime, report, commands = root / 'runtime', root / 'window.json', root / 'commands.json'
    frames = SessionFrames(); serial = 0
    node = desktop = session = None
    images = []
    def read():
        value = json.loads(report.read_text()); frames.observe(value); return value
    def state(): return read()['active_session']
    def wait(predicate, label):
        until = time.monotonic() + 20
        while time.monotonic() < until:
            if desktop is not None: require(desktop.poll() is None, 'owned_window_exited')
            try:
                value = predicate()
                if value: return value
            except (OSError, ValueError, KeyError, TypeError): pass
            time.sleep(.025)
        raise TimeoutError(label)
    def rpc(op, unresolved=False):
        result = subprocess.run([str(bins / 'khor-node'), 'request', str(runtime), json.dumps(op)],
                                env=env, capture_output=True, text=True, timeout=8)
        response = json.loads(result.stdout)
        if unresolved: return response
        require(result.returncode == 0 and response['ok'], 'ordinary_owner_request_unconfirmed')
        return response['value']
    def info(): return rpc({'TerminalInfo': scope})
    def send(ack=True, **values):
        nonlocal serial
        serial += 1; pending = commands.with_suffix('.pending')
        pending.write_text(json.dumps({'serial': serial, **values})); pending.replace(commands)
        if ack: wait(lambda: read()['command_serial'] == serial, 'own_command_not_executed')
    def capture(name):
        image = root / (name + '.png'); send(capture_image=str(image))
        wait(lambda: image.exists() and read().get('image_ready'), 'own_window_image_missing')
        images.append(image)
    def resize(mode):
        send(viewport62=mode)
        wait(lambda: abs(read()['width'] - (400 if mode == 'narrow' else 820)) < 2,
             'own_window_resize_not_observed')
    def actual_grid():
        actual = info(); geometry = actual['geometry']
        return state()['grid_dimensions'] == [geometry['columns'], geometry['rows']] and actual
    try:
        with (root / 'node.stderr').open('w') as errors:
            node = subprocess.Popen([str(bins / 'khor-node'), 'serve', str(runtime),
                                     str(bins / 'khor-session-host')], env=env,
                                    stdout=subprocess.DEVNULL, stderr=errors)
        wait(lambda: (runtime / 'node.json').exists(), 'node_not_ready')
        response = rpc({'Create': {'request': 'viewport62-create', 'cwd': str(root),
                                   'program': sys.executable, 'args': [str(Path(__file__).resolve()), '--producer']}}, unresolved=True)
        if response['ok']: identifier = response['value']['id']
        else:
            receipt = wait(lambda: (value := rpc({'CreateReceipt': {'request': 'viewport62-create'}}))
                           .get('state') == 'confirmed' and value, 'original_create_not_confirmed')
            identifier = receipt['session']['id']
        session = json.loads((runtime / 'sessions' / identifier / 'session.json').read_text())
        frames.bind(session); scope = {'session': identifier, 'generation': session['generation']}
        original = info()
        require(original['geometry'] == {'columns': 80, 'rows': 24} and not original['held'], 'initial_geometry_not_owned_80_columns')
        bundle = root / 'KhorViewport62.app'; executable = bundle / 'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True); executable.symlink_to(bins / 'khor-desktop')
        (bundle / 'Contents/Info.plist').write_bytes(plistlib.dumps({
            'CFBundleExecutable': 'khor-desktop', 'CFBundleIdentifier': 'org.khor.rebuild.viewport62',
            'CFBundleName': 'Khor Viewport Lab', 'CFBundlePackageType': 'APPL',
            'NSHighResolutionCapable': True, 'NSPrincipalClass': 'NSApplication'}))
        with (root / 'desktop.stdout').open('w') as output, (root / 'desktop.stderr').open('w') as errors:
            desktop = subprocess.Popen([str(executable), '--node-data', str(runtime), '--session', identifier,
                                        '--session-generation', session['generation'], '--acceptance-report', str(report),
                                        '--acceptance-commands', str(commands), '--window-size', '400x500'],
                                       env=env, stdout=output, stderr=errors)
        wait(lambda: view_ready(state(), 'text'), 'initial_session_not_ready')
        require(read()['pid'] == desktop.pid, 'unowned_window_report')
        send(grid=True)
        wait(lambda: view_ready(state(), 'vt') and state()['grid_scroll_max_x'] > 0, 'narrow_vt_not_ready')
        left = read(); capture('readonly-left')
        send(grid_scroll_x=-10000)
        wait(lambda: right_endpoint(read()), 'horizontal_scroll_not_observed')
        right = read(); first = readonly(left, right, original, info(), horizontal=True)
        capture('readonly-right')
        resize('wide')
        wait(lambda: state()['grid_scroll_max_x'] == 0, 'wide_viewport_not_fitted')
        wide = read(); readonly(left, wide, original, info()); capture('readonly-wide')
        resize('narrow')
        wait(lambda: state()['grid_scroll_max_x'] > 0, 'narrow_viewport_not_restored')
        narrowed = read(); readonly(left, narrowed, original, info())
        send(grid_scroll_x=-10000)
        wait(lambda: right_endpoint(read()), 'restored_horizontal_scroll_not_observed')
        readonly(narrowed, read(), original, info(), horizontal=True); capture('readonly-right-return')
        (root / 'readonly.json').write_text(json.dumps({**first, 'scalar_checks_passed': True,
             'viewport_sizes': [400, 820, 400], 'visual_review_required': True,
             'review': 'right edge label must be legible in readonly-right and readonly-right-return images'}))
        # Independent group: normal explicit control, no business input sent.
        start = read(); send(controller_action='acquire')
        wait(lambda: state()['raw_control']['held'] and state()['raw_control']['ready'], 'normal_control_not_acquired')
        narrow_info = wait(lambda: (value := actual_grid()) and value['geometry']['columns'] < original['geometry']['columns'] and value,
                           'controlled_narrow_geometry_not_confirmed')
        checks = [controller(start, read(), narrow_info, 'acquired')]
        held = read(); send(grid=False)
        checks.append(controller(held, read(), info(), 'blocked-text'))
        held = read(); send(records=True)
        checks.append(controller(held, read(), info(), 'blocked-records'))
        resize('wide')
        wide_info = wait(lambda: (value := actual_grid()) and value['geometry']['columns'] > narrow_info['geometry']['columns'] and value,
                         'controlled_wide_geometry_not_observed')
        checks.append(controller(start, read(), wide_info, 'resized')); capture('controlled-wide')
        resize('narrow')
        narrow_info = wait(lambda: (value := actual_grid()) and value['geometry']['columns'] < wide_info['geometry']['columns'] and value,
                           'controlled_narrow_geometry_not_restored')
        checks.append(controller(start, read(), narrow_info, 'resized'))
        send(controller_action='release')
        wait(lambda: not state()['raw_control']['held'] and not info()['held'], 'normal_control_not_returned')
        send(grid=False)
        wait(lambda: view_ready(state(), 'text') and state()['input_focused'], 'text_not_reachable_after_release')
        checks.append(controller(start, read(), info(), 'released-text'))
        send(grid=True)
        wait(lambda: view_ready(state(), 'vt'), 'grid_not_reachable_after_release')
        checks.append(controller(start, read(), info(), 'released-grid'))
        after_release = info(); released_view = read(); resize('wide')
        wait(lambda: read()['width'] > 800, 'released_observer_resize_missing')
        readonly(released_view, read(), after_release, info())
        (root / 'controller.json').write_text(json.dumps({'scalar_checks_passed': True, 'checks': checks,
                                                        'business_input_sent': False}))
        send(ack=False, browser_action='close_workspace')
        require(desktop.wait(timeout=10) == 0, 'own_window_not_closed_normally'); desktop = None
        rpc({'End': scope})
        wait(lambda: snapshot(session['host_pid']) is None, 'host_not_ended_normally'); session = None
    finally:
        errors = []
        for child in (desktop,):
            if child is not None and child.poll() is None:
                child.terminate()
                try: child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill(); child.wait(timeout=5); errors.append('forced_window_cleanup')
        if session is not None:
            try: rpc({'End': {'session': session['id'], 'generation': session['generation']}})
            except Exception: errors.append('end_unconfirmed')
            try: stop_owned_process(session['host_pid'], str(runtime / 'sessions' / session['id']))
            except Exception: errors.append('host_cleanup_unconfirmed')
        if node is not None and node.poll() is None:
            node.terminate()
            try: node.wait(timeout=10)
            except subprocess.TimeoutExpired:
                node.kill(); node.wait(timeout=5); errors.append('forced_node_cleanup')
        require(not errors, 'owned_fixture_cleanup_unconfirmed')
    for image in images:
        subprocess.run([str(bins / 'khor-desktop'), '--verify-image', str(image)], check=True,
                       capture_output=True, timeout=10)
    summary = {'passed': True, 'readonly_geometry_and_scroll': True, 'normal_control_lifecycle': True,
               'windows': 1, 'pty_programs': 1, 'own_images_decoded': len(images),
               'right_edge_visual_review_required': True}
    (root / 'summary.json').write_text(json.dumps(summary)); print(json.dumps(summary))


if __name__ == '__main__':
    if sys.argv[1:] == ['--producer']: producer()
    else: main()
