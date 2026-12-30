#!/usr/bin/env python3
"""Offline consistency checks for only the owned normal_outcomes fixture."""
import argparse
import hashlib
import json
from pathlib import Path
from normal_outcomes import line, require


def verify(result,events):
    original=result['original'];operations=result['operations']
    require(result['schema']==2)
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
        require(op['actual_effect_count']==number and op['ui_settled_within_window'] is True)
        require(op['other_draft_retained'] is True and op['both_views_observed_output'] is True)
        require(bool(op['receipt_observations']) and op['receipt_observations'][-1]['state']=='delivered')
    require(bool(events));names={};phases=set()
    for event in events:
        phases.add(event['phase'])
        require(bool(event['windows']))
        for row in event['windows']:
            require(all(row[key]==original[key] for key in ('session','generation','host_pid','shell_pid')))
            require(row['retired'] is False and row['window'] in ('wide','narrow'))
            pid=row['desktop_pid'];require(pid in result['desktop_pids'])
            require(names.setdefault(row['window'],pid)==pid)
    require(set(names)=={'wide','narrow'})
    require({'handoff_before_stop','handoff_after_ready','input_1','input_2','input_3','input_4'}<=phases)
    require(len(result['node_transitions'])==1)
    transition=result['node_transitions'][0]
    require(transition['old_pid']!=transition['new_pid'] and transition['original_session'] is True and transition['new_node_ready'] is True)
    before=transition['before_draft_bytes'];after=transition['after_draft_bytes']
    require(len(before)==len(after)==2 and all(type(v) is int and v>0 for v in before) and before==after)
    before_serial=transition['before_command_serials'];after_serial=transition['after_command_serials']
    require(len(before_serial)==len(after_serial)==2 and all(a>b for a,b in zip(after_serial,before_serial)))
    for phase,values,serials in (('handoff_before_stop',before,before_serial),('handoff_after_ready',after,after_serial)):
        rows=[event['windows'] for event in events if event['phase']==phase]
        require(bool(rows) and [r['input_bytes'] for r in rows[-1]]==values and [r['command_serial'] for r in rows[-1]]==serials)
    unknown=any(row['state']=='unknown' for op in operations for row in op['receipt_observations'])
    pending=sum(row['pending'] and not row['sending'] for event in events if event['phase'].startswith('input_')
        for row in event['windows'] if any(op['window']==row['window'] and event['phase']=='input_'+str(op['number']) for op in operations))
    require(result['receipt_unknown']==('observed' if unknown else 'not_observed') and result['ui_pending_snapshots']==pending)
    return dict(evidence_verified=True,ordinary_inputs=4,original_shell_effects=4,windows=2,normal_node_handoffs=1,
        receipt_unknown=result['receipt_unknown'],ui_pending_snapshots=pending,access_revocation=result['access_revocation'],
        boundary='offline fixture record consistency; PTY delivery, Shell effects and UI settlement checked separately; pending snapshot is not timeout or visible unknown; no induced timeout coverage')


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
