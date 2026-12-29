#!/usr/bin/env python3
"""Owned QA window physical memory and pointer-scroll measurements; same real PTY."""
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

import threading,statistics
memory_binary=Path(sys.argv[3]).resolve();memory_samples=[];sample_stop=threading.Event();memory_exceeded=threading.Event();sample_thread=None;measurements=[]
def memory(window):
    pid=report(window)['pid']
    ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','command='],capture_output=True,text=True,timeout=3)
    if str(window['report']) not in ps.stdout:raise RuntimeError('memory target is no longer the owned window')
    value=json.loads(subprocess.check_output([memory_binary,str(pid)],text=True,timeout=3));value['time']=time.monotonic();return value

def sample(window):
    while not sample_stop.wait(.1):
        try:
            value=memory(window);memory_samples.append(value)
            if value['physical_bytes']>256*1024*1024:
                memory_exceeded.set();pid=report(window)['pid']
                ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','command='],capture_output=True,text=True,timeout=3)
                if str(window['report']) in ps.stdout:os.kill(pid,signal.SIGTERM)
                return
        except (OSError,ValueError,subprocess.SubprocessError,RuntimeError):return

def own_wait(predicate,within=6):
    end=time.monotonic()+within
    while time.monotonic()<end:
        if memory_exceeded.is_set():raise RuntimeError('owned GUI exceeded 256MiB measurement safety ceiling')
        try:
            result=predicate()
            if result:return result
        except (OSError,ValueError,KeyError,TypeError):pass
        time.sleep(.02)
    raise TimeoutError('owned GUI response exceeded measurement deadline')

def measure(window,columns,rows):
    started=time.monotonic();first=len(memory_samples)
    assert act('ResizeTerminal',proof=proof,columns=columns,rows=rows)['ok']
    own_wait(lambda:state(window)['grid_dimensions']==[columns,rows] and state(window)['grid'] is not None)
    transition=time.monotonic()-started
    image=root/f'geometry-{columns}x{rows}.png';extra_images.append(image)
    command(window,capture_image=str(image));own_wait(lambda:report(window)['image_ready'] and image.exists())
    responses=[]
    for number in range(20):
        before=time.monotonic();command(window,grid_scroll_y=-32 if number%2==0 else 32,grid_scroll_x=-32 if number%2 else 0)
        own_wait(lambda:report(window)['command_serial']>=serial)
        responses.append(time.monotonic()-before);time.sleep(.08)
    values=memory_samples[first:];require=bool(values)
    if not require:raise RuntimeError('missing physical memory measurements')
    measurements.append({'columns':columns,'rows':rows,'physical_peak_bytes':max(v['physical_bytes'] for v in values),'resident_peak_bytes':max(v['resident_bytes'] for v in values),'resize_observation_seconds':round(transition,3),'scroll_reply_p50_ms':round(statistics.median(responses)*1000,2),'scroll_reply_max_ms':round(max(responses)*1000,2),'samples':len(values)})

try:
    log=(root/'node.log').open('wb');node=subprocess.Popen([bins/'khor-node','serve',runtime,bins/'khor-session-host'],stdout=log,stderr=log,env=minimal);log.close()
    wait(lambda:(runtime/'node.json').exists() and node_call('Ping')['ok'])
    session=node_call({'Create':{'request':'one-grid-performance-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}})['value']
    window={'report':root/'narrow.json','commands':root/'commands.json','image':root/'unused.png'};windows.append(window)
    subprocess.run(['open','-n','-o',str(root/'stdout'),'--stderr',str(root/'stderr'),'--env',f'HOME={root/"home"}',str(bundle),'--args','--node-data',str(runtime),'--session',session['id'],'--session-generation',session['generation'],'--acceptance-report',str(window['report']),'--acceptance-commands',str(window['commands']),'--window-size','400x500','--appearance','dark'],check=True,timeout=20)
    wait(lambda:state(window)['stream_confirmed']);command(window,grid=True);wait(lambda:state(window)['grid_open'])
    sample_thread=threading.Thread(target=sample,args=(window,),daemon=True);sample_thread.start()
    info=act('TerminalInfo')['value'];lease=act('AcquireController',epoch=info['controller_epoch'],controller='owned-performance-resizer')['value'];proof={'epoch':lease['epoch'],'token':'owned-performance-resizer'}
    measure(window,80,24)
    assert act('RenewController',proof=proof)['ok']
    measure(window,512,256)
    assert act('ReleaseController',proof=proof)['ok']
finally:
    sample_stop.set()
    if sample_thread:sample_thread.join(timeout=4)
    errors=[]
    try:
        for window in windows:
            try:stop_pid(report(window)['pid'],str(window['report']))
            except Exception as error:
                errors.append(error)
                # A hung measurement may be killed only after exact argv ownership.
                pid=report(window)['pid'];ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','command='],capture_output=True,text=True,timeout=3)
                if str(window['report']) in ps.stdout:os.kill(pid,signal.SIGKILL)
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
        (root/'measurements.json').write_text(json.dumps({'measurements':measurements,'peak_physical_bytes':max((v['physical_bytes'] for v in memory_samples),default=0),'safety_ceiling_exceeded':memory_exceeded.is_set(),'samples':len(memory_samples)},indent=2))
    if errors:raise errors[0]
for image in extra_images:subprocess.run([bins/'khor-desktop','--verify-image',image],check=True,timeout=15)
print(json.dumps({'measured':True,'qa_build':True,'same_pty':True,'measurements':measurements}))
