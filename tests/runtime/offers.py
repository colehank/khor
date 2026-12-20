#!/usr/bin/env python3
"""Real Runtime writer intents, including independent concurrent connections."""
import concurrent.futures, json, os, signal, socket, struct, subprocess, sys, time
from pathlib import Path
if not __debug__: raise RuntimeError('run without Python -O')
node_binary, host_binary, root = [Path(value).resolve() for value in sys.argv[1:4]]
root.mkdir(mode=0o700); os.umask(0o077)
(root/'home').mkdir(); (root/'tmp').mkdir()
runtime=root/'runtime'; node=None; session=None
minimal_env={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','LANG':'C.UTF-8'}
def exact(stream, count):
    data=b''
    while len(data)<count:
        chunk=stream.recv(count-len(data))
        if not chunk:raise EOFError('Runtime reply incomplete')
        data+=chunk
    return data
def call(endpoint, op, cookie=None):
    data=json.dumps({'version':1,'cookie':endpoint['cookie'] if cookie is None else cookie,'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(data))+data)
        count=struct.unpack('>I',exact(stream,4))[0]
        if count>256*1024:raise RuntimeError('oversized Runtime reply')
        return json.loads(exact(stream,count))
def node_call(op):return call(json.loads((runtime/'node.json').read_text()),op)
def start_node():
    log=(root/'node.log').open('ab')
    process=subprocess.Popen([node_binary,'serve',runtime,host_binary],stdout=log,stderr=log,env=minimal_env)
    log.close()
    deadline=time.monotonic()+20
    while time.monotonic()<deadline:
        if process.poll() is not None:raise RuntimeError('owned Node startup failed')
        try:
            endpoint=json.loads((runtime/'node.json').read_text())
            if endpoint['pid']==process.pid and call(endpoint,'Ping')['ok']:return process
        except (OSError,ValueError,EOFError):pass
        time.sleep(.02)
    process.terminate();process.wait(timeout=10);raise TimeoutError('owned Node startup')
def wait_effects(count):
    deadline=time.monotonic()+10
    while time.monotonic()<deadline:
        if (root/'effects.txt').exists() and (root/'effects.txt').read_bytes()==b'x'*count:return
        time.sleep(.01)
    raise RuntimeError('actual Shell effect count did not match accepted intents')
def scope():return {'session':session['id'],'generation':session['generation']}
def offer():
    deadline=time.monotonic()+10
    while time.monotonic()<deadline:
        reply=node_call({'WriteOffer':scope()})
        if reply['ok'] and reply['value']['input_ready'] and reply['value']['offer']:
            return reply['value']['offer']
        time.sleep(.01)
    raise TimeoutError('current writer offer not confirmed')
def submit(value,intent,payload):
    return node_call({'InputOffered':{**scope(),'request':str(value['sequence']),'offer':value['nonce'],'intent':intent,'bytes':list(payload)}})
def query(request,intent):return node_call({'ReceiptOffered':{**scope(),'request':str(request),'intent':intent}})
def delivered(request,intent):
    deadline=time.monotonic()+10
    while time.monotonic()<deadline:
        reply=query(request,intent)
        if reply['ok']:
            value=reply['value']
            assert set(value)=={'request','intent','receipt'}
            assert set(value['receipt'])=={'generation','digest','state'}
            assert value['request']==str(request) and value['intent']==intent
            assert value['receipt']['generation']==session['generation']
            if value['receipt']['state']=='delivered':return value
        time.sleep(.01)
    raise TimeoutError('original intent outcome did not become confirmed')
def no_offer(value):
    if isinstance(value,dict):
        assert not {'offer','nonce','intent','offered'} & set(value)
        for child in value.values():no_offer(child)
    elif isinstance(value,list):
        for child in value:no_offer(child)
def stop_owned_hosts():
    parent=runtime/'sessions'
    if not parent.exists():return
    for directory in parent.iterdir():
        record_path=directory/'session.json'
        if not record_path.exists():continue
        record=json.loads(record_path.read_text())
        if record['id']!=directory.name:raise RuntimeError('owned session cleanup identity changed')
        try:call(record['endpoint'],{'End':{'session':record['id'],'generation':record['generation']}})
        except (OSError,EOFError,ValueError):pass
        deadline=time.monotonic()+10;signalled=False
        while True:
            process=subprocess.run(['ps','-ww','-p',str(record['host_pid']),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=3)
            if process.returncode==1 and not process.stdout.strip():break
            process.check_returncode();fields=process.stdout.strip().split(None,1)
            if not fields or fields[0].startswith('Z'):break
            if len(fields)!=2 or str(directory) not in fields[1]:raise RuntimeError('refusing to signal an unrelated process')
            if time.monotonic()>deadline:
                if signalled:raise TimeoutError('owned Host cleanup did not finish')
                try:os.kill(record['host_pid'],signal.SIGTERM)
                except ProcessLookupError:break
                signalled=True;deadline=time.monotonic()+5
            time.sleep(.02)
try:
    node=start_node()
    created=node_call({'Create':{'request':'offers-shell','cwd':str(root),'program':'/bin/sh','args':['-i']}})
    assert created['ok'];session=created['value']
    endpoint=json.loads((runtime/'sessions'/session['id']/'session.json').read_text())['endpoint']
    assert not call(endpoint,{'WriteOffer':scope()},cookie='not-authorized')['ok']
    assert not node_call({'WriteOffer':{**scope(),'generation':'wrong-generation'}})['ok']
    before=node_call({'Read':{**scope(),'cursor':2**64-1}})
    assert before['ok'];no_offer(before['value'])
    assert set(before['value'])<={'start','next','gap','bytes','exited','input_ready'}
    no_offer(node_call({'History':{'session':session['id']}})['value'])
    # Original operations retain their strict three-field response shape.
    legacy=node_call({'Input':{**scope(),'request':'1','bytes':[]}})
    assert legacy['ok'] and set(legacy['value'])=={'generation','digest','state'}
    initial={'sequence':1,'nonce':'not-a-current-offer'}
    assert not submit(initial,'cannot-claim-legacy',b'')['ok']
    payload=b'printf x >> effects.txt\n'; winners=[]
    for index in range(16):
        value=offer();intents=[f'intent-{index}-a',f'intent-{index}-b']
        # Every submit opens a distinct TCP connection and independently authenticates.
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            replies=list(pool.map(lambda intent:submit(value,intent,payload),intents))
        assert sum(reply['ok'] for reply in replies)==1
        winner=intents[next(i for i,reply in enumerate(replies) if reply['ok'])]
        loser=next(intent for intent in intents if intent!=winner)
        delivered(value['sequence'],winner);wait_effects(index+1)
        assert not query(value['sequence'],loser)['ok']
        assert not node_call({'Receipt':{**scope(),'request':str(value['sequence'])}})['ok']
        assert not node_call({'Input':{**scope(),'request':str(value['sequence']),'bytes':list(payload)}})['ok']
        assert not submit(value,winner,b'printf BAD >> effects.txt\n')['ok']
        # Same intent only returns its original receipt, without another Shell write.
        assert submit(value,winner,payload)['ok'];wait_effects(index+1)
        winners.append((value,winner))
    # A known intent cannot be rebound to the next allocated sequence.
    fresh=offer();assert not submit(fresh,winners[0][1],payload)['ok']
    # A user-confirmed new intent may legitimately send identical text once more.
    assert submit(fresh,'explicit-new-intent',payload)['ok']
    delivered(fresh['sequence'],'explicit-new-intent');wait_effects(17)
    # Node restart retains the original Host and request outcomes.
    node.terminate();node.wait(timeout=10);node=start_node()
    retained=node_call({'History':{'session':session['id']}})['value']['session']
    assert retained['host_pid']==session['host_pid'] and retained['shell_pid']==session['shell_pid']
    for value,intent in winners:delivered(value['sequence'],intent)
    # End can race final publication; retry the read, never replace or restart the session.
    assert node_call({'End':scope()})['ok']
    deadline=time.monotonic()+10
    while True:
        final=node_call({'Read':{**scope(),'cursor':0}})
        if final['ok'] and final['value']['exited']:break
        if time.monotonic()>deadline:raise TimeoutError('original final output not published')
        time.sleep(.02)
    for value,intent in winners:
        delivered(value['sequence'],intent)
        assert not node_call({'Receipt':{**scope(),'request':str(value['sequence'])}})['ok']
    # Once the Host has exited, damaged disk binding is uncertainty, never
    # authoritative proof that an already executed input was not accepted.
    stop_owned_hosts()
    value,intent=winners[0]
    record_path=runtime/'sessions'/session['id']/'receipts'/str(value['sequence'])
    original=record_path.read_bytes();record=json.loads(original)
    def replace_record(value):
        staging=record_path.with_name(record_path.name+'.qa-new')
        staging.write_text(json.dumps(value));staging.chmod(0o600);staging.replace(record_path)
    try:
        for damage in ('missing','different','invalid-state'):
            changed=json.loads(original)
            if damage=='missing':changed.pop('offered')
            elif damage=='different':changed['offered']['intent']='unrelated-intent'
            else:changed['offered']['state']='damaged'
            replace_record(changed)
            reply=query(value['sequence'],intent)
            assert not reply['ok']
            assert not isinstance(reply.get('value'),dict) or reply['value'].get('state')!='not_accepted'
        replace_record(json.loads(original));delivered(value['sequence'],intent)
    finally:
        replace_record(json.loads(original))
    wait_effects(17)
finally:
    try:stop_owned_hosts()
    finally:
        if node is not None:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
result={'passed':True,'parallel_distinct_intents_single_winner':16,'actual_shell_effects':17,'legacy_aliases_rejected':32,'node_restart_retains_host':True,'final_receipts_bound_to_original_intent':True,'old_read_wire_has_no_offer':True,'damaged_offline_receipts_remain_unknown':3}
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
