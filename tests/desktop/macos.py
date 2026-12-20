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
node=None;reports=[];outcomes=[];stopped=set();signalled=set()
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
def gui_command(pid):
    # -ww is essential: the ownership argument can be beyond the normal display width.
    process=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=5)
    if process.returncode==1 and not process.stdout.strip():return None
    process.check_returncode()
    fields=process.stdout.strip().split(None,1)
    if not fields:return None
    if fields[0].startswith('Z'):return None
    if len(fields)!=2:raise RuntimeError('cannot confirm test GUI process identity')
    return fields[1]
def stop_gui(path):
    if path in stopped:return
    pid=json.loads(path.read_text())['pid']
    if not isinstance(pid,int) or pid<=1:raise RuntimeError('invalid test GUI process identity')
    deadline=time.monotonic()+10
    while True:
        command=gui_command(pid)
        if command is None:
            stopped.add(path);return
        if str(path) not in command:raise RuntimeError('refusing to signal an unrelated process')
        if path not in signalled:
            try:os.kill(pid,signal.SIGTERM)
            except ProcessLookupError:
                stopped.add(path);return
            signalled.add(path)
        if time.monotonic()>deadline:raise TimeoutError('test GUI did not exit after SIGTERM')
        time.sleep(.1)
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
    painted=wait_report(report,lambda data:data.get('image_ready') is True and (data.get('glyph_pixels') or 0)>200)
    assert painted['result']==state['result']
    outcomes.append({'appearance':appearance,'native_window':owned,'task_result':state['result']})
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
    result={'cases':['native_light_and_dark_owned_windows','real_node_and_workbench_task','refresh_failure_keeps_active_page','node_restart_keeps_active_page','long_chinese_filename_and_narrow_window','thirty_real_tasks_scroll_without_losing_active_task'],'windows':outcomes}
finally:
    cleanup_errors=[]
    try:
        for path in reports:
            try:stop_gui(path)
            except Exception as error:cleanup_errors.append(f'{path.name}: {type(error).__name__}: {error}')
    finally:
        # Even an unexpected GUI exception must never skip owned Node cleanup.
        try:
            if node is not None:
                if node.poll() is None:
                    try:node.terminate()
                    except ProcessLookupError:pass
                try:node.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    node.kill();node.wait(timeout=5)
        except Exception as error:cleanup_errors.append(f'owned Node: {type(error).__name__}: {error}')
    if cleanup_errors:raise RuntimeError('test cleanup failed: '+'; '.join(cleanup_errors))
# Publish success only after every owned process has been reaped or confirmed exited.
for outcome in outcomes:
    decoded=subprocess.run([binaries/'khor-desktop','--verify-image',root/f"{outcome['appearance']}.png"],check=True,capture_output=True,text=True,timeout=15)
    dimensions=json.loads(decoded.stdout)
    assert dimensions['width']>0 and dimensions['height']>0
    outcome['capture']=True
    outcome['image_dimensions']=dimensions
result['passed']=True
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
