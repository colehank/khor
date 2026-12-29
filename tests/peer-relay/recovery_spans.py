#!/usr/bin/env python3
"""One unchanged fallback sample with opt-in, bounded private-process timings."""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sys

OPERATIONS={'read','write_ready','input','receipt'}
EVENTS=set('client_authorize_begin client_authorize_end client_reauthorize_begin client_reauthorize_end authority_queued authority_work_begin authority_identity_begin authority_identity_end authority_record_begin authority_record_end authority_work_end authority_returned client_send client_reply server_received server_lock_begin server_lock_end server_authorize_begin server_authorize_end local_begin local_end response_begin response_end preflight_recheck_begin preflight_recheck_end writer_scope_begin writer_scope_end highwater_begin highwater_end pending_begin pending_end pty_begin pty_end delivered_begin delivered_end'.split())
OUTCOMES={'cancelled_or_early_exit','pre_reply_error','pre_reply_deadline','permission_error','permission_deadline','reply_expired','permission_completed_too_late','complete','unresponsive'}
PHASES=set('endpoint_bind local_admission carrier_prepare outer_connect upstream_ready inner_connect terminal_attach'.split())
ROLES=('relay','node_host','target','sibling','middle','client')


def scalar(value):
    return type(value) in (int,float) and math.isfinite(value) and value>=0


def micros(value):
    return type(value) is int and 0<=value<2**64


def records(data):
    if len(data)>128*1024:raise ValueError('trace_incomplete')
    result=dict(input_events=[],recovery=[],candidate_setup=[],incomplete=False)
    for line in data.splitlines():
        try:value=json.loads(line)
        except (ValueError,UnicodeDecodeError):
            if b'qa_input' in line or b'qa_recovery_spans' in line:raise ValueError('trace_invalid')
            continue
        if not isinstance(value,dict):continue
        if 'qa_input' in value:
            row=value['qa_input']
            if (not isinstance(row,dict) or set(row)!={'operation','event','elapsed_us'}
                    or row['operation'] not in OPERATIONS or row['event'] not in EVENTS
                    or not micros(row['elapsed_us'])):raise ValueError('trace_invalid')
            result['input_events'].append(row)
        if 'qa_recovery_spans' in value:
            row=value['qa_recovery_spans']
            if row=={'incomplete':True}:
                result['incomplete']=True;continue
            keys=('reply_available_us','permission_begin_us','permission_end_us')
            if (not isinstance(row,dict) or set(row)!={*keys,'elapsed_us','outcome'}
                    or row['outcome'] not in OUTCOMES or not micros(row['elapsed_us'])
                    or any(row[k] is not None and not micros(row[k]) for k in keys)):
                raise ValueError('trace_invalid')
            previous=0;missing=False
            for key in keys:
                current=row[key]
                if current is None:missing=True
                elif missing or not previous<=current<=row['elapsed_us']:raise ValueError('trace_invalid')
                else:previous=current
            if row['outcome']=='complete' and missing:raise ValueError('trace_invalid')
            result['recovery'].append(row)
        candidate=value.get('peer_candidate')
        if isinstance(candidate,dict) and 'setup' in candidate:
            setup=candidate['setup']
            if (not isinstance(setup,dict) or setup.get('phase') not in PHASES|{None}
                    or not scalar(setup.get('total_ms')) or not isinstance(setup.get('steps'),list)
                    or len(setup['steps'])>7):raise ValueError('setup_trace_invalid')
            steps=[]
            for row in setup['steps']:
                if (not isinstance(row,dict) or set(row)!={'phase','calls','completed','in_flight','elapsed_ms'}
                        or row['phase'] not in PHASES or not scalar(row['elapsed_ms'])
                        or any(type(row[k]) is not int or row[k]<0 for k in ('calls','completed','in_flight'))):
                    raise ValueError('setup_trace_invalid')
                steps.append(row)
            result['candidate_setup'].append(dict(phase=setup['phase'],total_ms=setup['total_ms'],steps=steps))
    if len(result['input_events'])>=256 or len(result['recovery'])>256:result['incomplete']=True
    return result


def main():
    if not __debug__:raise RuntimeError('run without -O')
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','relay','interposer','root'):
        parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args();os.umask(0o077)
    root=args.root.resolve();root.mkdir(mode=0o700)
    result=dict(passed=False,business_passed=False,diagnostics_complete=False,owned={})
    command=[sys.executable,'-B',str(Path(__file__).with_name('fallback.py')),
        *[str(getattr(args,key).resolve()) for key in ('peer','node','host','relay','interposer')],str(root/'sample'),'fallback']
    try:
        completed=subprocess.run(command,capture_output=True,env=dict(os.environ,KHOR_DIAG_TRACE='1',KHOR_QA_INPUT_TRACE='1',KHOR_QA_RECOVERY_SPANS='1'))
        (root/'fixture.stdout').write_bytes(completed.stdout);(root/'fixture.stderr').write_bytes(completed.stderr)
        if len(completed.stdout)+len(completed.stderr)>256*1024:raise ValueError('fixture_output_incomplete')
        finals=[]
        for line in completed.stdout.splitlines():
            try:value=json.loads(line)
            except ValueError:continue
            if isinstance(value,dict) and value.get('case')=='fallback':finals.append(value)
        result['business_passed']=completed.returncode==0 and len(finals)==1 and finals[0].get('passed') is True
        result['fixture_exit']=completed.returncode
        paths=sorted((root/'sample').glob('process-*.stderr'))
        if len(paths)!=len(ROLES):raise ValueError('owned_trace_missing')
        for index,role in enumerate(ROLES):
            result['owned'][role]=records((root/'sample'/('process-%d.stderr'%index)).read_bytes())
        client=result['owned']['client']
        result['diagnostics_complete']=(bool(client['input_events']) and bool(client['recovery'])
            and not any(row['incomplete'] for row in result['owned'].values()))
        result['passed']=result['business_passed'] and result['diagnostics_complete']
    except Exception as error:result['observation_failure']=type(error).__name__
    (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(dict(passed=result['passed'],business_passed=result['business_passed'],diagnostics_complete=result['diagnostics_complete'],observation_failure=result.get('observation_failure'))))
    return 0 if result['passed'] else 1


if __name__=='__main__':sys.exit(main())
