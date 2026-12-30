#!/usr/bin/env python3
"""Independent real unwritten-stream/other-connection QA; strict G6 groups remain separate."""
import argparse
import json
from pathlib import Path
import re
import sys
import isolated_prefix as qa
CASES=('empty-first-v4','empty-first-v6','pool-empty-first-v4','pool-empty-first-v6','pool-other-empty')


def number(value):
    qa.require(type(value) is int and 0<=value<2**64,'pending_numeric_proof');return value


def exclusive(value,target):
    qa.require(type(value) is list and len(value)==3,'pending_carrier_progress_shape')
    value=[number(item) for item in value];index={4:1,6:2}[target]
    qa.require(value[index]>0 and all(item==0 for i,item in enumerate(value) if i!=index),'pending_real_original_carrier')


def validate(value,case):
    qa.require(case in CASES and type(value) is dict,'pending_case_scope')
    qa.require(type(value.get('schema')) is int and value['schema']==1 and value.get('case')==case,'pending_schema_or_case')
    flags=('passed','same_original_connections','same_authenticated_peers','no_reconnect',
        'original_fin_confirmed_before_empty','stream_unchanged','preparation_not_business',
        'within_original_five_seconds','event_streams_complete','watch_joined','cleanup_confirmed')
    qa.require(all(value.get(name) is True for name in flags),'pending_original_or_cleanup_missing')
    other=case=='pool-other-empty';pool=case.startswith('pool-')
    qa.require(value.get('scope')==('other_empty_half_does_not_mark_idle_original' if other else
        'unwritten_original_stream_first_write_after_native_admission'),'pending_scope_mislabelled')
    qa.require(value.get('original_empty_before_preparation') is (not other) and
        value.get('other_connection_distinct') is other and value.get('other_connection_empty') is other,'pending_connection_marker_scope')
    qa.require(number(value.get('application_before_first_write'))==1 and
        number(value.get('request_calls'))==2 and number(value.get('application_requests_received'))==2 and
        number(value.get('request_errors'))==0,'pending_wait_or_replay_mislabeled')
    qa.require(number(value.get('original_stream_tx_before_preparation'))==
        number(value.get('original_stream_tx_before_first_write')),'pending_stream_was_not_unwritten')
    elapsed=number(value.get('operation_elapsed_us'));reply=number(value.get('reply_us'))
    qa.require(reply<=elapsed<5_000_000 and number(value.get('write_elapsed_us'))<5_000_000,'pending_original_absolute_deadline')
    target=number(value.get('target_family'));qa.require(target in (4,6),'pending_ip_target')
    if not other:qa.require(target==(4 if case.endswith('v4') else 6),'pending_wrong_original_family')
    exclusive(value.get('caller_rx_progress'),target);exclusive(value.get('server_rx_progress'),target)
    qa.require(number(value.get('real_pool_sources'))==(2 if pool else 1),'pending_real_pool_sources')
    qa.require(number(value.get('event_count'))<=64 and number(value.get('event_limit'))==64,'pending_event_bound')
    opened=value.get('original_opened_families')
    qa.require(type(opened) is list and len(opened)==2 and all(type(item) is bool for item in opened),'pending_native_open_shape')
    if other:
        qa.require(opened==[True,True] and number(value.get('original_idle_ip_closed'))>0 and
            number(value.get('original_idle_ip_count'))<=1 and number(value.get('original_idle_ip_limit'))==1,'pending_other_connection_lent_original_marker')
    else:
        qa.require(opened[0 if target==4 else 1] and number(value.get('original_idle_ip_count'))<=2 and
            number(value.get('original_idle_ip_limit'))==2,'pending_original_native_ready_missing')
    return value


def network_result(output,code,case):
    qa.require(case in CASES and len(output)<=1048576,'pending_output_scope')
    qa.require(code==0 and len(re.findall(rb'^test result: ',output,re.M))==1 and
        re.search(rb'^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; [0-9]+ filtered out; finished in [0-9.]+s$',output,re.M),'pending_native_test_red')
    def unique(pairs):
        value={}
        for key,item in pairs:qa.require(key not in value,'pending_duplicate_json');value[key]=item
        return value
    rows=[json.loads(line[len(b'G6_DUAL_RESULT='):],object_pairs_hook=unique) for line in output.splitlines() if line.startswith(b'G6_DUAL_RESULT=')]
    qa.require(len(rows)==1,'pending_original_result_missing')
    overflow=re.findall(rb'^G6_DUAL_TRACE_OVERFLOW=([0-9]+)$',output,re.M)
    qa.require(overflow==[b'0'],'pending_trace_incomplete')
    return validate(rows[0],case)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--case',choices=CASES,required=True)
    for name in ('network-test-bin','gate','root'):parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--change',choices=('native-dual',),default='native-dual',help=argparse.SUPPRESS)
    parser.add_argument('--namespace-child',action='store_true',help=argparse.SUPPRESS)
    for name in ('control-fd','parent-net-fd','parent-user-fd'):parser.add_argument('--'+name,type=int,help=argparse.SUPPRESS)
    args=parser.parse_args();args.phase='preflight';args.child_exit_code=None
    qa.network_result=network_result;qa.__file__=__file__
    try:
        if args.namespace_child:qa.child(args)
        else:
            qa.require(all(item is None for item in (args.control_fd,args.parent_net_fd,args.parent_user_fd)),'unexpected_controller')
            qa.launch(args)
    except (Exception,KeyboardInterrupt):
        print(json.dumps(dict(passed=False,stage=args.phase,failure='original_g6_pending_gate_unconfirmed')),file=sys.stderr);return 1
    return 0

if __name__=='__main__':raise SystemExit(main())
