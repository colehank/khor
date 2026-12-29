#!/usr/bin/env python3
"""Run an already-built native causal test; preserve all actual exit statuses."""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time

CASES={'automatic_pool_home_loss':'automatic_baseline','explicit_withdrawal_after_home_loss':'explicit_withdraw_control',
       'known_home_original_connection':'known_home_original','known_home_parallel_fresh_dial':'known_home_parallel_dial',
       'known_home_closed_connection_redial':'known_home_closed_redial',
       'known_home_prepared_original_connection':'known_home_prepared_original',
       'known_home_guarded_original_connection':'known_home_guarded_original',
       'automatic_guarded_original_connection':'automatic_guarded_original',
       'healthy_optin_pool_keeps_original_connection':'healthy_optin_pool',
       'healthy_default_single_keeps_original_connection':'healthy_default_single'}
POSITIVE_TESTS=('known_home_guarded_original_connection','automatic_guarded_original_connection',
                'healthy_optin_pool_keeps_original_connection','healthy_default_single_keeps_original_connection')


def selected_cases(suite):
    assert suite in ('investigation','positive')
    return {name:CASES[name] for name in POSITIVE_TESTS} if suite=='positive' else dict(CASES)


STAGES={'registration_accepted','registration_closed','home_snapshot_connected','home_snapshot_not_connected',
        'home_connected','home_auth_denied','home_protocol_incompatible','home_not_connected','report_observed',
        'open_begin','open_end_write_begin','write_end_read_begin','read_end','original_dispatch',
        'selected_is_not_connected_home','selected_is_connected_home','relay_stop_begin','relay_stopped',
        'explicit_withdraw_begin','explicit_withdraw_end','original_read_begin','original_read_succeeded',
        'original_read_invalid','original_read_transport_error','original_read_deadline','cleanup_finished',
        'new_home_ready_barrier','known_relay_candidates','actual_relay_paths','actual_selected_relay',
        'original_budget_begin','same_endpoint_identity','original_close_begin','original_close_end',
        'original_connection_retained','fresh_dial_begin','fresh_dial_error','fresh_dial_deadline','fresh_dial_authenticated',
        'home_snapshot_empty','home_empty','remote_snapshot_begin','original_still_open_after_fresh','original_target_still_open','known_relay_candidate','actual_relay_path','relay_prepare_begin','relay_prepare_result','healthy_no_fault','prepare_expired_rejected','prepare_wrong_peer_rejected',
        'carrier_quiet_observed','native_report_begin','native_report_result'}


def observation(stderr,case):
    values=[]
    for line in stderr.splitlines():
        if not line.startswith(b'{"native_pool_cause":'):continue
        decoded=json.loads(line)
        assert set(decoded)=={'native_pool_cause'}
        value=decoded['native_pool_cause'];values.append(value)
    assert len(values)==1,'native test did not execute exactly one causal case'
    value=values[0]
    assert set(value)=={'case','passed','business_reply','cleanup_ok','trace_overflow','original_dispatches','events'}
    assert value['case']==case and case in CASES.values()
    for key in ('passed','business_reply','cleanup_ok','trace_overflow'):assert type(value[key]) is bool
    assert type(value['original_dispatches']) is int and 0<=value['original_dispatches']<=1
    assert isinstance(value['events'],list) and 0<len(value['events'])<=128
    previous=-1
    for row in value['events']:
        assert set(row)=={'at_ms','role','stage','relay_index','count'}
        clock=row['at_ms']
        assert type(clock) in (int,float) and math.isfinite(clock) and clock>=previous
        previous=clock
        assert row['role'] in ('caller','target','relay','fixture') and row['stage'] in STAGES
        assert row['relay_index'] is None or (type(row['relay_index']) is int and row['relay_index'] in (0,1))
        assert type(row['count']) is int and 0<=row['count']<=8
    assert value['passed']==(value['business_reply'] and value['cleanup_ok'] and not value['trace_overflow']),'native success flags disagree'
    return value


def positive_evidence(value):
    """A positive native gate needs exercised guards, not just a zero exit."""
    assert value['case'] in {CASES[name] for name in POSITIVE_TESTS}
    assert value['passed'] and value['business_reply'] and value['cleanup_ok'] and not value['trace_overflow']
    assert value['original_dispatches']==1
    rows=value['events']
    def exactly(stage,role=None,count=1):
        matches=[row for row in rows if row['stage']==stage and (role is None or row['role']==role)]
        assert len(matches)==1 and matches[0]['count']==count,'required native proof not exercised'
        return matches[0]
    for stage,role in (('same_endpoint_identity','fixture'),('original_connection_retained','caller'),
                       ('original_target_still_open','target'),('original_read_succeeded','fixture'),
                       ('cleanup_finished','fixture')):exactly(stage,role)
    exactly('original_dispatch','target')
    began=exactly('original_budget_begin','fixture')['at_ms']
    replied=exactly('original_read_succeeded','fixture')['at_ms']
    assert 0<=replied-began<5000,'original business budget was not met'
    assert not any(row['stage'] in ('fresh_dial_begin','original_close_begin') for row in rows)
    if value['case'] in ('known_home_guarded_original','automatic_guarded_original'):
        for stage in ('relay_prepare_result','carrier_quiet_observed','native_report_result'):exactly(stage,'caller')
        if value['case']=='automatic_guarded_original':
            assert not any(row['stage'].startswith('explicit_withdraw') for row in rows)
        else:
            for role in ('caller','target'):exactly('explicit_withdraw_end',role,count=0)
    else:
        for stage in ('healthy_no_fault','prepare_expired_rejected','prepare_wrong_peer_rejected'):exactly(stage)
    return dict(original_read_reply=True,original_dispatches=1,original_connection_preserved=True,
                cleanup_confirmed=True,original_read_elapsed_ms=replied-began,pty_input_receipt='not_exercised',pty_effect='not_exercised')


def collect(binary,root,environment,suite):
    started=time.monotonic();cases=selected_cases(suite)
    report=dict(passed=False,scope='native_relay_home_cause_only',suite=suite,cases={})
    for name,case in cases.items():
        began=time.monotonic();row={}
        try:
            result=subprocess.run([str(binary),name,'--ignored','--exact','--nocapture','--test-threads=1'],capture_output=True,env=environment,timeout=45)
            (root/(case+'.stdout')).write_bytes(result.stdout);(root/(case+'.stderr')).write_bytes(result.stderr)
            row['returncode']=result.returncode
            value=observation(result.stderr,case);row['observation']=value
            assert (result.returncode==0)==value['passed'],'native outcome and actual exit disagree'
            if suite=='positive':row['positive_evidence']=positive_evidence(value)
        except subprocess.TimeoutExpired as error:
            (root/(case+'.stdout')).write_bytes(error.stdout or b'')
            (root/(case+'.stderr')).write_bytes(error.stderr or b'')
            row['collection_failure']='TimeoutExpired'
        except Exception as error:row['collection_failure']=type(error).__name__
        row['elapsed_ms']=(time.monotonic()-began)*1000
        report['cases'][case]=row
    report['passed']=len(report['cases'])==len(cases) and all(row.get('returncode')==0 and 'collection_failure' not in row for row in report['cases'].values())
    report['total_elapsed_ms']=(time.monotonic()-started)*1000
    return report


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--test-bin',required=True,type=Path);parser.add_argument('--root',required=True,type=Path)
    parser.add_argument('--suite',choices=('investigation','positive'),default='investigation',help='default retains all actual investigation red results; positive runs only four fixed native controls')
    args=parser.parse_args()
    assert __debug__ and sys.platform.startswith('linux')
    binary=args.test_bin.resolve(strict=True)
    os.umask(0o077);root=args.root.resolve();root.mkdir(mode=0o700)
    environment=dict(os.environ)
    for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy','LD_PRELOAD','RUST_LOG'):
        environment.pop(key,None)
    report=collect(binary,root,environment,args.suite)
    (root/'result.json').write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(dict(passed=report['passed'],cases={name:dict(returncode=row.get('returncode'),collection_failure=row.get('collection_failure')) for name,row in report['cases'].items()})))
    if not report['passed']:raise SystemExit(1)


if __name__=='__main__':main()
