"""Fixed three/four owned-pool sibling evidence; no product process or network IO."""
import json
import math

CASES={'native_pool_three_original_sibling':'pool_three_sibling','native_pool_four_original_sibling':'pool_four_sibling'}
NATIVE_CASES={'native_pool_three_known_carrier_guard':'pool_three_native_carrier','native_pool_four_known_carrier_guard':'pool_four_native_carrier'}
LATE_CASES={'native_pool_three_late_witness_guard':'pool_three_late_witness','native_pool_four_late_witness_guard':'pool_four_late_witness'}
EXISTING_CASES={'native_pool_three_existing_witness_guard':'pool_three_existing_witness','native_pool_four_existing_witness_guard':'pool_four_existing_witness'}
SOURCES={'pool_three_sibling':3,'pool_four_sibling':4,'pool_three_native_carrier':3,'pool_four_native_carrier':4,'pool_three_late_witness':3,'pool_four_late_witness':4,'pool_three_existing_witness':3,'pool_four_existing_witness':4}
STAGES={'pool_started','primary_dispatched','sibling_dispatched','original_budget_begin','primary_read_begin',
        'primary_read_returned','sibling_read_begin','sibling_read_returned','selected_relay_stop_begin',
        'selected_relay_stopped','cleanup_begin','cleanup_finished','original_operations_classified',
        'post_deadline_observation_begin','post_deadline_observation_end',
        *[role+'_response_'+event for role in ('primary','sibling') for event in
          ('write_begin','write_failed','submitted','acknowledged','stopped','ack_error')],
        'both_responses_inflight',*[role+'_manual_'+event for role in ('primary','sibling') for event in
          ('prepare_begin','prepare_returned','fresh_opened','existing_prepare_begin','existing_prepare_returned','progress_invalidated','report_begin','report_returned')]}


def observation(stderr,case):
    records=[]
    for line in stderr.splitlines():
        if not line.startswith(b'{"pool_sibling_cause":'):continue
        value=json.loads(line);assert set(value)=={'pool_sibling_cause'};records.append(value['pool_sibling_cause'])
    assert len(records)==1
    value=records[0]
    indices=('selected_before','sibling_selected_before','selected_after','sibling_selected_after',
             'target_selected_before','target_sibling_selected_before','target_selected_after','target_sibling_selected_after')
    homes=('caller_home_before','target_home_before','caller_home_after','target_home_after')
    flags=('passed','fault_injected','original_open','sibling_open','target_original_open','target_sibling_open',
           'identity_preserved','cleanup_ok','trace_overflow')
    assert set(value)=={'case','sources','phase','primary','sibling','primary_dispatches','sibling_dispatches',
        'primary_probes','sibling_probes','control','manual_primary','manual_sibling','elapsed_ms','events','responses','transport_profiles','post_deadline_profiled',*indices,*homes,*flags}|({'late_witness'} if 'late_witness' in value else set())|({'existing_prepare'} if 'existing_prepare' in value else set())|({'sender_observation'} if 'sender_observation' in value else set())
    assert value['case']==case and case in SOURCES
    existing=case in EXISTING_CASES.values()
    late=existing or case in LATE_CASES.values()
    native=late or case in NATIVE_CASES.values()
    assert value['control']==('known_carrier_existing_witness' if existing else 'known_carrier_late_witness' if late else 'known_carrier_native' if native else 'product')
    recheck=value.get('existing_prepare')
    if existing and recheck is not None:
        assert set(recheck)=={'primary','sibling'}
        assert all(reply is None or type(reply) is bool for reply in recheck.values())
    elif not existing:assert recheck is None
    witness=value.get('late_witness')
    if late and witness is not None:
        assert set(witness)=={'primary','sibling'}
        for row in witness.values():
            assert set(row)=={'prepare_reply','fresh_opened'}
            assert row['prepare_reply'] is None or type(row['prepare_reply']) is bool
            assert type(row['fresh_opened']) is bool
    elif not late:assert witness is None
    for field in ('manual_primary','manual_sibling'):
        assert value[field] in ('not_requested','operation_finished','policy_changed','deadline','prepare_rejected',
            'existing_prepare_rejected','witness_deadline','witness_closed','witness_lagged','witness_unapproved','witness_overflow','old_path_gone','progress_invalidated','reported_accepted','reported_rejected','response_not_inflight')
        if not native:assert value[field]=='not_requested'
    assert value['phase'] in ('pool_start','policy_load','endpoint_bind','primary_connect','sibling_connect',
        'target_binding','warm','carrier_snapshot','original_exchanges','policy_check','completed')
    assert type(value['sources']) is int and value['sources']==SOURCES[case];sources=value['sources']
    for flag in flags:assert type(value[flag]) is bool
    for field in indices:assert value[field] is None or (type(value[field]) is int and 0<=value[field]<sources)
    for field in homes:
        assert isinstance(value[field],list) and len(value[field])<=sources
        assert all(type(index) is int and 0<=index<sources for index in value[field])
        assert value[field]==sorted(set(value[field]))
    for field in ('primary','sibling'):
        assert value[field] in ('not_attempted','reply','invalid_reply','unresponsive','deadline','transport_or_policy_error')
    for field in ('primary_dispatches','sibling_dispatches'):assert type(value[field]) is int and 0<=value[field]<=1
    for field in ('primary_probes','sibling_probes'):
        assert value[field] is None or (type(value[field]) is int and 0<=value[field]<=3)
    elapsed=value['elapsed_ms'];assert type(elapsed) in (int,float) and math.isfinite(elapsed) and elapsed>=0
    if 'sender_observation' in value:
        from sender_observation import sender_observation
        sender_observation(value['sender_observation'],sources,elapsed)
    assert isinstance(value['events'],list) and 0<len(value['events'])<=64
    previous=-1
    for row in value['events']:
        assert set(row)=={'at_ms','stage'} and row['stage'] in STAGES
        at=row['at_ms'];assert type(at) in (int,float) and math.isfinite(at) and previous<=at<=elapsed;previous=at
    assert type(value['post_deadline_profiled']) is bool
    assert set(value['responses'])=={'at_classification','final'}
    for response in value['responses'].values():
        assert set(response)=={'primary','sibling'}
        assert all(state in ('not_attempted','write_started','submitted','acknowledged','stopped','write_failed','ack_error') for state in response.values())
    assert isinstance(value['transport_profiles'],list) and len(value['transport_profiles'])<=12
    control_fields={'path_abandon_tx','path_abandon_rx','status_available_tx','status_available_rx','status_backup_tx','status_backup_rx'}
    for row in value['transport_profiles']:
        assert set(row)=={'phase','role','at_ms','original','current','selected','closed','overflow'}|({'control_totals'} if 'control_totals' in row else set())
        assert row['phase'] in ('before_fault','at_classification','after_classification_profile')
        assert row['role'] in ('client_primary','client_sibling','server_primary','server_sibling')
        assert type(row['at_ms']) in (float,int) and math.isfinite(row['at_ms']) and 0<=row['at_ms']<=elapsed
        assert type(row['closed']) is bool and type(row['overflow']) is bool
        assert row['selected'] is None or (type(row['selected']) is int and 0<=row['selected']<sources)
        assert isinstance(row['current'],list) and len(row['current'])<=9
        if 'control_totals' in row:
            assert set(row['control_totals'])==control_fields
            assert all(type(count) is int and 0<=count<2**64 for count in row['control_totals'].values())
        for path in ([row['original']] if row['original'] is not None else [])+row['current']:
            assert set(path)=={'source','stream_tx','stream_rx','udp_rx','lost_packets','rtt_ms'}|(control_fields if 'path_abandon_tx' in path else set())
            for field in control_fields&set(path):assert type(path[field]) is int and 0<=path[field]<2**64
            assert path['source'] is None or (type(path['source']) is int and 0<=path['source']<sources)
            for field in ('stream_tx','stream_rx','udp_rx','lost_packets'):assert type(path[field]) is int and 0<=path[field]<2**64
            assert type(path['rtt_ms']) in (float,int) and math.isfinite(path['rtt_ms']) and path['rtt_ms']>=0
    if value['passed']:
        assert not value['post_deadline_profiled']
        assert value['phase']=='completed'
        if existing:assert recheck is not None and all(reply is True for reply in recheck.values())
        if late:
            assert witness is not None and all(row['fresh_opened'] and type(row['prepare_reply']) is bool for row in witness.values())
        if native:
            assert value['manual_primary']==value['manual_sibling']=='reported_accepted'
            assert value['primary_probes']==value['sibling_probes']==0
        assert all(value[flag] for flag in flags if flag!='trace_overflow') and not value['trace_overflow']
        assert value['primary']==value['sibling']=='reply' and value['primary_dispatches']==value['sibling_dispatches']==1
        assert value['selected_before'] is not None and value['selected_before']==value['sibling_selected_before']
        assert value['selected_after'] is not None and value['selected_after']!=value['selected_before']
        assert value['sibling_selected_after'] is not None and value['sibling_selected_after']!=value['selected_before']
        def at(stage):
            rows=[row['at_ms'] for row in value['events'] if row['stage']==stage];assert len(rows)==1;return rows[0]
        budget=at('original_budget_begin');stop=at('selected_relay_stop_begin');stopped=at('selected_relay_stopped')
        if native:
            inflight=at('both_responses_inflight');assert stopped<=inflight
            for role in ('primary','sibling'):
                assert at(role+'_response_submitted')<=inflight<=at(role+'_manual_prepare_begin')
                assert at(role+'_manual_prepare_returned')<=at(role+'_manual_report_begin')<=at(role+'_read_returned')
                if late:
                    if existing:
                        assert at(role+'_manual_fresh_opened')<=at(role+'_manual_existing_prepare_begin')<=at(role+'_manual_existing_prepare_returned')<=at(role+'_manual_report_begin')
                    assert at(role+'_manual_prepare_begin')<=at(role+'_manual_fresh_opened')<=at(role+'_manual_report_begin')<budget+5000

        assert max(at('primary_dispatched'),at('sibling_dispatched'))<=stop<=stopped
        for stage in ('primary_read_returned','sibling_read_returned'):assert stopped<=at(stage)<budget+5000
        assert at('cleanup_finished')>=max(at('primary_read_returned'),at('sibling_read_returned'))
    return value


def phase_times(value):
    def at(stage):
        values=[row['at_ms'] for row in value['events'] if row['stage']==stage];assert len(values)<=1
        return values[0] if values else None
    def span(begin,end):
        start=at(begin);finish=at(end)
        if start is None or finish is None:return None
        assert finish>=start;return finish-start
    return dict(primary_request_ms=span('primary_read_begin','primary_read_returned'),
                sibling_request_ms=span('sibling_read_begin','sibling_read_returned'),
                relay_stop_ms=span('selected_relay_stop_begin','selected_relay_stopped'),
                relay_stop_to_primary_reply_ms=span('selected_relay_stopped','primary_read_returned') if value['primary']=='reply' else None,
                relay_stop_to_sibling_reply_ms=span('selected_relay_stopped','sibling_read_returned') if value['sibling']=='reply' else None)
