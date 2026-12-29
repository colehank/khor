#!/usr/bin/env python3
"""Two owned native observers of a real Vim in one existing PTY. No display capture."""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time
from pathlib import Path
if not __debug__:raise RuntimeError('run without Python -O')
bins,root=map(lambda value:Path(value).resolve(),sys.argv[1:3]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;session=None;windows=[];serial=0;original=None;extra_images=[]
minimal={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','LANG':'en_US.UTF-8'}
def exact(stream,count):
    data=b''
    while len(data)<count:
        piece=stream.recv(count-len(data))
        if not piece:raise EOFError('incomplete Runtime reply')
        data+=piece
    return data
def call(endpoint,op):
    payload=json.dumps({'version':1,'cookie':endpoint['cookie'],'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(payload))+payload)
        count=struct.unpack('>I',exact(stream,4))[0]
        if count>2*1024*1024:raise RuntimeError('oversized reply')
        return json.loads(exact(stream,count))
def wait(predicate,within=20):
    deadline=time.monotonic()+within
    while time.monotonic()<deadline:
        try:
            value=predicate()
            if value:return value
        except (OSError,ValueError,EOFError,KeyError,TypeError):pass
        time.sleep(.025)
    raise TimeoutError('owned native terminal grid did not converge')
def node_call(op):return call(json.loads((runtime/'node.json').read_text()),op)
def act(name,**values):return node_call({name:{'session':session['id'],'generation':session['generation'],**values}})
def report(window):return json.loads(window['report'].read_text())
def state(window):return report(window)['active_session']
def command(window,**values):
    global serial
    serial+=1;p=window['commands'].with_suffix('.new');p.write_text(json.dumps({'serial':serial,**values}));p.chmod(0o600);p.replace(window['commands'])
    wait(lambda:report(window)['command_serial']>=serial)
def stop_pid(pid,marker):
    deadline=time.monotonic()+10;signalled=False
    while True:
        ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=5)
        if ps.returncode==1 and not ps.stdout.strip():return
        ps.check_returncode();fields=ps.stdout.strip().split(None,1)
        if fields and fields[0].startswith('Z'):return
        if len(fields)!=2 or marker not in fields[1]:
            if len(fields)==2 and not (fields[1].startswith('(') and fields[1].endswith(')')):
                raise RuntimeError('refusing to signal unrelated process')
            # A process can exit between ps's state and argv reads. Wait for
            # positive exit evidence; never signal an unmatched command line.
            exit_deadline=time.monotonic()+1
            while time.monotonic()<exit_deadline:
                again=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=3)
                if again.returncode==1 and not again.stdout.strip():return
                again.check_returncode()
                observed=again.stdout.strip().split(None,1)
                if observed and observed[0].startswith('Z'):return
                if len(observed)==2 and not (observed[1].startswith('(') and observed[1].endswith(')')):
                    raise RuntimeError('refusing to signal unrelated process')
                time.sleep(.02)
            raise RuntimeError('refusing to signal unrelated process')
        if not signalled:
            try:os.kill(pid,signal.SIGTERM)
            except ProcessLookupError:return
            signalled=True
        if time.monotonic()>deadline:raise TimeoutError('owned process cleanup')
        time.sleep(.05)
bundle=root/'KhorTerminalGridLab.app';executable=bundle/'Contents/MacOS/khor-desktop';executable.parent.mkdir(parents=True);executable.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.grid.lab','CFBundleName':'Khor Terminal Grid Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
try:
    log=(root/'node.log').open('wb');node=subprocess.Popen([bins/'khor-node','serve',runtime,bins/'khor-session-host'],stdout=log,stderr=log,env=minimal);log.close()
    wait(lambda:(runtime/'node.json').exists() and node_call('Ping')['ok'])
    fixture=root/'controlled.rs';fixture.write_text('fn main() {\n    println!("中文 组合 é");\n}\n')
    created=node_call({'Create':{'request':'one-real-grid-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}});assert created['ok'];session=created['value']
    record=runtime/'sessions'/session['id']/'session.json';original=record.read_bytes()
    offer=act('WriteOffer')['value']['offer']
    reply=act('InputOffered',request=str(offer['sequence']),offer=offer['nonce'],intent='launch-controlled-real-vim',bytes=list(b"/usr/bin/vi -u NONE -i NONE -n -c 'set number' -c 'syntax on' controlled.rs\n"));assert reply['ok']
    wait(lambda:act('ReceiptOffered',request=str(offer['sequence']),intent='launch-controlled-real-vim')['value']['receipt']['state']=='delivered')
    for name,size in [('wide','820x600'),('narrow','400x500')]:
        window={'report':root/f'{name}.json','commands':root/f'{name}-commands.json','image':root/f'{name}-grid.png'};windows.append(window)
        subprocess.run(['open','-n','-o',str(root/f'{name}.stdout'),'--stderr',str(root/f'{name}.stderr'),'--env',f'HOME={root/"home"}',str(bundle),'--args','--node-data',str(runtime),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
        wait(lambda:state(window)['stream_confirmed'] and state(window)['output_bytes']>100)
        command(window,grid=True)
        wait(lambda:state(window)['grid_open'] and state(window)['grid']['alternate'] and state(window)['grid']['nonblank']>20 and state(window)['grid']['wide']>0)
        assert state(window)['host_pid']==session['host_pid'] and state(window)['shell_pid']==session['shell_pid']
        command(window,capture_image=str(window['image']))
        wait(lambda:report(window)['image_ready'] and window['image'].exists())
    narrow=windows[1]
    wait(lambda:state(narrow)['grid_scroll_max_y']>0)
    command(narrow,grid_scroll_y=-48)
    wait(lambda:state(narrow)['grid_scroll_y']<-10)
    command(narrow,grid_scroll_x=-48)
    wait(lambda:state(narrow)['grid_scroll_x']<-10)
    scroll_before=state(narrow)['grid_scroll_y'];time.sleep(.6)
    assert abs(state(narrow)['grid_scroll_y']-scroll_before)<2
    info=act('TerminalInfo')['value'];assert not info['held'] and info['geometry']=={'columns':80,'rows':24}
    assert act('WriteOffer')['value']['offer']['sequence']==offer['sequence']+1
    # Only a real Host controller may resize; both existing observer grids follow.
    lease=act('AcquireController',epoch=info['controller_epoch'],controller='fixture-resizer')['value'];proof={'epoch':lease['epoch'],'token':'fixture-resizer'}
    assert act('ResizeTerminal',proof=proof,columns=93,rows=39)['ok']
    for window in windows:wait(lambda window=window:state(window)['grid_dimensions']==[93,39] and state(window)['grid']['wide']>0)
    time.sleep(.6)
    assert abs(state(narrow)['grid_scroll_y']-scroll_before)<2
    # Real PTYs may report one column. Alacritty requires at least two; the
    # window must discard stale native cells, while retaining the readable record.
    assert act('ResizeTerminal',proof=proof,columns=1,rows=1)['ok']
    for window in windows:wait(lambda window=window:state(window)['grid_dimensions']==[1,1] and state(window)['grid'] is None and state(window)['grid_open'])
    unsupported=root/'one-column-unavailable.png';extra_images.append(unsupported)
    command(windows[0],capture_image=str(unsupported));wait(lambda:report(windows[0])['image_ready'] and unsupported.exists())
    for window in windows:assert not state(window)['retired'] and state(window)['output_bytes']>0
    assert act('ResizeTerminal',proof=proof,columns=2,rows=1)['ok']
    for window in windows:wait(lambda window=window:state(window)['grid_dimensions']==[2,1] and state(window)['grid'] is not None and state(window)['grid']['rows']==1)
    assert act('ResizeTerminal',proof=proof,columns=93,rows=39)['ok']
    for window in windows:wait(lambda window=window:state(window)['grid_dimensions']==[93,39] and state(window)['grid'] is not None)
    assert act('ReleaseController',proof=proof)['ok']
    before=[state(window)['output_bytes'] for window in windows];record.write_bytes(b'{"id":')
    time.sleep(1)
    for window,count in zip(windows,before):assert state(window)['grid_open'] and state(window)['output_bytes']>=count and not state(window)['retired']
    record.write_bytes(original)
    # A confirmed new generation clears grid cells as well as the retained text.
    changed=json.loads(original);changed['generation']='confirmed-new-generation';record.write_text(json.dumps(changed));record.chmod(0o600)
    for window in windows:wait(lambda window=window:state(window)['retired'] and state(window)['grid'] is None and state(window)['output_bytes']==0)
    record.write_bytes(original);time.sleep(.6)
    for window in windows:assert state(window)['retired'] and state(window)['grid'] is None
finally:
    errors=[]
    try:
        if original is not None:record.write_bytes(original)
        for window in windows:
            try:stop_pid(report(window)['pid'],str(window['report']))
            except Exception as error:errors.append(error)
        if session:
            try:
                owned=json.loads((runtime/'sessions'/session['id']/'session.json').read_text())
                try:call(owned['endpoint'],{'End':{'session':owned['id'],'generation':owned['generation']}})
                except (OSError,EOFError,ValueError):pass
                stop_pid(owned['host_pid'],str(runtime/'sessions'/session['id']))
            except Exception as error:errors.append(error)
    finally:
        if node:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise errors[0]
for image in [window['image'] for window in windows]+extra_images:subprocess.run([bins/'khor-desktop','--verify-image',image],check=True,timeout=15)
result={'passed':True,'native_observer_windows':2,'real_vim_same_pty':True,'observers_do_not_resize_or_write':True,'controller_resize_updates_both_grids':True,'one_column_clears_native_grid_and_two_by_one_recovers':True,'real_pointer_scroll_retained_across_resize_output':True,'partial_metadata_retains_grid':True,'confirmed_generation_clears_grid_without_revival':True,'decoded_images':[str(window['image']) for window in windows]}
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
