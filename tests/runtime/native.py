#!/usr/bin/env python3
"""Two real owned ACP processes through the official SDK and Runtime.
The --agent mode is an explicit wire interoperability fixture, not an AI agent.
All files and subprocesses belong to the supplied new private test directory.
"""
import concurrent.futures,json,os,signal,socket,struct,subprocess,sys,time
from pathlib import Path
if len(sys.argv)>1 and sys.argv[1]=='--agent':
    native='fixture-'+str(os.getpid());pending=None;permission_id=0
    for line in sys.stdin:
        value=json.loads(line);method=value.get('method');rid=value.get('id')
        if method is None:
            assert value.get('result',{}).get('outcome',{}).get('outcome')=='cancelled',value
            with open(sys.argv[2]+'.permissions','a') as record:record.write(str(rid)+'\n')
            continue
        if rid is None:
            if method=='session/cancel' and pending is not None:
                print(json.dumps({'jsonrpc':'2.0','id':pending,'result':{'stopReason':'cancelled'}}),flush=True)
                Path(sys.argv[2]+'.cancelled').write_text('cancelled');pending=None
            continue
        if method=='initialize':result={'protocolVersion':1,'agentCapabilities':{},'agentInfo':{'name':'interop fixture','version':'1'}}
        elif method=='session/new':
            permission_id+=1
            print(json.dumps({'jsonrpc':'2.0','id':'permission-'+str(permission_id),'method':'session/request_permission','params':{'sessionId':'another-conversation','toolCall':{'toolCallId':'fixture-foreign','title':'foreign fixture request','status':'pending'},'options':[{'optionId':'allow','name':'Allow fixture','kind':'allow_once'}]}}),flush=True)
            print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':native,'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':'initial stream'}}}}),flush=True)
            result={'sessionId':native}
        elif method=='session/prompt':
            params=value['params'];assert params['sessionId']==native
            permission_id+=1
            print(json.dumps({'jsonrpc':'2.0','id':'permission-'+str(permission_id),'method':'session/request_permission','params':{'sessionId':native,'toolCall':{'toolCallId':'fixture-own','title':'own fixture request','status':'pending'},'options':[{'optionId':'allow','name':'Allow fixture','kind':'allow_once'}]}}),flush=True)
            with open(sys.argv[2],'a') as effects:effects.write(json.dumps(params,ensure_ascii=False)+'\n')
            print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':native,'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':'fixture output'}}}}),flush=True)
            text=params['prompt'][0]['text']
            if text=='hold':pending=rid;continue
            reason=text if text in ['end_turn','cancelled','refusal','max_tokens','max_turn_requests'] else 'end_turn'
            result={'stopReason':reason}
        else:print(json.dumps({'jsonrpc':'2.0','id':rid,'error':{'code':-32601,'message':'not implemented'}}),flush=True);continue
        print(json.dumps({'jsonrpc':'2.0','id':rid,'result':result}),flush=True)
    sys.exit(0)
node_bin,host_bin,root=map(Path,sys.argv[1:]);root.mkdir(mode=0o700);os.umask(0o077)
(root/'home').mkdir();(root/'tmp').mkdir();runtime=root/'runtime';node=None;owned=[];passed=False;timings={}
env={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin','LANG':'C.UTF-8'}
def exact(s,n):
    result=b''
    while len(result)<n:
        chunk=s.recv(n-len(result))
        if not chunk:raise EOFError()
        result+=chunk
    return result
def call(ep,op):
    data=json.dumps({'version':1,'cookie':ep['cookie'],'op':op}).encode()
    with socket.create_connection(('127.0.0.1',ep['port']),timeout=3) as s:
        s.settimeout(5);s.sendall(struct.pack('>I',len(data))+data)
        return json.loads(exact(s,struct.unpack('>I',exact(s,4))[0]))
def wait(fn):
    end=time.monotonic()+12
    while time.monotonic()<end:
        try:
            result=fn()
            if result:return result
        except (OSError,EOFError,ValueError,KeyError):pass
        time.sleep(.01)
    raise TimeoutError('native fixture convergence')
def act(session,binding,op,**fields):
    return call(endpoint,{op:{'session':session['id'],'generation':session['generation'],'native_id':binding['native_id'],**fields}})
try:
    node=subprocess.Popen([str(node_bin),'serve',str(runtime),str(host_bin)],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    endpoint=wait(lambda:json.loads((runtime/'node.json').read_text()))
    for index in range(3):
        request='native-'+str(index)
        start={'start':{'request':request,'cwd':str(root),'program':sys.executable,'args':[str(Path(__file__).resolve()),'--agent',str(root/('effects'+str(index)))]},'home':str(root/'home')}
        response=call(endpoint,{'NativeCreate':start})
        if not response['ok']:
            response=wait(lambda:(r:=call(endpoint,{'NativeCreateReceipt':{'request':request}}))['ok'] and r['value'].get('state')=='confirmed' and r)
            resource=response['value']['resource']
        else:resource=response['value']
        descriptor=resource['session'];binding=resource['native'];owned.append((descriptor,binding))
        # The public descriptor is intentionally credential-free. Load only fixture-owned private record.
        session=json.loads((runtime/'sessions'/descriptor['id']/'session.json').read_text());owned[-1]=(session,binding)
        scope={'session':session['id'],'generation':session['generation']}
        if index==2:
            # No prompt was sent: source observation itself must retire old rights.
            wait(lambda:act(session,binding,'NativeRead',cursor=0)['ok'])
            path=runtime/'sessions'/session['id']/'native.json';saved=path.read_bytes()
            path.write_text('{')
            wait(lambda:not call(session['endpoint'],{'NativeRead':{**scope,'native_id':binding['native_id'],'cursor':0}})['ok'])
            assert call(session['endpoint'],{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}})['value']['input_ready'] is False
            path.write_bytes(saved)
            wait(lambda:(r:=act(session,binding,'NativeWriteOffer'))['ok'] and r['value']['input_ready'])
            replacement=json.loads(saved);replacement['native_id']='cold-replacement';temporary=path.with_suffix('.fixture');temporary.write_text(json.dumps(replacement));temporary.chmod(0o600);temporary.replace(path)
            assert not act(session,binding,'NativeWriteOffer')['ok']
            wait(lambda:call(session['endpoint'],{'NativeRead':{**scope,'native_id':binding['native_id'],'cursor':0}})['value']['revoked'])
            path.write_bytes(saved)
            value=call(session['endpoint'],{'NativeRead':{**scope,'native_id':binding['native_id'],'cursor':0}})['value']
            assert value['revoked'] and value['events']==[] and value['input_ready'] is False
            assert call(session['endpoint'],{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}})['value']['offer'] is None
            assert not (root/'effects2').exists()
            continue
        offer=wait(lambda:(r:=call(endpoint,{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}}))['ok'] and r['value']['offer'])
        prompt={'request':str(offer['sequence']),'offer':offer['nonce'],'intent':'intent-'+str(index),'text':'你好 '+str(index)}
        reply=act(session,binding,'NativePrompt',**prompt);assert reply['ok'],reply
        receipt=wait(lambda:(r:=act(session,binding,'NativeReceipt',request=prompt['request'],intent=prompt['intent']))['ok'] and r['value']['state']=='completed' and r)
        assert receipt['value']['native_id']==binding['native_id']
        assert act(session,binding,'NativePrompt',**prompt)['value']['state']=='completed'
        assert len((root/('effects'+str(index))).read_text().splitlines())==1
        output=act(session,binding,'NativeRead',cursor=0);assert output['ok'] and any(e['kind']=='agent_text' for e in output['value']['events']),output
        wait(lambda:len((root/('effects'+str(index)+'.permissions')).read_text().splitlines())>=2)
        assert sum(e['kind']=='notice' and '工具操作' in e.get('message','') for e in output['value']['events'])==1,output
        assert not call(endpoint,{'Input':{**scope,'request':'999','bytes':[120]}})['ok']
        assert not call(endpoint,{'WriteOffer':scope})['ok']
    assert owned[0][1]['native_id']!=owned[1][1]['native_id']
    session,binding=owned[0]
    def turn(text):
        scope={'session':session['id'],'generation':session['generation']}
        offer=wait(lambda:(r:=call(endpoint,{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}}))['ok'] and r['value']['offer']);assert offer
        prompt={'request':str(offer['sequence']),'offer':offer['nonce'],'intent':'turn-'+str(offer['sequence']),'text':text}
        reply=act(session,binding,'NativePrompt',**prompt);assert reply['ok']
        return prompt
    for reason in ['cancelled','refusal','max_tokens','max_turn_requests','end_turn']:
        prompt=turn(reason)
        r=wait(lambda:(r:=act(session,binding,'NativeReceipt',request=prompt['request'],intent=prompt['intent']))['ok'] and r['value']['state'] in ['completed','stopped'] and r)
        assert r['value']['stop_reason']==reason,r
        assert r['value']['state']==('completed' if reason=='end_turn' else 'stopped'),r
    for index in range(8):
        scope={'session':session['id'],'generation':session['generation']}
        offer=wait(lambda:(r:=call(endpoint,{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}}))['ok'] and r['value']['offer']);assert offer
        sequence=str(offer['sequence']);payload='parallel-'+str(index)
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            replies=list(pool.map(lambda intent:act(session,binding,'NativePrompt',request=sequence,offer=offer['nonce'],intent=intent,text=payload),['left-'+str(index),'right-'+str(index)]))
        outcomes=[]
        for intent in ['left-'+str(index),'right-'+str(index)]:
            response=wait(lambda:(r:=act(session,binding,'NativeReceipt',request=sequence,intent=intent))['ok'] and r['value']['state'] in ['completed','not_accepted'] and r)
            outcomes.append(response['value']['state'])
        assert sorted(outcomes)==['completed','not_accepted'],outcomes
        assert sum(payload in line for line in (root/'effects0').read_text().splitlines())==1
    prompt=turn('hold')
    wait(lambda:act(session,binding,'NativeRead',cursor=0)['value']['working'])
    cold=act(session,binding,'NativeReceipt',request='99999',intent='cold-read');assert cold['ok'] and cold['value']['state']=='unknown'
    started=time.monotonic();read=act(session,binding,'NativeRead',cursor=0);read_ms=(time.monotonic()-started)*1000;assert read['ok'] and read_ms<250
    started=time.monotonic();cancel=act(session,binding,'NativeCancel',request=prompt['request'],intent=prompt['intent']);cancel_ms=(time.monotonic()-started)*1000;assert cancel['ok'] and cancel_ms<250
    wait(lambda:(root/'effects0.cancelled').exists());cancel_effect_ms=(time.monotonic()-started)*1000;assert cancel_effect_ms<250
    wait(lambda:(r:=act(session,binding,'NativeReceipt',request=prompt['request'],intent=prompt['intent']))['ok'] and r['value']['stop_reason']=='cancelled')
    timings={'read_ms':read_ms,'cancel_ms':cancel_ms,'cancel_effect_ms':cancel_effect_ms}
    output=act(session,binding,'NativeRead',cursor=0)['value'];assert any(e.get('text')=='initial stream' for e in output['events'])
    # Confirmed replacement blocks this Host incarnation, including after old metadata restoration.
    path=runtime/'sessions'/session['id']/'native.json';saved=path.read_bytes();replacement=json.loads(saved);replacement['native_id']='replacement'
    scope={'session':session['id'],'generation':session['generation']};offer=wait(lambda:(r:=call(endpoint,{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}}))['ok'] and r['value']['offer']);assert offer
    path.write_text(json.dumps(replacement))
    assert not act(session,binding,'NativeWriteOffer')['ok']
    wait(lambda:call(session['endpoint'],{'NativeRead':{**scope,'native_id':binding['native_id'],'cursor':0}})['value']['revoked'])
    rejected=call(session['endpoint'],{'NativeRead':{**scope,'native_id':binding['native_id'],'cursor':0}})
    assert rejected['ok'] and rejected['value']['revoked'] and rejected['value']['events']==[],rejected
    path.write_bytes(saved)
    assert call(endpoint,{'NativeWriteOffer':{**scope,'native_id':binding['native_id']}})['value']['input_ready'] is False
    assert 'must not execute' not in (root/'effects0').read_text()

    assert not act(owned[0][0],owned[1][1],'NativeRead',cursor=0)['ok']
    passed=True
finally:
    errors=[]
    try:
        for session,_ in owned:
            try:call(session['endpoint'],{'End':{'session':session['id'],'generation':session['generation']}})
            except (OSError,EOFError):pass
        for session,_ in owned:
            for key in ('host_pid','shell_pid'):
                pid=session[key];marker=str(runtime/'sessions'/session['id']) if key=='host_pid' else str(root/'effects')
                deadline=time.monotonic()+10;signalled=False
                try:
                    while True:
                        ps=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=3)
                        if ps.returncode==1 and not ps.stdout.strip():break
                        ps.check_returncode();fields=ps.stdout.strip().split(None,1)
                        if not fields or fields[0].startswith('Z'):break
                        if time.monotonic()>deadline:
                            if len(fields)!=2 or marker not in fields[1]:raise RuntimeError('refusing to signal unrelated process')
                            if signalled:raise TimeoutError('owned native process cleanup')
                            try:os.kill(pid,signal.SIGTERM)
                            except ProcessLookupError:break
                            signalled=True;deadline=time.monotonic()+3
                        time.sleep(.02)
                except BaseException as error:errors.append(error)
    finally:
        if node is not None:
            node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise RuntimeError('owned native process cleanup failed') from errors[0]
if passed:print(json.dumps({'passed':True,'profiles':len(owned),'identity_replay_stream_stops_cancel_replacement':True,**timings}),flush=True)
