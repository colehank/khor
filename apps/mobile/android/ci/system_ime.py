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
from pathlib import Path
from hosted import require_hosted

PACKAGE = 'dev.khor.rebuild.terminal'
ACTIVITY = PACKAGE + '/.SystemImeActivity'
AUTOMATION_REPORT = 'files/ime-automation.json'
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


def adb_kind(values):
    """Fixed command families only; never expose command arguments or output."""
    if values[:3] == ('shell', 'dumpsys', 'window'): return 'window'
    if values[:3] == ('shell', 'dumpsys', 'input_method'): return 'input-method'
    if len(values) == 2 and values[0] == 'shell' and all(
            marker in values[1] for marker in ('KHOR_IME_WINDOW_V1', 'KHOR_IME_STATE_V1', 'KHOR_IME_METHOD_V1')):
        return 'initial-context'
    if values[:3] == ('shell', 'run-as', PACKAGE):
        if values[3:] == ('cat', 'files/system-ime.json'): return 'activity-report'
        if values[3:] == ('cat', AUTOMATION_REPORT): return 'observer-report'
        if len(values) == 5 and values[3] == 'touch': return 'observer-request'
        return 'owned-file'
    if values[:3] == ('shell', 'input', 'touchscreen'): return 'touch'
    if values[:2] == ('shell', 'input'): return 'keyevent'
    return 'other'


def adb_failure_summary(kind, result, elapsed, *, exception=None):
    """Inspect only for fixed error classes; retain no excerpts, commands or IDs."""
    out = result.stdout if result is not None and isinstance(result.stdout, bytes) else b''
    err = result.stderr if result is not None and isinstance(result.stderr, bytes) else b''
    code = result.returncode if result is not None else None
    category = 'timeout' if isinstance(exception, subprocess.TimeoutExpired) else 'launch' if exception is not None else 'remote-exit'
    if exception is None:
        lower = err.lower()
        service = out.lower()
        if b'permission denied' in lower or b'securityexception' in lower: category = 'permission'
        elif re.search(rb'^(?:adb: |error: )device offline\s*$', lower, re.MULTILINE): category = 'device-offline'
        elif re.search(rb'^(?:(?:adb: |error: )?(?:no devices/emulators found|device not found)|(?:adb: |error: )device [^\r\n]{1,256} not found)\s*$', lower, re.MULTILINE): category = 'device-missing'
        elif re.search(rb'^(?:adb: |error: )closed\s*$', lower, re.MULTILINE): category = 'transport-closed'
        elif re.search(rb'^.*dump timeout.*$', service, re.MULTILINE) or re.search(rb'^(?:adb: |error: )timed out\s*$', lower, re.MULTILINE): category = 'service-timeout'
        elif service.startswith(b'error dumping service info:'): category = 'service-failure'
        elif type(code) is int and code < 0: category = 'signal'
    phase = 'unobserved'
    if kind == 'initial-context':
        phases = re.findall(rb'^KHOR_IME_FAILURE_V1:(window|state|method):([0-9]{1,3})$', err, re.MULTILINE)
        if len(phases) == 1 and 1 <= int(phases[0][1]) <= 255: phase = phases[0][0].decode('ascii')
    return dict(command=kind if kind in {'window','input-method','initial-context','activity-report','observer-report',
                    'observer-request','owned-file','touch','keyevent','other'} else 'other',
                substage=phase, category=category,
                exit_code=code if type(code) is int and -255 <= code <= 255 else 'unobserved',
                elapsed_ms=round(max(0, min(120000, elapsed * 1000)), 3),
                stdout_bytes=min(len(out), 2*1024*1024+1), stderr_bytes=min(len(err), 2*1024*1024+1))


def adb_command(serial, values, *, run=subprocess.run, clock=time.monotonic, on_failure=None):
    def evidence(summary):
        print(json.dumps(dict(scope='system-latin-input-only', evidence='adb-command-failed', **summary)), flush=True)
        if on_failure is not None:
            try:on_failure(summary)
            except Exception:pass # Diagnostics cannot replace the original gate failure.
    started = clock()
    try:
        result = run(['adb', '-s', serial, *values], capture_output=True, timeout=25)
    except (subprocess.TimeoutExpired, OSError) as error:
        evidence(adb_failure_summary(adb_kind(values), None, clock()-started, exception=error))
        raise
    if result.returncode:
        evidence(adb_failure_summary(adb_kind(values), result, clock()-started))
        # Preserve the original gate decision; classification is diagnostic only.
        fail('adb-permission' if b'Permission denied' in result.stderr or b'SecurityException' in result.stderr else 'adb-command')
    if len(result.stdout) > 2 * 1024 * 1024: fail('diagnostic-size-limit')
    return result.stdout.decode(errors='strict').strip()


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


def require_ime_owner(method, keyboard, *, preparing=False):
    # Android 16 dumps per-user BindingController state. Selected is settings,
    # mCurId is the actual bound IME; never substitute one for the other or
    # match a history/client/other-user field elsewhere in the large dump.
    lines = [line.rstrip() for line in method.splitlines()]
    users = [match.group(1) for line in lines
             if (match := re.fullmatch(r'  mCurrentImeUserId=([0-9]+)', line))]
    if len(users) != 1: fail('ime-user-unconfirmed')
    headers = [(index, match.group(1)) for index, line in enumerate(lines)
               if (match := re.fullmatch(r'  UserId=([0-9]+)', line))]
    matches = [(start, headers[index + 1][0] if index + 1 < len(headers) else len(lines))
               for index, (start, user) in enumerate(headers) if user == users[0]]
    if len(matches) != 1: fail('ime-user-unconfirmed')
    start, end = matches[0]
    section = lines[start + 1:end]
    controllers = [index for index, line in enumerate(section) if line == '    mBindingController:']
    if len(controllers) != 1: fail('ime-binding-unconfirmed')
    fields = {}
    for line in section[controllers[0] + 1:]:
        if not line.startswith('      '): break
        match = re.fullmatch(r'      (mSelectedMethodId|mCurId|mHasMainConnection|mCurMethod)=(\S+)', line)
        if match:
            key, value = match.groups()
            if key in fields: fail('ime-binding-ambiguous')
            fields[key] = value
    if set(fields) != {'mSelectedMethodId', 'mCurId', 'mHasMainConnection', 'mCurMethod'}:
        fail('ime-binding-unconfirmed')
    if fields['mHasMainConnection'] != 'true' or fields['mCurMethod'] == 'null' or fields['mCurId'] == 'null':
        # Only a completely parsed, selected original IME may still be binding
        # before the first key. Missing/duplicate/unknown fields are not pending.
        if (preparing and fields['mSelectedMethodId'] == keyboard
                and fields['mCurId'] in (keyboard, 'null')
                and fields['mHasMainConnection'] in ('true', 'false')):
            return False
        fail('ime-binding-unconfirmed')
    if fields['mSelectedMethodId'] != keyboard or fields['mCurId'] != keyboard:
        fail('ime-ownership')
    return True


class InputConnectionGuard:
    """Compare opaque client connection identity only in memory; never report it."""
    def __init__(self): self.original = None

    def check(self, method):
        rows = re.findall(r'^  mServedInputConnection=(.+)$', method, re.MULTILINE)
        if len(rows) != 1 or len(rows[0]) > 2048: fail('input-connection-unconfirmed')
        # Android 16 RemoteInputConnectionImpl.toString identifies the actual
        # TerminalInput. Ignore mutable View geometry/flags in its suffix.
        match = re.fullmatch(r'RemoteInputConnectionImpl\{connection=dev\.khor\.rebuild\.terminal\.TerminalInput@([0-9a-f]+) mDeactivateRequested=false mServedView=dev\.khor\.rebuild\.terminal\.TerminalView\{[^\r\n]+\}\}', rows[0])
        if match is None: fail('input-connection-unconfirmed')
        identity = match.group(1)
        if self.original is None: self.original = identity
        elif self.original != identity: fail('input-connection-changed')


class KeyboardGeometryGuard:
    def __init__(self, prepared=None):
        self.original = prepared[:3] if prepared is not None else None
        self.keys = dict(zip(('a', 'b', 'space'), prepared[3])) if prepared is not None else None
        self.proof = prepared[4] if prepared is not None else None

    def check(self, row):
        value = (tuple(row['window']), row['display'], row['rotation'])
        if self.original is None: self.original = value
        elif self.original != value: fail('keyboard-geometry-changed')
        if self.proof is not None and geometry_proof(row) != self.proof:
            fail('keyboard-geometry-changed')
        if self.keys is not None and tuple(row['key']) != self.keys.get(row['request']):
            fail('keyboard-geometry-changed')


def automation_target(row, request, *, emit=True):
    statuses = {'window-missing', 'window-ambiguous', 'key-missing', 'key-ambiguous',
                'key-outside-window', 'key-occluded', 'touch-exploration-enabled', 'observer-failed',
                'virtual-keys-missing', 'key-description-unsupported', 'key-disabled-or-invisible',
                'observer-connect-failed', 'observer-configure-failed', 'observer-query-failed',
                'editor-window-missing', 'editor-window-ambiguous', 'editor-node-missing',
                'editor-node-ambiguous', 'editor-node-disabled-or-invisible', 'editor-instance-changed', 'editor-initial-phase-ended',
                'observer-not-enabled', 'observer-cache-unavailable', 'observer-tree-busy', 'qwerty-incomplete',
                'qwerty-ambiguous', 'qwerty-invalid-bounds', 'qwerty-case-unsupported', 'qwerty-key-covered', 'qwerty-window-shape'}
    if request not in ('editor', 'editor-readonly', 'a', 'b', 'space'): fail('observer-protocol')
    if not isinstance(row, dict) or row.get('request') != request: fail('observer-protocol')
    if row.get('status') != 'key-ready':
        if emit and request.startswith('editor') and row.get('status') == 'key-outside-window':
            geometry = {}
            for name in ('key', 'window'):
                value = row.get(name)
                if (isinstance(value, list) and len(value) == 4 and
                        all(type(v) is int and 0 <= v <= 16384 for v in value)):
                    geometry[name] = value
            print(json.dumps(dict(scope='system-latin-input-only', evidence='editor-geometry-rejected',
                                  request=request, geometry=geometry)), flush=True)
        if row.get('geometry_mode') == 'gboard-observed-qwerty' and emit:
            print(json.dumps(dict(scope='system-latin-input-only', evidence='gboard-selection-failed',
                                  state=gboard_diagnostics(row))), flush=True)
        fail(row['status'] if row.get('status') in statuses else 'observer-protocol')
    mode, _ = geometry_proof(row) if not request.startswith('editor') else ('public-text-entry', ())
    provider = 'terminal-view' if request.startswith('editor') else 'gboard-qwerty-key' if mode == 'gboard-observed-qwerty' else 'latin-key'
    if row.get('provider') != provider:
        fail('virtual-keys-missing')
    def rectangle(value):
        return isinstance(value, list) and len(value) == 4 and all(type(v) is int and 0 <= v <= 16384 for v in value) and value[0] < value[2] and value[1] < value[3]
    key, window = row.get('key'), row.get('window')
    if not rectangle(key) or not rectangle(window): fail('key-bounds')
    if not (window[0] <= key[0] < key[2] <= window[2] and window[1] <= key[1] < key[3] <= window[3]):
        fail('key-outside-window')
    if type(row.get('display')) is not int or row['display'] != 0 or type(row.get('rotation')) is not int or row['rotation'] not in (0, 1, 2, 3):
        fail('key-display')
    if row.get('touch_exploration') is not False: fail('touch-exploration-enabled')
    # Print only the fixed requested key and bounded geometry of this synthetic
    # IME/test window. Never retain XML, arbitrary labels or other UI content.
    if emit:
        print(json.dumps(dict(scope='system-latin-input-only', evidence='key-geometry', key=request,
                              bounds=key, window=window, display=0, rotation=row['rotation'],
                              touch_exploration=False)), flush=True)
    return ((key[0] + key[2]) // 2, (key[1] + key[3]) // 2)


def prepare_editor(query, request, deadline, *, clock=time.monotonic, pause=time.sleep):
    """Observe initial layout before its one touch; never accept out-of-window geometry."""
    if request not in ('editor','editor-readonly'):fail('observer-protocol')
    started=clock();observations=waits=0
    previous=anchor=None
    def rectangle(value):
        return (isinstance(value,list) and len(value)==4 and all(type(v) is int and 0<=v<=16384 for v in value)
                and value[0]<value[2] and value[1]<value[3])
    def vertical(first,second):
        return (first[0]==second[0] and first[2]==second[2] and first[3]-first[1]==second[3]-second[1]
                and abs(first[1]-second[1])<=16)
    try:
        while clock()<deadline:
            observations+=1;row=query()
            if clock()>=deadline:break
            if (isinstance(row,dict) and row.get('request')==request and
                    row.get('status') in ('editor-window-missing','editor-node-missing','observer-tree-busy')):
                previous=None
                pause(min(.15,max(0,deadline-clock())))
                continue
            initial=request=='editor'
            pending=initial and isinstance(row,dict) and row.get('status')=='editor-startup-layout'
            if initial and isinstance(row,dict) and row.get('status') in ('key-ready','editor-startup-layout'):
                if row.get('editor_identity_confirmed') is not True or row.get('window_focused') is not True:
                    fail('editor-instance-changed')
                if (row.get('request')!=request or row.get('provider')!='terminal-view'
                        or not rectangle(row.get('key')) or not rectangle(row.get('window'))
                        or type(row.get('display')) is not int or row['display']!=0
                        or type(row.get('rotation')) is not int or row['rotation'] not in (0,1,2,3)
                        or row.get('touch_exploration') is not False):fail('observer-protocol')
                signature=(tuple(row['key']),tuple(row['window']),row['display'],row['rotation'])
                if anchor is None:anchor=signature
                if (signature[2:]!=anchor[2:] or not vertical(anchor[0],signature[0])
                        or not vertical(anchor[1],signature[1])):fail('editor-layout-unstable')
                if pending:
                    key,frame=row['key'],row['window']
                    if (key[0]!=frame[0] or key[2]!=frame[2] or key[3]-key[1]!=frame[3]-frame[1]
                            or not 0<abs(key[1]-frame[1])<=16):fail('key-outside-window')
                    waits+=1;previous=None
                    pause(min(.15,max(0,deadline-clock())))
                    continue
                # The original visibility, bounds, provider and display checks
                # remain authoritative. Only two identical valid trees may tap.
                automation_target(row,request,emit=False)
                if previous==signature:
                    if clock()>=deadline:break
                    return automation_target(row,request)
                previous=signature
                pause(min(.15,max(0,deadline-clock())))
                continue
            return automation_target(row,request)
        fail('editor-readiness-timeout')
    finally:
        now=clock()
        print(json.dumps(dict(scope='system-latin-input-only',evidence='editor-readiness-timing',
            request=request,observations=observations,startup_waits=waits,
            elapsed_ms=round((now-started)*1000,3),remaining_ms=round(max(0,deadline-now)*1000,3),
            deadline_exhausted=now>=deadline)),flush=True)


def geometry_proof(row):
    mode = row.get('geometry_mode', 'public-text-entry')
    if mode == 'public-text-entry':
        if row.get('ime_family') == 'gboard-package': fail('observer-protocol')
        return (mode, ())
    if mode != 'gboard-observed-qwerty' or row.get('ime_family') != 'gboard-package': fail('observer-protocol')
    if row.get('idle_confirmed') is not True or row.get('cache_cleared') is not True: fail('observer-protocol')
    if any(not isinstance(row.get(name), list) or len(row[name]) != 3 or any(type(v) is not int for v in row[name])
           for name in ('row_matches', 'row_layouts')): fail('observer-protocol')
    if (row.get('row_matches') != [10, 9, 7] or row.get('row_layouts') != [1, 1, 1] or
            type(row.get('layout_count')) is not int or row['layout_count'] != 1 or
            row.get('space_kind') not in ('space-token', 'english-us-token') or row.get('letter_case') != 'lower'):
        fail('observer-protocol')
    layout, frame = row.get('layout'), row.get('window')
    if not isinstance(layout, list) or len(layout) != 27 or not isinstance(frame, list) or len(frame) != 4:
        fail('observer-protocol')
    for key in layout:
        if not (isinstance(key, list) and len(key) == 4 and
                all(type(v) is int and 0 <= v <= 16384 for v in key) and
                all(type(v) is int and 0 <= v <= 16384 for v in frame) and
                frame[0] <= key[0] < key[2] <= frame[2] and frame[1] <= key[1] < key[3] <= frame[3]):
            fail('key-bounds')
    for index, first in enumerate(layout):
        for second in layout[index + 1:]:
            if max(first[0], second[0]) < min(first[2], second[2]) and max(first[1], second[1]) < min(first[3], second[3]):
                fail('keyboard-geometry-changed')
    if layout[ord('p') - ord('a')][2] - layout[ord('q') - ord('a')][0] < (frame[2] - frame[0]) * .75:
        fail('qwerty-window-shape')
    if row.get('request') in ('a', 'b', 'space'):
        index = {'a': 0, 'b': 1, 'space': 26}[row['request']]
        if row.get('key') != layout[index]: fail('keyboard-geometry-changed')
    return (mode, tuple(tuple(key) for key in layout))


def tree_signature(row):
    if row.get('request') != 'keyboard' or row.get('status') != 'tree-ready': fail('observer-protocol')
    keys = row.get('keys')
    proof = geometry_proof(row)
    if type(row.get('virtual_keys')) is not int or not 0 <= row['virtual_keys'] <= 256: fail('observer-protocol')
    if proof[0] == 'public-text-entry' and row['virtual_keys'] < 3: fail('observer-protocol')
    if not isinstance(keys, list) or len(keys) != 3: fail('observer-protocol')
    if proof[0] == 'gboard-observed-qwerty' and keys != [row['layout'][0], row['layout'][1], row['layout'][26]]:
        fail('keyboard-geometry-changed')
    provider = 'gboard-qwerty-key' if proof[0] == 'gboard-observed-qwerty' else 'latin-key'
    for name, bounds in zip(('a', 'b', 'space'), keys):
        automation_target(dict(row, request=name, status='key-ready', provider=provider, key=bounds), name, emit=False)
    for index, first in enumerate(keys):
        for second in keys[index + 1:]:
            if max(first[0], second[0]) < min(first[2], second[2]) and max(first[1], second[1]) < min(first[3], second[3]):
                fail('keyboard-geometry-changed')
    return (tuple(row['window']), row['display'], row['rotation'], tuple(tuple(key) for key in keys), proof)


def gboard_diagnostics(row):
    """Only fixed recognized key tokens and bounded synthetic IME geometry."""
    result = {}
    for name in ('accessibility_enabled', 'include_unimportant', 'interactive_windows', 'idle_confirmed', 'cache_cleared'):
        if type(row.get(name)) is not bool: fail('observer-protocol')
        result[name] = row[name]
    for name, limit in (('nodes', 2048), ('virtual_keys', 256), ('generic_views', 2048), ('buttons', 2048),
                        ('literal_class_keys', 256), ('text_entry_keys', 256), ('text_entry_without_click', 256),
                        ('non_entry_click_actions', 2048), ('clickable_without_action', 2048),
                        ('recognized_labels', 2048), ('unknown_click_labels', 2048), ('root_children', 2048),
                        ('null_children', 2048), ('foreign_nodes', 2048), ('enabled_click_nodes', 2048),
                        ('visible_click_nodes', 2048), ('eligible_click_nodes', 2048)):
        value = row.get(name)
        if type(value) is not int or not 0 <= value <= limit: fail('observer-protocol')
        result[name] = value
    if result['eligible_click_nodes'] != result['recognized_labels'] + result['unknown_click_labels']:
        fail('observer-protocol')
    reasons = {'missing-label', 'duplicate-label', 'inner-spacing', 'row-height', 'inner-width',
               'edge-inner-boundary', 'overlap', 'none'}
    values = row.get('row_rejections')
    if not isinstance(values, list) or len(values) != 3 or any(not isinstance(v, str) or v not in reasons for v in values):
        fail('observer-protocol')
    result['row_rejections'] = values
    value = row.get('layout_rejection')
    if not isinstance(value, str) or value not in {'rows-incomplete', 'cross-row-step', 'cross-row-indent',
                                                 'cross-row-gap', 'space-shape', 'multiple-layouts', 'multiple-rows', 'duplicate-label',
                                                 'token-limit', 'invalid-bounds', 'overlap', 'letter-case', 'none'}:
        fail('observer-protocol')
    result['layout_rejection'] = value
    geometry = row.get('row_geometry')
    if (not isinstance(geometry, list) or len(geometry) != 3 or any(not isinstance(v, list) or len(v) != 10 or
            any(type(n) is not int or not -16384 <= n <= 16384 for n in v) for v in geometry)):
        fail('observer-protocol')
    result['row_geometry'] = geometry
    keys = row.get('fixed_keys')
    if not isinstance(keys, list) or len(keys) > 128 or type(row.get('fixed_keys_truncated')) is not bool:
        fail('observer-protocol')
    safe = []
    for key in keys:
        if not isinstance(key, dict): fail('observer-protocol')
        name, kind, case, bounds = (key.get(field) for field in ('name', 'kind', 'case', 'bounds'))
        if name == 'space':
            if kind not in ('space-token', 'english-us-token') or case != 'not-letter': fail('observer-protocol')
        elif not (isinstance(name, str) and len(name) == 1 and 'a' <= name <= 'z' and kind == 'letter' and case in ('lower', 'upper')):
            fail('observer-protocol')
        if not (isinstance(bounds, list) and len(bounds) == 4 and all(type(v) is int and 0 <= v <= 16384 for v in bounds)
                and bounds[0] < bounds[2] and bounds[1] < bounds[3]): fail('observer-protocol')
        safe.append(dict(name=name, kind=kind, case=case, bounds=bounds))
    result.update(fixed_keys=safe, fixed_keys_truncated=row['fixed_keys_truncated'])
    if 'observed_window' in row:
        window = row['observed_window']
        if not (isinstance(window, list) and len(window) == 4 and all(type(v) is int and 0 <= v <= 16384 for v in window)
                and window[0] < window[2] and window[1] < window[3]): fail('observer-protocol')
        result['observed_window'] = window
    return result


def prepare_keyboard(query, deadline, *, family=None, clock=time.monotonic, pause=time.sleep, phase='initial'):
    if phase not in ('initial', 'a', 'b', 'space'): fail('observer-protocol')
    counts = dict(observations=0, missing_window=0, missing_keys=0, unsupported_description=0,
                  incomplete_qwerty=0, busy=0, ime_preparing=0, stable=False, failure_kind='none')
    try:
        return _prepare_keyboard(query, deadline, family=family, clock=clock, pause=pause, counts=counts, initial=phase == 'initial')
    except EvidenceFailure as error:
        if error.label in {'ime-ownership', 'input-connection-changed', 'input-connection-unconfirmed', 'ime-connection-changed', 'activity-focus',
                           'ime-user-unconfirmed', 'ime-binding-unconfirmed', 'ime-binding-ambiguous'}:
            counts['failure_kind'] = 'owner-or-connection'
        elif error.label in {'window-ambiguous', 'key-ambiguous', 'qwerty-ambiguous'}:
            counts['failure_kind'] = 'ambiguous'
        elif error.label in {'key-occluded', 'qwerty-key-covered'}:
            counts['failure_kind'] = 'covered'
        elif error.label in {'virtual-tree-late', 'virtual-tree-window-timeout', 'virtual-tree-keys-timeout',
                             'virtual-tree-description-timeout', 'qwerty-layout-timeout', 'virtual-tree-busy-timeout',
                             'virtual-tree-unstable', 'observer-deadline', 'initial-ime-ready-timeout'}:
            counts['failure_kind'] = 'deadline'
        else: counts['failure_kind'] = 'rejected'
        raise
    finally:
        print(json.dumps(dict(scope='system-latin-input-only', evidence='virtual-tree-counts', phase=phase,
                              state=counts)), flush=True)


def _prepare_keyboard(query, deadline, *, family, clock, pause, counts, initial):
    """Observe two fresh whole-keyboard trees; never type or reset a deadline."""
    previous, last_metrics, last_status, reports = None, None, None, 0
    pending = {'window-missing': 'virtual-tree-window-timeout',
               'virtual-keys-missing': 'virtual-tree-keys-timeout',
               'key-description-unsupported': 'virtual-tree-description-timeout',
               'qwerty-incomplete': 'qwerty-layout-timeout',
               'observer-tree-busy': 'virtual-tree-busy-timeout'}
    if initial: pending['observer-ime-preparing'] = 'initial-ime-ready-timeout'
    while clock() < deadline:
        if counts['observations'] >= 512: fail('observer-protocol')
        counts['observations'] += 1
        row = query('keyboard')
        if clock() >= deadline: fail('virtual-tree-late')
        if not isinstance(row, dict) or row.get('request') != 'keyboard': fail('observer-protocol')
        status = row.get('status')
        known = set(pending) | {'tree-ready', 'key-ambiguous', 'key-outside-window', 'key-occluded',
                              'touch-exploration-enabled', 'observer-not-enabled', 'observer-cache-unavailable',
                              'qwerty-ambiguous', 'qwerty-invalid-bounds', 'qwerty-case-unsupported', 'qwerty-key-covered', 'qwerty-window-shape'}
        if not isinstance(status, str) or status not in known: fail('observer-protocol')
        counter = {'window-missing': 'missing_window', 'virtual-keys-missing': 'missing_keys',
                   'key-description-unsupported': 'unsupported_description', 'qwerty-incomplete': 'incomplete_qwerty',
                   'observer-tree-busy': 'busy', 'observer-ime-preparing': 'ime_preparing'}.get(status)
        if counter is not None: counts[counter] += 1
        metrics = dict(status=status)
        if family is not None and row.get('ime_family') != family: fail('ime-family-changed')
        if row.get('geometry_mode', 'public-text-entry') == 'gboard-observed-qwerty':
            if row.get('ime_family') != 'gboard-package': fail('observer-protocol')
            metrics.update(geometry_mode='gboard-observed-qwerty', ime_family='gboard-package')
            metrics.update(gboard_diagnostics(row))
            for name, maximum in (('recognized_labels', 2048), ('unknown_click_labels', 2048), ('layout_count', 4096)):
                value = row.get(name)
                if type(value) is not int or not 0 <= value <= maximum: fail('observer-protocol')
                metrics[name] = value
            for name, limits in (('row_matches', (10, 9, 7)), ('row_layouts', (9, 9, 9))):
                value = row.get(name)
                if not isinstance(value, list) or len(value) != 3 or any(type(v) is not int or not 0 <= v <= limit for v, limit in zip(value, limits)):
                    fail('observer-protocol')
                metrics[name] = value
            for name, allowed in (('space_kind', {'unknown', 'space-token', 'english-us-token'}),
                                  ('letter_case', {'unknown', 'lower', 'upper', 'mixed'})):
                if not isinstance(row.get(name), str) or row[name] not in allowed: fail('observer-protocol')
                metrics[name] = row[name]
        elif row.get('geometry_mode', 'public-text-entry') != 'public-text-entry': fail('observer-protocol')
        for name in ('accessibility_enabled', 'include_unimportant', 'interactive_windows'):
            if type(row.get(name)) is not bool: fail('observer-protocol')
            metrics[name] = row[name]
        for name, maximum in (('nodes', 2048), ('virtual_keys', 256), ('generic_views', 2048), ('buttons', 2048),
                              ('literal_class_keys', 256), ('text_entry_keys', 256), ('text_entry_without_click', 256),
                              ('non_entry_click_actions', 2048), ('clickable_without_action', 2048)):
            if type(row.get(name)) is not int or not 0 <= row[name] <= maximum: fail('observer-protocol')
            metrics[name] = row[name]
        if metrics['virtual_keys'] + metrics['text_entry_without_click'] != metrics['text_entry_keys']:
            fail('observer-protocol')
        if metrics != last_metrics and reports < 8:
            print(json.dumps(dict(scope='system-latin-input-only', evidence='virtual-tree', state=metrics)), flush=True)
            reports += 1
        last_metrics, last_status = metrics, status
        if not all(metrics[name] for name in ('accessibility_enabled', 'include_unimportant', 'interactive_windows')):
            fail('observer-not-enabled')
        if status == 'tree-ready':
            signature = tree_signature(row)
            if previous == signature:
                counts['stable'] = True
                return signature
            previous = signature
        elif status in pending:
            previous = None
        else: fail(status)
        pause(.05)
    fail(pending.get(last_status, 'virtual-tree-unstable'))


@contextmanager
def continuous_automation(adb, serial, keyboard, deadline):
    if time.monotonic() >= deadline: fail('observer-deadline')
    adb('shell', 'run-as', PACKAGE, 'mkdir', '-p', 'files')
    process = subprocess.Popen(['adb', '-s', serial, 'shell', 'am', 'instrument', '-w',
                                '-e', 'keyboard', keyboard.split('/')[0], '-e', 'budget', str(max(0, int((deadline - time.monotonic()) * 1000))),
                                PACKAGE + '/.SystemImeAutomation'],
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    last_sequence = -1
    def read(request):
        nonlocal last_sequence
        while time.monotonic() < deadline:
            # A validated startup sequence proves this observer's report exists.
            # Java replaces it atomically, so read a fresh report on every poll
            # without an extra ADB process just to recheck the same filename.
            # A missing/unreadable established report remains an ADB failure.
            if last_sequence >= 0 or 'ime-automation.json' in adb('shell', 'run-as', PACKAGE, 'ls', 'files').splitlines():
                row = json.loads(adb('shell', 'run-as', PACKAGE, 'cat', AUTOMATION_REPORT))
                status = row.get('status')
                if status in ('observer-connect-failed', 'observer-configure-failed', 'observer-query-failed'): fail(status)
                sequence = row.get('sequence')
                if type(sequence) is not int or not 0 <= sequence <= 512: fail('observer-protocol')
                if time.monotonic() >= deadline: fail('observer-deadline')
                if row.get('request') == request and sequence > last_sequence:
                    last_sequence = sequence
                    return row
            if process.poll() is not None: fail('observer-exited')
            time.sleep(.05)
        fail('observer-deadline')
    def query(request):
        if request not in ('editor', 'a', 'b', 'space', 'editor-readonly', 'keyboard'): fail('observer-protocol')
        if time.monotonic() >= deadline: fail('observer-deadline')
        adb('shell', 'run-as', PACKAGE, 'touch', 'files/ime-request-' + request)
        return read(request)
    try:
        row = read('startup')
        if row.get('status') != 'ready': fail('observer-protocol')
        yield query
    finally:
        # This connection and package are owned by the gate. Never touch a
        # pre-existing package or leave an automation service alive on failure.
        try: adb('shell', 'run-as', PACKAGE, 'touch', 'files/ime-request-stop')
        except (EvidenceFailure, subprocess.TimeoutExpired, OSError): pass
        try: process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            process.terminate()
            try: process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def require_activity_focus(window):
    if not any('mCurrentFocus=' in line and PACKAGE in line and 'SystemImeActivity' in line for line in window.splitlines()):
        fail('activity-focus')


def initial_context(adb):
    """Same three ordered post-tree reads, one fixed shell transport startup."""
    markers=('KHOR_IME_WINDOW_V1','KHOR_IME_STATE_V1','KHOR_IME_METHOD_V1','KHOR_IME_END_V1')
    def checked(command, phase):
        return (command + " || { status=$?; printf '\\nKHOR_IME_FAILURE_V1:" + phase
                + ":%s\\n' \"$status\" >&2; exit \"$status\"; }; ")
    command=("set -eu; printf '%s\\n' '"+markers[0]+"'; " + checked('dumpsys window','window') +
             "printf '\\n%s\\n' '"+markers[1]+"'; " + checked('run-as '+PACKAGE+' cat files/system-ime.json','state') +
             "printf '\\n%s\\n' '"+markers[2]+"'; " + checked('dumpsys input_method','method') +
             "printf '\\n%s\\n' '"+markers[3]+"'")
    raw=adb('shell',command)
    if not isinstance(raw,str):fail('initial-context-protocol')
    lines=raw.splitlines()
    if not lines or lines[0]!=markers[0] or lines[-1]!=markers[-1]:fail('initial-context-protocol')
    if any(lines.count(marker)!=1 for marker in markers):fail('initial-context-protocol')
    positions=[lines.index(marker) for marker in markers]
    if positions!=sorted(positions):fail('initial-context-protocol')
    parts=['\n'.join(lines[start+1:end]).strip('\n') for start,end in zip(positions,positions[1:])]
    if any(not part for part in parts):fail('initial-context-protocol')
    try:row=json.loads(parts[1])
    except (ValueError,TypeError):fail('initial-context-protocol')
    if not isinstance(row,dict):fail('initial-context-protocol')
    return parts[0],row,parts[2]


def initial_change_summary(before, after, *, object_changed=False):
    """Bounded diagnostics only; never changes an acceptance decision."""
    before=before if isinstance(before,dict) else {}
    after=after if isinstance(after,dict) else {}
    def changed(keys):
        if any(type(before.get(key)) is not int or type(after.get(key)) is not int for key in keys):
            return 'unobserved'
        return any(before[key]!=after[key] for key in keys)
    visible=(before['ime_visible']!=after['ime_visible'] if type(before.get('ime_visible')) is bool
             and type(after.get('ime_visible')) is bool else 'unobserved')
    return dict(input_object_changed=object_changed is True,
                lifecycle_changed=changed(('resume','pause','stop')),
                authorization_scope_reset=changed(('authorize_reset_calls','hold_reset_calls','clear_reset_calls','sink_reset_calls')),
                visibility_changed=visible)


def initial_keyboard_observation(adb, focused, snapshot, observer, keyboard, connection, *, context=None, deadline=None, baseline=None):
    """Before any key only: align the real tree with the already pinned connection.

    Pending samples never count as stable trees. No tap, editor restart, new
    connection, retry after input, or deadline exists in this read-only barrier.
    """
    started=time.monotonic() if context is not None else None
    tree = observer('keyboard')
    tree_finished=time.monotonic() if context is not None else None
    row, focus_verified, pending = None, False, False
    ownership = dict(verified=False, status='unobserved')
    rejected = True
    object_changed = False
    try:
        if context is None:
            focused()
            row = snapshot()
            method = None
        else:
            window,row,method=context()
            require_activity_focus(window)
        focus_verified = True
        if (row.get('stage') != 'tap-editor'
                or any(row.get(key) is not True for key in ('focused', 'ime_active', 'accepting'))
                or row.get('readonly') is not False or type(row.get('ime_visible')) is not bool
                or any(type(row.get(key)) is not int or row[key] != expected
                       for key, expected in (('bytes', 0), ('events', 0), ('resume', 1), ('pause', 0), ('stop', 0)))):
            fail('ime-connection-changed')
        if context is None:method = adb('shell', 'dumpsys', 'input_method')
        # Never let an unbound IME conceal a replaced/missing served connection.
        if connection is None or connection.original is None: fail('input-connection-unconfirmed')
        connection.check(method)
        owner_ready = require_ime_owner(method, keyboard, preparing=True)
        ownership = dict(verified=owner_ready, status='confirmed' if owner_ready else 'ime-binding-unconfirmed')
        pending = not owner_ready or not row['ime_visible']
        if pending:
            if not isinstance(tree, dict): fail('observer-protocol')
            # Unsafe/ambiguous/covered trees retain their exact fatal status.
            if tree.get('status') in ('tree-ready', 'window-missing', 'virtual-keys-missing',
                    'key-description-unsupported', 'qwerty-incomplete', 'observer-tree-busy'):
                tree = dict(tree, status='observer-ime-preparing')
        rejected = False
        return tree
    except EvidenceFailure as error:
        object_changed = error.label == 'input-connection-changed'
        if error.label in ('ime-user-unconfirmed', 'ime-binding-unconfirmed', 'ime-binding-ambiguous',
                           'ime-ownership', 'input-connection-unconfirmed', 'input-connection-changed'):
            ownership = dict(verified=False, status=error.label)
        raise
    finally:
        if context is not None:
            now=time.monotonic()
            print(json.dumps(dict(scope='system-latin-input-only',evidence='initial-observation-timing',
                tree_ms=round((tree_finished-started)*1000,3),post_tree_ms=round((now-tree_finished)*1000,3),
                remaining_ms=round(max(0,deadline-now)*1000,3) if deadline is not None else None,
                deadline_exhausted=now>=deadline if deadline is not None else None,
                changes_since_focus_ready=initial_change_summary(baseline,row,object_changed=object_changed))),flush=True)
        report_evidence('initial-ime-rejected' if rejected else 'initial-ime-preparing' if pending else 'initial-ime-confirmed', row,
                        focus_verified=focus_verified, ownership=ownership)



def check_key_connection(adb, focused, live, snapshot, keyboard, label, connection, *, emit):
    focus_error, owner_error, row = None, None, None
    focus_verified = False
    ownership = {'verified': False, 'status': 'unobserved'}
    try:
        try:
            focused()
            focus_verified = True
        except EvidenceFailure as error: focus_error = error
        row = snapshot()
        try:
            method = adb('shell', 'dumpsys', 'input_method')
            require_ime_owner(method, keyboard)
            if connection is not None: connection.check(method)
            ownership = {'verified': True, 'status': 'confirmed'}
        except EvidenceFailure as error:
            owner_error = error
            ownership = {'verified': False, 'status': error.label}
        except (subprocess.TimeoutExpired, OSError) as error:
            ownership = {'verified': False, 'status': 'command-timeout' if isinstance(error, subprocess.TimeoutExpired) else 'adb-launch'}
            raise
    finally:
        # Emit the failing current state too, not merely the preceding key's.
        # All these operations are read-only; no failed condition reaches tap.
        if emit or focus_error is not None or owner_error is not None or row is None or not live(row):
            report_evidence('pre-touch-' + label, row, focus_verified=focus_verified, ownership=ownership)
    if focus_error is not None: raise focus_error
    if not live(row): fail('ime-connection-changed')
    if owner_error is not None: raise owner_error



def tap_ime_key(adb, focused, live, snapshot, target, keyboard, label, connection=None, geometry=None, *, deadline=None, family=None):
    if callable(target) and family == 'gboard-package' and deadline is not None:
        fetch, latest = target, [None]
        def whole_tree(_):
            row = fetch()
            # Even a missing tree must not hide an owner/focus/connection change.
            check_key_connection(adb, focused, live, snapshot, keyboard, label, connection, emit=False)
            if not isinstance(row, dict) or row.get('request') != label: fail('observer-protocol')
            latest[0] = row
            if row.get('status') == 'key-ready':
                geometry_proof(row)  # All 26 letters and the space, never a cached target.
                keys = [row['layout'][0], row['layout'][1], row['layout'][26]]
                return dict(row, request='keyboard', status='tree-ready', keys=keys)
            return dict(row, request='keyboard')
        prepare_keyboard(whole_tree, deadline, family=family, clock=time.monotonic, pause=time.sleep, phase=label)
        target = latest[0]
    else:
        target = target() if callable(target) else target
    if deadline is not None and time.monotonic() >= deadline: fail('observer-deadline')
    x, y = automation_target(target, label)
    if geometry is not None: geometry.check(target)
    # No touch is retried. Recheck after the last complete observation and
    # immediately before this key's one real touchscreen action.
    check_key_connection(adb, focused, live, snapshot, keyboard, label, connection, emit=True)
    if deadline is not None and time.monotonic() >= deadline: fail('observer-deadline')
    adb('shell', 'input', 'touchscreen', 'tap', str(x), str(y))


ACTIVITY_FAILURES = {'authority', 'extra-input', 'wrong-input', 'attach', 'recreated', 'missing-stop', 'readonly'}
ACTIVITY_STAGES = {'starting', 'tap-editor', 'committed', 'paused', 'stopped', 'returned-readonly'}


def evidence_summary(row):
    """Only the owned Activity's fixed phases, bounded counters and booleans."""
    row = row if isinstance(row, dict) else {}
    stage = row.get('stage')
    known = ACTIVITY_STAGES | {'FAIL-' + label for label in ACTIVITY_FAILURES}
    result = {'stage': stage if isinstance(stage, str) and stage in known else 'unknown'}
    for key in ('focused', 'ime_active', 'accepting', 'ime_visible', 'readonly'):
        result[key] = row[key] if type(row.get(key)) is bool else 'unknown'
    for key, maximum in (('bytes', 3), ('events', 16), ('resume', 4), ('pause', 4), ('stop', 4),
                         ('composing_calls', 10000), ('commit_calls', 10000),
                         ('finish_calls', 10000), ('key_calls', 10000),
                         *[(name,10000) for name in ('commit_retired_calls','commit_invalid_calls',
                           'submit_context_calls','empty_calls','native_rejected_calls','sink_rejected_calls',
                           'accepted_calls','editor_created_calls','editor_retired_calls','close_calls',
                           'authorize_reset_calls','hold_reset_calls','clear_reset_calls','sink_reset_calls')]):
        if key.endswith('_calls') and key not in row: continue
        value = row.get(key)
        result[key] = value if type(value) is int and 0 <= value <= maximum else 'out-of-range'
    return result


def report_evidence(point, row, *, focus_verified=None, ownership=None):
    allowed = {'after-a', 'after-b', 'after-space', 'exact-timeout', 'activity-failed',
               'initial-ime-preparing', 'initial-ime-rejected', 'initial-ime-confirmed', 'initial-focus-ready'}
    allowed |= {prefix + key for prefix in ('before-windows-', 'pre-touch-') for key in ('a', 'b', 'space')}
    report = dict(scope='system-latin-input-only', evidence=point if point in allowed else 'unknown',
                  state=evidence_summary(row))
    if type(focus_verified) is bool: report['host_focus_verified'] = focus_verified
    if isinstance(ownership, dict):
        statuses = {'unobserved', 'confirmed', 'ime-user-unconfirmed', 'ime-binding-unconfirmed',
                    'ime-binding-ambiguous', 'ime-ownership', 'input-connection-unconfirmed', 'input-connection-changed',
                    'adb-command', 'adb-permission', 'command-timeout', 'adb-launch'}
        status = ownership.get('status')
        report['ownership'] = dict(verified=ownership.get('verified') is True and status == 'confirmed',
                                   status=status if isinstance(status, str) and status in statuses else 'unobserved')
    print(json.dumps(report), flush=True)


def exact_failure(row):
    safe = evidence_summary(row)
    if safe['stage'] == 'unknown' or any(value in ('unknown', 'out-of-range') for key, value in safe.items() if key != 'stage'):
        return 'exact-evidence-inconsistent'
    if not all(safe[key] for key in ('focused', 'ime_active', 'accepting', 'ime_visible')):
        return 'exact-connection-changed'
    if safe['bytes'] == 0 and safe['events'] == 0:
        return 'exact-no-submission'
    if safe['bytes'] in (1, 2) and safe['events'] > 0:
        return 'exact-partial-submission'
    if safe['bytes'] == 3 and safe['events'] > 0:
        return 'exact-late-submission' if safe['stage'] == 'committed' else 'exact-stage-not-committed'
    return 'exact-evidence-inconsistent'


def require_activity_report(row):
    stage = row.get('stage', '') if isinstance(row, dict) else ''
    if not isinstance(stage, str): fail('activity-report-malformed')
    if stage.startswith('FAIL-'):
        report_evidence('activity-failed', row)
        fail('activity-' + stage[5:] if stage[5:] in ACTIVITY_FAILURES else 'activity-rejected')


def wait_state(snapshot, predicate, seconds=15, failure='stage-evidence-timeout', *, clock=time.monotonic, pause=time.sleep):
    end = clock() + seconds
    row = None
    while clock() < end:
        try:
            row = snapshot()
        except EvidenceFailure as error:
            if error.label != 'adb-command': raise
            pause(.1); continue
        except ValueError:
            fail('activity-report-malformed')
        require_activity_report(row)
        # Blocking run-as/ADB and predicate work share the original deadline.
        # Even exact bytes observed after it cannot make the gate green.
        if clock() >= end: break
        if predicate(row):
            if clock() >= end: break
            return row
        pause(.1)
    if failure == 'exact-commit-timeout':
        report_evidence('exact-timeout', row)
        fail(exact_failure(row))
    if failure == 'focus-ime-connection-timeout' and isinstance(row, dict):
        fail('activity-focus-timeout' if not row['focused'] else 'ime-not-active' if not row['ime_active']
             else 'connection-not-accepting' if not row['accepting'] else 'ime-not-visible')
    fail(failure)


def main():
    deadline = time.monotonic() + 120  # Same single outer two-minute gate; never reset.
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serial', required=True)
    parser.add_argument('--apk', required=True, type=Path)
    args = parser.parse_args()
    emulator_only(args.serial)
    try: require_hosted()
    except (RuntimeError, ValueError, OSError, KeyError): fail('hosted-policy')
    if not args.apk.is_file(): fail('owned-apk-missing')
    from host_health import from_environment
    health=from_environment()
    mark('emulator-identity')
    def adb(*values):
        return adb_command(args.serial, values, on_failure=health.failure if health is not None else None)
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
    family = ('gboard-package' if keyboard_package == 'com.google.android.inputmethod.latin' else
              'aosp-latin-package' if keyboard_package == 'com.android.inputmethod.latin' else 'other-preinstalled')
    print(json.dumps(dict(scope='system-latin-input-only', evidence='ime-family', family=family,
                          gboard=family == 'gboard-package', aosp_latin=family == 'aosp-latin-package',
                          preinstalled=True)), flush=True)
    def snapshot(): return json.loads(adb('shell', 'run-as', PACKAGE, 'cat', 'files/system-ime.json'))
    def wait(predicate, seconds=15, failure='stage-evidence-timeout'):
        return wait_state(snapshot, predicate, seconds, failure)
    def focused():
        window = adb('shell', 'dumpsys', 'window')
        require_activity_focus(window)
    def tap_editor(request='editor'):
        focused()
        def before_touch():
            focused()
            if request=='editor':
                row=snapshot();require_activity_report(row)
                if (row['stage']!='tap-editor' or row['readonly'] is not False
                        or any(row[key]!=value for key,value in (('bytes',0),('events',0),('resume',1),('pause',0),('stop',0)))):
                    fail('ime-connection-changed')
        x, y = prepare_editor(lambda: (before_touch(), observer(request))[1], request, deadline)
        before_touch()
        if time.monotonic()>=deadline:fail('editor-readiness-timeout')
        adb('shell', 'input', 'touchscreen', 'tap', str(x), str(y))
    mark('install-owned-probe')
    with owned_probe(adb, args.apk):
        adb('shell', 'am', 'force-stop', PACKAGE)
        mark('observer-connect')
        with continuous_automation(adb, args.serial, keyboard, deadline) as observer:
            adb('shell', 'am', 'start', '-W', '-n', ACTIVITY)
            mark('focus-and-ime')
            wait(lambda r: r['stage'] == 'tap-editor')
            tap_editor()
            focus_until = min(deadline, time.monotonic() + 15)
            live = lambda r: r['focused'] and r['ime_active'] and r['accepting'] and r['ime_visible']
            focus_ready=wait(live, seconds=max(0, focus_until - time.monotonic()), failure='focus-ime-connection-timeout')
            report_evidence('initial-focus-ready',focus_ready)
            before_separator = None
            connection = InputConnectionGuard()
            method = adb('shell', 'dumpsys', 'input_method')
            require_ime_owner(method, keyboard)
            connection.check(method)
            mark('keyboard-tree-ready')
            def initial_tree(request):
                if request != 'keyboard': fail('observer-protocol')
                return initial_keyboard_observation(adb, focused, snapshot, observer, keyboard, connection,
                    context=lambda:initial_context(adb),deadline=focus_until,baseline=focus_ready)
            prepared = prepare_keyboard(initial_tree, focus_until, family=family)
            geometry = KeyboardGeometryGuard(prepared)
            for key in ('a', 'b', 'space'):
                mark('tap-' + key)
                require_activity_report(snapshot())
                focused()
                before_windows = wait(live, failure='focus-ime-connection-timeout')
                method = adb('shell', 'dumpsys', 'input_method')
                require_ime_owner(method, keyboard)
                connection.check(method)
                report_evidence('before-windows-' + key, before_windows, focus_verified=True,
                                ownership={'verified': True, 'status': 'confirmed'})
                if key == 'space': before_separator = snapshot()['bytes']
                tap_ime_key(adb, focused, live, snapshot, lambda: observer(key), keyboard, key, connection, geometry,
                            deadline=deadline, family=family)
                after = snapshot()
                report_evidence('after-' + key, after)
                require_activity_report(after)
            mark('exact-submission')
            committed = wait(lambda r: r['stage'] == 'committed' and r['bytes'] == 3 and r['events'] > 0, failure='exact-commit-timeout')
            connection.check(adb('shell', 'dumpsys', 'input_method'))
            mark('home-stop')
            adb('shell', 'input', 'keyevent', 'KEYCODE_HOME')
            wait(lambda r: r['stage'] == 'stopped' and r['pause'] >= 1 and r['stop'] >= 1, failure='actual-stop-timeout')
            mark('readonly-return')
            adb('shell', 'am', 'start', '-W', '-f', '0x10200000', '-n', ACTIVITY)
            wait(lambda r: r['stage'] == 'returned-readonly' and r['resume'] == 2 and r['readonly'] and r['focused'] and not r['ime_visible'] and not r['accepting'], failure='readonly-return-timeout')
            tap_editor('editor-readonly')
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
