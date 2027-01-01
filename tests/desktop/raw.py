#!/usr/bin/env python3
"""Two owned native observers of a real Vim in one existing PTY. No display capture."""
import json,os,plistlib,signal,socket,struct,subprocess,sys,time
from pathlib import Path
if not __debug__:raise RuntimeError('run without Python -O')
bins,root=map(lambda value:Path(value).resolve(),sys.argv[1:3]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;session=None;windows=[];serial=0;original=None;proxy_binding=None;proxy_binding_bytes=None;proxy_binding_identity=None;extra_images=[];proxy=None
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
import threading
class ControlledChannel:
    def __init__(self, endpoint):
        self.endpoint=endpoint.copy();self.stop=threading.Event();self.deny=threading.Event();self.receipts=threading.Event();self.drop_next=threading.Event();self.drop_next.set();self.lock=threading.Lock();self.slots=threading.BoundedSemaphore(8);self.dropped=0;self.renew_queries=0;self.receipt_queries=0
        self.listener=socket.socket();self.listener.bind(('127.0.0.1',0));self.listener.listen(8);self.listener.settimeout(.1)
        self.thread=threading.Thread(target=self.run,daemon=True);self.thread.start()
    def run(self):
        while not self.stop.is_set():
            try:stream,_=self.listener.accept()
            except socket.timeout:continue
            except OSError:return
            if not self.slots.acquire(blocking=False):stream.close();continue
            threading.Thread(target=self.connection,args=(stream,),daemon=True).start()
    def connection(self,stream):
        try:
            with stream:
                stream.settimeout(3);count=struct.unpack('>I',exact(stream,4))[0]
                if count>2*1024*1024:raise RuntimeError('owned proxy frame bound')
                request=json.loads(exact(stream,count));assert request['cookie']==self.endpoint['cookie'];op=request['op']
                if isinstance(op,dict) and 'ReceiptOffered' in op:
                    with self.lock:self.receipt_queries+=1
                    if self.receipts.is_set():reply={'ok':False,'value':'temporary lane overload; request not accepted'}
                    else:reply=call(self.endpoint,op)
                elif isinstance(op,dict) and 'RenewController' in op:
                    with self.lock:self.renew_queries+=1
                    if self.deny.is_set():reply={'ok':False,'value':'temporary lane overload; request not accepted'}
                    else:reply=call(self.endpoint,op)
                else:reply=call(self.endpoint,op)
                if isinstance(op,dict) and 'InputControlled' in op:
                    with self.lock:
                        if self.drop_next.is_set():self.drop_next.clear();self.dropped+=1;return
                payload=json.dumps(reply).encode();stream.sendall(struct.pack('>I',len(payload))+payload)
        except (OSError,EOFError,ValueError):pass
        finally:self.slots.release()
    def close(self):
        self.stop.set();self.listener.close();self.thread.join(timeout=2)
bundle=root/'KhorTerminalGridLab.app';executable=bundle/'Contents/MacOS/khor-desktop';executable.parent.mkdir(parents=True);executable.symlink_to(bins/'khor-desktop')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleExecutable':'khor-desktop','CFBundleIdentifier':'org.khor.rebuild.grid.lab','CFBundleName':'Khor Terminal Grid Lab','CFBundlePackageType':'APPL','NSHighResolutionCapable':True,'NSPrincipalClass':'NSApplication'}))
try:
    log=(root/'node.log').open('wb');node=subprocess.Popen([bins/'khor-node','serve',runtime,bins/'khor-session-host'],stdout=log,stderr=log,env=minimal);log.close()
    wait(lambda:(runtime/'node.json').exists() and node_call('Ping')['ok'])
    fixture=root/'controlled.rs';fixture.write_text('fn main() {\n    println!("中文 组合 é");\n}\n')
    created=node_call({'Create':{'request':'one-real-grid-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}});assert created['ok'];session=created['value']
    record=runtime/'sessions'/session['id']/'session.json';original=record.read_bytes()
    # The desktop proxy changes transport only; session.json remains Host authority.
    proxy=ControlledChannel(json.loads(original)['endpoint'])
    binding_path=runtime/'qa-proxy-origin.json'
    proxy_binding_bytes=json.dumps({'authority':json.loads(original)['endpoint'],'port':proxy.listener.getsockname()[1]}).encode()
    with binding_path.open('xb') as binding:
        proxy_binding=binding_path
        created_binding=os.fstat(binding.fileno());proxy_binding_identity=(created_binding.st_dev,created_binding.st_ino)
        binding.write(proxy_binding_bytes)
    assert record.read_bytes()==original
    offer=act('WriteOffer')['value']['offer']
    reply=act('InputOffered',request=str(offer['sequence']),offer=offer['nonce'],intent='launch-controlled-real-vim',bytes=list(b"/usr/bin/vi -u NONE -i NONE -n -c 'set number' -c 'syntax on' controlled.rs\n"));assert reply['ok'],'owned input request rejected'
    wait(lambda:act('ReceiptOffered',request=str(offer['sequence']),intent='launch-controlled-real-vim')['value']['receipt']['state']=='delivered')
    for name,size in [('wide','820x600'),('narrow','400x500')]:
        window={'report':root/f'{name}.json','commands':root/f'{name}-commands.json','image':root/f'{name}-grid.png'};windows.append(window)
        subprocess.run(['open','-n','-o',str(root/f'{name}.stdout'),'--stderr',str(root/f'{name}.stderr'),'--env',f'HOME={root/"home"}','--env',f'KHOR_QA_SESSION_PROXY_PORT={proxy.listener.getsockname()[1]}','--env',f'KHOR_QA_SESSION_PROXY_GENERATION={session["generation"]}','--env',f'KHOR_QA_SESSION_PROXY_RUNTIME={runtime}',str(bundle),'--args','--node-data',str(runtime),'--open-text',str(fixture),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size',size,'--appearance',('dark' if name=='narrow' else 'light')],check=True,timeout=20)
        wait(lambda:state(window)['stream_confirmed'] and state(window)['output_bytes']>100)
        command(window,grid=True)
        wait(lambda:state(window)['grid_open'] and state(window)['grid']['alternate'] and state(window)['grid']['nonblank']>20 and state(window)['grid']['wide']>0)
        assert state(window)['host_pid']==session['host_pid'] and state(window)['shell_pid']==session['shell_pid']
        command(window,capture_image=str(window['image']))
        wait(lambda:report(window)['image_ready'] and window['image'].exists())
    wide,narrow=windows
    command(wide,controller_action="acquire")
    wait(lambda:state(wide)['raw_control']['ready'] and state(wide)['raw_input_painted'])
    wait(lambda:act('TerminalInfo')['value']['geometry']!={'columns':80,'rows':24})
    def matching_geometry():
        actual=act('TerminalInfo')['value']['geometry']
        return all(state(window)['grid_dimensions']==[actual['columns'],actual['rows']] for window in windows)
    wait(matching_geometry)
    command(narrow,controller_action="acquire");time.sleep(.4)
    assert not state(narrow)['raw_control']['held'] and not state(narrow)['raw_control']['ready']
    first_sequence=state(wide)['raw_control']['next_sequence']
    command(wide,raw_text='i')
    wait(lambda:state(wide)['raw_control']['next_sequence']>first_sequence and not state(wide)['raw_control']['pending'] and state(wide)['raw_events']==0)
    burst=['界é']+['x']*200
    burst_sequence=state(wide)['raw_control']['next_sequence']
    started=time.monotonic();command(wide,raw_burst=burst)
    wait(lambda:state(wide)['raw_control']['next_sequence']>burst_sequence and state(wide)['raw_events']==0 and state(wide)['raw_control']['queued_bytes']==0 and not state(wide)['raw_control']['pending'])
    elapsed=time.monotonic()-started
    command(wide,raw_key='escape');command(wide,raw_text=':wq');command(wide,raw_key='enter')
    expected='界é'+'x'*200
    wait(lambda:(root/'controlled.rs').read_text().startswith(expected))
    wait(lambda:not state(wide)['grid']['alternate'])
    if report(wide)['terminal_engine'] == 'libghostty-vt':
        # A real shell writes a six-pixel PNG through the existing PTY. The
        # second observer must see it without taking control or sending input.
        (root/'kitty-show').write_bytes(
            b'\x1b[2J\x1b[H\x1b_Ga=T,t=d,f=100,i=23001,c=9,r=2,q=2,C=1;'
            b'iVBORw0KGgoAAAANSUhEUgAAAAYAAAABCAIAAAByq0inAAAAEElEQVR4nGP4z8AARAxIFAA42gX7AwcIlwAAAABJRU5ErkJggg=='
            b'\x1b\\\x1b[4;1H')
        (root/'kitty-delete').write_bytes(b'\x1b_Ga=d,d=I,i=23001,q=2;\x1b\\')
        for action,count in [('show',1),('delete',0)]:
            command(wide,raw_text='cat kitty-'+action)
            command(wide,raw_key='enter')
            wait(lambda:all(state(window)['grid']['images']==count for window in windows))
            image=root/f'kitty-{action}.png'
            command(wide,capture_image=str(image))
            wait(lambda:report(wide)['image_ready'] and image.exists())
            extra_images.append(image)
        assert not state(narrow)['raw_control']['held']
    command(wide,raw_text='printf RAW >>raw-effects.txt');command(wide,raw_key='enter')
    wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAW')
    proxy.deny.set();wait(lambda:not state(wide)['raw_control']['ready'])
    before=state(wide)['output_bytes'];queries=proxy.renew_queries
    command(wide,raw_text='printf HOLD >>raw-effects.txt');command(wide,raw_key='enter')
    wait(lambda:state(wide)['raw_control']['queued_bytes']>0)
    time.sleep(2.2)
    assert state(wide)['output_bytes']>=before and state(wide)['grid'] is not None
    assert (root/'raw-effects.txt').read_bytes()==b'RAW' and proxy.renew_queries-queries<=5
    proxy.deny.clear();wait(lambda:state(wide)['raw_control']['paused'])
    time.sleep(1.3);assert (root/'raw-effects.txt').read_bytes()==b'RAW'
    command(wide,resume_raw=True);wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAWHOLD')
    proxy.receipts.set();proxy.drop_next.set();queries=proxy.receipt_queries
    command(wide,raw_text='printf UNKNOWN >>raw-effects.txt');command(wide,raw_key='enter')
    wait(lambda:state(wide)['raw_control']['pending'] and state(wide)['raw_control']['paused'])
    command(wide,raw_text='printf DRAFT >>raw-effects.txt');time.sleep(2.2)
    assert state(wide)['raw_control']['pending'] and state(wide)['raw_control']['queued_bytes']>0
    assert state(wide)['raw_input_focused'] and proxy.receipt_queries-queries<=10
    assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLD'
    command(wide,controller_action="release");wait(lambda:not state(wide)['raw_control']['held'] and state(wide)['raw_control']['pending'])
    assert not state(wide)['raw_control']['ready']
    proxy.receipts.clear();wait(lambda:not state(wide)['raw_control']['pending'])
    time.sleep(1.3);assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLD'
    command(wide,controller_action="acquire");wait(lambda:state(wide)['raw_control']['held'])
    command(wide,resume_raw=True);wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWN')
    command(wide,raw_key='enter');wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFT')
    command(wide,raw_text='printf BAD >>raw-effects.txt\n');time.sleep(.4)
    assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFT'
    raw_image=root/'raw-controlled-grid.png';extra_images.append(raw_image)
    command(wide,capture_image=str(raw_image));wait(lambda:report(wide)['image_ready'] and raw_image.exists())
    command(wide,controller_action="release");wait(lambda:not state(wide)['raw_control']['held'])
    command(narrow,controller_action="acquire");wait(lambda:state(narrow)['raw_control']['ready'])
    command(wide,raw_text='printf BAD >>raw-effects.txt');command(wide,raw_key='enter');time.sleep(.4)
    assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFT'
    command(narrow,raw_text='printf NEXT >>raw-effects.txt');command(narrow,raw_key='enter')
    wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFTNEXT')
    # A cached inactive view cannot renew forever or reuse an expired proof.
    command(narrow,select_task=1);wait(lambda:report(narrow)['active_session'] is None)
    expires=time.monotonic()+40
    while not act('TerminalInfo')['value']['can_claim']:
        if time.monotonic()>expires:raise TimeoutError('inactive controller did not expire')
        time.sleep(.1)
    command(wide,discard_raw=True);command(wide,controller_action="acquire")
    wait(lambda:state(wide)['raw_control']['ready'] and state(wide)['raw_input_painted'])
    command(narrow,select_session=session['id']);wait(lambda:report(narrow)['active_session'] is not None and not state(narrow)['raw_control']['held'])
    command(narrow,raw_text='printf BAD >>raw-effects.txt');command(narrow,raw_key='enter');time.sleep(.4)
    assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFTNEXT'
    command(wide,raw_text='printf AFTER >>raw-effects.txt');command(wide,raw_key='enter')
    wait(lambda:(root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFTNEXTAFTER')
    command(wide,controller_action="release");wait(lambda:not state(wide)['raw_control']['held'])
    command(narrow,discard_raw=True);command(narrow,controller_action="acquire");wait(lambda:state(narrow)['raw_control']['ready'])
    proxy.deny.set();wait(lambda:not state(narrow)['raw_control']['ready'])
    command(narrow,raw_text='printf BAD >>raw-effects.txt');command(narrow,raw_key='enter')
    wait(lambda:state(narrow)['raw_control']['queued_bytes']>0)
    old_bound=record.read_bytes();changed=json.loads(old_bound);changed['generation']='confirmed-replacement';record.write_text(json.dumps(changed));record.chmod(0o600)
    for window in windows:wait(lambda window=window:state(window)['retired'] and state(window)['output_bytes']==0 and state(window)['raw_control']['queued_bytes']==0 and not state(window)['raw_control']['held'])
    record.write_bytes(old_bound);time.sleep(.6)
    for window in windows:assert state(window)['retired'] and state(window)['grid'] is None
    assert (root/'raw-effects.txt').read_bytes()==b'RAWHOLDUNKNOWNDRAFTNEXTAFTER'

    assert state(wide)['host_pid']==session['host_pid'] and state(narrow)['shell_pid']==session['shell_pid']
    assert record.read_bytes()==original
    observations={'host_authority_unchanged':True,'real_raw_input':True,'unicode_vim_burst_events':len(burst),'burst_seconds':round(elapsed,3),'actual_effects':'RAWHOLDUNKNOWNDRAFTNEXTAFTER','inactive_claim_expires_and_cannot_write':True,'early_release_preserves_original_receipt':True,'resource_withdrawal_clears_protected_input':True,'dropped_business_replies':proxy.dropped,'capacity_recovers_without_replay':True,'single_existing_host':True,'observer_cannot_write_or_claim':True,'multiline_text_rejected':True}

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
        if proxy_binding is not None and proxy_binding_bytes is not None:
            try:
                current_binding=proxy_binding.lstat()
                if proxy_binding.is_symlink() or (current_binding.st_dev,current_binding.st_ino)!=proxy_binding_identity or proxy_binding.read_bytes()!=proxy_binding_bytes:
                    raise RuntimeError('owned proxy binding changed; refusing cleanup')
                proxy_binding.unlink()
            except FileNotFoundError:pass
            except Exception as error:errors.append(error)
        if proxy:proxy.close()
        if node:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise errors[0]
for image in [window['image'] for window in windows]+extra_images:subprocess.run([bins/'khor-desktop','--verify-image',image],check=True,timeout=15)
if (root/'kitty-show').exists():
    subprocess.run(['xcrun','swift',Path(__file__).with_name('kitty-pixels.swift'),
                    root/'kitty-show.png',root/'kitty-delete.png'],check=True,timeout=90)
    observations['kitty_png_pixels_and_delete']=True
result={'passed':True,**observations,'decoded_images':len(windows)+len(extra_images)}
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
