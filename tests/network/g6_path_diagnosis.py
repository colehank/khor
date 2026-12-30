#!/usr/bin/env python3
"""Read only bounded existing G6 evidence; diagnostics never replace acceptance gates."""
import argparse
import json
from pathlib import Path
import sys
import g6_steady
LIMIT=1048576


def diagnosis(data,case,code):
    g6_steady.qa.require(len(data)<=LIMIT and case in g6_steady.CASES,'g6_diagnosis_scope')
    target=0 if case.endswith('relay') else 6 if case.endswith('v4-v6') else 4
    traces=[];server=[];failures=[];events=[];window=None
    def rows(value):
        g6_steady.qa.require(type(value) is list and len(value)==3,'g6_diagnosis_rows')
        g6_steady.qa.require({row[0] for row in value}=={0,4,6},'g6_diagnosis_families')
        for row in value:
            g6_steady.qa.require(type(row) is list and len(row)==8,'g6_diagnosis_row')
            for n in row:g6_steady.number(n)
        return value
    for line in data.splitlines():
        if line.startswith(b'G6_DUAL_TRACE='):
            value=json.loads(line.split(b'=',1)[1]);rows(value['paths'])
            for key in ('phase','event','at_us','request_calls','application_received'):g6_steady.number(value[key])
            traces.append(value)
        elif line.startswith(b'G6_DUAL_SERVER='):
            value=json.loads(line.split(b'=',1)[1]);rows(value['paths'])
            for key in ('event','at_us','application_received'):g6_steady.number(value[key])
            server.append(value)
        elif line.startswith(b'G6_DUAL_PATH_EVENT='):
            value=json.loads(line.split(b'=',1)[1])
            g6_steady.qa.require(value.get('event') in ('opened','selected','closed','lagged','ended','unknown') and value.get('side') in (0,1),'g6_diagnosis_native_event')
            g6_steady.qa.require((value.get('family') is None or (type(value['family']) is int and value['family'] in (0,4,6))),'g6_diagnosis_native_family')
            for key in ('side','observed_at_us'):g6_steady.number(value[key])
            for key in ('path_ordinal','udp_rx','udp_tx','stream_rx','stream_tx','lost_packets','rtt_us','missed'):
                if value.get(key) is not None:g6_steady.number(value[key])
            events.append(value)
        elif line.startswith(b'G6_DUAL_PATH_WINDOW='):
            value=json.loads(line.split(b'=',1)[1])
            g6_steady.qa.require(value.get('stage') in ('subscribed_before_fault','fault_written_original_operation','original_operation_finished'),'g6_diagnosis_native_window')
            if value['stage']=='original_operation_finished':
                g6_steady.qa.require(window is None and type(value.get('complete')) is bool and value.get('limit')==32,'g6_diagnosis_native_window_shape')
                g6_steady.number(value['event_count']);
                if 'server_paths' in value:rows(value['server_paths'])
                if 'caller_paths' in value:rows(value['caller_paths'])
                window=value
        elif line.startswith(b'G6_DUAL_FAILURE='):
            value=json.loads(line.split(b'=',1)[1]);g6_steady.qa.require(set(value)=={'phase','part','elapsed'},'g6_diagnosis_failure_shape')
            for n in value.values():g6_steady.number(n)
            failures.append(value)
    g6_steady.qa.require(len(events)<=32 and (window is None or window['event_count']==len(events)),'g6_diagnosis_native_event_capacity')
    g6_steady.qa.require(len(traces)<=128 and len(server)<=256 and len(failures)<=8,'g6_diagnosis_evidence_capacity')
    switched=[row for row in traces if row['phase']==8];g6_steady.qa.require(switched,'g6_diagnosis_original_window_missing')
    replies=[row for row in switched if row['event']==3 and row['request_calls']==3 and row['application_received']==3]
    waits=[row for row in switched if row['event']==4]
    delivered=[row for row in server if row['application_received']==3]
    def target_rows(source):return [path for row in source for path in row['paths'] if path[0]==target]
    caller_seen=any(row[1]>0 and row[3]>0 for row in target_rows(switched))
    server_seen=any(row[1]>0 and row[3]>0 for row in target_rows(delivered))
    selected=lambda row:sorted(path[0] for path in row['paths'] if path[2]>0)
    def event_seen(side):return any(row['side']==side and row['family']==target and (row.get('udp_rx') or 0)>0 for row in events)
    caller_seen |= event_seen(0);server_seen |= event_seen(1)
    native=dict(available=bool(events) or window is not None,complete=(window['complete'] and len(events)<32 and all(row['event'] not in ('lagged','ended','unknown') for row in events)) if window else None,
        event_count=len(events),caller_target_closed=sum(row['side']==0 and row['family']==target and row['event']=='closed' for row in events),
        server_target_closed=sum(row['side']==1 and row['family']==target and row['event']=='closed' for row in events),
        caller_target_selected=sum(row['side']==0 and row['family']==target and row['event']=='selected' for row in events),
        server_target_selected=sum(row['side']==1 and row['family']==target and row['event']=='selected' for row in events))
    phase=next((row for row in failures if row['phase']==8),None)
    original='passed' if code==0 else 'failed'
    if code==0:g6_steady.network_result(data,code,case)
    return dict(diagnostic_only=True,case=case,original_gate=original,target_family=target,
        failure_phase=phase['phase'] if phase else None,failure_part=phase['part'] if phase else None,
        original_reply_observed=bool(replies),original_wait_target_timeout=bool(phase and phase['part']==2 and phase['elapsed']==1),
        target_udp_observed=dict(caller=caller_seen,server=server_seen),
        target_reachability_evidence='both_endpoint_native_observations' if caller_seen and server_seen else 'server_endpoint_only' if server_seen else 'caller_endpoint_only' if caller_seen else 'not_observed',
        caller_selected_after_reply=selected(replies[-1]) if replies else None,
        caller_selected_at_wait_end=selected(waits[-1]) if waits else None,
        server_selected_at_reply_submission=selected(delivered[-1]) if delivered else None,
        native_event_observation=native,
        server_final_selection=selected(dict(paths=window['server_paths'])) if window and 'server_paths' in window else 'not_observed',
        limits='snapshots_omit_closed_paths_and_do_not_prove_bidirectional_admission_or_target_business')


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--stdout',type=Path,required=True)
    parser.add_argument('--case',choices=g6_steady.CASES,required=True);parser.add_argument('--exit-code',type=int,required=True)
    args=parser.parse_args()
    try:
        with args.stdout.open('rb') as stream:data=stream.read(LIMIT+1)
        print(json.dumps(diagnosis(data,args.case,args.exit_code),sort_keys=True))
        return 0 if args.exit_code==0 else 1
    except (Exception,KeyboardInterrupt):
        print(json.dumps(dict(diagnostic_only=True,original_gate='not_proven',failure='bounded_evidence_unavailable')),file=sys.stderr);return 2


if __name__=='__main__':raise SystemExit(main())
