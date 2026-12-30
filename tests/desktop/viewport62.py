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
from viewport62_evidence import readonly, controller, right_endpoint, grid_pair, scalars
from views61_evidence import SessionFrames, require, view_ready
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'runtime'))
from owned_process import snapshot, stop_owned_process

WIDTHS = {'narrow': 400, 'wide': 1024}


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
    def wait_frame(predicate, label):
        def sample():
            frame = read()
            return frame if predicate(frame) else None
        return wait(sample, label)
    def capture(name, predicate=lambda frame: True):
        image = root / (name + '.png'); send(capture_image=str(image))
        frame = wait_frame(lambda frame: image.exists() and frame.get('image_ready') and predicate(frame),
                           'own_window_image_missing_or_wrong_endpoint')
        images.append(image)
        return frame
    def resize(mode):
        send(viewport62=mode)
        return wait_frame(lambda frame: abs(frame['width'] - WIDTHS[mode]) < 2,
                          'own_window_resize_not_observed')
    def wait_grid(predicate, label):
        def sample():
            pair = grid_pair(read(), info())
            return pair if pair is not None and predicate(pair['frame'], pair['info']) else None
        return wait(sample, label)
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
        left = wait_frame(lambda frame: view_ready(frame['active_session'], 'vt')
                          and frame['active_session']['grid_scroll_max_x'] > 0
                          and frame['active_session']['grid_scroll_x'] == 0, 'narrow_left_endpoint_not_ready')
        left_image = capture('readonly-left', lambda frame: frame['active_session']['grid_scroll_x'] == 0)
        send(grid_scroll_x=-10000)
        right = wait(lambda: right_endpoint(read()), 'horizontal_right_endpoint_not_observed')
        first = readonly(left, right, original, info(), horizontal=True)
        right_image = capture('readonly-right', right_endpoint)
        resize('wide')
        wide = wait_frame(lambda frame: frame['active_session']['grid_scroll_max_x'] == 0
                          and frame['active_session']['grid_scroll_x'] == 0, 'wide_viewport_not_fitted')
        readonly(left, wide, original, info()); capture('readonly-wide')
        resize('narrow')
        narrowed = wait_frame(lambda frame: frame['active_session']['grid_scroll_max_x'] > 0
                              and frame['active_session']['grid_scroll_x'] == 0, 'narrow_left_endpoint_not_restored')
        readonly(left, narrowed, original, info())
        send(grid_scroll_x=-10000)
        returned = wait(lambda: right_endpoint(read()), 'restored_right_endpoint_not_observed')
        readonly(narrowed, returned, original, info(), horizontal=True)
        returned_image = capture('readonly-right-return', right_endpoint)
        endpoints = {name: scalars(frame) for name, frame in (
            ('left', left), ('left_image', left_image), ('right', right), ('right_image', right_image),
            ('wide', wide), ('returned_left', narrowed), ('returned_right', returned), ('returned_image', returned_image))}
        (root / 'readonly.json').write_text(json.dumps({**first, 'scalar_checks_passed': True,
             'endpoints': endpoints, 'viewport_sizes': [400, 1024, 400], 'visual_review_required': True,
             'review': 'right edge label must be legible in readonly-right and readonly-right-return images'}))
        # Each async phase returns the exact frame paired with matching public
        # geometry/holder state. Never validate a later independent report read.
        start = returned_image; send(controller_action='acquire')
        acquired = wait_grid(lambda frame, actual: frame['active_session']['raw_control']['ready']
                             and actual['held'] and actual['geometry']['columns'] < original['geometry']['columns'],
                             'controlled_narrow_geometry_not_confirmed')
        narrow_info = acquired['info']
        checks = []
        def check(before, pair, phase):
            result = controller(before, pair['frame'], pair['info'], phase)
            result['frame'] = scalars(pair['frame'])
            result['public_geometry'] = pair['info']['geometry']
            result['public_held'] = pair['info']['held']
            checks.append(result)
        check(start, acquired, 'acquired')
        held = acquired['frame']; send(grid=False)
        blocked = wait_grid(lambda frame, actual: actual['held'], 'held_text_check_not_confirmed')
        check(held, blocked, 'blocked-text')
        held = blocked['frame']; send(records=True)
        blocked = wait_grid(lambda frame, actual: actual['held'], 'held_records_check_not_confirmed')
        check(held, blocked, 'blocked-records')
        resize('wide')
        widened = wait_grid(lambda frame, actual: actual['held'] and actual['geometry']['columns'] > narrow_info['geometry']['columns'],
                            'controlled_wide_geometry_not_observed')
        check(start, widened, 'resized'); capture('controlled-wide')
        resize('narrow')
        narrowed_pair = wait_grid(lambda frame, actual: actual['held'] and actual['geometry']['columns'] < widened['info']['geometry']['columns'],
                                  'controlled_narrow_geometry_not_restored')
        check(start, narrowed_pair, 'resized')
        send(controller_action='release')
        released = wait_grid(lambda frame, actual: not actual['held'], 'normal_control_not_returned')
        send(grid=False)
        text_frame = wait_frame(lambda frame: view_ready(frame['active_session'], 'text')
                                and frame['active_session']['input_focused'], 'text_not_reachable_after_release')
        check(start, {'frame': text_frame, 'info': info()}, 'released-text')
        send(grid=True)
        returned_pair = wait_grid(lambda frame, actual: view_ready(frame['active_session'], 'vt') and not actual['held'],
                                  'grid_not_reachable_after_release')
        check(start, returned_pair, 'released-grid')
        resize('wide')
        wide_released = wait_frame(lambda frame: abs(frame['width'] - WIDTHS['wide']) < 2, 'released_observer_resize_missing')
        readonly(returned_pair['frame'], wide_released, returned_pair['info'], info())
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
