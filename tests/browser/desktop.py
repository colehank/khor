#!/usr/bin/env python3
"""Real GPUI -> packaged WebKit -> existing private Host -> real Noq -> loopback.

QA commands call the same UI actions. They do not test physical mouse delivery.
Images come from the explicitly owned GPUI window, never a display capture.
Only fresh identities, private files and controlled loopback targets are used.
"""
import argparse
import http.server
import json
import os
from pathlib import Path
import plistlib
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode = True
if not __debug__: raise RuntimeError('run without Python -O')


def wait(read, predicate, label, seconds=20):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        try:
            value = read()
            if predicate(value): return value
        except (OSError, ValueError, KeyError): pass
        time.sleep(.05)
    raise TimeoutError(label)


def verify(args):
    assert sys.platform == 'darwin' and __debug__
    m = args.root.lstat()
    assert stat.S_ISDIR(m.st_mode) and m.st_uid == os.getuid() and not m.st_mode & 0o077
    os.umask(0o077)
    lab = Path(tempfile.mkdtemp(prefix='desktop-', dir=args.root))
    assert len(os.fsencode(lab / 'a/browser.sock')) < 100, 'choose a shorter private root'
    report, commands, cache = lab/'report.json', lab/'commands.json', lab/'cache'
    absent = lab/'absent-node'; fixture = lab/'selected.txt'; fixture.write_text('isolated UI task\n')
    children, logs, serial, gui_pid, birth, passed = [], [], 0, None, None, False
    requests = []

    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            assert self.headers.get('Proxy-Authorization') is None
            requests.append((self.headers.get('Host'), self.path))
            body = b'' if self.path == '/empty' else b'isolated-desktop-browser-marker'
            self.send_response(503 if self.path == '/error' else 200)
            self.send_header('Content-Type', 'text/plain'); self.send_header('Content-Length', str(len(body)))
            self.end_headers(); self.wfile.write(body)
        def log_message(self, *_): pass

    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    threading.Thread(target=target.serve_forever, daemon=True).start()

    def run(*values):
        result = subprocess.run([str(args.route), *map(str, values)], capture_output=True, text=True, timeout=20)
        assert result.returncode == 0, 'isolated CLI failed; no credentials or inputs logged'
        return json.loads(result.stdout)

    def serve(command, data):
        log = (lab/f'{data.name}-{len(logs)}.log').open('w'); logs.append(log)
        child = subprocess.Popen([str(args.route), command, str(data), '127.0.0.1:0'], stdout=subprocess.PIPE, stderr=log, text=True)
        children.append(child)
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            assert selector.select(10), 'private Host ready deadline'
        ready = json.loads(child.stdout.readline()); assert child.poll() is None
        return child, ready

    def stop(child):
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            try: child.wait(timeout=5)
            except subprocess.TimeoutExpired: child.kill(); child.wait(timeout=5)

    def state(): return json.loads(report.read_text())
    def browser(): return state().get('browser') or {}
    def action(action, wait_ack=True, **values):
        nonlocal serial
        serial += 1
        temporary = commands.with_suffix('.new')
        temporary.write_text(json.dumps(dict(serial=serial, browser_action=action, **values)))
        temporary.replace(commands)
        if wait_ack: wait(state, lambda value: value.get('command_serial') == serial, 'QA action acknowledgement')

    def page(content):
        return wait(browser, lambda b: (b.get('page') or {}).get('content') == content, f'actual WebKit content {content}')

    def helpers():
        result = subprocess.check_output(['ps', '-ww', '-axo', 'ppid=,pid=,command='], text=True)
        owned = []
        for line in result.splitlines():
            fields = line.strip().split(None, 2)
            if len(fields) == 3 and fields[2].startswith(str(cache)+'/') and fields[2].endswith('/MacOS/khor-browser'):
                owned.append((int(fields[0]), int(fields[1])))
        return owned

    def close_page():
        action('close'); wait(browser, lambda b: b.get('client') is False, 'client released')
        wait(helpers, lambda values: not values, 'actual helper exited after page close', 6)

    def gui_identity():
        result = subprocess.run(['ps', '-ww', '-p', str(gui_pid), '-o', 'lstart=', '-o', 'command='], capture_output=True, text=True, timeout=5)
        return result.stdout.strip() if result.returncode == 0 else ''

    def stop_gui():
        if gui_pid is None: return
        current = gui_identity()
        if not current: return
        assert str(report) in current and current.split(None, 5)[:5] == birth, 'refusing to signal a replaced process'
        os.kill(gui_pid, signal.SIGTERM)
        wait(gui_identity, lambda value: not value, 'owned GPUI process exit', 8)

    try:
        a, c = lab/'a', lab/'c'
        aid, cid = run('init', a)['id'], run('init', c)['id']
        run('pair', a, cid); run('pair', c, aid)
        destination = f'127.0.0.1:{target.server_port}'
        exit_info = run('publish-exit', c, 'desktop-fixture', destination)
        cproc, cr = serve('serve', c); aproc, ar = serve('serve-browser', a)
        run('publish-route', a, 'selected-exit', cid, cr['addresses'][0], exit_info['resource'], exit_info['generation'], destination)
        bundle = lab/'KhorBrowserLab.app'; executable = bundle/'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True); executable.symlink_to(args.desktop)
        (bundle/'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='khor-desktop', CFBundleIdentifier='org.khor.rebuild.browser.lab', CFBundleName='Khor Browser Lab', CFBundlePackageType='APPL', NSPrincipalClass='NSApplication')))
        subprocess.run(['open', '-n', '-o', str(lab/'gui.stdout'), '--stderr', str(lab/'gui.stderr'), str(bundle), '--args', '--node-data', str(absent), '--browser-manager', str(a), '--browser-cache', str(cache), '--open-text', str(fixture), '--acceptance-report', str(report), '--acceptance-commands', str(commands), '--window-size', '1000x650'], check=True, timeout=20)
        initial = wait(state, lambda value: value.get('result') is not None, 'actual selected task')
        gui_pid = initial['pid']; birth = gui_identity().split(None, 5)[:5]
        original = (initial['active_task'], initial['result'])
        action('show'); wait(browser, lambda b: b.get('manager') is True, 'explicit existing manager')
        assert not cache.exists() and not helpers() and not absent.exists()
        for command in ('retry', 'focus'):
            action(command)
            assert browser().get('notice') == '尚未打开网页，先明确选择地址和出口'
            assert browser()['status'] == '输入地址并选择出口' and not helpers()
        borrowed = f'http://borrowed.test:{target.server_port}/marker'
        action('url', url=borrowed); action('open')
        assert browser().get('client') is False and not requests
        action('discover'); wait(browser, lambda b: b.get('choices') == [] and not b.get('querying'), 'no grant yields no selectable exit')
        assert not requests
        action('url', url=f'http://127.0.0.1:{target.server_port}/marker'); action('local'); action('open'); page('Ready')
        owned = helpers(); assert len(owned) == 1 and owned[0][0] == gui_pid
        window = json.loads(subprocess.check_output([str(args.window), str(owned[0][1])], text=True))
        assert window['width'] > 0 and window['height'] > 0
        action('show'); page('Ready'); assert len(requests) == 1
        submitted = browser()['submitted_revision']
        action('url', url='invalid draft'); action('open')
        assert browser().get('notice') == '输入完整的 http 或 https 网址'
        assert browser()['status'] == '网页已载入'
        assert browser()['url'] == 'invalid draft' and browser()['submitted_revision'] == submitted
        action('url', url=f'http://127.0.0.1:{target.server_port}/empty'); action('open'); page('Blank')
        assert browser().get('notice') is None
        action('url', url=f'http://127.0.0.1:{target.server_port}/error'); action('open'); page('SiteError(503)')
        assert len(requests) == 3
        close_page()
        run('grant-exit', c, exit_info['resource'], aid, aid, 60000)
        action('url', url=borrowed); action('discover')
        listed = wait(browser, lambda b: len(b.get('choices') or []) == 1 and not b.get('querying'), 'authorized pinned choice')
        scope = listed['choices'][0]['scope']
        action('exit', index=0); action('open'); page('Ready'); assert len(requests) == 4
        active_exit = browser()['active_exit']; assert active_exit != '本机出口'
        action('local')
        assert browser()['pending_exit'] == '本机出口' and browser()['active_exit'] == active_exit
        action('open')
        assert browser()['status'] == '网页已载入' and browser().get('notice')
        assert browser()['active_exit'] == active_exit and len(requests) == 4
        action('exit', index=0)
        action('capture', path=str(lab/'browser-controls.png'))
        wait(browser, lambda b: (b.get('glyph_pixels') or 0) > 100, 'owned GPUI controls pixels')
        subprocess.run([str(args.desktop), '--verify-image', str(lab/'browser-controls.png')], check=True, capture_output=True, timeout=10)
        stop(aproc)
        wait(browser, lambda b: (b.get('page') or {}).get('problem') == 'ExitUnconfirmed', 'lost manager retains original exit')
        assert len(requests) == 4
        action('open')  # A refused action must not hide the real recovery state.
        assert len(requests) == 4
        assert browser()['status'] == '原出口未确认，页面不会自动重载'
        assert browser().get('notice') == '先重试原出口，或关闭网页后重新选择'
        aproc, restarted = serve('serve-browser', a); assert restarted['id'] == ar['id']
        assert len(requests) == 4
        action('retry'); page('Ready'); assert len(requests) == 5
        assert browser()['status'] == '网页已载入', browser()
        assert browser().get('notice') is None
        run('grant-exit', c, exit_info['resource'], aid, aid, 0)
        action('retry')
        wait(browser, lambda b: (b.get('page') or {}).get('problem') == 'ExitUnconfirmed', 'withdrawn exit is not a site failure')
        assert len(requests) == 5
        run('grant-exit', c, exit_info['resource'], aid, aid, 60000)
        action('retry')
        action('barrier')
        blocked=wait(browser,lambda b:(b.get('barrier') or {}).get('serial')==serial,'original retry read fence')['barrier']
        assert blocked['problem']=='ExitUnconfirmed', blocked
        wait(browser, lambda b: (b.get('page') or {}).get('problem') == 'ExitUnconfirmed', 'old scope cannot revive')
        assert len(requests) == 5
        close_page(); action('discover')
        fresh = wait(browser, lambda b: len(b.get('choices') or []) == 1 and not b.get('querying'), 'explicit fresh choice')
        assert fresh['choices'][0]['scope'] != scope
        action('exit', index=0); action('open'); page('Ready'); assert len(requests) == 6
        action('close_window'); wait(state, lambda value: value.get('browser') is None, 'control window closed')
        wait(helpers, lambda values: not values, 'control close reaps its helper', 6)
        assert not absent.exists() and cproc.poll() is None
        final = state(); assert (final['active_task'], final['result']) == original
        # Closing the owning workspace must also close an active content view.
        action('show'); wait(browser, lambda b: b.get('manager') is True, 'reopened control')
        action('url', url=borrowed); action('discover')
        wait(browser, lambda b: len(b.get('choices') or []) == 1 and not b.get('querying'), 'same configured exit')
        action('exit', index=0); action('open'); page('Ready'); assert len(requests) == 7
        action('close_workspace', wait_ack=False)
        wait(gui_identity, lambda value: not value, 'workspace normal close exits the application', 8)
        wait(helpers, lambda values: not values, 'workspace close leaves no content helper', 6)
        gui_pid = None
        # No manager is a distinct, usable local mode, never an implicit borrowed
        # exit. The same synthetic target is reached only after explicit Local.
        report, commands, cache = lab/'local-report.json', lab/'local-commands.json', lab/'local-cache'
        subprocess.run(['open', '-n', '-o', str(lab/'local.stdout'), '--stderr', str(lab/'local.stderr'), str(bundle), '--args', '--node-data', str(absent), '--browser-cache', str(cache), '--open-text', str(fixture), '--acceptance-report', str(report), '--acceptance-commands', str(commands)], check=True, timeout=20)
        initial = wait(state, lambda value: value.get('result') is not None, 'local-only task')
        gui_pid = initial['pid']; birth = gui_identity().split(None, 5)[:5]
        action('show'); wait(browser, lambda b: b.get('manager') is False, 'explicit missing manager mode')
        assert not cache.exists() and not helpers()
        action('url', url=borrowed); action('discover')
        assert browser()['status'] == '输入地址并选择出口'
        assert browser().get('notice') == '访问设备尚未连接，借网不可用' and len(requests) == 7
        action('url', url=f'http://127.0.0.1:{target.server_port}/marker'); action('local'); action('open'); page('Ready')
        assert len(requests) == 8
        action('close_workspace', wait_ack=False)
        wait(gui_identity, lambda value: not value, 'local workspace normal close', 8)
        wait(helpers, lambda values: not values, 'local workspace helper exit', 6)
        gui_pid = None
        passed = True
        print(json.dumps(dict(actual_gpui=True, packaged_webkit=True, actual_noq=True, qa_actions_not_mouse_events=True, mouse_hit_testing=False, native_window=window, owned_controls_png='browser-controls.png', target_gets=len(requests), original_task_retained=True, no_node_created=True, no_automatic_page_replay=True, missing_manager_local_mode=True, workspace_close_reaps_helper=True)), flush=True)
    finally:
        stop_gui()
        wait(helpers, lambda values: not values, 'parent exit reaps only its own native helpers', 6)
        for child in children: stop(child)
        for log in logs: log.close()
        target.shutdown(); target.server_close()
        if passed:
            for name in ('a', 'c'): shutil.rmtree(lab/name)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--desktop', type=Path, required=True); parser.add_argument('--route', type=Path, required=True)
    parser.add_argument('--window', type=Path, required=True); parser.add_argument('--root', type=Path, required=True)
    options = parser.parse_args()
    for name in ('desktop', 'route', 'window', 'root'): setattr(options, name, getattr(options, name).resolve())
    verify(options)
