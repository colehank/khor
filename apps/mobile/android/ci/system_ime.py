"""Opt-in real system Latin keyboard taps on one explicit disposable AVD.

No text injection, clipboard, candidate fabrication, IME install/settings changes,
or device commands at import time. Missing keyboard accessibility is a failure.
"""
import argparse
from contextlib import contextmanager
import os
import json
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from hosted import require_hosted

PACKAGE = 'dev.khor.rebuild.terminal'
ACTIVITY = PACKAGE + '/.SystemImeActivity'
TREE = '/data/local/tmp/khor-system-ime.xml'
STAGE = 'initial'


def mark(stage):
    global STAGE
    STAGE = stage
    print(json.dumps(dict(scope='system-latin-input-only', stage=stage)), flush=True)


class EvidenceFailure(RuntimeError):
    def __init__(self, label):
        super().__init__(label)
        self.label = label


def fail(label):
    raise EvidenceFailure(label)


def emulator_only(serial):
    if not re.fullmatch(r'emulator-[0-9]+', serial):
        fail('explicit-emulator-required')


def isolated_avd(name, avd_home, runner_temp):
    if name.splitlines() not in (['KhorIsolated'], ['KhorIsolated', 'OK']):
        fail('isolated-avd-name')
    if not avd_home or not runner_temp:
        fail('isolated-avd-home')
    home, root = Path(avd_home).resolve(), Path(runner_temp).resolve()
    if not home.is_relative_to(root) or home == root or home.name != 'avd' or not home.parent.name.startswith('khor-android.'):
        fail('isolated-avd-home')


@contextmanager
def owned_probe(adb, apk):
    # Never replace, stop or uninstall a package that predates this gate.
    packages = adb('shell', 'pm', 'list', 'packages', PACKAGE).splitlines()
    if any(not re.fullmatch(r'package:[A-Za-z0-9_.]+', row) for row in packages):
        fail('package-query-unconfirmed')
    if 'package:' + PACKAGE in packages:
        fail('target-package-exists')
    result = adb('install', '--no-incremental', '-t', str(apk.resolve()))
    if not result.splitlines() or result.splitlines()[-1] != 'Success':
        fail('install-unconfirmed')
    try:
        yield
    finally:
        failing = sys.exc_info()[0] is not None
        clean = True
        for command in [('shell', 'am', 'force-stop', PACKAGE), ('uninstall', PACKAGE)]:
            try: adb(*command)
            except (RuntimeError, subprocess.TimeoutExpired, OSError): clean = False
        if not clean and not failing: fail('owned-package-cleanup')


def key_node(xml, keyboard, label):
    aliases = {'a': {'a'}, 'b': {'b'}, 'space': {'space', 'spacebar', ' '}}
    nodes = [n for n in ET.fromstring(xml).iter('node') if n.get('package') == keyboard]
    if not nodes: fail('ime-window-missing')
    # LatinIME exposes ACTION_CLICK virtual keys without setting clickable.
    # This exact provider class has real per-key hit boxes; never guess a grid.
    keys = [n for n in nodes if n.get('clickable') == 'true' or
            n.get('class') == 'com.android.inputmethod.keyboard.Key']
    if not keys: fail('virtual-keys-missing')
    matches = [n for n in keys if (n.get('content-desc') or n.get('text', '')).lower() in aliases[label]]
    if not matches: fail('key-description-unsupported')
    if len(matches) != 1: fail('key-ambiguous')
    node = matches[0]
    if node.get('enabled') != 'true': fail('key-disabled')
    bounds = re.fullmatch(r'\[(\d+),(\d+)\]\[(\d+),(\d+)\]', node.get('bounds', ''))
    if not bounds: fail('key-bounds')
    l, t, r, b = map(int, bounds.groups())
    if r <= l or b <= t: fail('key-bounds')
    return ((l + r) // 2, (t + b) // 2)


def require_ime_owner(method, keyboard):
    if not re.search(r'\bmCurMethodId=' + re.escape(keyboard) + r'(?:\s|$)', method):
        fail('ime-ownership')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serial', required=True)
    parser.add_argument('--apk', required=True, type=Path)
    args = parser.parse_args()
    emulator_only(args.serial)
    try: require_hosted()
    except (RuntimeError, ValueError, OSError, KeyError): fail('hosted-policy')
    if not args.apk.is_file(): fail('owned-apk-missing')
    mark('emulator-identity')
    def adb(*values):
        result = subprocess.run(['adb', '-s', args.serial, *values], capture_output=True, timeout=25)
        if result.returncode: fail('adb-permission' if b'Permission denied' in result.stderr or b'SecurityException' in result.stderr else 'adb-command')
        if len(result.stdout) > 2 * 1024 * 1024: fail('diagnostic-size-limit')
        return result.stdout.decode(errors='strict').strip()
    inventory = subprocess.run(['adb', 'devices'], capture_output=True, text=True, timeout=10, check=True)
    devices = [line.split() for line in inventory.stdout.splitlines()[1:] if line.strip()]
    if devices != [[args.serial, 'device']] or adb('shell', 'getprop', 'ro.kernel.qemu') != '1':
        fail('isolated-emulator-required')
    isolated_avd(adb('emu', 'avd', 'name'), os.environ.get('ANDROID_AVD_HOME'), os.environ.get('RUNNER_TEMP'))
    if adb('shell', 'getprop', 'ro.build.version.sdk') != '36' or adb('shell', 'getconf', 'PAGE_SIZE') != '16384':
        fail('avd-configuration')
    keyboard = adb('shell', 'settings', 'get', 'secure', 'default_input_method')
    if not re.fullmatch(r'[A-Za-z0-9_.]+/[A-Za-z0-9_.]+', keyboard): fail('system-ime-unselected')
    keyboard_package = keyboard.split('/')[0]
    paths = adb('shell', 'pm', 'path', keyboard_package).splitlines()
    if not paths or not all(p.startswith(('package:/system/', 'package:/product/', 'package:/system_ext/', 'package:/apex/')) for p in paths):
        fail('system-ime-not-preinstalled')
    def snapshot(): return json.loads(adb('shell', 'run-as', PACKAGE, 'cat', 'files/system-ime.json'))
    def wait(predicate, seconds=15, failure='stage-evidence-timeout'):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            try:
                row = snapshot()
            except EvidenceFailure as error:
                if error.label != 'adb-command': raise
                time.sleep(.1); continue
            except ValueError:
                fail('activity-report-malformed')
            if row['stage'].startswith('FAIL-'): fail('activity-' + row['stage'][5:] if row['stage'][5:] in ('authority', 'extra-input', 'wrong-input', 'attach', 'recreated', 'missing-stop', 'readonly') else 'activity-rejected')
            if predicate(row): return row
            time.sleep(.1)
        if failure == 'focus-ime-connection-timeout' and 'row' in locals():
            fail('activity-focus-timeout' if not row['focused'] else 'ime-not-active' if not row['ime_active']
                 else 'connection-not-accepting' if not row['accepting'] else 'ime-not-visible')
        fail(failure)
    def hierarchy():
        try:
            # API 36 supports --windows. Remove stale results before querying.
            adb('shell', 'rm', '-f', TREE)
            adb('shell', 'uiautomator', 'dump', '--windows', TREE)
            try: raw = adb('exec-out', 'cat', TREE)
            except EvidenceFailure as error:
                if error.label == 'adb-command': fail('windows-unavailable')
                raise
            try: root = ET.fromstring(raw)
            except ET.ParseError: fail('windows-xml-malformed')
            nodes = list(root.iter('node'))
            if not nodes: fail('windows-empty')
            # Only these synthetic test/system-IME nodes may reach selectors.
            selected = ET.Element('hierarchy')
            for node in nodes:
                if node.get('package') in (PACKAGE, keyboard_package):
                    selected.append(ET.Element('node', {k: node.get(k, '') for k in
                        ('package', 'class', 'content-desc', 'text', 'enabled', 'clickable', 'bounds')}))
            return ET.tostring(selected, encoding='unicode')
        except subprocess.TimeoutExpired: fail('windows-query-timeout')
        finally:
            failed = sys.exc_info()[0] is not None
            try: adb('shell', 'rm', '-f', TREE)
            except (EvidenceFailure, subprocess.TimeoutExpired):
                if not failed: fail('windows-cleanup')
    def focused():
        window = adb('shell', 'dumpsys', 'window')
        if not any('mCurrentFocus=' in line and PACKAGE in line and 'SystemImeActivity' in line for line in window.splitlines()):
            fail('activity-focus')
    def tap_editor():
        focused()
        rows = [n for n in ET.fromstring(hierarchy()).iter('node') if n.get('package') == PACKAGE and n.get('content-desc') == '终端']
        if len(rows) != 1: fail('terminal-node-missing')
        values = list(map(int, re.findall(r'\d+', rows[0].get('bounds', ''))))
        if len(values) != 4: fail('terminal-bounds')
        l, t, r, b = values
        if r <= l or b <= t: fail('terminal-touch-area')
        adb('shell', 'input', 'touchscreen', 'tap', str((l+r)//2), str((t+b)//2))
    mark('install-owned-probe')
    with owned_probe(adb, args.apk):
        adb('shell', 'am', 'force-stop', PACKAGE)
        adb('shell', 'am', 'start', '-W', '-n', ACTIVITY)
        mark('focus-and-ime')
        wait(lambda r: r['stage'] == 'tap-editor')
        tap_editor()
        live = lambda r: r['focused'] and r['ime_active'] and r['accepting'] and r['ime_visible']
        wait(live, failure='focus-ime-connection-timeout')
        before_separator = None
        for key in ('a', 'b', 'space'):
            mark('tap-' + key)
            focused()
            wait(live, failure='focus-ime-connection-timeout')
            method = adb('shell', 'dumpsys', 'input_method')
            require_ime_owner(method, keyboard)
            if key == 'space': before_separator = snapshot()['bytes']
            x, y = key_node(hierarchy(), keyboard_package, key)
            adb('shell', 'input', 'touchscreen', 'tap', str(x), str(y))
        mark('exact-submission')
        committed = wait(lambda r: r['stage'] == 'committed' and r['bytes'] == 3 and r['events'] > 0, failure='exact-commit-timeout')
        mark('home-stop')
        adb('shell', 'input', 'keyevent', 'KEYCODE_HOME')
        wait(lambda r: r['stage'] == 'stopped' and r['pause'] >= 1 and r['stop'] >= 1, failure='actual-stop-timeout')
        mark('readonly-return')
        adb('shell', 'am', 'start', '-W', '-f', '0x10200000', '-n', ACTIVITY)
        wait(lambda r: r['stage'] == 'returned-readonly' and r['resume'] == 2 and r['readonly'] and r['focused'] and not r['ime_visible'] and not r['accepting'], failure='readonly-return-timeout')
        tap_editor()
        time.sleep(.3)
        final = snapshot()
        if final['stage'] != 'returned-readonly' or not final['readonly'] or not final['focused'] or final['accepting'] or final['ime_visible'] or final['bytes'] != committed['bytes'] or final['events'] != committed['events']:
            fail('readonly-return-input')
        result = dict(scope='system-latin-input-only', system_latin_keyboard=True, exact_submission=True, before_separator_bytes=before_separator,
                              actual_stop=True, same_instance_readonly_return=True, candidate_selection='manual_required',
                              pinyin='manual_required')
    print(json.dumps(result))


if __name__ == '__main__':
    try: main()
    except Exception as error:
        print(json.dumps(dict(scope='system-latin-input-only', passed=False, stage=STAGE,
                              failure=error.label if isinstance(error, EvidenceFailure) else ('command-timeout' if isinstance(error, subprocess.TimeoutExpired) else 'harness-error'), pinyin='manual_required')))
        sys.exit(1)
