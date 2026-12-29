"""Fixed-schema local observations only; never an alternate choice policy."""
import json
GATES=set('missing_pairs before_confirmation episode_expired wrong_operation before_decision invalid_time stale insufficient_gain unstable eligible'.split())
TRIGGERS=set('context_unavailable capability_unsupported primary_fast waiting_two_slow_reads trigger_window_lost cooldown original_deadline'.split())


def number(value):return type(value) is int and 0<=value<2**64


def observations(data):
    result=dict(paired_costs=[],decisions=[],incomplete=False)
    if len(data)>128*1024:raise ValueError('choice_observation_incomplete')
    for line in data.splitlines():
        try:value=json.loads(line)
        except (ValueError,UnicodeDecodeError):
            if b'read_choice_sample' in line or b'read_choice_observation' in line:raise ValueError('choice_observation_invalid')
            continue
        if not isinstance(value,dict):continue
        if 'read_choice_sample' in value:
            row=value['read_choice_sample']
            keys={'primary_us','candidate_us','primary_issued_us','candidate_issued_us','primary_completed_us','candidate_completed_us'}
            if not isinstance(row,dict) or set(row)!=keys or not all(number(v) for v in row.values()):raise ValueError('choice_observation_invalid')
            for role in ('primary','candidate'):
                if row[role+'_completed_us']-row[role+'_issued_us']!=row[role+'_us']:raise ValueError('choice_observation_invalid')
            result['paired_costs'].append(row)
        if 'read_choice_observation' in value:
            row=value['read_choice_observation']
            if isinstance(row,dict) and set(row)=={'incomplete'} and row['incomplete'] is True:
                result['incomplete']=True;continue
            if not isinstance(row,dict):raise ValueError('choice_observation_invalid')
            if row.get('stage')=='gate':
                if (set(row)!={'stage','reason','pairs','marker_us','observed_us','span_us'}
                        or row['reason'] not in GATES or type(row['pairs']) is not int or not 0<=row['pairs']<=3
                        or not all(number(row[k]) for k in ('marker_us','observed_us','span_us'))):raise ValueError('choice_observation_invalid')
            elif row.get('stage')=='episode_end':
                if (set(row)!={'stage','reason','pairs','span_us'} or row['reason'] not in {'context_changed','episode_expired','worker_finished'}
                        or type(row['pairs']) is not int or not 0<=row['pairs']<=3 or not number(row['span_us'])):raise ValueError('choice_observation_invalid')
            elif row.get('stage')=='trigger':
                if (set(row)!={'stage','reason','primary_us','slow_reads','previous_completion_gap_us'}
                        or row['reason'] not in TRIGGERS or type(row['slow_reads']) is not int or not 0<=row['slow_reads']<=2
                        or any(row[k] is not None and not number(row[k]) for k in ('primary_us','previous_completion_gap_us'))):raise ValueError('choice_observation_invalid')
            else:raise ValueError('choice_observation_invalid')
            result['decisions'].append(row)
    if not result['decisions'] or len(result['decisions'])>32 or len(result['paired_costs'])>3:result['incomplete']=True
    return result
