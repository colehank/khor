#!/usr/bin/env python3
"""Opt-in real TLS/QUIC Read choice; no synthetic protocol or quality samples."""
import argparse
import fcntl
import json
import mmap
import os
from pathlib import Path
import select
import signal
import struct
import subprocess
import sys
import time
from urllib.parse import urlparse
from create_receipt import create_session
from local_trace import LocalTrace
from read_choice_observe import observations
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'recovery'))
from relay_gate import RelayGate
from runtime_gate import RuntimeGate


def check_counts(user_reads, target_reads, sentinel_reads, events, *, choice):
    """Compare independent dispatch observations; missing evidence is never zero."""
    if any(type(v) is not int or v<0 for v in (user_reads,target_reads,sentinel_reads)):
        raise AssertionError('read_counts_incomplete')
    if choice:
        assert user_reads==6 and target_reads==10 and sentinel_reads==1,'actual_read_cap'
        for stage,count in (('episode_started',1),('candidate_prepared_read_only',1),
                            ('candidate_read_measured',3),('selected_read_only',1)):
            assert events.count(stage)==count,'choice_trace_incomplete_or_over_cap'
    else:
        assert user_reads==6 and target_reads==6 and sentinel_reads==0 and not events,'extra_read_on_healthy_or_default'


def shutdown_diagnostics(data):
    allowed={'signal_received','foreground_dropped_endpoint_close_started','endpoint_close_finished'}
    rows=[]
    for line in data.splitlines():
        try:value=json.loads(line)
        except (ValueError,UnicodeDecodeError):
            if b'read_choice_shutdown' in line:raise ValueError('shutdown_diagnostic_invalid')
            continue
        if not isinstance(value,dict) or 'read_choice_shutdown' not in value:continue
        row=value['read_choice_shutdown']
        if (not isinstance(row,dict) or set(row)!={'stage','elapsed_us'}
                or row['stage'] not in allowed or type(row['elapsed_us']) is not int
                or not 0<=row['elapsed_us']<2**64 or len(rows)>=3
                or (rows and row['elapsed_us']<rows[-1]['elapsed_us'])):
            raise ValueError('shutdown_diagnostic_invalid')
        rows.append(row)
    return rows


def check_new_binding(original, current):
    # End preserves both fields; that alone is not a stale-generation premise.
    assert all(isinstance(v.get(k),str) and v[k] for v in (original,current) for k in ('id','generation')),'generation_binding_incomplete'
    assert original['id']!=current['id'] and original['generation']!=current['generation'],'new_binding_not_established'


def within_resource_gate(elapsed, counts):
    return (type(elapsed) in (int,float) and 0<=elapsed<8
            and isinstance(counts,list) and len(counts)==3
            and all(type(v) is int and v==0 for v in counts))


def main():
    if not __debug__:raise RuntimeError('run without -O')
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','relay','interposer','root'):
        parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--case',choices=('baseline','healthy','choose','revoke','cancel','generation','candidate-loss','candidate-loss-kill','lease-unsupported'),required=True)
    parser.add_argument('--observe-choice',action='store_true')
    args=parser.parse_args();os.umask(0o077)
    root=args.root.resolve();root.mkdir(mode=0o700)
    peer,node,host,relay,interposer=(str(getattr(args,k).resolve()) for k in ('peer','node','host','relay','interposer'))
    children=[];buffers={};traces={};sessions=[];relay_gate=RelayGate();runtime_gate=None;mapping=None
    result=dict(passed=False,case=args.case,phase='setup',feature_required='peer-relay',samples=[],slot_observations=[])
    fixture_started=time.monotonic();middle_fault_at=None
    def launch(argv,env=None):
        child=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
        children.append(child);buffers[child.pid]=b'';traces[child.pid]=LocalTrace(child.stderr)
        return child
    def receive(child,within=9):
        until=time.monotonic()+within
        while b'\n' not in buffers[child.pid]:
            left=until-time.monotonic()
            if left<=0 or not select.select([child.stdout],[],[],left)[0]:raise TimeoutError('response_missing')
            block=os.read(child.stdout.fileno(),262144)
            if not block:raise EOFError('child_exited')
            buffers[child.pid]+=block
        line,buffers[child.pid]=buffers[child.pid].split(b'\n',1);return json.loads(line)
    def run(*cmd):
        value=subprocess.run([peer,*map(str,cmd)],capture_output=True,timeout=15)
        if value.returncode:raise RuntimeError('admin_refused')
        return json.loads(value.stdout)
    def wait(check,within=8):
        until=time.monotonic()+within
        while time.monotonic()<until:
            if check():return
            time.sleep(.01)
        raise TimeoutError('fixture_condition')
    def act(child,value):
        started=time.monotonic();child.stdin.write((json.dumps(value)+'\n').encode());child.stdin.flush()
        reply=receive(child);return reply,(time.monotonic()-started)*1000
    def config(name,value):
        path=root/name;path.write_text(json.dumps(value));return path
    def stages(child):
        rows=[]
        for line in traces[child.pid].snapshot().splitlines():
            try:value=json.loads(line)
            except ValueError:continue
            if isinstance(value,dict) and 'read_choice' in value:rows.append(value['read_choice']['stage'])
        return rows
    def slots(data):
        count=0
        for i in range(8):
            path=data/('peer-relay-slot-%d.lock'%i)
            if not path.exists():continue
            with path.open('r+b') as file:
                try:fcntl.flock(file,fcntl.LOCK_EX|fcntl.LOCK_NB)
                except BlockingIOError:count+=1
        return count
    def read(child):
        reply,elapsed=act(child,dict(op='read',cursor=0))
        result['samples'].append(dict(elapsed_ms=elapsed,ok=reply['ok'],network=reply.get('_network')))
        if reply['ok']:
            value=reply['value'];assert value['start']==0 and value['next']==len(value['bytes']) and not value['gap'],'cursor_or_gap'
        return reply
    try:
        token=root/'relay.token';token.write_text(os.urandom(24).hex()+'\n')
        relay_child=launch([relay,'http',token,'127.0.0.1:0',relay_gate.url])
        parsed=urlparse(receive(relay_child)['listen_url']);relay_gate.backend=(parsed.hostname,parsed.port)
        profile=config('auto.json',dict(mode='auto_direct_relay',relay_url=relay_gate.url,token_file='relay.token'))
        runtime=root/'runtime';runtime.mkdir(mode=0o700)
        launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
        session=create_session(node,runtime,dict(request='read-choice',cwd=str(root),program='/bin/sh',args=['-i']),sessions.append)
        runtime_gate=RuntimeGate(root/'gateway',runtime,session)
        arrivals=[];runtime_gate.on_read=lambda scope:arrivals.append(scope.get('cursor'))
        a,m,b=(root/name for name in ('source','middle','target'))
        aid,mid,bid=[run('init',data)['id'] for data in (a,m,b)]
        for data,ids in ((a,(mid,bid)),(m,(aid,bid)),(b,(aid,mid))):
            for identity in ids:run('pair',data,identity)
        run('grant-terminal',b,runtime_gate.root,aid,session['id'],'write')
        target=launch([peer,*([] if args.case=='lease-unsupported' else ['--allow-read-candidate-lease']),'--network',profile,'serve-terminal-relay',b,'127.0.0.1:0',runtime_gate.root]);baddr=receive(target)['addresses'][0]
        middle=launch([peer,'serve-peer-relay',m,'127.0.0.1:0']);maddr=receive(middle)['addresses'][0]
        bg=run('forward-allow',b,'target',config('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),60000)['grant']
        mg=run('forward-allow',m,'middle',config('middle.json',dict(source=aid,target=bid,target_hint=baddr,target_grant=bg,session=session['id'],generation=session['generation'])),60000)['grant']
        plan=config('fallback.json',dict(enabled=True,middle=mid,hint=maddr,grant=mg))
        gate_path=root/'udp-gate';gate_path.write_bytes(struct.pack('QQQ',0 if args.case=='healthy' else 4|(int(baddr.rsplit(':',1)[1])<<16),0,0))
        with gate_path.open('r+b') as file:mapping=mmap.mmap(file.fileno(),24)
        client=launch([peer,'--network',profile,'--peer-relay-fallback',plan,*([] if args.case=='baseline' else ['--foreground-read-choice']),'terminal',a,'127.0.0.1:0',bid,baddr,session['id'],session['generation'],'choice-view','write'],dict(os.environ,LD_PRELOAD=interposer,KHOR_TEST_UDP_GATE=str(gate_path),KHOR_DIAG_TRACE='1',KHOR_QA_READ_CHOICE_OBSERVE='1' if args.observe_choice else '0'))
        attached=receive(client);assert attached['ok'],'attach_refused'
        expected='ip' if args.case=='healthy' else 'relay'
        assert any(p['kind']==expected and p['selected'] for p in attached['_network']['after']['paths']),'primary_carrier_not_reached'
        before=act(client,dict(op='write_ready'))[0];assert before['ok'] and before['value']['writable']
        original_offer=before['value']['next_request']
        initial_reads=len(arrivals);sentinels=arrivals.count(2**64-1)
        relay_gate.data_delay=0 if args.case=='healthy' else .075
        result['phase']='trigger'
        for _ in range(2):assert read(client)['ok'],'primary_read_failed'
        if args.case in ('baseline','healthy','lease-unsupported'):
            for _ in range(4):assert read(client)['ok']
            check_counts(6,len(arrivals)-initial_reads,arrivals.count(2**64-1)-sentinels,stages(client),choice=False)
            result['extra_reads']=0
        else:
            wait(lambda:'candidate_prepared_read_only' in stages(client),within=.8)
            result['phase']='observe'
            # Freeze user cadence in advance; no extra primary requests for sampling.
            # Three paired real Reads span >=2s while the oldest completion stays <2s.
            episode_at=time.monotonic()
            for offset in (0,.7,1.4):
                time.sleep(max(0,episode_at+offset-time.monotonic()))
                assert read(client)['ok'],'paired_primary_read_failed'
            time.sleep(max(0,episode_at+2.05-time.monotonic()))
            wait(lambda:stages(client).count('candidate_read_measured')==3,within=.5)
            result['phase']='selection'
            selected=read(client);assert selected['ok'],'selected_read_failed'
            assert any(p['selected'] and p['kind']=='peer_relay' for p in selected['_network']['after']['paths']),'actual_peer_carrier_not_used'
            check_counts(6,len(arrivals)-initial_reads,arrivals.count(2**64-1)-sentinels,stages(client),choice=True)
            # Six user Reads + one sentinel + three measured duplicates, exactly.
            result.update(extra_reads=4,selected=True)
            observed=len(arrivals);time.sleep(.25);assert len(arrivals)==observed,'idle_business_probe'
            result['phase']='invalidate'
            if args.case=='revoke':
                run('revoke-terminal',b,aid,session['id'])
                try:assert not read(client)['ok'],'revoked_read_accepted'
                except EOFError:assert client.wait(timeout=7)!=0
            elif args.case=='generation':
                ended=subprocess.run([node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}})],capture_output=True,timeout=8)
                assert ended.returncode==0 and json.loads(ended.stdout)['ok'],'end_failed'
                # End preserves generation and retained output remains readable.
                # Do not reinterpret its legitimate EOF as an authorization failure.
                result['end_preserves_generation']=True
                client.stdin.close();assert client.wait(timeout=7)==0
                next_session=create_session(node,runtime,dict(request='read-choice-next',cwd=str(root),program='/bin/sh',args=['-i']),sessions.append)
                check_new_binding(session,next_session)
                runtime_gate.add_session(next_session)
                run('grant-terminal',b,runtime_gate.root,aid,next_session['id'],'read')
                result['phase']='old-generation-against-new-binding'
                before_stale=len(runtime_gate.calls)
                stale=launch([peer,'terminal',a,'127.0.0.1:0',bid,baddr,next_session['id'],session['generation'],'stale-view','read'])
                try:assert receive(stale)['ok'] is False,'old_generation_accepted'
                except EOFError:assert stale.wait(timeout=7)!=0
                if stale.poll() is None:
                    stale.stdin.close();stale.wait(timeout=7)
                assert len(runtime_gate.calls)==before_stale,'old_generation_dispatched_to_node'
                # Positive control: the same real new Session accepts its own generation.
                current=launch([peer,'terminal',a,'127.0.0.1:0',bid,baddr,next_session['id'],next_session['generation'],'current-view','read'])
                assert receive(current)['ok'],'new_generation_not_authorized'
                assert read(current)['ok'],'new_generation_read_failed'
                current.stdin.close();assert current.wait(timeout=7)==0
                result.update(old_generation_rejected=True,old_generation_node_dispatches=0,new_generation_read_confirmed=True)
            elif args.case=='cancel':
                entered,release=runtime_gate.pause_operation('Read',cursor=0)
                client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
                assert entered.wait(.5),'inflight_read_not_observed'
                cancel_started=time.monotonic()
                client.send_signal(signal.SIGINT)
                try:
                    assert client.wait(timeout=1)==0,'cancel_exit_failed'
                finally:
                    result['cancel_observation']=dict(elapsed_ms=(time.monotonic()-cancel_started)*1000,
                        exited=client.poll() is not None,exit_code=client.poll())
                    release.set()
                assert client.stdout.read()==b'', 'cancelled_late_reply_escaped'
                result['inflight_cancel']=True
            elif args.case in ('candidate-loss','candidate-loss-kill'):
                middle_fault_at=time.monotonic()
                result['middle_fault']='sigkill' if args.case=='candidate-loss-kill' else 'sigterm'
                if args.case=='candidate-loss-kill':middle.kill()
                else:middle.terminate()
                middle.wait(timeout=3)
                result['middle_exit_elapsed_ms']=(time.monotonic()-middle_fault_at)*1000
                assert read(client)['ok'],'candidate_loss_did_not_return_to_primary'
                result['candidate_loss_primary_recovered']=True
        if client.poll() is None and args.case not in ('revoke','generation'):
            ready=act(client,dict(op='write_ready'))[0]
            assert ready['ok'] and ready['value']['writable'] and ready['value']['next_request']==original_offer,'writer_stolen'
            command=b'printf X >> effects\n'
            sent=act(client,dict(op='input',request='1',bytes=list(command)))[0]
            assert sent['ok'],'original_input_refused'
            wait(lambda:(root/'effects').exists() and (root/'effects').read_bytes()==b'X')
            assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==1,'input_replayed'
            result['original_input_dispatches']=1
        if client.poll() is None:
            if not client.stdin.closed:client.stdin.close()
            assert client.wait(timeout=7)==0
        result['phase']='slots-reclaimed'
        def reclaimed():
            counts=[slots(data) for data in (a,m,b)]
            rows=result['slot_observations']
            if not rows or rows[-1]['owned_counts']!=counts:
                if len(rows)>=32:raise RuntimeError('slot_observation_incomplete')
                rows.append(dict(elapsed_ms=(time.monotonic()-fixture_started)*1000,owned_counts=counts))
            return counts==[0,0,0]
        resource_started=time.monotonic()
        try:
            wait(reclaimed)
            final_counts=[slots(data) for data in (a,m,b)]
            assert within_resource_gate(time.monotonic()-resource_started,final_counts),'resource_gate_expired'
            result['resource_gate_passed']=True
        except (TimeoutError,AssertionError):
            result['resource_gate_passed']=False
            result['resource_gate_elapsed_ms']=(time.monotonic()-resource_started)*1000
            if args.case in ('candidate-loss','candidate-loss-kill'):
                # Observation after a failed gate cannot turn this sample green.
                observation_until=time.monotonic()+35
                result['reclaimed_after_failed_gate']=False
                while time.monotonic()<observation_until:
                    if reclaimed():
                        result['reclaimed_after_failed_gate']=True
                        result['release_since_middle_fault_ms']=(time.monotonic()-middle_fault_at)*1000
                        break
                    time.sleep(.05)
            raise
        if middle_fault_at is not None:
            result['release_since_middle_fault_ms']=(time.monotonic()-middle_fault_at)*1000
        assert not relay_gate.errors,'relay_fixture_error'
        result.update(passed=True,slots_reclaimed=True,choice_stages=stages(client),actual_target_reads=len(arrivals)-initial_reads)
    except Exception as error:
        result.update(failure=type(error).__name__,failure_detail=str(error))
    finally:
        errors=[]
        for session in sessions:
            try:
                ended=subprocess.run([node,'request',root/'runtime',json.dumps({'End':{'session':session['id'],'generation':session['generation']}})],capture_output=True,timeout=8)
                # Already-ended generation is checked in that scenario above.
                if ended.returncode and args.case!='generation':errors.append('end_failed')
            except Exception:errors.append('end_exception')
        for child in reversed(children):
            try:
                if child.poll() is None:
                    if not child.stdin.closed:child.stdin.close()
                    try:child.wait(timeout=7)
                    except subprocess.TimeoutExpired:child.terminate();child.wait(timeout=3)
            except Exception:errors.append('child_shutdown_failed')
        if runtime_gate:
            try:runtime_gate.close()
            except Exception:errors.append('runtime_gate_close_failed')
        relay_gate.close()
        if mapping:mapping.close()
        for index,child in enumerate(children):
            try:
                traces[child.pid].reader.join(timeout=1)
                if traces[child.pid].reader.is_alive():raise RuntimeError('trace_not_closed')
                data=traces[child.pid].snapshot()
                (root/('child-%d.stderr'%index)).write_bytes(data)
                if 'client' in locals() and child is client:
                    result['shutdown_observations']=shutdown_diagnostics(data)
                    result['choice_stages']=stages(client)
                    if args.observe_choice:
                        result['choice_observation_applicable']=args.case!='baseline'
                        result['choice_observation']=None if args.case=='baseline' else observations(data)
                        if result['choice_observation'] is not None and result['choice_observation']['incomplete']:errors.append('choice_observation_incomplete')
            except Exception:errors.append('trace_incomplete')
        if 'original_input_dispatches' in result:
            try:
                if (root/'effects').read_bytes()!=b'X':errors.append('post_shutdown_effect_changed')
            except OSError:errors.append('post_shutdown_effect_missing')
        if 'actual_target_reads' in result and len(arrivals)-initial_reads!=result['actual_target_reads']:
            errors.append('late_target_read_after_shutdown')
        if runtime_gate and runtime_gate.errors:errors.append('runtime_fixture_error')
        if errors:result.update(passed=False,cleanup_errors=errors)
        (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
        print(json.dumps(result))
    return 0 if result['passed'] else 1


if __name__=='__main__':sys.exit(main())
