#!/usr/bin/env python3
"""Offline consistency checks for only the owned normal_outcomes fixture."""
import argparse
import hashlib
import json
from pathlib import Path
from normal_outcomes import line, require


def verify(result,events):
    original=result['original'];operations=result['operations']
    require(result['passed'] is True and result['failures']==[] and result['normal_window_close'] is True)
    require(len(result['desktop_pids'])==len(set(result['desktop_pids']))==2)
    require(result['cleanup']['failures']==[] and result['cleanup']['confirmed']==result['cleanup']['ended']==1)
    require(result['access_revocation']=='separate_existing_task_results_acceptance_not_covered')
    require(len(operations)==4 and result['final_effects']==4)
    require([op['window'] for op in operations]==['wide','narrow','wide','narrow'])
    requests=[int(op['request']) for op in operations]
    require(len(set(requests))==4 and requests==sorted(requests) and requests[0]>0)
    for number,op in enumerate(operations,1):
        digest=hashlib.sha256((line(number)+'\n').encode()).hexdigest()
        require(op['number']==number and op['dispatches']==1 and op['expected_digest']==digest)
        require(op['receipt']==dict(generation=original['generation'],digest=digest,state='delivered'))
        require(op['request_source']=='ui_offer_sequence_and_original_intent_bound_record')
        require(op['receipt_query']==dict(ReceiptOffered=dict(session=original['session'],generation=original['generation'],request=op['request'],intent=op['intent'])))
        require(op['receipt_envelope']==dict(request=op['request'],intent=op['intent'],receipt=op['receipt']))
        require(op['actual_effect_count']==number and op['confirmed_in_observation_window'] is True)
        require(op['other_draft_retained'] is True and op['both_views_observed_output'] is True)
        require(bool(op['receipt_observations']) and op['receipt_observations'][-1]['state']=='delivered')
        require(op['receipt_unknown_observed']==any(r['state']=='unknown' for r in op['receipt_observations']))
    require(bool(events));names={};phases=set()
    for event in events:
        phases.add(event['phase'])
        require(bool(event['windows']))
        for row in event['windows']:
            require(all(row[key]==original[key] for key in ('session','generation','host_pid','shell_pid')))
            require(row['retired'] is False and row['window'] in ('wide','narrow'))
            pid=row['desktop_pid'];require(pid in result['desktop_pids'])
            require(names.setdefault(row['window'],pid)==pid)
    for op in operations:
        pending=any(row['pending'] and not row['sending'] for event in events if event['phase']=='input_'+str(op['number'])
            for row in event['windows'] if row['window']==op['window'])
        require(op['pending_after_send_observed']==pending)
    require(set(names)=={'wide','narrow'})
    require({'normal_node_handoff','input_1','input_2','input_3','input_4'}<=phases)
    require(len(result['node_transitions'])==1)
    transition=result['node_transitions'][0]
    require(transition['old_pid']!=transition['new_pid'] and transition['original_session'] is True and transition['drafts_retained'] is True)
    unknown=any(op['receipt_unknown_observed'] or op['pending_after_send_observed'] for op in operations)
    require(result['unknown_observed']==unknown)
    require(result['unknown_coverage']==('natural_observation_only_not_forced' if unknown else 'not_observed'))
    return dict(evidence_verified=True,ordinary_inputs=4,original_shell_effects=4,windows=2,normal_node_handoffs=1,
        unknown_coverage=result['unknown_coverage'],access_revocation=result['access_revocation'],
        boundary='offline fixture record consistency; delivered is PTY delivery, not command completion; no induced timeout coverage')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--result',type=Path,required=True);parser.add_argument('--events',type=Path,required=True)
    args=parser.parse_args()
    try:report=verify(json.loads(args.result.read_text()),json.loads(args.events.read_text()))
    except (OSError,ValueError,KeyError,TypeError,AssertionError):
        report=dict(evidence_verified=False,failure='missing_or_inconsistent_owned_evidence')
    print(json.dumps(report))
    if not report['evidence_verified']:raise SystemExit(1)


if __name__=='__main__':main()
