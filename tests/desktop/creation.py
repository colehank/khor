#!/usr/bin/env python3
"""BIN_DIR SOURCE_DIR NEW_PRIVATE_ROOT; SDK wire fixtures, never a user's agent.

Capture only these windows' own render output, with the narrow window foreground
when requesting its later image. No global input or desktop screenshot is used.
"""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time,threading,shlex,concurrent.futures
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
bundle=root/'KhorSessionCreationLab.app';exe=bundle/'Contents/MacOS/khor-desktop';exe.parent.mkdir(parents=True);exe.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.session.creation.lab','CFBundleName':'Khor Session Creation Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
class Proxy:
    """Owned Node channel. One business frame is forwarded once; its reply is lost."""
    def __init__(self,endpoint):
        self.endpoint=endpoint;self.stop=False;self.block=True;self.lost=False;self.counts={};self.lock=threading.Lock()
        self.listener=socket.socket();self.listener.bind(('127.0.0.1',0));self.listener.listen(16);self.listener.settimeout(.1)
        self.port=self.listener.getsockname()[1];self.capacity=threading.BoundedSemaphore(8);self.pool=concurrent.futures.ThreadPoolExecutor(max_workers=8)
        self.thread=threading.Thread(target=self.run,daemon=True);self.thread.start()
    def run(self):
        while not self.stop:
            try:stream,_=self.listener.accept()
            except socket.timeout:continue
            except OSError:break
            if self.capacity.acquire(False):self.pool.submit(self.handle,stream)
            else:stream.close()
    def handle(self,stream):
        try:
            with stream:
                stream.settimeout(3);count=struct.unpack('>I',exact(stream,4))[0];assert count<=256*1024;frame=json.loads(exact(stream,count));assert frame['version']==1 and frame['cookie']==self.endpoint['cookie'];op=frame['op'];kind=op if isinstance(op,str) else next(iter(op))
                with self.lock:self.counts[kind]=self.counts.get(kind,0)+1
                if kind=='NativeCreateReceipt' and self.block:reply={'ok':True,'value':{'request':op[kind]['request'],'state':'unknown'}}
                else:reply=call(self.endpoint,op)
                if kind=='NativeCreate' and not self.lost:self.lost=True;return
                data=json.dumps(reply).encode();stream.sendall(struct.pack('>I',len(data))+data)
        except (OSError,EOFError):pass
        finally:self.capacity.release()
    def count(self,kind):
        with self.lock:return self.counts.get(kind,0)
    def close(self):
        self.stop=True;self.listener.close();self.thread.join(timeout=3);self.pool.shutdown(wait=True)
def creation(window):return report(window)['creation']
def sessions():return list((runtime/'sessions').glob('*/session.json'))
def choose(window,key,path):
    command(window,**{key:str(path)})
    wait(lambda:creation(window)['phase']=='draft')
def replace(path,content):
    temporary=path.with_suffix('.fixture');temporary.write_bytes(content);temporary.chmod(0o600);temporary.replace(path)
proxy=None;saved_node=None
try:
    node=subprocess.Popen([str(bins/'khor-node'),'serve',str(runtime),str(bins/'khor-session-host')],env=minimal,stdout=subprocess.DEVNULL,stderr=(root/'node.stderr').open('w'))
    endpoint=wait(lambda:json.loads((runtime/'node.json').read_text()))
    text=root/'用于创建会话的真实任务.txt';text.write_text('Khor 中文\n')
    cwd=root/'本机工作目录';cwd.mkdir();
    for name in ('甲','乙'):
        directory=root/name;directory.mkdir();(directory/'同名配置目录').mkdir()
        executable=directory/'同名ACP程序';marker=directory/'starts';effects=directory/'effects'
        executable.write_text('#!/bin/sh\nprintf "started\\n" >> '+shlex.quote(str(marker))+'\nexec '+shlex.quote(sys.executable)+' '+shlex.quote(str(source/'tests/runtime/native.py'))+' --agent '+shlex.quote(str(effects))+'\n');executable.chmod(0o700)
    for name,size in [('wide','820x600'),('narrow','400x500')]:
        window={'report':root/(name+'.json'),'commands':root/(name+'-commands.json'),'image':root/(name+'.png')};windows.append(window)
        subprocess.run(['open','-n','-o',str(root/(name+'.stdout')),'--stderr',str(root/(name+'.stderr')),'--env','HOME='+str(root/'home'),str(bundle),'--args','--node-data',str(runtime),'--open-text',str(text),'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
        wait(lambda:report(window)['result'] and report(window)['connection']=='Online')
        command(window,new_session='shell');choose(window,'pick_cwd',cwd)
        wait(lambda:creation(window)['painted'] and creation(window)['cwd_selected'])
        command(window,capture_image=str(window['image']));wait(lambda:window['image'].exists())
    wide,narrow=windows
    # A real Shell is created from the Task, with no agent selected or installed.
    command(wide,start_session=True)
    wait(lambda:report(wide)['creation'] is None and state(wide) and state(wide)['stream_confirmed'] and state(wide)['ready_sequence'])
    shell=state(wide)['session'];generation=state(wide)['generation'];assert len(sessions())==1
    effect=root/'shell-once';command(wide,text='printf x >> '+shlex.quote(str(effect)),focus=True,send=True)
    wait(lambda:effect.exists() and effect.read_bytes()==b'x' and not state(wide)['pending'] and state(wide)['input_bytes']==0)
    wait(lambda:state(wide)['ready_sequence'])
    command(wide,text="printf '%s\\n' "+' '.join(str(i)+'-read-position' for i in range(140)),focus=True,send=True)
    wait(lambda:not state(wide)['pending'] and state(wide)['cursor']>1000)
    command(wide,scroll_y=-256,text='保留的原终端草稿',focus=True);time.sleep(.6);before=state(wide);assert before['scroll_y']<0
    command(wide,new_session='native');choose(wide,'pick_cwd',cwd);choose(wide,'pick_program',root/'甲/同名ACP程序');choose(wide,'pick_profile',root/'甲/同名配置目录')
    assert creation(wide)['program_selected'];command(wide,cancel_pick=True);assert creation(wide)['program_selected']
    choose(wide,'pick_program',root/'不存在/同名ACP程序');assert not creation(wide)['program_selected']
    command(wide,start_session=True);assert len(sessions())==1 and not (root/'甲/starts').exists()
    choose(wide,'pick_program',root/'乙/同名ACP程序');choose(wide,'pick_profile',root/'不存在/同名配置目录');assert not creation(wide)['profile_selected']
    command(wide,start_session=True);assert len(sessions())==1
    choose(wide,'pick_profile',root/'乙/同名配置目录');saved_node=(runtime/'node.json').read_bytes();replace(runtime/'node.json',b'{')
    command(wide,start_session=True);wait(lambda:creation(wide)['phase']=='not_sent')
    assert len(sessions())==1 and not (root/'甲/starts').exists() and not (root/'乙/starts').exists()
    assert state(wide)['session']==shell and state(wide)['input_bytes']==len('保留的原终端草稿'.encode()) and state(wide)['scroll_y']==before['scroll_y']
    replace(runtime/'node.json',saved_node)
    proxy=Proxy(endpoint);controlled=dict(endpoint);controlled['port']=proxy.port;replace(runtime/'node.json',json.dumps(controlled).encode())
    command(wide,start_session=True);wait(lambda:creation(wide)['phase']=='unknown' and proxy.lost)
    assert proxy.count('NativeCreate')==1 and (root/'乙/starts').read_text().splitlines()==['started'] and not (root/'甲/starts').exists()
    for _ in range(5):command(wide,start_session=True)
    assert proxy.count('NativeCreate')==1
    command(wide,close_creation=True);wait(lambda:report(wide)['creation'] is None)
    time.sleep(2.3);count=proxy.count('NativeCreateReceipt');time.sleep(1.1);assert proxy.count('NativeCreateReceipt')==count
    assert state(wide)['session']==shell and state(wide)['input_bytes']==len('保留的原终端草稿'.encode()) and state(wide)['input_focused'] and state(wide)['scroll_y']==before['scroll_y']
    command(wide,select_task=1);proxy.block=False
    command(wide,new_session='native');wait(lambda:creation(wide)['phase']=='ready')
    assert report(wide)['active_task']==1 and report(wide)['active_session'] is None and proxy.count('NativeCreate')==1
    native=creation(wide)['created_session'];assert native and native!=shell
    saved=json.loads((runtime/'sessions'/native/'native-start.json').read_text())
    assert saved['start']['program']==str((root/'乙/同名ACP程序').resolve()) and saved['home']==str((root/'乙/同名配置目录').resolve())
    command(wide,select_session=native);wait(lambda:state(wide)['profile']=='acp' and state(wide)['ready_sequence'])
    command(wide,text='created-through-ui',focus=True,send=True)
    wait(lambda:not state(wide)['pending'] and state(wide)['input_bytes']==0 and (root/'乙/effects').exists())
    assert (root/'乙/effects').read_text().count('created-through-ui')==1
    # Compact configuration return revalidates the exact original Shell and draft.
    command(narrow,close_creation=True);command(narrow,refresh_catalog=True)
    wait(lambda:report(narrow)['session_count']>=2);command(narrow,select_session=shell)
    wait(lambda:state(narrow) and state(narrow)['stream_confirmed'] and state(narrow)['ready_sequence'])
    command(narrow,text='窄窗草稿',focus=True);command(narrow,new_session='native');command(narrow,close_creation=True)
    wait(lambda:state(narrow) and state(narrow)['session']==shell and state(narrow)['input_focused'])
    assert state(narrow)['input_bytes']==len('窄窗草稿'.encode())
    # A partial record is uncertainty: return waits without revealing the old frame,
    # then restores the same draft after authoritative metadata becomes readable.
    metadata=runtime/'sessions'/shell/'session.json';original=metadata.read_bytes()
    command(narrow,new_session='native');replace(metadata,b'{');command(narrow,close_creation=True)
    time.sleep(.5);assert state(narrow) is None
    replace(metadata,original)
    wait(lambda:state(narrow) and state(narrow)['input_focused'])
    assert state(narrow)['input_bytes']==len('窄窗草稿'.encode())
    # A different generation is confirmed withdrawal, even if the old file returns.
    command(narrow,new_session='native');changed=json.loads(original);changed['generation']='f'*len(generation)
    if changed['generation']==generation:changed['generation']='e'*len(generation)
    replace(metadata,json.dumps(changed).encode());command(narrow,close_creation=True)
    time.sleep(.8);assert state(narrow) is None
    replace(metadata,original);time.sleep(1.3)
    assert state(narrow) is None
    assert len(sessions())==2 and (root/'乙/starts').read_text().splitlines()==['started']
    passed=True
finally:
    errors=[]
    try:
        if saved_node is not None:replace(runtime/'node.json',saved_node)
        for window in windows:
            try:
                if window['report'].exists():stop_pid(report(window)['pid'],(str(bins/'khor-desktop'),str(window['report']),str(runtime)))
            except BaseException as error:errors.append(error)
        for path in sessions():
            session=json.loads(path.read_text())
            try:call(session['endpoint'],{'End':{'session':session['id'],'generation':session['generation']}})
            except (OSError,EOFError):pass
            try:stop_pid(session['host_pid'],(str(bins/'khor-session-host'),str(path.parent)))
            except BaseException as error:errors.append(error)
    finally:
        if proxy is not None:proxy.close()
        if node is not None:
            node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise RuntimeError('owned creation cleanup failed') from errors[0]
for window in windows:subprocess.run([str(bins/'khor-desktop'),'--verify-image',str(window['image'])],check=True,timeout=10,capture_output=True)
if passed:print(json.dumps({'passed':True,'windows':2,'task_shell_and_native_create':True,'invalid_replacement_clears_prior_choice':True,'cancel_retains_choice':True,'same_basename_scope_verified':True,'lost_creation_reply_no_resend':True,'hidden_receipt_poll_stops':True,'late_result_keeps_task':True,'shell_draft_scroll_retained':True,'compact_return_revalidates':True,'compact_busy_recovers_without_draft_loss':True,'compact_replacement_does_not_revive':True,'actual_native_prompt_once':True,'images_decoded_after_cleanup':2}))
