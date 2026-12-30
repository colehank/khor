#!/usr/bin/env python3
"""Independent strict original-carrier and thirty-second G6 stability group."""
import argparse
import json
from pathlib import Path
import re
import sys
import isolated_prefix as qa
CASES=tuple(prefix+'steady-monitor-'+change for prefix in ('','pool-') for change in ('v4-v6','v6-v4','relay'))


def number(value):
    qa.require(type(value) is int and 0<=value<2**64,'steady_numeric_proof');return value


def exclusive(values,target):
    qa.require(type(values) is list and len(values)==3,'steady_carrier_progress_shape')
    values=[number(value) for value in values];index={0:0,4:1,6:2}[target]
    qa.require(values[index]>0 and all(value==0 for i,value in enumerate(values) if i!=index),'steady_real_target_stream_missing')


def network_result(output,code,case):
    qa.require(case in CASES and len(output)<=1048576,'steady_case_scope')
    qa.require(code==0 and len(re.findall(rb'^test result: ',output,re.M))==1 and
        re.search(rb'^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; [0-9]+ filtered out; finished in [0-9.]+s$',output,re.M) is not None,'steady_native_test_red')
    def unique(pairs):
        result={}
        for key,value in pairs:
            qa.require(key not in result,'steady_duplicate_json_key');result[key]=value
        return result
    rows=[json.loads(line[len(b'G6_DUAL_RESULT='):],object_pairs_hook=unique) for line in output.splitlines() if line.startswith(b'G6_DUAL_RESULT=')]
    qa.require(len(rows)==1,'steady_original_result_missing');value=rows[0]
    qa.require(type(value.get('schema')) is int and value['schema']==1 and value.get('case')==case and value.get('passed') is True and value.get('cleanup_confirmed') is True,'steady_result_or_cleanup')
    overflows=re.findall(rb'^G6_DUAL_TRACE_OVERFLOW=([0-9]+)$',output,re.M)
    qa.require(len(overflows)==14 and all(item==b'0' for item in overflows),'steady_trace_incomplete')
    pool=case.startswith('pool-');target=0 if case.endswith('relay') else 6 if case.endswith('v4-v6') else 4
    original=value.get('original_switch');qa.require(type(original) is dict,'steady_original_gate_missing')
    qa.require(original.get('case')==case.replace('steady-','',1) and original.get('passed') is True and
        original.get('same_endpoint_and_connection') is True and original.get('relay_retained') is True,'steady_original_switch_scope')
    qa.require(number(original.get('application_requests_received'))==3 and number(original.get('fault_dropped_packets'))>0 and
        number(original.get('after_change_reply_ms'))<5000,'steady_original_five_second_gate')
    qa.require(original.get('requested_target_family')==target and original.get('target_ip_delivery_proven') is (target!=0),'steady_actual_target_unproven')
    strict=original.get('strict_original_carrier');qa.require(type(strict) is dict and strict.get('both_selected_target') is True and strict.get('within_original_five_seconds') is True,'steady_original_dual_roles_missing')
    exclusive(strict.get('caller_rx_progress'),target);exclusive(strict.get('server_rx_progress'),target)
    if pool:
        qa.require(number(original.get('real_pool_sources'))==2 and number(original.get('request_calls'))==3 and number(original.get('held_dispatches'))==1,'steady_original_pool_counts')
        qa.require(original.get('policy_denied_without_dispatch') is True and original.get('reply_permission_denied_without_delivery') is True,'steady_original_pool_permission_controls')
    stable=value.get('steady');qa.require(type(stable) is dict,'steady_samples_missing')
    qa.require(all(stable.get(key) is True for key in ('same_original_connections','same_authenticated_peers','no_reconnect','event_streams_complete')),'steady_original_identity_changed')
    qa.require(stable.get('scope')=='blocked_old_family_stability_not_interface_epoch_retirement','steady_scope_mislabelled')
    qa.require(number(stable.get('sample_count'))==100 and number(stable.get('elapsed_us'))>=30000000 and number(stable.get('request_errors'))==0 and stable.get('target_family')==target,'steady_duration_or_count')
    qa.require(number(stable.get('request_calls_before'))==3 and number(stable.get('request_calls_after'))==103,'steady_call_replay')
    before=4 if pool else 3
    qa.require(number(stable.get('received_before'))==before and number(stable.get('received_after'))==before+100,'steady_delivery_replay')
    qa.require(number(stable.get('held_dispatches_before'))==(2 if pool else 1) and stable.get('held_dispatches_after')==stable['held_dispatches_before'],'steady_hidden_dispatch')
    qa.require(number(stable.get('path_events_observed'))<=256 and number(stable.get('event_limit'))==256 and number(stable.get('old_selections_seen'))==0,'steady_native_event_evidence')
    samples=stable.get('samples');qa.require(type(samples) is list and len(samples)==100,'steady_samples_incomplete')
    for sequence,sample in enumerate(samples):
        qa.require(type(sample) is dict and set(sample)=={'sequence','reply_us','caller_rx_progress','server_rx_progress','both_selected_target'},'steady_sample_shape')
        qa.require(number(sample['sequence'])==sequence and number(sample['reply_us'])<5000000 and sample['both_selected_target'] is True,'steady_original_sample_gate')
        exclusive(sample['caller_rx_progress'],target);exclusive(sample['server_rx_progress'],target)
    return value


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
            qa.require(all(value is None for value in (args.control_fd,args.parent_net_fd,args.parent_user_fd)),'unexpected_controller');qa.launch(args)
    except (Exception,KeyboardInterrupt):
        print(json.dumps(dict(passed=False,stage=args.phase,failure='original_g6_steady_gate_unconfirmed')),file=sys.stderr);return 1
    return 0

if __name__=='__main__':raise SystemExit(main())
