#!/usr/bin/env python3
"""Real PTY controller fencing and resize. All processes/files belong to this fixture."""
import concurrent.futures,fcntl,json,os,signal,socket,struct,subprocess,sys,time
from pathlib import Path
from owned_process import stop_owned_process
if not __debug__:raise RuntimeError('run without Python -O')
node_bin,host_bin,root=map(lambda value:Path(value).resolve(),sys.argv[1:4]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;session=None
minimal={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','LANG':'C.UTF-8'}
def exact(stream,count):
    data=b''
    while len(data)<count:
        chunk=stream.recv(count-len(data))
        if not chunk:raise EOFError('incomplete reply')
        data+=chunk
    return data
def call(endpoint,op,cookie=None):
    payload=json.dumps({'version':1,'cookie':endpoint['cookie'] if cookie is None else cookie,'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(payload))+payload)
        count=struct.unpack('>I',exact(stream,4))[0]
        if count>256*1024:raise RuntimeError('oversized reply')
        return json.loads(exact(stream,count))
def wait(predicate,within=10):
    deadline=time.monotonic()+within
    while time.monotonic()<deadline:
        try:
            value=predicate()
            if value:return value
        except (OSError,ValueError,EOFError,KeyError):pass
        time.sleep(.01)
    raise TimeoutError('owned Runtime state did not converge')
def node_call(op):return call(json.loads((runtime/'node.json').read_text()),op)
def scope():return {'session':session['id'],'generation':session['generation']}
def act(name,**args):return node_call({name:{**scope(),**args}})
def info():
    reply=act('TerminalInfo');assert reply['ok'],reply;return reply['value']
def delivered(request,intent):
    return wait(lambda:(reply:=act('ReceiptOffered',request=str(request),intent=intent))['ok'] and reply['value']['receipt']['state']=='delivered')
def send(proof,request,intent,text):return act('InputControlled',proof=proof,request=str(request),intent=intent,bytes=list(text.encode()))
def stop_owned_hosts():
    parent=runtime/'sessions'
    if not parent.exists():return
    for directory in parent.iterdir():
        path=directory/'session.json'
        if not path.exists():continue
        owned=json.loads(path.read_text())
        if owned['id']!=directory.name:raise RuntimeError('owned session cleanup identity changed')
        try:call(owned['endpoint'],{'End':{'session':owned['id'],'generation':owned['generation']}})
        except (OSError,EOFError,ValueError):pass
        stop_owned_process(owned['host_pid'],str(directory))
try:
    log=(root/'node.log').open('wb');node=subprocess.Popen([node_bin,'serve',runtime,host_bin],env=minimal,stdout=log,stderr=log);log.close()
    wait(lambda:(runtime/'node.json').exists() and node_call('Ping')['ok'])
    created=node_call({'Create':{'request':'controller-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}});assert created['ok'];session=created['value']
    directory=runtime/'sessions'/session['id'];endpoint=json.loads((directory/'session.json').read_text())['endpoint']
    initial=info();assert initial['geometry']=={'columns':80,'rows':24} and not initial['held'] and initial['can_claim']
    assert not (runtime/'remote-terminal.lock').exists() and not (directory/'input-highwater.json').exists()
    original_offer=act('WriteOffer')['value']['offer']
    # A controller handoff with no input must invalidate a previously issued offer
    # without allocating a sequence or changing the input high-water mark.
    handoff=act('AcquireController',epoch=initial['controller_epoch'],controller='geometry-only')['value']
    handoff_proof={'epoch':handoff['epoch'],'token':'geometry-only'}
    recovered=act('AcquireController',epoch=initial['controller_epoch'],controller='geometry-only')['value']
    assert recovered['epoch']==handoff['epoch'] and recovered['next_sequence']==handoff['next_sequence']
    assert act('ResizeTerminal',proof=handoff_proof,columns=93,rows=39)['ok']
    assert act('ReleaseController',proof=handoff_proof)['ok']
    stale=act('InputOffered',request=str(original_offer['sequence']),offer=original_offer['nonce'],intent='geometry-only-stale',bytes=list(b'printf BAD >>effects.txt\n'))
    assert not stale['ok'] and stale['value']['state']=='not_accepted'
    fresh=act('WriteOffer')['value']['offer']
    assert fresh['sequence']==original_offer['sequence'] and fresh['nonce']!=original_offer['nonce']
    assert not (root/'effects.txt').exists() and not (directory/'input-highwater.json').exists()
    original_offer=fresh;initial=info()
    intents=['window-one','window-two']
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        replies=list(pool.map(lambda token:act('AcquireController',epoch=initial['controller_epoch'],controller=token),intents))
    assert sum(reply['ok'] for reply in replies)==1
    winner=next(index for index,reply in enumerate(replies) if reply['ok']);lease=replies[winner]['value']
    proof={'epoch':lease['epoch'],'token':intents[winner]};wrong={'epoch':lease['epoch'],'token':intents[1-winner]}
    assert not call(endpoint,{'ResizeTerminal':{**scope(),'proof':proof,'columns':100,'rows':40}},cookie='unauthorized')['ok']
    assert not act('ResizeTerminal',proof=wrong,columns=100,rows=40)['ok']
    assert info()['geometry']==initial['geometry']
    assert act('ResizeTerminal',proof=proof,columns=100,rows=40)['value']=={'columns':100,'rows':40}
    assert not act('ResizeTerminal',proof=proof,columns=0,rows=40)['ok'] and info()['geometry']=={'columns':100,'rows':40}
    assert not act('WriteOffer')['value']['input_ready'] and act('WriteOffer')['value']['offer'] is None
    rejected=act('InputOffered',request=str(lease['next_sequence']),offer=original_offer['nonce'],intent='other-window-input',bytes=list(b'printf BAD >>effects.txt\n'))
    assert not rejected['ok'] and rejected['value']['state']=='not_accepted'
    request=lease['next_sequence'];reply=send(proof,request,'first-controlled-input','stty size >size.txt; printf x >>effects.txt\n');assert reply['ok']
    delivered(request,'first-controlled-input');wait(lambda:(root/'size.txt').read_text().split()==['40','100'] and (root/'effects.txt').read_bytes()==b'x')
    assert (root/'effects.txt').read_bytes()==b'x'
    assert not act('ReleaseController',proof=wrong)['ok'] and act('ControllerStatus',proof=proof)['ok']
    assert act('ReleaseController',proof=proof)['ok']
    assert not act('AcquireController',epoch=initial['controller_epoch'],controller=intents[winner])['ok']
    late=act('InputOffered',request=str(request+1),offer=original_offer['nonce'],intent='old-offer-after-release',bytes=list(b'printf BAD >>effects.txt\n'))
    assert not late['ok'] and late['value']['state']=='not_accepted'
    assert (root/'effects.txt').read_bytes()==b'x'

    assert not act('ResizeTerminal',proof=proof,columns=40,rows=10)['ok'] and info()['geometry']=={'columns':100,'rows':40}
    second=act('AcquireController',epoch=info()['controller_epoch'],controller='replacement-window');assert second['ok']
    second_proof={'epoch':second['value']['epoch'],'token':'replacement-window'}
    delivered(request,'first-controlled-input')
    assert not send(proof,second['value']['next_sequence'],'retired-controller','printf BAD >>effects.txt\n')['ok']
    request2=second['value']['next_sequence'];assert send(second_proof,request2,'replacement-input','printf x >>effects.txt\n')['ok'];delivered(request2,'replacement-input')
    wait(lambda:(root/'effects.txt').read_bytes()==b'xx')
    assert act('ReleaseController',proof=second_proof)['ok']
    # Per-session state is independent, including when a gateway starts later.
    other=node_call({'Create':{'request':'independent-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}})['value']
    other_scope={'session':other['id'],'generation':other['generation']}
    other_info=node_call({'TerminalInfo':other_scope})['value']
    other_lease=node_call({'AcquireController':{**other_scope,'epoch':other_info['controller_epoch'],'controller':'other-session'}})['value']
    other_proof={'epoch':other_lease['epoch'],'token':'other-session'}
    assert node_call({'ResizeTerminal':{**other_scope,'proof':other_proof,'columns':77,'rows':31}})['ok']
    assert info()['geometry']=={'columns':100,'rows':40} and not info()['held']
    # Probing must never create/truncate the gateway file or mistake an unsafe
    # record for an absent or released gateway.
    gateway_file=runtime/'remote-terminal.lock'
    assert not gateway_file.exists()
    marker=runtime/'private-marker'
    marker.write_bytes(b'preserve')
    def unsafe_gateway():
        assert not act('TerminalInfo')['ok']
        assert not act('AcquireController',epoch=second_proof['epoch']+1,controller='unsafe')['ok']
    gateway_file.symlink_to(marker.name)
    unsafe_gateway()
    gateway_file.unlink()
    gateway_file.mkdir(mode=0o700)
    unsafe_gateway()
    gateway_file.rmdir()
    gateway_file.write_bytes(b'unmodified')
    gateway_file.chmod(0o640)
    unsafe_gateway()
    gateway_file.chmod(0o600)
    assert info()['can_claim']
    assert gateway_file.read_bytes()==b'unmodified' and marker.read_bytes()==b'preserve'
    # A crashed legacy gateway leaves an unlocked file. A live gateway cannot
    # evict an already acquired local controller; new claims remain conservative.
    gateway=subprocess.Popen([sys.executable,'-c',"import fcntl,sys,time; f=open(sys.argv[1],'a+b'); fcntl.flock(f,fcntl.LOCK_EX); print('ready',flush=True); time.sleep(60)",str(runtime/'remote-terminal.lock')],stdout=subprocess.PIPE,text=True,env=minimal)
    try:
        assert gateway.stdout.readline().strip()=='ready'
        assert node_call({'ResizeTerminal':{**other_scope,'proof':other_proof,'columns':78,'rows':32}})['ok']
        assert node_call({'ControllerStatus':{**other_scope,'proof':other_proof}})['ok']
        assert not info()['can_claim']
    finally:
        gateway.kill();gateway.wait(timeout=5);gateway.stdout.close()
    assert info()['can_claim']
    # The existing gateway owns admission: local windows may not steal its terminal.
    lock=(runtime/'remote-terminal.lock').open('a+b')
    os.chmod(runtime/'remote-terminal.lock',0o600);fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
    try:
        current=info();assert not current['held'] and not current['can_claim']
        assert not act('AcquireController',epoch=current['controller_epoch'],controller='cannot-steal-gateway')['ok']
    finally:fcntl.flock(lock,fcntl.LOCK_UN);lock.close()
    assert gateway_file.read_bytes()==b'unmodified'
    expiry_offer=act('WriteOffer')['value']['offer']
    current=info();assert current['can_claim'];last=act('AcquireController',epoch=current['controller_epoch'],controller='last-window');assert last['ok']
    expired_proof={'epoch':last['value']['epoch'],'token':'last-window'}
    # Querying/recovering the same claim must not renew its original deadline.
    time.sleep(30.05)
    assert not act('ControllerStatus',proof=expired_proof)['ok']
    assert not act('AcquireController',epoch=current['controller_epoch'],controller='last-window')['ok']
    assert not act('ResizeTerminal',proof=expired_proof,columns=90,rows=30)['ok']
    assert info()['can_claim']
    after_expiry=act('InputOffered',request=str(expiry_offer['sequence']),offer=expiry_offer['nonce'],intent='expired-control-stale-offer',bytes=list(b'printf BAD >>effects.txt\n'))
    assert not after_expiry['ok'] and after_expiry['value']['state']=='not_accepted'
    assert act('WriteOffer')['value']['offer']['sequence']==expiry_offer['sequence']
    assert node_call({'History':{'session':session['id']}})['value']['session']['host_pid']==session['host_pid']
    assert node_call({'History':{'session':session['id']}})['value']['session']['shell_pid']==session['shell_pid']
    assert (root/'effects.txt').read_bytes()==b'xx'
finally:
    try:stop_owned_hosts()
    finally:
        if node:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
result={'passed':True,'concurrent_claim_single_winner':True,'wrong_writer_resize_denied':True,'actual_pty_size':[40,100],'actual_effects':2,'retired_controller_denied':True,'gateway_admission_preserved':True,'same_host_and_shell':True,'old_offer_fenced_without_advancing_input':True,'real_expiry_fences_old_offer':True,'independent_session_geometry':True,'gateway_start_crash_residual':True}
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
