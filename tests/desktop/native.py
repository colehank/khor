#!/usr/bin/env python3
"""BIN_DIR SOURCE_DIR NEW_PRIVATE_ROOT; SDK wire fixtures, never a user's agent.

Capture only these windows' own render output, with the narrow window foreground
when requesting its later image. No global input or desktop screenshot is used.
"""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time
from pathlib import Path
bins,source,root=map(lambda value:Path(value).resolve(),sys.argv[1:]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;owned=[];windows=[];serial=0;passed=False
minimal={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','LANG':'en_US.UTF-8'}
def exact(stream,count):
    data=b''
    while len(data)<count:
        value=stream.recv(count-len(data))
        if not value:raise EOFError('incomplete owned Runtime reply')
        data+=value
    return data
def call(endpoint,op):
    payload=json.dumps({'version':1,'cookie':endpoint['cookie'],'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(payload))+payload)
        count=struct.unpack('>I',exact(stream,4))[0]
        if count>256*1024:raise RuntimeError('oversized owned reply')
        return json.loads(exact(stream,count))
def wait(predicate,within=20):
    end=time.monotonic()+within
    while time.monotonic()<end:
        try:
            value=predicate()
            if value:return value
        except (OSError,EOFError,ValueError,KeyError,TypeError):pass
        time.sleep(.025)
    raise TimeoutError('owned native window did not converge')
def report(window):return json.loads(window['report'].read_text())
def state(window):return report(window)['active_session']
def command(window,**values):
    global serial
    serial+=1;p=window['commands'].with_suffix('.fixture');p.write_text(json.dumps({'serial':serial,**values}));p.chmod(0o600);p.replace(window['commands'])
    wait(lambda:report(window)['command_serial']>=serial)
def stop_pid(pid,marker):
    end=time.monotonic()+10;signalled=False
    while True:
        ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=3)
        if ps.returncode==1 and not ps.stdout.strip():return
        ps.check_returncode();fields=ps.stdout.strip().split(None,1)
        if not fields or fields[0].startswith('Z'):return
        if time.monotonic()>end:
            if len(fields)!=2 or not all(value in fields[1] for value in ([marker] if isinstance(marker,str) else marker)):raise RuntimeError('refusing to signal unrelated process')
            if signalled:raise TimeoutError('owned native cleanup')
            try:os.kill(pid,signal.SIGTERM)
            except ProcessLookupError:return
            signalled=True;end=time.monotonic()+3
        time.sleep(.025)
bundle=root/'KhorNativeACPLab.app';exe=bundle/'Contents/MacOS/khor-desktop';exe.parent.mkdir(parents=True);exe.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.native.acp.lab','CFBundleName':'Khor Native ACP Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
try:
    node=subprocess.Popen([str(bins/'khor-node'),'serve',str(runtime),str(bins/'khor-session-host')],env=minimal,stdout=subprocess.DEVNULL,stderr=(root/'node.stderr').open('w'))
    endpoint=wait(lambda:json.loads((runtime/'node.json').read_text()))
    for index in range(2):
        request='window-native-'+str(index)
        start={'start':{'request':request,'cwd':str(root),'program':sys.executable,'args':[str(source/'tests/runtime/native.py'),'--agent',str(root/('effects'+str(index)))]},'home':str(root/'home')}
        response=call(endpoint,{'NativeCreate':start})
        if not response['ok']:
            response=wait(lambda:(r:=call(endpoint,{'NativeCreateReceipt':{'request':request}}))['ok'] and r['value'].get('state')=='confirmed' and r);resource=response['value']['resource']
        else:resource=response['value']
        session=json.loads((runtime/'sessions'/resource['session']['id']/'session.json').read_text());owned.append((session,resource['native']))
    assert owned[0][1]['native_id'] != owned[1][1]['native_id']
    for name,size,index in [('other','820x600',1),('wide','820x600',0),('narrow','400x500',0)]:
        session,binding=owned[index]
        window={'report':root/(name+'.json'),'commands':root/(name+'-commands.json'),'image':root/(name+'.png')};windows.append(window)
        subprocess.run(['open','-n','-o',str(root/(name+'.stdout')),'--stderr',str(root/(name+'.stderr')),'--env','HOME='+str(root/'home'),str(bundle),'--args','--node-data',str(runtime),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
        wait(lambda:state(window)['profile']=='acp' and state(window)['stream_confirmed'] and state(window)['input_painted'] and state(window)['ready_sequence'])
        assert state(window)['native_id']==binding['native_id']
        command(window,capture_image=str(window['image']))
        wait(lambda:window['image'].exists())
    other,wide,narrow=windows
    command(wide,text='hold',focus=True,send=True)
    wait(lambda:state(wide)['pending'] and state(wide)['working'])
    draft='新的中文草稿'
    command(wide,text=draft,focus=True)
    command(wide,cancel=True)
    wait(lambda:not state(wide)['pending'])
    assert state(wide)['input_bytes']==len(draft.encode()) and state(wide)['input_focused']
    wait(lambda:state(wide)['ready_sequence'])
    command(wide,send=True)
    wait(lambda:not state(wide)['pending'] and state(wide)['input_bytes']==0)
    assert len((root/'effects0').read_text().splitlines())==2
    assert not (root/'effects1').exists()
    command(narrow,text='保留的草稿',focus=True)
    before=state(narrow)['output_bytes'];path=runtime/'sessions'/owned[0][0]['id']/'native.json';saved=path.read_bytes()
    path.write_text('{')
    wait(lambda:not state(narrow)['stream_confirmed'] and state(narrow)['ready_sequence'] is None)
    time.sleep(.4)
    assert state(narrow)['output_bytes']==before and state(narrow)['input_bytes']==len('保留的草稿'.encode()) and state(narrow)['input_focused']
    path.write_bytes(saved)
    wait(lambda:state(narrow)['stream_confirmed'] and state(narrow)['ready_sequence'])
    assert state(narrow)['input_bytes']==len('保留的草稿'.encode())
    command(narrow,capture_image=str(root/'narrow-recovered.png'))
    wait(lambda:(root/'narrow-recovered.png').exists())
    changed=json.loads(saved);changed['native_id']='replacement-native';p=path.with_suffix('.fixture');p.write_text(json.dumps(changed));p.chmod(0o600);p.replace(path)
    wait(lambda:state(wide)['retired'] and state(narrow)['retired'])
    for window in [wide,narrow]:assert state(window)['output_bytes']==0 and state(window)['input_bytes']==0 and not state(window)['input_focused']
    path.write_bytes(saved);time.sleep(.6)
    for window in [wide,narrow]:assert state(window)['retired'] and state(window)['ready_sequence'] is None and state(window)['output_bytes']==0
    assert not state(other)['retired'] and state(other)['stream_confirmed']
    passed=True
finally:
    errors=[]
    try:
        for window in windows:
            try:
                if window['report'].exists():stop_pid(report(window)['pid'],(str(bins/'khor-desktop'),str(window['report']),str(runtime)))
            except BaseException as error:errors.append(error)
        for session,_ in owned:
            try:call(session['endpoint'],{'End':{'session':session['id'],'generation':session['generation']}})
            except (OSError,EOFError):pass
        for session,_ in owned:
            try:stop_pid(session['host_pid'],str(runtime/'sessions'/session['id']));stop_pid(session['shell_pid'],str(root/'effects'))
            except BaseException as error:errors.append(error)
    finally:
        if node is not None:
            node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise RuntimeError('owned native window cleanup failed') from errors[0]
for image in [window['image'] for window in windows]+[root/'narrow-recovered.png']:
    subprocess.run([str(bins/'khor-desktop'),'--verify-image',str(image)],check=True,timeout=10,capture_output=True)
if passed:print(json.dumps({'passed':True,'windows':3,'profiles':2,'draft_late_receipt':True,'transient_recovery':True,'permanent_replacement':True,'images_decoded_after_cleanup':4}))
