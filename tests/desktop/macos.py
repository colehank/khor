#!/usr/bin/env python3
"""Real GPUI windows, owned Node, and real selected text; never captures a display."""
import json, os, plistlib, signal, subprocess, sys, time
from pathlib import Path
if not __debug__: raise RuntimeError('run without Python -O')
binaries, root, helper = map(lambda value: Path(value).resolve(), sys.argv[1:4])
root.mkdir(mode=0o700);os.umask(0o077)
home=root/'home';home.mkdir(mode=0o700)
runtime=root/'runtime'
fixture=root/(('中文任务名称'*13)+'.txt');fixture.write_text('Khor\n中文')
fixtures=[]
for index in range(1,30):
    path=root/f'任务{index:02}.txt';path.write_text('Khor\n中文');fixtures.append(path)
fixtures.append(fixture)
bundle=root/'KhorRebuildP41Lab.app'; executable=bundle/'Contents/MacOS/khor-desktop'
executable.parent.mkdir(parents=True);executable.symlink_to(binaries/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.p41.lab','CFBundleName':'Khor Rebuild Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
node=None;reports=[];outcomes=[]
def start_node():
    log=(root/'node.log').open('ab')
    process=subprocess.Popen([binaries/'khor-node','serve',runtime,binaries/'khor-session-host'],stdout=log,stderr=log,env={**os.environ,'HOME':str(home)})
    log.close();return process
def wait_report(path,predicate,within=25):
    deadline=time.monotonic()+within
    while time.monotonic()<deadline:
        try:
            report=json.loads(path.read_text())
            if predicate(report):return report
        except (OSError,ValueError,KeyError):pass
        time.sleep(.1)
    raise TimeoutError(f'test window did not reach expected state ({path.name})')
def stop_gui(path):
    try:
        pid=json.loads(path.read_text())['pid']
        command=subprocess.check_output(['ps','-p',str(pid),'-o','command='],text=True)
        if str(path) not in command: raise RuntimeError('refusing to signal an unrelated process')
        os.kill(pid,signal.SIGTERM)
    except (ProcessLookupError,subprocess.CalledProcessError):pass
def launch(appearance):
    report=root/f'{appearance}.json';reports.append(report)
    image=root/f'{appearance}.png'
    command=['open','-n','-o',str(root/f'{appearance}.stdout'),'--stderr',str(root/f'{appearance}.stderr'),'--env',f'HOME={home}',str(bundle),'--args','--node-data',str(runtime),*[part for path in fixtures for part in ('--open-text',str(path))],'--acceptance-report',str(report),'--appearance',appearance,'--acceptance-image',str(image),'--window-size',('640x480' if appearance=='light' else '400x500')]
    subprocess.run(command,check=True,timeout=20)
    state=wait_report(report,lambda data:data.get('connection')=='Online' and data.get('result')=='lines=2 chars=7 bytes=11')
    owned=json.loads(subprocess.check_output([helper,str(state['pid'])],text=True))
    assert owned['window_id']>0 and owned['width']>0 and owned['height']>0
    assert state['node_pid']==node.pid
    scrolled=wait_report(report,lambda data:data.get('task_count')==30 and data.get('scroll_y',0)<0 and data.get('scroll_max_y',0)>0 and data.get('bottom_task_index')==29)
    assert scrolled['active_task']==30
    deadline=time.monotonic()+20
    while time.monotonic()<deadline:
        if image.exists() and image.stat().st_size>8:break
        time.sleep(.1)
    captured=image.exists() and image.read_bytes()[:8]==b'\x89PNG\r\n\x1a\n'
    assert captured, 'own GPUI scene did not produce an image'
    painted=wait_report(report,lambda data:(data.get('glyph_pixels') or 0)>200)
    assert painted['result']==state['result']
    outcomes.append({'appearance':appearance,'native_window':owned,'capture':captured,'task_result':state['result']})
    return report,state
try:
    node=start_node()
    deadline=time.monotonic()+15
    while not (runtime/'node.json').exists():
        if time.monotonic()>deadline:raise TimeoutError('owned Node startup')
        time.sleep(.05)
    light,original=launch('light'); active=original['active_task']
    saved=(runtime/'node.json').read_bytes();(runtime/'node.json').write_text('incomplete refresh')
    unknown=wait_report(light,lambda data:data.get('connection')=='Unknown')
    assert unknown['active_task']==active and unknown['result']==original['result']
    (runtime/'node.json').write_bytes(saved)
    recovered=wait_report(light,lambda data:data.get('connection')=='Online')
    assert recovered['active_task']==active and recovered['node_pid']==node.pid
    node.terminate();node.wait(timeout=10)
    offline=wait_report(light,lambda data:data.get('connection')=='Unknown')
    assert offline['active_task']==active and offline['result']==original['result']
    node=start_node()
    reconnected=wait_report(light,lambda data:data.get('connection')=='Online' and data.get('node_pid')==node.pid)
    assert reconnected['active_task']==active and reconnected['result']==original['result']
    stop_gui(light)
    dark,_=launch('dark');stop_gui(dark)
    result={'passed':True,'cases':['native_light_and_dark_owned_windows','real_node_and_workbench_task','refresh_failure_keeps_active_page','node_restart_keeps_active_page','long_chinese_filename_and_narrow_window','thirty_real_tasks_scroll_without_losing_active_task'],'windows':outcomes}
    (root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
finally:
    for path in reports:
        try:stop_gui(path)
        except (OSError,ValueError):pass
    if node is not None and node.poll() is None:node.terminate();node.wait(timeout=10)
