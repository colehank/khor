#!/usr/bin/env python3
"""BIN_DIR SOURCE_DIR NEW_PRIVATE_ROOT; macOS, qa,ghostty-vt,browser, one actual window."""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time
from views61_evidence import DRAFT, require, validate
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'runtime'))
from owned_process import snapshot, stop_owned_process


def main():
    if not __debug__:
        raise RuntimeError('run without Python -O')
    bins, source, root = (Path(value).resolve() for value in sys.argv[1:])
    root.mkdir(mode=0o700)
    os.umask(0o077)
    for name in ('home', 'tmp', 'project', 'profile'):
        (root / name).mkdir(mode=0o700)
    env = {'HOME': str(root / 'home'), 'TMPDIR': str(root / 'tmp'),
           'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'LANG': 'en_US.UTF-8'}
    runtime, report, commands = root / 'runtime', root / 'window.json', root / 'commands.json'
    status = root / 'work.json'
    node = desktop = session = None
    serial = 0
    results = []
    images = []
    def read(path):
        return json.loads(path.read_text())
    def wait(predicate, label, seconds=20):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if desktop is not None:
                require(desktop.poll() is None, 'owned_window_exited')
            try:
                value = predicate()
                if value:
                    return value
            except (OSError, ValueError, KeyError, TypeError):
                pass
            time.sleep(.025)
        raise TimeoutError(label)
    def rpc(op, unconfirmed=False):
        result = subprocess.run([str(bins / 'khor-node'), 'request', str(runtime), json.dumps(op)],
                                env=env, capture_output=True, text=True, timeout=8)
        response = json.loads(result.stdout)
        if unconfirmed:
            return response
        require(result.returncode == 0 and response['ok'], 'ordinary_owner_request_unconfirmed')
        return response['value']
    def send(ack=True, **values):
        nonlocal serial
        serial += 1
        temporary = commands.with_suffix('.pending')
        temporary.write_text(json.dumps({'serial': serial, **values}))
        temporary.replace(commands)
        if ack:
            wait(lambda: read(report)['command_serial'] == serial, 'own_command_unconfirmed')
        return serial
    def state():
        return read(report)['active_session']
    def ready(mode, withdrawn=False):
        value = state()
        if mode == 'records':
            return value.get('profile') == 'cli-records' and (
                value.get('retired') if withdrawn else value.get('visible') and value.get('stream_confirmed')
                and value.get('fixture_profile0') and value.get('view_focused'))
        return value.get('profile') != 'cli-records' and value.get('stream_confirmed') and (
            value.get('grid_open') == (mode == 'vt')) and (mode != 'vt' or not value.get('grid_loading') and (value.get('grid') or {}).get('nonblank', 0) > 0)
    def switch(mode, withdrawn=False):
        before, first = read(report), read(status)
        number = send(refresh_catalog=True, refresh_view=mode)
        wait(lambda: ready(mode, withdrawn), 'requested_view_not_ready')
        last = wait(lambda: (value := read(status))['ticks'] > first['ticks'] and value,
                    'normal_work_stopped')
        after = read(report)
        result = validate(before, after, first, last, mode, number, withdrawn)
        if mode == 'records':
            require(after['active_session']['source'] == binding['id'], 'record_binding_changed')
        results.append(result)
        return after['active_session']
    def capture(mode):
        image = root / (mode + '.png')
        send(capture_image=str(image))
        wait(lambda: image.exists() and read(report).get('image_ready'), 'own_view_image_not_ready')
        images.append(image)
    try:
        with (root / 'node.stderr').open('w') as errors:
            node = subprocess.Popen([str(bins / 'khor-node'), 'serve', str(runtime),
                                     str(bins / 'khor-session-host')], env=env,
                                    stdout=subprocess.DEVNULL, stderr=errors)
        wait(lambda: (runtime / 'node.json').exists(), 'node_not_ready')
        project = root / 'project'
        sid = '8f714ef2-c615-498b-9049-3a82657d67d1'
        directory = root / 'profile/.claude/projects' / str(project).replace('/', '-')
        directory.mkdir(parents=True)
        history = directory / (sid + '.jsonl')
        adapter = root / 'read-fixture.py'
        adapter.write_text('#!' + sys.executable + '\n' + (source / 'tests/runtime/cli_observation.py').read_text())
        adapter.chmod(0o700)
        created = rpc({'Create': {'request': 'views61-create', 'cwd': str(project),
                                  'program': sys.executable, 'args': [str(source / 'tests/desktop/views61_workload.py'),
                                  str(history), sid, str(project), str(status)]}}, unconfirmed=True)
        if created['ok']:
            identifier = created['value']['id']
        else:
            receipt = wait(lambda: (value := rpc({'CreateReceipt': {'request': 'views61-create'}}))
                           .get('state') == 'confirmed' and value, 'original_create_not_confirmed')
            identifier = receipt['session']['id']
        session = wait(lambda: read(runtime / 'sessions' / identifier / 'session.json'), 'session_not_ready')
        scope = {'session': identifier, 'generation': session['generation']}
        wait(lambda: status.exists(), 'synthetic_program_not_ready')
        rpc({'CliObservationConfigure': {**scope, 'request': 'views61-observer', 'expected': None,
                                         'spec': {'native_id': sid, 'program': str(adapter),
                                                  'args': ['--adapter'], 'home': str(root / 'profile')}}})
        configured = wait(lambda: (reply := rpc({'CliObservationReceipt': {**scope, 'request': 'views61-observer'}}))
                          .get('state') == 'configured' and reply, 'observer_not_configured')
        binding = configured['binding']
        bundle = root / 'KhorViews61.app'
        executable = bundle / 'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True)
        executable.symlink_to(bins / 'khor-desktop')
        (bundle / 'Contents/Info.plist').write_bytes(plistlib.dumps({
            'CFBundleExecutable': 'khor-desktop', 'CFBundleIdentifier': 'org.khor.rebuild.views61',
            'CFBundleName': 'Khor Views Lab', 'CFBundlePackageType': 'APPL',
            'NSHighResolutionCapable': True, 'NSPrincipalClass': 'NSApplication'}))
        with (root / 'desktop.stdout').open('w') as output, (root / 'desktop.stderr').open('w') as errors:
            desktop = subprocess.Popen([str(executable), '--node-data', str(runtime), '--session', identifier,
                                        '--session-generation', session['generation'], '--acceptance-report', str(report),
                                        '--acceptance-commands', str(commands), '--window-size', '400x500',
                                        '--appearance', 'light'], env=env, stdout=output, stderr=errors)
        wait(lambda: ready('text') and state()['ready_sequence'], 'original_text_not_ready')
        require(read(report)['pid'] == desktop.pid, 'unowned_window_report')
        send(text='run', focus=True, send=True)
        wait(lambda: read(status)['running'] and read(status)['starts'] == 1
             and not state()['pending'] and state()['input_bytes'] == 0, 'normal_command_not_started_once')
        send(text=DRAFT, focus=True, scroll_y=-128)
        wait(lambda: state().get('fixture_draft_present') and state()['scroll_y'] < 0, 'text_draft_scroll_not_observed')
        text_scroll = state()['scroll_y']
        capture('text')
        switch('vt')
        capture('vt')
        send(grid_scroll_y=-32)
        wait(lambda: state()['grid_scroll_y'] < 0, 'vt_scroll_not_observed')
        vt_scroll = state()['grid_scroll_y']
        switch('records')
        capture('records')
        require(state()['source'] == binding['id'], 'different_observer_binding')
        send(records_scroll_y=-128)
        wait(lambda: state()['scroll_y'] < 0, 'records_scroll_not_observed')
        records_scroll = state()['scroll_y']
        require(switch('text')['scroll_y'] == text_scroll, 'text_scroll_changed_on_return')
        require(switch('vt')['grid_scroll_y'] == vt_scroll, 'vt_scroll_changed_on_return')
        require(switch('records')['scroll_y'] == records_scroll, 'records_scroll_changed_on_return')
        send(records_refresh=True)
        wait(lambda: (state().get('manual_refresh') or {}).get('serial') == serial, 'manual_refresh_not_executed')
        manual = state()['manual_refresh']
        require(manual['before_visible'] and manual['after_visible'] and manual['before_fixture']
                and manual['after_fixture'] and manual['same_focus'] and manual['same_scroll'],
                'manual_refresh_did_not_retain_records')
        wait(lambda: not state()['reloading'] and state()['visible'], 'manual_refresh_not_completed')
        rpc({'CliObservationWithdraw': {'target': {**scope, 'observation': binding['id'], 'native_id': sid}}})
        wait(lambda: state()['retired'] and not state()['visible'] and state()['output_bytes'] == 0,
             'explicit_withdraw_not_applied')
        switch('text')
        switch('vt')
        switch('records', withdrawn=True)
        require(read(status)['unexpected'] == 0, 'draft_or_duplicate_input_reached_program')
        send(ack=False, browser_action='close_workspace')
        require(desktop.wait(timeout=10) == 0, 'owned_window_did_not_close_normally')
        desktop = None
        rpc({'End': scope})
        wait(lambda: snapshot(session['host_pid']) is None, 'original_host_did_not_end_normally', seconds=10)
        session = None
        summary = {'passed': True, 'windows': 1, 'pty_programs': 1, 'views': ['text', 'vt', 'records'],
                   'checks': results, 'manual_refresh_retained': True, 'record_withdraw_cleared': True,
                   'original_terminal_continued': True, 'unsent_draft_not_delivered': True,
                   'refresh_evidence': 'pending at dispatch; not physical IO overlap'}
    finally:
        errors = []
        def terminate(child):
            if child is not None and child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait(timeout=5)
                    raise RuntimeError('owned_process_required_forced_cleanup')
        try:
            terminate(desktop)
        except BaseException as error:
            errors.append(error)
        if session is not None:
            try:
                rpc({'End': {'session': session['id'], 'generation': session['generation']}})
            except BaseException as error:
                errors.append(error)
            try:
                stop_owned_process(session['host_pid'], str(runtime / 'sessions' / session['id']))
            except BaseException as error:
                errors.append(error)
        try:
            terminate(node)
        except BaseException as error:
            errors.append(error)
        if errors:
            raise RuntimeError('owned_fixture_cleanup_unconfirmed') from errors[0]
    for image in images:
        subprocess.run([str(bins / 'khor-desktop'), '--verify-image', str(image)],
                       check=True, capture_output=True, timeout=10)
    summary['own_view_images_decoded'] = len(images)
    (root / 'summary.json').write_text(json.dumps(summary, indent=2))
    print(json.dumps(summary))


if __name__ == '__main__':
    main()
