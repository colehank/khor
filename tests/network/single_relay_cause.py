#!/usr/bin/env python3
"""Owned-loopback single NativeAuto/old-connection/sibling cause controls; no build."""
import argparse
import json
import math
import os
from pathlib import Path
import socket
import subprocess
import sys
import time
sys.dont_write_bytecode=True
from tcp_scope import TcpScope

PREFIX='p2p::recovery_tests::single_relay_cause::'
CASES={'native_single_no_ip_healthy_sibling':'single_healthy',
       'native_single_no_ip_restart_original':'single_restart',
       'native_single_no_ip_primary_path_loss':'single_path_loss',
       'native_single_no_ip_primary_connection_loss':'single_connection_loss'}
STAGES={'relay_started','primary_dispatched','sibling_dispatched','sibling_original_stream_open',
        'original_budget_begin','primary_read_begin','primary_read_returned','relay_stop_begin','relay_stopped',
        'same_origin_restarted','primary_path_close_begin','primary_path_closed','primary_path_close_refused',
        'healthy_no_fault','sibling_reply','cleanup_begin','cleanup_finished','primary_path_close_unsupported',
        'primary_path_missing','primary_path_inspection','primary_connection_close_begin','primary_connection_closed'}


def observation(stderr,case):
    records=[]
    for line in stderr.splitlines():
        if not line.startswith(b'{"single_relay_cause":'):continue
        value=json.loads(line);assert set(value)=={'single_relay_cause'};records.append(value['single_relay_cause'])
    assert len(records)==1,'single Relay test did not execute exactly once'
    value=records[0]
    assert set(value)=={'case','passed','primary','sibling','primary_dispatches','sibling_dispatches','fault_injected',
        'original_open','sibling_open','identity_preserved','probe_eligible','probe_attempts','cleanup_ok',
        'trace_overflow','elapsed_ms','events','fault_status','native_auto_hint','registrations_before','registrations_after',
        'probe_pool_only_eligible','strict_native_auto_eligible','legacy_native_auto_eligible'}
    assert value['case']==case and case in CASES.values()
    for key in ('passed','fault_injected','original_open','sibling_open','identity_preserved','cleanup_ok','trace_overflow'):
        assert type(value[key]) is bool
    for key in ('probe_eligible','probe_pool_only_eligible','strict_native_auto_eligible','legacy_native_auto_eligible'):
        assert value[key] is None or type(value[key]) is bool
    assert value['native_auto_hint'] is None or value['native_auto_hint'] is True
    for key in ('registrations_before','registrations_after'):
        assert (key=='registrations_before' and value[key] is None) or (type(value[key]) is int and 0<=value[key]<=64)
    assert value['probe_attempts'] is None or (type(value['probe_attempts']) is int and 0<=value['probe_attempts']<=3)
    assert value['fault_status'] in ('not_reached','not_requested','injected','unsupported','path_missing')
    assert value['fault_injected']==(value['fault_status']=='injected')
    if value['fault_status'] in ('unsupported','path_missing'):assert case=='single_path_loss' and not value['passed']
    assert value['primary'] in ('not_attempted','reply','invalid_reply','unresponsive','deadline','transport_or_policy_error')
    assert value['sibling'] in ('not_attempted','reply','deadline','transport_or_fixture_error')
    for key in ('primary_dispatches','sibling_dispatches'):assert type(value[key]) is int and 0<=value[key]<=1
    elapsed=value['elapsed_ms'];assert type(elapsed) in (float,int) and math.isfinite(elapsed) and elapsed>=0
    assert isinstance(value['events'],list) and 0<len(value['events'])<=64
    previous=-1
    for row in value['events']:
        assert set(row)=={'at_ms','stage'} and row['stage'] in STAGES
        clock=row['at_ms'];assert type(clock) in (float,int) and math.isfinite(clock) and previous<=clock<=elapsed
        previous=clock
    stages=[row['stage'] for row in value['events']]
    if value['fault_injected']:
        assert case!='single_healthy'
        assert {'single_restart':'relay_stopped','single_path_loss':'primary_path_closed','single_connection_loss':'primary_connection_closed'}[case] in stages
    if value['fault_status']=='unsupported':assert 'primary_path_close_unsupported' in stages
    if value['sibling']=='reply':
        assert value['sibling_dispatches']==1 and stages.count('sibling_reply')==1
        assert stages.count('sibling_original_stream_open')==1
    if value['passed']:
        assert value['primary']==value['sibling']=='reply' and value['primary_dispatches']==value['sibling_dispatches']==1
        assert value['original_open'] and value['sibling_open'] and value['identity_preserved']
        assert value['cleanup_ok'] and not value['trace_overflow'] and value['probe_eligible'] is True
        assert all(value[key] is False for key in ('probe_pool_only_eligible','strict_native_auto_eligible','legacy_native_auto_eligible'))
        assert value['probe_attempts']==0 and value['native_auto_hint'] is True
        assert type(value['registrations_before']) is int and value['registrations_before']>=2
        if case=='single_restart':assert value['registrations_after']>value['registrations_before']
        assert value['fault_injected']==(case!='single_healthy')
        for stage in ('original_budget_begin','primary_read_begin','primary_dispatched','primary_read_returned','cleanup_finished'):
            assert stages.count(stage)==1
        if case=='single_restart':assert stages.count('same_origin_restarted')==1
        if case=='single_healthy':assert stages.count('healthy_no_fault')==1
        began=next(row['at_ms'] for row in value['events'] if row['stage']=='original_budget_begin')
        for stage in ('primary_read_returned','sibling_reply'):
            finished=next(row['at_ms'] for row in value['events'] if row['stage']==stage)
            assert 0<=finished-began<5000
    return value


def phase_times(value):
    """Separate the actual Relay application outage from request/close timing."""
    def at(stage):
        rows=[row['at_ms'] for row in value['events'] if row['stage']==stage]
        assert len(rows)<=1
        return rows[0] if rows else None
    def span(begin,end):
        start=at(begin);finish=at(end)
        if start is None or finish is None:return None
        assert finish>=start
        return finish-start
    return dict(primary_request_ms=span('primary_read_begin','primary_read_returned'),
                sibling_completion_from_budget_ms=span('original_budget_begin','sibling_reply'),
                relay_stop_ms=span('relay_stop_begin','relay_stopped'),
                relay_application_gap_ms=span('relay_stopped','same_origin_restarted'),
                relay_stop_to_primary_reply_ms=span('relay_stopped','primary_read_returned') if value['primary']=='reply' else None,
                relay_stop_to_sibling_reply_ms=span('relay_stopped','sibling_reply') if value['sibling']=='reply' else None,
                primary_connection_close_ms=span('primary_connection_close_begin','primary_connection_closed'))


def run(binary,library,root,suite='single',observe_routes=False,profile_after_deadline=False):
    assert suite in ('single','pool-siblings','pool-native-controls','pool-native-ready','pool-native-existing') and type(observe_routes) is bool
    assert not observe_routes or suite in ('pool-siblings','pool-native-controls','pool-native-ready','pool-native-existing')
    assert type(profile_after_deadline) is bool and (not profile_after_deadline or suite in ('pool-siblings','pool-native-controls','pool-native-ready','pool-native-existing'))
    cases=CASES;prefix=PREFIX;parse=observation;times=phase_times;counts={case:1 for case in CASES.values()}
    if suite in ('pool-siblings','pool-native-controls','pool-native-ready','pool-native-existing'):
        from pool_sibling_observation import CASES as cases,SOURCES as counts,observation as parse,phase_times as times
        if suite=='pool-native-controls':
            from pool_sibling_observation import NATIVE_CASES as cases
        if suite=='pool-native-ready':
            from pool_sibling_observation import LATE_CASES as cases
        if suite=='pool-native-existing':
            from pool_sibling_observation import EXISTING_CASES as cases
        prefix=PREFIX+'pool_siblings::'
    started=time.monotonic();report=dict(passed=False,suite=suite,scope='owned_literal_loopback_single_relay_no_ip_candidates' if suite=='single' else 'owned_literal_loopback_pool_siblings_no_ip_candidates',
        pty_input_receipt='not_exercised',pty_effect='not_exercised',cases={})
    for name,case in cases.items():
        directory=root/case;directory.mkdir(mode=0o700)
        # Hold all reservations together, then release once. No collision retries.
        reservations=[];ports=[]
        try:
            for _ in range(counts[case]):
                reservation=socket.socket();reservations.append(reservation)
                reservation.bind(('127.0.0.1',0));ports.append(reservation.getsockname()[1])
        finally:
            for reservation in reservations:reservation.close()
        scope=TcpScope(directory/'tcp-scope',set(ports))
        trap=socket.socket();trap.bind(('127.0.0.1',0));trap.listen(4);trap.setblocking(False)
        environment=scope.environment(library)
        environment.pop('RUST_LOG',None);environment['TMPDIR']=str(directory)
        environment['KHOR_TEST_SINGLE_TRAP_PORT']=str(trap.getsockname()[1])
        environment.pop('KHOR_QA_OBSERVE_POOL_ROUTES',None)
        if observe_routes:environment['KHOR_QA_OBSERVE_POOL_ROUTES']='1'
        environment.pop('KHOR_QA_POOL_POST_DEADLINE',None)
        if profile_after_deadline:environment['KHOR_QA_POOL_POST_DEADLINE']='1'
        row={};began=time.monotonic()
        try:
            result=subprocess.run([str(binary),prefix+name,'--ignored','--exact','--nocapture','--test-threads=1'],
                                  capture_output=True,timeout=30,env=environment)
            (directory/'stdout').write_bytes(result.stdout);(directory/'stderr').write_bytes(result.stderr)
            row['returncode']=result.returncode;value=parse(result.stderr,case);row['observation']=value
            row['phase_times']=times(value)
            row['execution']='unsupported' if value.get('fault_status')=='unsupported' else 'not_reached' if value.get('fault_status')=='not_reached' else 'executed'
            assert (result.returncode==0)==value['passed'],'native outcome and actual exit disagree'
            from pool_observation import pool_route,pool_monitor
            route_rows=[];monitor_rows=[];offset=0
            for line in result.stderr.splitlines(keepends=True):
                if line.startswith(b'{"pool_monitor":'):
                    assert observe_routes
                    monitor_rows.append(dict(stderr_offset=offset,monitor=pool_monitor(json.loads(line)['pool_monitor'])))
                if line.startswith(b'{"pool_route":'):
                    assert observe_routes
                    route_rows.append(dict(stderr_offset=offset,route=pool_route(json.loads(line)['pool_route'])))
                offset+=len(line)
            assert len(route_rows)<=48
            assert len(monitor_rows)<=8
            row['monitor_observation']=dict(enabled=observe_routes,events=monitor_rows,evidence='observed' if monitor_rows else 'not_observed',clock='native_process_monotonic_batched_after_exchange',limited=any(not item['monitor']['complete'] for item in monitor_rows))
            row['route_observation']=dict(enabled=observe_routes,events=route_rows,clock='per_endpoint_native_monotonic_and_stderr_order',limited=any(item['route']['event']=='limit' or item['route'].get('overflow',False) for item in route_rows))
        except subprocess.TimeoutExpired as error:
            (directory/'stdout').write_bytes(error.stdout or b'');(directory/'stderr').write_bytes(error.stderr or b'')
            row['collection_failure']='TimeoutExpired'
        except Exception as error:row['collection_failure']=type(error).__name__
        accepted=0
        try:
            connection,_=trap.accept();connection.close();accepted=1
        except BlockingIOError:pass
        finally:trap.close()
        row['excluded_receiver_accepts']=accepted
        row['tcp_scope']=scope.counters();row['elapsed_ms']=(time.monotonic()-began)*1000
        row['unexpected_denied_attempts']=max(0,row['tcp_scope']['denied']-1)
        if accepted or row['tcp_scope']['denied']!=1 or row['tcp_scope']['port80']:
            row['collection_failure']='IsolationUnexpectedAttempt'
        if row['tcp_scope']['allowed']==0:row['collection_failure']='IsolationNotExercised'
        report['cases'][case]=row
    report['passed']=all(row.get('returncode')==0 and 'collection_failure' not in row for row in report['cases'].values())
    report['total_elapsed_ms']=(time.monotonic()-started)*1000
    return report


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('test-bin','tcp-scope','root'):parser.add_argument('--'+name,required=True,type=Path)
    parser.add_argument('--suite',choices=('single','pool-siblings','pool-native-controls','pool-native-ready','pool-native-existing'),default='single')
    parser.add_argument('--observe-pool-routes',action='store_true')
    parser.add_argument('--profile-after-deadline',action='store_true',help='pool suite only: fixed two-second read-only profiling after failed business classification; never late success')
    args=parser.parse_args();assert __debug__ and sys.platform.startswith('linux') and sys.byteorder=='little'
    # Missing binaries/libraries fail before mkdir, writes, sockets or processes.
    binary=args.test_bin.resolve(strict=True);library=args.tcp_scope.resolve(strict=True)
    assert binary.is_file() and os.access(binary,os.X_OK) and library.is_file()
    os.umask(0o077);root=args.root.resolve();root.mkdir(mode=0o700)
    report=run(binary,library,root,args.suite,args.observe_pool_routes,args.profile_after_deadline);(root/'result.json').write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(dict(passed=report['passed'],cases={case:dict(returncode=row.get('returncode'),execution=row.get('execution'),collection_failure=row.get('collection_failure')) for case,row in report['cases'].items()})))
    if not report['passed']:raise SystemExit(1)


if __name__=='__main__':main()
