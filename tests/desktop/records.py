#!/usr/bin/env python3
"""BIN_DIR SOURCE_DIR NEW_PRIVATE_ROOT; SDK wire fixtures, never a user's agent.

Capture only these windows' own render output, with the narrow window foreground
when requesting its later image. No global input or desktop screenshot is used.
"""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time
from pathlib import Path
from records_reassociation import reassociate, manual_refresh_retained, confirmed_cold_wait, first_association
bins,source,root=map(lambda value:Path(value).resolve(),sys.argv[1:]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;owned=[];windows=[];serial=0;passed=False;observation_specs=[]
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
    raise TimeoutError('owned CLI records window did not converge')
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
            if signalled:raise TimeoutError('owned CLI records cleanup')
            try:os.kill(pid,signal.SIGTERM)
            except ProcessLookupError:return
            signalled=True;end=time.monotonic()+3
        time.sleep(.025)
bundle=root/'KhorCLIRecordsLab.app';exe=bundle/'Contents/MacOS/khor-desktop';exe.parent.mkdir(parents=True);exe.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.cli.records.lab','CFBundleName':'Khor CLI Records Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
try:
    node=subprocess.Popen([str(bins/'khor-node'),'serve',str(runtime),str(bins/'khor-session-host')],env=minimal,stdout=subprocess.DEVNULL,stderr=(root/'node.stderr').open('w'))
    endpoint=wait(lambda:json.loads((runtime/'node.json').read_text()))
    adapter=root/'read-fixture.py';adapter.write_text('#!/usr/bin/python3\n'+(source/'tests/runtime/cli_observation.py').read_text());adapter.chmod(0o700)
    project=root/'project';project.mkdir();sid='8f714ef2-c615-498b-9049-3a82657d67d1'
    for index in range(2):
        home=root/('profile-'+str(index));home.mkdir();directory=home/'.claude/projects'/str(project).replace('/','-');directory.mkdir(parents=True)
        history=directory/(sid+'.jsonl');request='records-'+str(index)
        response=call(endpoint,{'Create':{'request':request,'cwd':str(project),'program':sys.executable,'args':[str(source/'tests/runtime/cli_observation.py'),'--producer',str(history),sid,str(project),'PROFILE'+str(index)]}})
        if response['ok']:identifier=response['value']['id']
        else:identifier=wait(lambda:(r:=call(endpoint,{'CreateReceipt':{'request':request}}))['ok'] and r['value'].get('state')=='confirmed' and r)['value']['session']['id']
        session=json.loads((runtime/'sessions'/identifier/'session.json').read_text());scope={'session':identifier,'generation':session['generation']};owned.append((session,scope))
        wait(lambda:history.exists() and len(history.read_text().splitlines())==2)
        spec={'native_id':sid,'program':str(adapter),'args':['--adapter'],'home':str(home)}
        observation_specs.append(spec.copy())
        if index == 0:
            assert call(endpoint,{'CliObservationConfigure':{**scope,'request':request,'expected':None,'spec':spec}})['ok']
            wait(lambda:(r:=call(endpoint,{'CliObservationReceipt':{**scope,'request':request}}))['ok'] and r['value']['state']=='configured')
    for name,size,index in [('other','820x600',1),('wide','820x600',0),('narrow','400x500',0)]:
        session,scope=owned[index];window={'report':root/(name+'.json'),'commands':root/(name+'-commands.json'),'image':root/(name+'.png')};windows.append(window)
        subprocess.run(['open','-n','-o',str(root/(name+'.stdout')),'--stderr',str(root/(name+'.stderr')),'--env','HOME='+str(root/'home'),str(bundle),'--args','--node-data',str(runtime),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
        wait(lambda:state(window)['stream_confirmed'] and state(window)['row_cells']>10 and state(window)['ready_sequence'])
        command(window,text='中文记录：'+'很长的文件名字与正常换行。'*8,focus=True,send=True)
        wait(lambda:not state(window)['pending'] and state(window)['input_bytes']==0)
        command(window,text='保留原终端草稿',focus=True)
        command(window,records=True)
        if index == 1:
            # The existing independent window first enters the real never-configured
            # page. An early UI snapshot cannot satisfy a completed Info witness.
            cold = wait(lambda:(observed:=report(window)) and confirmed_cold_wait(observed.get('active_session')) and observed)
            request='records-'+str(index);spec=observation_specs[index]
            assert call(endpoint,{'CliObservationConfigure':{**scope,'request':request,'expected':None,'spec':spec}})['ok']
            configured = wait(lambda:(r:=call(endpoint,{'CliObservationReceipt':{**scope,'request':request}}))['ok'] and r['value']['state']=='configured' and r)
            binding=configured['value']['binding']
            first = wait(lambda:(observed:=report(window)) and observed.get('active_session',{}).get('source')==binding['id']
                         and observed['active_session'].get('stream_confirmed') and observed['active_session'].get('visible') and observed)
            cold_result=first_association(cold,first,binding)
            (root/'cold-first-association.json').write_text(json.dumps(cold_result))
        wait(lambda:state(window).get('profile')=='cli-records' and state(window)['visible'] and state(window)['output_bytes']>0)
        assert state(window)['input_bytes']==len('保留原终端草稿'.encode())
        command(window,capture_image=str(window['image']));wait(lambda:window['image'].exists())
    other,wide,narrow=windows
    assert state(wide)['source']==state(narrow)['source'] and state(wide)['source']!=state(other)['source']
    session,scope=owned[0];path=runtime/'sessions'/session['id']/'cli-observation-v1.json';saved=path.read_bytes()
    path.write_text('{');time.sleep(1.3)
    for window in [wide,narrow]:assert state(window)['visible'] and state(window)['output_bytes']>0 and not state(window)['retired']
    replacement=path.with_suffix('.fixture');replacement.write_bytes(saved);replacement.chmod(0o600);replacement.replace(path)
    wait(lambda:state(wide)['visible'] and not state(wide)['reading'])
    # First observe the real manual handler independently of owner replacement.
    wait(lambda:all(state(window)['stream_confirmed'] and not state(window)['reloading'] for window in windows))
    manual_before = {name: state(window) for name, window in [('wide',wide),('narrow',narrow),('other',other)]}
    manual_serial = serial + 1
    command(wide,records_refresh=True)
    manual = state(wide).get('manual_refresh')
    (root/'manual-refresh.json').write_text(json.dumps(manual))
    manual_refresh_retained(manual, manual_serial)
    wait(lambda:state(wide)['stream_confirmed'] and not state(wide)['reloading'])
    for name,window in [('wide',wide),('narrow',narrow),('other',other)]:
        after=state(window);before=manual_before[name]
        assert after['visible'] and not after['retired'] and after['source']==before['source']
        assert after['output_bytes']==before['output_bytes'] and after['input_bytes']==before['input_bytes']
        assert (after['host_pid'],after['shell_pid'])==(before['host_pid'],before['shell_pid'])
    # Normal owner reselects the same authorized synthetic source. One original
    # request and its receipt only; no direct metadata or authority mutation.
    reassociation = reassociate(call, endpoint, scope, observation_specs[0],
        lambda: {name: state(window) for name, window in [('wide',wide),('narrow',narrow),('other',other)]},
        root/'normal-reassociation.json')
    command(wide,records=False)
    wait(lambda:state(wide).get('profile')!='cli-records')
    assert state(wide)['input_bytes']==len('保留原终端草稿'.encode()) and state(wide)['input_focused']
    command(wide,records=True);wait(lambda:state(wide).get('profile')=='cli-records' and state(wide)['visible'])
    assert call(endpoint,{'CliObservationWithdraw':{'target':{**scope,'observation':state(wide)['source'],'native_id':sid}}})['ok']
    wait(lambda:state(wide)['retired'] and state(narrow)['retired'])
    for window in [wide,narrow]:assert state(window)['output_bytes']==0 and state(window)['input_bytes']==len('保留原终端草稿'.encode())
    assert state(other)['visible'] and not state(other)['retired']
    command(wide,records=False);wait(lambda:state(wide).get('profile')!='cli-records' and state(wide)['ready_sequence'])
    command(wide,text='真实终端仍可输入',focus=True,send=True)
    wait(lambda:not state(wide)['pending'] and state(wide)['input_bytes']==0)
    history=root/'profile-0/.claude/projects'/str(project).replace('/','-')/(sid+'.jsonl')
    wait(lambda:any('PROFILE0:received:真实终端仍可输入' in str(json.loads(line)['message']['content']) for line in history.read_text().splitlines()))
    records=[json.loads(line) for line in history.read_text().splitlines()]
    assert sum(record['type']=='user' and record['message']['content']=='真实终端仍可输入' for record in records)==1
    # In contrast to withdrawing only the observer, replacing the original
    # execution authority clears its terminal draft as well as record contents.
    session,_=owned[1];path=runtime/'sessions'/session['id']/'session.json';saved=path.read_bytes()
    changed=json.loads(saved);changed['generation']='replacement-execution'
    replacement=path.with_suffix('.fixture');replacement.write_text(json.dumps(changed));replacement.chmod(0o600);replacement.replace(path)
    wait(lambda:state(other)['retired'] and state(other)['output_bytes']==0 and state(other)['input_bytes']==0)
    replacement.write_bytes(saved);replacement.chmod(0o600);replacement.replace(path);time.sleep(.6)
    assert state(other)['retired'] and state(other)['output_bytes']==0 and state(other)['input_bytes']==0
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
            try:stop_pid(session['host_pid'],str(runtime/'sessions'/session['id']))
            except BaseException as error:errors.append(error)
    finally:
        if node is not None:
            node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise RuntimeError('owned native window cleanup failed') from errors[0]
for image in [window['image'] for window in windows]:
    subprocess.run([str(bins/'khor-desktop'),'--verify-image',str(image)],check=True,timeout=10,capture_output=True)
if passed:print(json.dumps({'passed':True,'windows':3,'profiles':2,'readonly_scope_isolation':True,'draft_preserved':True,'transient_recovery':True,'withdraw_clears_only_records':True,'original_pty_input_once':True,'execution_replacement_clears_draft':True,'images_decoded_after_cleanup':3,'normal_reassociation_observed':reassociation['passed'],'actual_manual_refresh_body_retained':True,'cold_first_association_observed':cold_result['passed']}))
