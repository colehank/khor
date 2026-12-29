#!/usr/bin/env python3
"""Private G5 actual two-leg TLS/QUIC/PTY matrix; default output is scalar JSON."""
import argparse
import json
import os
from pathlib import Path
import signal
import socket
import sys
import time
from urllib.parse import urlparse
from types import SimpleNamespace
from g5_owner_controls import controlled
from g5_caller_observe import read as caller_read, publication as caller_publication
from g5_blackhole_observe import observe as observe_blackhole
from create_receipt import create_session
from g5_business_support import LegEvidence, Owned, slots, wait, lifecycle_rows, local_read_outcome
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'recovery'))
from relay_gate import RelayGate
from runtime_gate import RuntimeGate
from effect import wait_for_effect

CASES=('relay-second-leg','stale-hint','relay-recover','relay-unavailable','middle-freeze','forward-disabled','inflight-terminal-revoke','inflight-forward-revoke','owner-late-close')


def run_case(args,case):
    root=args.root/case;root.mkdir(mode=0o700)
    owned=Owned(root);leg=LegEvidence();gate=None
    runtime_gate=None;sessions=[];client=None;middle=None;reserve=None;releases=[];fault_started=None
    result=dict(case=case,passed=False,phase='setup',feature_required='peer-relay',slot_observations=[],local_read_mode='v1' if args.local_read_outcome_v1 else 'legacy')
    peer,node,host,relay=map(str,(args.peer,args.node,args.host,args.relay))
    def config(name,value):
        path=root/name;path.write_text(json.dumps(value));return path
    def admin(*argv):return owned.run(peer,*argv)
    def original(reply):
        assert reply['ok'],'original_read_refused'
        value=reply['value'];assert value['start']==0 and value['next']==len(value['bytes']) and not value['gap'],'cursor_changed'
    def read():
        started=time.monotonic()
        try:
            if args.caller_observation:
                result['phase']='caller-observation'
                reply,evidence=caller_read(owned,client,args.caller_observation)
                result['caller_observation']=evidence
                assert not evidence['errors'],'caller_observation_incomplete'
                assert evidence['consumer_received_within_budget'],'caller_result_after_five_seconds'
            else:reply=owned.act(client,dict(op='read',cursor=0),within=5)
            assert time.monotonic()-started<5,'business_deadline'
            original(reply);return reply
        finally:result['last_read_ms']=(time.monotonic()-started)*1000
    try:
        gate=RelayGate(on_data=leg.observe)
        token=root/'relay.token';token.write_text(os.urandom(24).hex()+'\n')
        relay_child=owned.launch(relay,'http',token,'127.0.0.1:0',gate.url)
        address=urlparse(owned.receive(relay_child)['listen_url']);gate.backend=(address.hostname,address.port)
        target_policy=config('target-network.json',dict(mode='relay_only',relay_url=gate.url,token_file='relay.token'))
        middle_policy=config('middle-network.json',dict(mode='auto_direct_relay',relay_url=gate.url,token_file='relay.token'))
        runtime=root/'runtime';runtime.mkdir(mode=0o700)
        serving=owned.launch(node,'serve',runtime,host);wait(lambda:(runtime/'node.json').exists())
        session=create_session(node,runtime,dict(request='g5-owned',cwd=str(root),program='/bin/sh',args=['-i']),sessions.append)
        runtime_gate=RuntimeGate(root/'gateway',runtime,session)
        a,m,b=(root/name for name in ('source','middle','target'))
        aid,mid,bid=[admin('init',data)['id'] for data in (a,m,b)]
        # A has exactly one distinct middle. B is paired only for inner TLS authority.
        for data,identities in ((a,(mid,bid)),(m,(aid,bid)),(b,(aid,mid))):
            for identity in identities:admin('pair',data,identity)
        admin('grant-terminal',b,runtime_gate.root,aid,session['id'],'write')
        retired_hint=None
        if case=='stale-hint':
            retired=owned.launch(peer,'serve-terminal-relay',b,'127.0.0.1:0',runtime_gate.root)
            previous=owned.receive(retired);assert previous['id']==bid
            retired_hint=previous['addresses'][0]
            retired.send_signal(signal.SIGTERM);assert retired.wait(timeout=5)==0,'retired_target_not_closed'
            reserve=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
            reserve.bind((retired_hint.rsplit(':',1)[0],int(retired_hint.rsplit(':',1)[1])))
            result['real_retired_hint_reserved_without_service']=True
        target=owned.launch(peer,'--network',target_policy,'serve-terminal-relay',b,'relay',runtime_gate.root)
        target_ready=owned.receive(target);assert target_ready['id']==bid and target_ready['addresses']==[],'target_has_ip_alternative'
        middle=owned.launch(peer,'--network',middle_policy,'serve-peer-relay',m,'127.0.0.1:0')
        middle_ready=owned.receive(middle);maddr=middle_ready['addresses'][0]
        socket.inet_aton(maddr.rsplit(':',1)[0]);assert int(maddr.rsplit(':',1)[1])>0,'first_leg_ip_missing'
        leg.bind(mid,bid)
        bg=admin('forward-allow',b,'target',config('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),60000)['grant']
        hint='relay'
        if case=='stale-hint':hint=retired_hint
        mg=admin('forward-allow',m,'middle',config('middle.json',dict(source=aid,target=bid,target_hint=hint,target_grant=bg,session=session['id'],generation=session['generation'])),60000)['grant']
        if case=='forward-disabled':admin('forward-revoke',m,mg)
        result['phase']='original-carrier-attach'
        attached_at=time.monotonic()
        # No network/Relay configuration on A: actual outer A→M is IP only.
        client=owned.launch(peer,'--observe-network',*(['--local-read-outcome-v1'] if args.local_read_outcome_v1 else []),'terminal-via',a,'127.0.0.1:0',mid,maddr,mg,bid,session['id'],session['generation'],'g5-view','write')
        if case=='forward-disabled':
            try:assert not owned.receive(client,5)['ok'],'disabled_forward_accepted'
            except EOFError:assert client.wait(timeout=1)!=0
            assert time.monotonic()-attached_at<5,'disabled_forward_deadline'
            assert not runtime_gate.calls and not (root/'effects').exists(),'disabled_forward_dispatched'
            assert not any(leg.snapshot()[key] for key in ('out_to_middle','out_to_target','in_from_middle','in_from_target')),'disabled_forward_second_leg_traffic'
            result.update(forwarding_refused=True,original_input_dispatches=0)
        else:
            attached=owned.receive(client,5)
            assert time.monotonic()-attached_at<5,'attach_deadline'
            assert attached['ok'],'attach_refused'
            assert all(attached['value']['session'][key]==session[key] for key in ('id','generation','host_pid','shell_pid')),'original_pty_changed'
            inner=attached['_network']['inner'];assert inner['mode']=='peer_relay' and not inner['local_addresses'],'inner_not_custom'
            assert inner['paths'] and all(path['kind']=='peer_relay' for path in inner['paths']),'inner_path_changed'
            assert leg.confirmed(),'second_leg_relay_not_proven'
            assert [slots(data) for data in (a,m,b)]==[1,1,1],'actual_slot_admission_missing'
            result.update(first_leg_ip_only=True,target_relay_only=True,second_leg_relay_confirmed=True,original_pty=True)
            assert owned.act(client,dict(op='write_ready'))['value']['writable'] is True
            result['phase']='original-input-once'
            until=time.monotonic()+8
            synthetic=b"printf '%07168d' 0; printf X >> effects\n" if args.caller_observation=='consumer-backpressure' else b'printf X >> effects\n'
            delivered=owned.act(client,dict(op='input',request='1',bytes=list(synthetic)))
            while not delivered['ok'] or delivered['value'].get('state')!='delivered':
                left=until-time.monotonic();assert left>0,'original_receipt_deadline'
                delivered=owned.act(client,dict(op='receipt',request='1'),within=min(5,left))
                if delivered['value'].get('state')!='delivered':time.sleep(min(.02,max(0,until-time.monotonic())))
            wait_for_effect(root/'effects',within=max(0,until-time.monotonic()))
            assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==1,'input_replayed'
            result['original_input_dispatches']=1
            read()
            if case in ('relay-recover','relay-unavailable','middle-freeze'):
                result['phase']='fault-original-read'
                entered,release=runtime_gate.pause_operation('Read',cursor=0);releases.append(release)
                calls_before=sum(kind=='Read' for kind,_ in runtime_gate.calls)
                started=time.monotonic();fault_started=started;pending=owned.observe(client,started,within=40 if args.observe_blackhole else 8);owned.send(client,dict(op='read',cursor=0))
                assert entered.wait(.5),'original_read_not_inflight'
                if case=='middle-freeze':
                    owned.freeze(middle);release.set()
                    time.sleep(.5)
                    assert client.poll() is None,'middle_freeze_closed_client'
                    middle.send_signal(signal.SIGCONT);owned.stopped.remove(middle)
                    result['middle_resumed']=True
                else:
                    before=gate.data_dropped;pongs=gate.control_pongs
                    gate.wedged=True;gate.probing=True;release.set()
                    wait(lambda:gate.data_dropped>before and gate.control_pongs>=pongs+2,within=min(1,max(0,started+5-time.monotonic())))
                    result.update(second_leg_dropped=gate.data_dropped-before,second_leg_control_pongs=gate.control_pongs-pongs)
                    if case=='relay-recover':gate.wedged=False
                left=started+5-time.monotonic();assert left>0,'business_deadline'
                try:
                    reply=pending.before(started+5)
                    assert time.monotonic()-started<5,'business_deadline'
                    if args.local_read_outcome_v1 and 'local_read_outcome' in reply:
                        local=local_read_outcome(reply)
                        assert local is not None,'malformed_local_read_outcome'
                        result.update(local_read_outcome=local,local_result_ms=(pending.completed-started)*1000,
                            local_result_before_five_seconds=pending.completed<started+5,
                            original_read_once=sum(kind=='Read' for kind,_ in runtime_gate.calls)==calls_before+1)
                        # Preserve the legacy remote-result line as red; local
                        # failure knowledge is a separately named contract.
                        raise AssertionError('local_failure_is_not_legacy_remote_result')
                    if case=='relay-unavailable':assert not reply['ok'],'unavailable_path_succeeded'
                    else:original(reply)
                except EOFError:
                    assert case=='relay-unavailable','recoverable_path_closed'
                result['fault_read_ms']=(time.monotonic()-started)*1000
                assert time.monotonic()-started<5,'business_deadline'
                assert sum(kind=='Read' for kind,_ in runtime_gate.calls)==calls_before+1,'original_read_replayed'
                result['original_read_once']=True
            if case in ('inflight-terminal-revoke','inflight-forward-revoke','owner-late-close'):
                control=SimpleNamespace(client=client,result=result,owned=owned,runtime_gate=runtime_gate,releases=releases,
                    peer=peer,a=a,m=m,b=b,aid=aid,mid=mid,bid=bid,maddr=maddr,mg=mg,session=session)
                try:client=controlled(case,control)
                finally:
                    if hasattr(control,'started') and 'controlled_read_ms' not in result:result['controlled_read_ms']=(time.monotonic()-control.started)*1000
            assert (root/'effects').read_bytes()==b'X','side_effect_changed'
        result['phase']='essential-services-before-close'
        assert all(child.poll() is None for child in (serving,relay_child,target,middle)),'essential_service_exited_early'
        result['essential_services_alive_before_close']=True
        result['phase']='close-and-eight-second-resource-gate'
        closed=time.monotonic()
        if client.poll() is None:
            client.stdin.close();client.wait(timeout=min(5,max(.001,closed+8-time.monotonic())))
        while time.monotonic()<closed+8:
            counts=[slots(data) for data in (a,m,b)]
            if not result['slot_observations'] or result['slot_observations'][-1]['counts']!=counts:
                if len(result['slot_observations'])>=32:raise RuntimeError('slot_observation_incomplete')
                result['slot_observations'].append(dict(elapsed_ms=(time.monotonic()-closed)*1000,counts=counts))
            if counts==[0,0,0]:break
            time.sleep(.02)
        assert time.monotonic()<closed+8 and [slots(data) for data in (a,m,b)]==[0,0,0],'resource_gate_failed'
        assert not gate.errors and not runtime_gate.errors,'fixture_io_error'
        result.update(passed=True,slots_reclaimed=True)
    except Exception as error:
        result.update(error=type(error).__name__,failure_stage=result['phase'])
        if fault_started is not None and result['phase']=='fault-original-read':result['fault_read_ms']=(time.monotonic()-fault_started)*1000
        if isinstance(error,AssertionError):result['assertion']=str(error)
        if owned.observers:
            if args.observe_blackhole:
                pending=owned.observers[-1]
                result['blackhole_natural_observation']=observe_blackhole(pending,owned.traces[pending.child.pid],
                    lambda:[slots(data) for data in (a,m,b)],
                    lambda:all(child.poll() is None for child in (serving,relay_child,target,middle)),
                    lambda:gate.wedged and gate.probing)
            result['response_observations']=[pending.finish() for pending in owned.observers]
            try:result['pre_harness_cleanup_slots']=[slots(data) for data in (a,m,b)]
            except OSError as slot_error:
                result['pre_harness_cleanup_slots']=None;result['pre_harness_slot_error']=type(slot_error).__name__
            result['harness_cleanup_after_send_ms']=(time.monotonic()-owned.observers[-1].started)*1000
    finally:
        if gate:gate.wedged=False
        for release in releases:release.set()
        errors=[]
        for child in owned.stopped:
            try:
                if child.poll() is None:child.send_signal(signal.SIGCONT)
            except OSError:errors.append("owned_resume_failed")
        for session in sessions:
            try:
                ended=owned.run(node,'request',root/'runtime',json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
                if not ended['ok']:errors.append('end_refused')
            except Exception:errors.append('end_failed')
        try:errors+=owned.cleanup()
        except Exception:errors.append("owned_cleanup_incomplete")
        if 'caller_observation' in result:
            result['caller_observation']['publication_after_cleanup']=caller_publication(owned.traces[client.pid])
        if runtime_gate:
            try:runtime_gate.close()
            except Exception:errors.append("runtime_cleanup_failed")
            if runtime_gate.errors:errors.append("runtime_fixture_error")
            allowed={'BarrierTimeout','ValueError','AssertionError','RuntimeError','TimeoutError'}
            result['runtime_fixture_errors']=[value if value in allowed else 'other_fixture_error' for value in runtime_gate.errors[:32]]
            if len(runtime_gate.errors)>32:errors.append('runtime_error_observation_incomplete')
            read_events=[row for row in runtime_gate.events if row.get('kind')=='Read']
            last=next((index for index in range(len(read_events)-1,-1,-1) if read_events[index]['event']=='admitted'),None)
            result['last_runtime_read_stages_ms']=None if last is None else {name:next(((row['at']-read_events[last]['at'])*1000 for row in read_events[last:] if row['event']==name),None) for name in ('admitted','node_request_sent','node_reply_received','client_reply_sent')}
            count=sum(kind=='Input' for kind,_ in runtime_gate.calls);result['final_input_dispatches']=count
            if count!=(0 if case=='forward-disabled' else 1):errors.append('final_input_count')
        if case!='forward-disabled':
            try:
                if (root/'effects').read_bytes()!=b'X':errors.append('post_shutdown_effect_changed')
                else:result['post_shutdown_effect_once']=True
            except OSError:errors.append('post_shutdown_effect_missing')
        if gate:
            try:gate.close()
            except Exception:errors.append("relay_cleanup_failed")
            if gate.errors:errors.append("relay_fixture_error")
        if reserve:reserve.close()
        if owned.observers and 'response_observations' not in result:result['response_observations']=[pending.finish() for pending in owned.observers]
        lifecycle=[]
        for trace in owned.traces.values():
            try:
                data=trace.snapshot()
                if b'terminal_via_lifecycle' in data:lifecycle.append(lifecycle_rows(data))
            except Exception:lifecycle.append(dict(events=None,incomplete=True));errors.append('lifecycle_trace_incomplete')
        result['terminal_via_lifecycle']=lifecycle if lifecycle else dict(events=None,incomplete=True)
        result['second_leg_packets']=leg.snapshot()
        if result['second_leg_packets']['foreign']:errors.append('foreign_relay_peer')
        if case=='forward-disabled' and any(result['second_leg_packets'][key] for key in ('out_to_middle','out_to_target','in_from_middle','in_from_target')):errors.append('disabled_forward_final_relay_traffic')
        if errors:result.update(passed=False,cleanup_errors=errors)
        (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    return result


def main():
    if not __debug__:raise RuntimeError('run without -O')
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','relay','root'):parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--case',choices=(*CASES,'all'),default='all')
    parser.add_argument('--observe-blackhole',action='store_true',help='Keep original relay-unavailable red and fault active; observe natural cleanup without more requests')
    parser.add_argument('--local-read-outcome-v1',action='store_true',help='Separate explicit local Read outcome comparison; never substitutes a local failure for the original remote-result gate')
    parser.add_argument('--caller-observation',choices=('normal','source-cpu-stop','consumer-backpressure'),help='Independent real healthy-carrier caller-cost/negative observation, only relay-second-leg')
    args=parser.parse_args()
    if args.caller_observation and (args.case!='relay-second-leg' or args.observe_blackhole):parser.error('--caller-observation requires only --case relay-second-leg')
    if args.observe_blackhole and args.case!='relay-unavailable':parser.error('--observe-blackhole requires --case relay-unavailable')
    for name in ('peer','node','host','relay'):setattr(args,name,getattr(args,name).resolve(strict=True))
    args.root=args.root.resolve();assert not args.root.exists(),'new_private_root_required'
    os.umask(0o077);args.root.mkdir(mode=0o700)
    rows=[run_case(args,case) for case in (CASES if args.case=='all' else (args.case,))]
    summary=dict(passed=all(row['passed'] for row in rows),cases=rows)
    (args.root/'summary.json').write_text(json.dumps(summary,indent=2)+'\n');print(json.dumps(summary))
    return 0 if summary['passed'] else 1


if __name__=='__main__':raise SystemExit(main())
