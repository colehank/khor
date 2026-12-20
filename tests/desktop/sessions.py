#!/usr/bin/env python3
"""Owned native windows + real Shell. Input stays inside GPUI's native input handler."""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time,threading,concurrent.futures
from pathlib import Path
if not __debug__:raise RuntimeError('run without Python -O')
bins,root=map(lambda value:Path(value).resolve(),sys.argv[1:3])
root.mkdir(mode=0o700);os.umask(0o077);(root/'home').mkdir();runtime=root/'runtime'
node=None;session=None;windows=[];serial=0;restores={};proxy=None;original_record=None
def exact(stream,count):
    data=b''
    while len(data)<count:
        piece=stream.recv(count-len(data))
        if not piece:raise EOFError('incomplete reply')
        data+=piece
    return data
def call(endpoint,op):
    payload=json.dumps({'version':1,'cookie':endpoint['cookie'],'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(payload))+payload)
        count=struct.unpack('>I',exact(stream,4))[0]
        if count>8*1024*1024:raise RuntimeError('oversized reply')
        return json.loads(exact(stream,count))
class ControlledProxy:
    # Owned test-only transport; every admitted business request goes to the real Host.
    def __init__(self,endpoint):
        self.endpoint=dict(endpoint);self.mode='on';self.stopped=False
        self.listener=socket.socket();self.listener.bind(('127.0.0.1',0));self.listener.listen(16);self.listener.settimeout(.1)
        self.port=self.listener.getsockname()[1];self.pool=concurrent.futures.ThreadPoolExecutor(max_workers=8);self.capacity=threading.BoundedSemaphore(8)
        self.thread=threading.Thread(target=self.run,daemon=True);self.thread.start()
    def run(self):
        while not self.stopped:
            try:stream,_=self.listener.accept()
            except socket.timeout:continue
            except OSError:break
            if not self.capacity.acquire(False):stream.close();continue
            self.pool.submit(self.forward,stream)
    def forward(self,stream):
        try:
            with stream:
                stream.settimeout(3)
                if self.mode=='off':return
                count=struct.unpack('>I',exact(stream,4))[0]
                if count>256*1024:raise RuntimeError('oversized test request')
                request=json.loads(exact(stream,count));op=request['op']
                reply={'ok':False,'value':'temporary read contention'} if self.mode=='read_busy' and isinstance(op,dict) and 'Read' in op else call(self.endpoint,op)
                data=json.dumps(reply).encode();stream.sendall(struct.pack('>I',len(data))+data)
        except (OSError,EOFError,ValueError):pass
        finally:self.capacity.release()
    def close(self):
        self.stopped=True;self.listener.close();self.thread.join(timeout=5);self.pool.shutdown(wait=True)
def wait(predicate,within=20):
    deadline=time.monotonic()+within
    while time.monotonic()<deadline:
        try:
            result=predicate()
            if result:return result
        except (OSError,ValueError,KeyError,EOFError,TypeError):pass
        time.sleep(.025)
    raise TimeoutError('owned session window did not reach expected state')
def read(window):return json.loads(window['report'].read_text())
def state(window):return read(window)['active_session']
def command(window,**values):
    global serial
    serial+=1;temp=window['commands'].with_suffix('.new');temp.write_text(json.dumps({'serial':serial,**values}));temp.chmod(0o600);temp.replace(window['commands'])
    return serial
def completed(window,number):return wait(lambda:read(window)['command_serial']>=number)
def effects(count):return (root/'effects.txt').read_bytes()==b'x'*count
bundle=root/'KhorP42Lab.app';executable=bundle/'Contents/MacOS/khor-desktop';executable.parent.mkdir(parents=True);executable.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.p42.lab','CFBundleName':'Khor Shell Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
def launch(name,size):
    window={'report':root/f'{name}.json','commands':root/f'{name}-commands.json','image':root/f'{name}.png'};windows.append(window)
    subprocess.run(['open','-n','-o',str(root/f'{name}.stdout'),'--stderr',str(root/f'{name}.stderr'),'--env',f'HOME={root/"home"}',str(bundle),'--args','--node-data',str(runtime),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--acceptance-image',str(window['image']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
    wait(lambda:state(window)['ready_sequence'] and state(window)['row_cells']>10 and read(window)['image_ready']);return window

def stop_window(window):
    pid=read(window)['pid'];deadline=time.monotonic()+10;signalled=False
    while True:
        ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=5)
        if ps.returncode==1 and not ps.stdout.strip():return
        ps.check_returncode();fields=ps.stdout.strip().split(None,1)
        if not fields or fields[0].startswith('Z'):return
        if len(fields)!=2 or str(window['report']) not in fields[1]:raise RuntimeError('refusing to signal unrelated process')
        if not signalled:
            try:os.kill(pid,signal.SIGTERM)
            except ProcessLookupError:return
            signalled=True
        if time.monotonic()>deadline:raise TimeoutError('owned window cleanup')
        time.sleep(.05)
try:
    log=(root/'node.log').open('wb');node=subprocess.Popen([bins/'khor-node','serve',runtime,bins/'khor-session-host'],stdout=log,stderr=log,env={**os.environ,'HOME':str(root/'home')});log.close()
    endpoint=wait(lambda:json.loads((runtime/'node.json').read_text()))
    session=call(endpoint,{'Create':{'request':'native-window-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}})['value']
    scope={'session':session['id'],'generation':session['generation']}
    record_path=runtime/'sessions'/session['id']/'session.json';original_record=record_path.read_bytes();record_value=json.loads(original_record)
    proxy=ControlledProxy(record_value['endpoint']);record_value['endpoint']['port']=proxy.port
    record_path.write_text(json.dumps(record_value));record_path.chmod(0o600)
    wide=launch('wide','820x600');narrow=launch('narrow','400x500')
    assert state(wide)['ready_sequence']==state(narrow)['ready_sequence']
    # Independent window intents compete for the same live offer; only one executes.
    for window in windows:command(window,text='printf x >> effects.txt',send=True)
    wait(lambda:effects(1));wait(lambda:all(not state(window)['pending'] for window in windows))
    drafts=[window for window in windows if state(window)['input_bytes']]
    assert len(drafts)==1;loser=drafts[0]
    wait(lambda:state(loser)['ready_sequence']);command(loser,send=True)
    wait(lambda:effects(2));wait(lambda:not state(loser)['input_bytes'])
    # A busy or partial Node record cannot disable independently verified Host input.
    node_record=runtime/'node.json';restores[node_record]=node_record.read_bytes();node_record.write_text('{')
    wait(lambda:(state(wide)['ready_sequence'] or 0)>=3);command(wide,text='printf x >> effects.txt',send=True)
    wait(lambda:effects(3));wait(lambda:not state(wide)['input_bytes'])
    node_record.write_bytes(restores.pop(node_record))
    # Live output drains full chunks promptly while idle polling remains bounded.
    wait(lambda:(state(wide)['ready_sequence'] or 0)>=4)
    command(wide,text="dd if=/dev/zero bs=1024 count=170 2>/dev/null | tr '\\000' X; printf LIVE-TAIL; printf d >large-done",send=True)
    wait(lambda:(root/'large-done').exists())
    owned=json.loads((runtime/'sessions'/session['id']/'session.json').read_text())
    target=call(owned['endpoint'],{'Read':{**scope,'cursor':2**64-1}})['value']['next'];started=time.monotonic()
    for window in windows:wait(lambda:state(window)['cursor']>=target)
    catchup_seconds=time.monotonic()-started;assert catchup_seconds<2.2
    number=command(wide,text='live scroll draft',focus=True,scroll_y=-256);completed(wide,number)
    wait(lambda:abs(state(wide)['scroll_y']+256)<1);time.sleep(.8);assert abs(state(wide)['scroll_y']+256)<1
    # Output contention does not disable independently refreshed writer confirmation.
    proxy.mode='read_busy'
    wait(lambda:not state(wide)['stream_confirmed'] and state(wide)['ready_sequence'])
    before_cursor=state(wide)['cursor'];wait(lambda:(state(narrow)['ready_sequence'] or 0)>=5)
    command(narrow,text='printf x >>effects.txt; printf OTHER-WINDOW',send=True);wait(lambda:effects(4));wait(lambda:not state(narrow)['input_bytes'])
    proxy.mode='on';wait(lambda:state(wide)['cursor']>before_cursor)
    time.sleep(.8);assert abs(state(wide)['scroll_y']+256)<1 and state(wide)['input_bytes']==len('live scroll draft'.encode())
    # A continuously unreachable Host expires old offers, preserving the draft.
    proxy.mode='off';time.sleep(2.2)
    assert not state(wide)['retired'] and state(wide)['ready_sequence'] is None and state(wide)['input_bytes']==len('live scroll draft'.encode())
    proxy.mode='on';wait(lambda:state(wide)['ready_sequence'])
    # Partial scoped metadata preserves output, draft and focus; it is not revocation.
    command(wide,text='草稿保留',focus=True);wait(lambda:state(wide)['input_bytes']==len('草稿保留'.encode()))
    before=state(wide);record=runtime/'sessions'/session['id']/'session.json';restores[record]=record.read_bytes();record.write_text('{')
    time.sleep(1.1);after=state(wide)
    assert not after['retired'] and after['input_focused'] and after['input_bytes']==before['input_bytes'] and after['output_bytes']>=before['output_bytes']
    record.write_bytes(restores.pop(record))
    # A single-line paste normalizes CR/LF rather than executing its hidden second line.
    number=command(wide,text='printf NEVER >> hidden.txt\r\nprintf NEVER >> hidden.txt');completed(wide,number);time.sleep(.3);assert not (root/'hidden.txt').exists()
    # Oversize edits are rejected whole; Enter must not execute the preceding valid draft.
    number=command(wide,text='x'*16384,send=True);completed(wide,number);time.sleep(.3);assert not (root/'hidden.txt').exists()
    command(wide,text='');wait(lambda:state(wide)['input_bytes']==0)
    wait(lambda:state(wide)['ready_sequence']);command(wide,text="printf HEAD; dd if=/dev/zero bs=1024 count=90 2>/dev/null | tr '\\000' X; printf TAIL; exit",send=True)
    final_path=runtime/'sessions'/session['id']/'final.json'
    final=wait(lambda:json.loads(final_path.read_text()))
    assert final['exited'] and b'TAIL' in bytes(final['bytes'])[-64:]
    for window in windows:
        wait(lambda:state(window)['cursor']==final['next'] and state(window)['output_bytes']>=90*1024)
        assert state(window)['ready_sequence'] is None
    number=command(wide,text='保留滚动草稿',focus=True,scroll_y=-256);completed(wide,number)
    wait(lambda:abs(state(wide)['scroll_y']+256)<1);time.sleep(.8)
    assert abs(state(wide)['scroll_y']+256)<1 and state(wide)['input_focused']
    # Ended cached views still observe real authority withdrawal and never revive.
    runtime.chmod(0o755)
    for window in windows:wait(lambda:state(window)['retired'] and state(window)['input_bytes']==0 and state(window)['output_bytes']==0)
    runtime.chmod(0o700);time.sleep(.4)
    assert all(state(window)['retired'] for window in windows)
finally:
    errors=[]
    try:
        for path,data in restores.items():
            try:path.write_bytes(data)
            except Exception as error:errors.append(error)
        try:
            if runtime.exists():runtime.chmod(0o700)
        except Exception as error:errors.append(error)
        for window in windows:
            try:stop_window(window)
            except Exception as error:errors.append(error)
        try:
            if proxy:proxy.close()
        except Exception as error:errors.append(error)
        try:
            if original_record is not None:(runtime/'sessions'/session['id']/'session.json').write_bytes(original_record)
        except Exception as error:errors.append(error)
        if session:
            record=runtime/'sessions'/session['id']/'session.json'
            owned=json.loads(record.read_text())
            try:call(owned['endpoint'],{'End':{'session':session['id'],'generation':session['generation']}})
            except (OSError,EOFError,ValueError):pass
            deadline=time.monotonic()+10;signalled=False
            while True:
                ps=subprocess.run(['ps','-ww','-p',str(owned['host_pid']),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=5)
                if ps.returncode==1 and not ps.stdout.strip():break
                ps.check_returncode();fields=ps.stdout.strip().split(None,1)
                if not fields or fields[0].startswith('Z'):break
                if len(fields)!=2 or str(record.parent) not in fields[1]:raise RuntimeError('refusing to signal unrelated Host')
                if time.monotonic()>deadline:
                    if signalled:raise TimeoutError('owned Host cleanup')
                    try:os.kill(owned['host_pid'],signal.SIGTERM)
                    except ProcessLookupError:break
                    signalled=True;deadline=time.monotonic()+5
                time.sleep(.05)
    finally:
        if node:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise errors[0]
for window in windows:subprocess.run([bins/'khor-desktop','--verify-image',window['image']],check=True,timeout=15)
result={'passed':True,'native_windows':2,'same_offer_single_winner':True,'actual_effects':4,'node_partial_write_keeps_input':True,'scoped_partial_write_retains_draft_focus':True,'oversize_paste_does_not_execute_old_draft':True,'final_90k_tail_retained':True,'ended_revocation_clears_both_views':True,'live_170k_catchup_seconds':round(catchup_seconds,3),'live_and_ended_scroll_retained':True,'new_output_preserves_scrolled_draft':True,'host_unreachable_expires_old_offer':True,'output_busy_keeps_fresh_write_confirmation':True}
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
