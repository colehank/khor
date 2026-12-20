#!/usr/bin/env python3
"""Owned CLI -> read-only ACP -> real original Runtime/PTY.
Pass a fixed public adapter executable, or '-' for the explicit interoperability
fixture. No model, login, credentials or user history is used in either mode.
"""
import concurrent.futures,json,os,shlex,signal,socket,struct,subprocess,sys,time,uuid
from pathlib import Path
if len(sys.argv)>1 and sys.argv[1]=='--adapter':
    # This is a deliberately identified wire fixture. Product framing uses the
    # official SDK; fixed upstream compatibility is tested with the fourth arg.
    home=Path(os.environ['HOME']);last=None
    for line in sys.stdin:
        request=json.loads(line);method=request.get('method');rid=request.get('id')
        if rid is None:continue
        if method=='initialize':
            result={'protocolVersion':1,'agentCapabilities':{},'_meta':{'sessionRead':{'supported':True}},'agentInfo':{'name':'explicit read interoperability fixture','version':'1'}}
        elif method=='_session/read':
            params=request['params'];sid=params['sessionId'];paths=list((home/'.claude/projects').glob('*/'+sid+'.jsonl'))
            if len(paths)!=1:
                print(json.dumps({'jsonrpc':'2.0','id':rid,'error':{'code':-32602,'message':'fixture conversation not found'}}),flush=True);continue
            records=[json.loads(value) for value in paths[0].read_text().splitlines()]
            replay=params['replayFrom'];begin=0 if replay['type']=='start' else int(replay['cursorId'])
            for record in records[begin:]:
                role=record['type'];content=record['message']['content'];text=content if isinstance(content,str) else ''.join(item['text'] for item in content)
                print(json.dumps({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':sid,'update':{'sessionUpdate':'user_message_chunk' if role=='user' else 'agent_message_chunk','content':{'type':'text','text':text}}}}),flush=True)
            result={'cursorId':str(len(records))}
        else:
            raise RuntimeError('read-only observer attempted forbidden operation: '+str(method))
        print(json.dumps({'jsonrpc':'2.0','id':rid,'result':result}),flush=True)
    raise SystemExit(0)
if '--producer' in sys.argv:
    path=Path(sys.argv[2]);sid=sys.argv[3];cwd=sys.argv[4];tag=sys.argv[5];parent=None
    def record(role,text):
        global parent
        identifier=str(uuid.uuid4());message={'role':role,'content':text if role=='user' else [{'type':'text','text':text}]}
        if role=='assistant':message.update(id='msg_'+identifier,type='message',model='explicit-interop-fixture',stop_reason='end_turn',stop_sequence=None,usage={'input_tokens':1,'output_tokens':1})
        value={'type':role,'uuid':identifier,'parentUuid':parent,'sessionId':sid,'cwd':cwd,'version':'2.1.327','userType':'external','isSidechain':False,'timestamp':'2026-12-20T12:00:00.000Z','message':message}
        with path.open('a') as file:file.write(json.dumps(value)+'\n');file.flush();os.fsync(file.fileno())
        parent=identifier
    record('user',tag+':initial-user');record('assistant',tag+':initial-assistant');print('EXPLICIT CLI INTEROP FIXTURE READY',flush=True)
    for line in sys.stdin:
        line=line.rstrip('\r\n');record('user',line);record('assistant',tag+':received:'+line);print('FIXTURE ACK '+line,flush=True)
    raise SystemExit(0)
if not __debug__:raise RuntimeError('run without Python -O')
node_arg,host_arg,adapter_arg,root_arg=sys.argv[1:]
node_bin=Path(node_arg).resolve();host_bin=Path(host_arg).resolve();root=Path(root_arg).resolve();root.mkdir(mode=0o700);os.umask(0o077)
adapter_args=[]
if adapter_arg=='-':
    adapter=root/'explicit-read-fixture.py';adapter.write_text('#!/usr/bin/python3\n'+Path(__file__).read_text());adapter.chmod(0o700);adapter_args=['--adapter']
else:adapter=Path(adapter_arg).resolve()
(root/'home').mkdir();(root/'tmp').mkdir();project=root/'project';project.mkdir();runtime=root/'runtime';node=None;owned=[]
minimal={'HOME':str(root/'home'),'TMPDIR':str(root/'tmp'),'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','LANG':'C.UTF-8'}
def exact(stream,count):
    data=b''
    while len(data)<count:
        block=stream.recv(count-len(data))
        if not block:raise EOFError('incomplete owned response')
        data+=block
    return data
def call(endpoint,op,cookie=None):
    data=json.dumps({'version':1,'cookie':endpoint['cookie'] if cookie is None else cookie,'op':op}).encode()
    with socket.create_connection(('127.0.0.1',endpoint['port']),timeout=3) as stream:
        stream.settimeout(5);stream.sendall(struct.pack('>I',len(data))+data);count=struct.unpack('>I',exact(stream,4))[0]
        if count>256*1024:raise RuntimeError('oversized Runtime frame')
        return json.loads(exact(stream,count))
def wait(predicate,within=12):
    deadline=time.monotonic()+within
    while time.monotonic()<deadline:
        try:
            value=predicate()
            if value:return value
        except (OSError,EOFError,ValueError,KeyError,TypeError):pass
        time.sleep(.02)
    raise TimeoutError('owned CLI observation did not converge')
def rpc(op):return call(json.loads((runtime/'node.json').read_text()),op)
def scope(item):return {'session':item['session']['id'],'generation':item['session']['generation']}
def op(item,name,**fields):return rpc({name:{**scope(item),**fields}})
def target(item):return {**scope(item),'observation':item['binding']['id'],'native_id':item['binding']['native_id']}
def read(item,lease):return rpc({'CliObservationRead':{'target':target(item),'lease':lease,'revision':None,'cursor':None}})
def text(reply):
    assert reply['ok'] and reply['value']['kind']=='window',reply
    return '\n'.join(event.get('text',event.get('message','')) for event in reply['value']['window']['events'])
def opened(item,reader):
    response=wait(lambda:(r:=rpc({'CliObservationOpen':{'target':target(item),'reader':reader}}))['ok'] and r['value'].get('lease') and r)
    return response['value']['lease']
def close(item,lease):return rpc({'CliObservationClose':{'target':target(item),'lease':lease}})
def child_adapters(item):
    pid=item['session']['host_pid'];tasks=Path('/proc')/str(pid)/'task';result=[]
    if not Path('/proc/self').exists():
        listing=subprocess.run(['ps','-ww','-axo','pid=,ppid=,uid=,command='],capture_output=True,text=True,check=True,timeout=3)
        for line in listing.stdout.splitlines():
            fields=line.split(None,3)
            if len(fields)!=4 or int(fields[1])!=pid or int(fields[2])!=os.getuid():continue
            argv=shlex.split(fields[3])
            if argv and (argv[0]==str(adapter) or len(argv)>1 and argv[1]==str(adapter)):result.append(int(fields[0]))
        return result
    children=set()
    for task in tasks.iterdir():
        try:children.update((task/'children').read_text().split())
        except FileNotFoundError:pass
    for value in children:
        candidate=Path('/proc')/value
        try:
            if candidate.stat().st_uid==os.getuid():
                executable=(candidate/'exe').resolve()
                argv=(candidate/'cmdline').read_bytes().split(b'\0')
                if executable==adapter or argv and (os.fsdecode(argv[0])==str(adapter) or len(argv)>1 and os.fsdecode(argv[1])==str(adapter)):result.append(int(value))
        except OSError:pass
    return result
def raw(item,message,intent):
    lease=item['controller'];proof={'epoch':lease['epoch'],'token':item['controller_token']}
    ready=op(item,'ControllerStatus',proof=proof);assert ready['ok'];sequence=ready['value']['next_sequence'];assert sequence
    response=op(item,'InputControlled',proof=proof,request=str(sequence),intent=intent,bytes=list((message+'\n').encode()))
    assert response['ok'] or response['value'].get('state')=='unknown',response
    wait(lambda:(r:=op(item,'ReceiptOffered',request=str(sequence),intent=intent))['ok'] and r['value']['receipt']['state']=='delivered')
def cleanup_host(item):
    session=item['session'];pid=session['host_pid'];directory=runtime/'sessions'/session['id']
    try:call(session['endpoint'],{'End':scope(item)})
    except (OSError,EOFError):pass
    deadline=time.monotonic()+10;signalled=False
    while True:
        p=subprocess.run(['ps','-ww','-p',str(pid),'-o','stat=','-o','command='],capture_output=True,text=True,timeout=3)
        if p.returncode==1 and not p.stdout.strip():return
        p.check_returncode();fields=p.stdout.strip().split(None,1)
        if fields and fields[0].startswith('Z'):return
        if len(fields)!=2 or shlex.split(fields[1]) != [str(host_bin), str(directory)]:
            end=time.monotonic()+1
            while time.monotonic()<end:
                p=subprocess.run(['ps','-p',str(pid),'-o','stat='],capture_output=True,text=True,timeout=3)
                if p.returncode==1 and not p.stdout.strip() or p.stdout.strip().startswith('Z'):return
                time.sleep(.02)
            raise RuntimeError('refusing to signal an unrelated process')
        if time.monotonic()>deadline:
            if signalled:raise TimeoutError('owned CLI Host did not stop')
            os.kill(pid,signal.SIGTERM);signalled=True;deadline=time.monotonic()+3
        time.sleep(.02)
try:
    log=(root/'node.log').open('w');node=subprocess.Popen([node_bin,'serve',runtime,host_bin],env=minimal,stdout=log,stderr=log);log.close()
    wait(lambda:(runtime/'node.json').exists() and rpc('Ping')['ok'])
    sid='8f714ef2-c615-498b-9049-3a82657d67d1'
    for tag in ('ALPHA','BETA'):
        home=root/('profile-'+tag);home.mkdir(mode=0o700);directory=home/'.claude/projects'/str(project).replace('/','-');directory.mkdir(parents=True)
        history=directory/(sid+'.jsonl')
        response=rpc({'Create':{'request':'cli-'+tag,'cwd':str(project),'program':sys.executable,'args':[str(Path(__file__).resolve()),'--producer',str(history),sid,str(project),tag]}})
        if not response['ok']:
            confirmed=wait(lambda:(r:=rpc({'CreateReceipt':{'request':'cli-'+tag}}))['ok'] and r['value'].get('state')=='confirmed' and r)
            session_id=confirmed['value']['session']['id']
        else:session_id=response['value']['id']
        session=json.loads((runtime/'sessions'/session_id/'session.json').read_text())
        item={'session':session,'home':home,'history':history,'tag':tag};owned.append(item)
        wait(lambda:history.exists() and len(history.read_text().splitlines())==2)
        info=op(item,'TerminalInfo');assert info['ok'];epoch=info['value']['controller_epoch']
        spec={'native_id':sid,'program':str(adapter),'args':adapter_args,'home':str(home)};item['spec']=spec
        response=op(item,'CliObservationConfigure',request='configure-'+tag,expected=None,spec=spec);assert response['ok'],response
        confirmed=wait(lambda:(r:=op(item,'CliObservationReceipt',request='configure-'+tag))['ok'] and r['value']['state']=='configured' and r)
        item['binding']=confirmed['value']['binding']
        # Discovery/receipt inspection never starts a read adapter.
        assert op(item,'CliObservationInfo')['ok'] and not child_adapters(item)
        first_open=rpc({'CliObservationOpen':{'target':target(item),'reader':'same-window-name'}})
        assert first_open['ok'] and first_open['value']['lease'] is None, first_open
        item['lease']=opened(item,'same-window-name')
        ready=wait(lambda:(r:=read(item,item['lease']))['ok'] and r['value']['kind']=='window' and r['value']['window']['state']=='ready' and r)
        value=text(ready);assert tag+':initial-assistant' in value and ('BETA' if tag=='ALPHA' else 'ALPHA') not in value
        assert op(item,'TerminalInfo')['value']['controller_epoch']==epoch
        assert not (runtime/'sessions'/session['id']/'input-highwater.json').exists()
    alpha,beta=owned;second=opened(alpha,'second-window');wait(lambda:len(child_adapters(alpha))==1)
    initial_pid=child_adapters(alpha)[0]
    if Path('/proc/self').exists():
        metrics={}
        for item in owned:
            pid=child_adapters(item)[0]
            values=(Path('/proc')/str(pid)/'smaps_rollup').read_text().splitlines()
            metrics[item['tag']]={line.split(':',1)[0]:int(line.split()[1]) for line in values if line.startswith(('Rss:','Pss:'))}
        (root/'reader-memory-kib.json').write_text(json.dumps(metrics,indent=2))
    wrong=rpc({'CliObservationRead':{'target':target(beta),'lease':alpha['lease'],'revision':None,'cursor':None}})
    assert wrong['ok'] and wrong['value']['kind']=='reader_closed',wrong
    assert not call(alpha['session']['endpoint'],{'CliObservationInfo':scope(alpha)},cookie='untrusted')['ok']
    for item in owned:
        status=op(item,'TerminalInfo')['value'];token='explicit-controller-'+item['tag'];item['controller_token']=token
        response=op(item,'AcquireController',epoch=status['controller_epoch'],controller=token);assert response['ok'];item['controller']=response['value']
    raw(alpha,'first-input','first-cli-input')
    wait(lambda:'ALPHA:received:first-input' in text(read(alpha,second)))
    assert 'first-input' not in beta['history'].read_text()
    assert close(alpha,alpha['lease'])['ok'];assert child_adapters(alpha)==[initial_pid]
    assert close(alpha,second)['ok']
    new=opened(alpha,'same-window-name');assert new['token']!=alpha['lease']['token']
    assert close(alpha,alpha['lease'])['ok'];alpha['lease']=new
    wait(lambda:len(child_adapters(alpha))==1 and child_adapters(alpha)[0]!=initial_pid)
    wait(lambda:(r:=read(alpha,new))['ok'] and r['value']['kind']=='window' and r['value']['window']['state']=='ready')
    killed=child_adapters(alpha)[0];os.kill(killed,signal.SIGKILL)
    raw(alpha,'after-reader-kill','after-reader-kill')
    wait(lambda:'ALPHA:received:after-reader-kill' in text(read(alpha,new)),within=15)
    assert alpha['session']['shell_pid']==json.loads((runtime/'sessions'/alpha['session']['id']/'session.json').read_text())['shell_pid']
    path=runtime/'sessions'/alpha['session']['id']/'cli-observation-v1.json';saved=path.read_bytes();path.write_text('{')
    wait(lambda:(r:=read(alpha,new))['ok'] and r['value']['kind']=='authority_unconfirmed')
    path.write_bytes(saved)
    wait(lambda:(r:=read(alpha,new))['ok'] and r['value']['kind']=='window' and r['value']['window']['state']=='ready',within=15)
    changed=json.loads(saved);changed['spec']['home']=str(beta['home']);path.write_text(json.dumps(changed))
    wait(lambda:(r:=read(alpha,new))['ok'] and r['value']['kind']=='revoked')
    path.write_bytes(saved);time.sleep(.5)
    assert read(alpha,new)['value']['kind']=='revoked'
    assert rpc({'CliObservationOpen':{'target':target(alpha),'reader':'old-source-restore'}})['value']['lease'] is None
    raw(alpha,'after-source-revocation','after-source-revocation')
    wait(lambda:'ALPHA:received:after-source-revocation' in alpha['history'].read_text())
    assert text(read(beta,beta['lease'])).startswith('BETA:initial-user')
    assert close(beta,beta['lease'])['ok'];wait(lambda:not child_adapters(beta))
    beta_lease=opened(beta,'profile-identity-check')
    wait(lambda:(r:=read(beta,beta_lease))['ok'] and r['value']['kind']=='window')
    old_home=beta['home'].with_name('retired-profile-BETA');beta['home'].rename(old_home);beta['home'].mkdir(mode=0o700)
    wait(lambda:(r:=read(beta,beta_lease))['ok'] and r['value']['kind']=='revoked')
    beta['home'].rmdir();old_home.rename(beta['home'])
    assert read(beta,beta_lease)['value']['kind']=='revoked'
    raw(beta,'original-pty-after-profile-replacement','profile-replacement-pty')
    wait(lambda:'BETA:received:original-pty-after-profile-replacement' in beta['history'].read_text())
    wait(lambda:not child_adapters(beta))
    # Explicitly selecting the restored profile creates a NEW observation epoch.
    old_binding=beta['binding']
    response=op(beta,'CliObservationConfigure',request='explicit-reselect-BETA',expected=old_binding['id'],spec=beta['spec'])
    assert response['ok'],response
    confirmed=wait(lambda:(r:=op(beta,'CliObservationReceipt',request='explicit-reselect-BETA'))['ok'] and r['value']['state']=='configured' and r)
    beta['binding']=confirmed['value']['binding'];assert beta['binding']['id']!=old_binding['id']
    final_lease=opened(beta,'explicit-reselection')
    wait(lambda:(r:=read(beta,final_lease))['ok'] and r['value']['kind']=='window' and r['value']['window']['state']=='ready')
    record=runtime/'sessions'/beta['session']['id']/'cli-observation-v1.json';saved=record.read_bytes()
    assert rpc({'CliObservationWithdraw':{'target':target(beta)}})['ok']
    wait(lambda:not record.exists());record.write_bytes(saved);record.chmod(0o600)
    assert read(beta,final_lease)['value']['kind']=='revoked'
    assert rpc({'CliObservationOpen':{'target':target(beta),'reader':'restored-withdrawn-record'}})['value']['lease'] is None
    raw(beta,'after-explicit-observer-withdrawal','after-explicit-observer-withdrawal')
    wait(lambda:'BETA:received:after-explicit-observer-withdrawal' in beta['history'].read_text())
    wait(lambda:not child_adapters(beta))
    for item, expected in [(alpha,['first-input','after-reader-kill','after-source-revocation']),
                           (beta,['original-pty-after-profile-replacement','after-explicit-observer-withdrawal'])]:
        messages=[json.loads(line)['message']['content'] for line in item['history'].read_text().splitlines() if json.loads(line)['type']=='user']
        assert messages==[item['tag']+':initial-user']+expected, messages
    result={'passed':True,'profiles':2,'same_native_id_isolated':True,'two_views_one_adapter':True,'old_close_cannot_stop_new':True,'reader_failure_keeps_pty_writable':True,'source_uncertainty_recovers':True,'source_replacement_does_not_revive':True,'revocation_does_not_stop_original_pty':True,'profile_identity_replacement_stays_retired':True,'withdrawn_epoch_never_revives':True}
finally:
    errors=[]
    try:
        # A lost Create reply can precede publication to this test's owned list.
        # Include only records under this newly created private Runtime directory.
        known={item['session']['id'] for item in owned}
        for record in (runtime/'sessions').glob('*/session.json'):
            session=json.loads(record.read_text())
            if session['id'] not in known:
                assert record.parent.name==session['id']
                owned.append({'session':session})
        for item in owned:
            try:cleanup_host(item)
            except BaseException as error:errors.append(error)
    finally:
        if node is not None:
            if node.poll() is None:node.terminate()
            try:node.wait(timeout=10)
            except subprocess.TimeoutExpired:node.kill();node.wait(timeout=5)
    if errors:raise RuntimeError('owned Runtime cleanup failed') from errors[0]
(root/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
