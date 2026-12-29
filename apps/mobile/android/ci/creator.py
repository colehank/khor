"""Independent ordinary Android creator/offline Run UI gate on the owned API36 AVD."""
import argparse
import json
import os
from pathlib import Path
import re
import sys
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from hosted import require_hosted
from workbench import PACKAGE, adb, enter, keyboard_visible, launch, press, snapshot, tap, visible
from remote import devices, run
from detached import check_reader, resources

STAGE = 'initial'


def mark(stage):
    global STAGE
    STAGE = stage
    print(json.dumps(dict(scope='android-original-creator', stage=stage)), flush=True)


def note_value(rows, label):
    positions = [index for index, row in enumerate(rows) if row.get('text') == label
                 and row.get('class') == 'android.widget.TextView']
    if len(positions) != 1 or positions[0] + 1 >= len(rows):
        raise RuntimeError('original metadata label was not unique')
    row = rows[positions[0] + 1]
    if row.get('class') != 'android.widget.TextView' or not row.get('text'):
        raise RuntimeError('original metadata value missing')
    return row['text']


def original_task(rows, node):
    task = dict(node=node, store=note_value(rows, '任务库 ID'), task=note_value(rows, '任务 ID'))
    if not all(re.fullmatch(r'[A-Za-z0-9_-]{1,128}', task[key]) for key in ('store', 'task')):
        raise RuntimeError('original Task locator malformed')
    return task


def restored(rows, task, run):
    if original_task(rows, task['node']) != task or note_value(rows, '原执行记录') != run['id']:
        raise RuntimeError('restored Task or Run substituted')
    texts = {row.get('text') for row in rows}
    if ('原操作 ' + run['operation'] not in texts or '版本 2 · 已完成' not in texts
            or '查看原任务成果' not in texts or '打开终端' in texts
            or '绑定当前终端' in texts or '选择执行出口' in texts
            or any(row.get('content-desc') == '终端' for row in rows)):
        raise RuntimeError('restored original phase or read-only boundary incorrect')


def main(binary, apk, root):
    require_hosted()
    if os.environ.get('ANDROID_SERIAL') != 'emulator-5554':
        raise RuntimeError('isolated emulator required')
    if (adb('emu', 'avd', 'name').splitlines()[0] != 'KhorIsolated'
            or adb('shell', 'getconf', 'PAGE_SIZE') != '16384'
            or adb('shell', 'getprop', 'ro.build.version.sdk') != '36'):
        raise RuntimeError('owned API36 16KiB AVD required')
    if PACKAGE in adb('shell', 'pm', 'list', 'packages', PACKAGE):
        raise RuntimeError('test package already exists')
    root.mkdir(mode=0o700)  # Exclusive evidence root; never adopt an old run.
    deadline = time.monotonic() + 180
    def budget():
        if time.monotonic() >= deadline: raise TimeoutError('original creator UI budget exhausted')
    def step(stage, action):
        budget(); mark(stage)
        result = action()
        budget()
        return result
    outcome = None
    try:
        adb('install', '-t', str(apk))
        with devices(binary, root, tasks=True) as fixture:
            launch_info, lab, session, _, source, _ = fixture
            original = launch_info['selection']
            home, peer, task_cli = source.parent / 'b', binary / 'khor-peer', binary / 'khor-task'
            host, port = original['hint'].rsplit(':', 1)
            if host != '127.0.0.1': raise RuntimeError('synthetic host must be loopback')
            local = re.search(r'src (10\.0\.2\.\d+)', adb('shell', 'ip', 'route', 'get', '10.0.2.2'))
            if not local: raise RuntimeError('isolated emulator interface unconfirmed')
            step('launch', launch)
            step('create-identity', lambda: press('创建设备身份'))
            actor = visible(lambda row: re.fullmatch('[a-f0-9]{64}', row['text']))[0]['text']
            if actor in (original['actor'], original['node']): raise RuntimeError('creator identity not independent')
            run(peer, 'pair', home, actor)
            step('pair-address', lambda: press('添加执行设备'))
            step('direct-route', lambda: press('直连'))
            step('pair-locator', lambda: enter('creator-direct', [('执行设备 ID', original['node']),
                ('本机地址', local[1] + ':0'), ('对端地址', '10.0.2.2:' + port)]))
            step('confirm-pair', lambda: press('确认配对'))
            visible(lambda row: row['text'] == '移除配对')
            run(peer, 'grant-terminal', home, lab.root, actor, session['id'], 'write')
            step('resources', lambda: press('终端和文件'))
            step('select-original-session', lambda: press('控制  ' + session['id']))
            step('tasks', lambda: press('查看任务'))
            step('new-task', lambda: press('新建任务'))
            step('submit-original', lambda: enter('creator-goal', [('目标', 'android-creator-test')]))
            visible(lambda row: row['text'] == '复制任务引用')
            task = original_task(snapshot(), original['node'])
            step('bind-original', lambda: press('绑定当前终端'))
            step('confirm-bind', lambda: press('绑定'))
            visible(lambda row: row['text'] == '打开终端')
            selected = dict(original, actor=actor)
            with resources(binary, source, selected) as (choice, entered, release, calls, reader, viewer):
                step('execution-choices', lambda: press('选择执行出口'))
                step('select-real-route', lambda: press(choice['resource'] + ' → ' + choice['exit']['resource']))
                field = visible(lambda row: row['class'] == 'android.widget.EditText'
                                and row['content-desc'] == 'HTTP 路径')[0]
                step('path-focus', lambda: tap(field))
                visible(lambda row: row['content-desc'] == 'HTTP 路径' and row['focused'] == 'true')
                adb('shell', 'input', 'keycombination', 'KEYCODE_CTRL_LEFT', 'KEYCODE_A')
                adb('shell', 'input', 'text', '/detached')
                visible(lambda row: row['content-desc'] == 'HTTP 路径' and row['text'] == '/detached')
                if keyboard_visible(): adb('shell', 'input', 'keyevent', 'KEYCODE_BACK')
                step('path-consent', lambda: press('继续'))
                step('single-original-start', lambda: press('创建版本并执行'))
                if not entered.wait(5): raise RuntimeError('original GET did not enter')
                step('offline', lambda: adb('shell', 'am', 'force-stop', PACKAGE))
                def admin(action):
                    path = source.parent / (uuid4().hex + '.json')
                    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
                    with os.fdopen(fd, 'w') as output: json.dump(action, output)
                    reply = run(task_cli, 'admin', home, path)
                    if reply.get('state') != 'confirmed': raise RuntimeError('owner observation was not confirmed')
                    return reply['value']
                progress = admin(dict(op='inspect', task=task))
                current = progress['latest_run']
                if progress['revision'] != 2 or current['phase'] != 'working' or current['artifacts']:
                    raise RuntimeError('offline original Run was not independently working')
                accepted = dict(task=task, run=current['id'], attempt=dict(operation=int(current['operation'])),
                    binding=dict(task=task, node=selected['node'], session=selected['session'],
                                 generation=selected['generation'], revision=1))
                completed = {}
                def observe(action, reference, run_value, artifact):
                    if reference != task or run_value['id'] != current['id']:
                        raise RuntimeError('offline reader substituted original Run')
                    completed.update(run=run_value, artifact=artifact)
                check_reader(binary, source, selected, accepted, reader, viewer, release, completed_probe=observe)
                run(peer, 'revoke-terminal', home, actor, session['id'])
                step('reconnect-original-identity', launch)
                step('select-original-peer', lambda: press(selected['node']))
                step('restore-dial-hint', lambda: press('填写连接地址'))
                step('restore-direct', lambda: press('直连'))
                step('restore-locator', lambda: enter('creator-reconnect', [
                    ('本机地址', local[1] + ':0'), ('对端地址', '10.0.2.2:' + port)]))
                step('historical-requests', lambda: press('原任务进度'))
                step('original-request-only', lambda: press('android-creator-test'))
                visible(lambda row: row['text'] == '查看原任务成果')
                restored(snapshot(), task, completed['run'])
                step('original-artifacts', lambda: press('查看原任务成果'))
                visible(lambda row: row['text'] == 'HTTP 响应')
                texts = [row['text'] for row in snapshot()]
                reference = completed['artifact']['reference']
                if not any(reference['artifact'] in text and reference['version'] in text for text in texts):
                    raise RuntimeError('original artifact version absent from UI')
                if '尚无可准备的目标' not in texts or any(text == '确认准备' for text in texts):
                    raise RuntimeError('ordinary UI fabricated publication capability')
                latest = admin(dict(op='inspect', task=task))
                if (latest['latest_run'] != completed['run'] or calls != ['/detached']
                        or lab.call({'History': {'session': session['id']}})['session']['shell_pid'] != session['shell_pid']):
                    raise RuntimeError('original Task/Run/shell or GET count changed')
                budget()
                outcome = dict(scope='android-original-creator', api=36, page_size=16384,
                    physical_phone=False, ordinary_ui=True, creator_identity_independent=True,
                    task_created=True, gets=1, offline_reader_real_payload=True,
                    terminal_revoked=True, original_run_recovered=True, original_artifact_version=True,
                    original_shell_retained=True, publication_target_available=False, publication_dispatched=False)
    finally:
        failing = sys.exc_info()[0] is not None
        try: adb('uninstall', PACKAGE)
        except Exception:
            if not failing: raise
    budget()
    if outcome is None: raise RuntimeError('original creator verdict missing')
    (root / 'outcome.json').write_text(json.dumps(outcome) + '\n')
    print(json.dumps(outcome))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bins', type=Path, required=True)
    parser.add_argument('--apk', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True)
    args = parser.parse_args()
    try:
        main(args.bins.resolve(), args.apk.resolve(), args.root)
    except Exception as error:
        print(json.dumps(dict(scope='android-original-creator', passed=False, stage=STAGE,
                              category=type(error).__name__)), flush=True)
        raise SystemExit(1) from None
