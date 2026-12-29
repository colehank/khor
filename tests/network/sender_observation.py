"""Passive actual-sender milestones; no PTO is inferred from sample spacing."""
import math

COUNTERS={'cwnd','sent_packets','sent_bytes','lost_packets','lost_bytes','stream_tx','stream_rx','udp_tx','udp_rx',
          'ack_rx','path_ack_rx','data_blocked_tx','stream_data_blocked_tx','max_data_rx','max_stream_data_rx',
          'stop_sending_rx','reset_stream_rx'}
EVENTS={'submitted','old_stream_sent','abandon_received','old_path_removed','old_loss','new_stream_sent',
        'flow_blocked','response_final','at_deadline','after_deadline'}


def sender_observation(value,sources,elapsed):
    assert set(value)=={'enabled','poll_ms','pto_evidence','overflow','rows'}
    assert type(value['enabled']) is bool and type(value['overflow']) is bool
    assert type(value['poll_ms']) is int and value['poll_ms']==50
    assert value['pto_evidence']=='not_observed'
    assert isinstance(value['rows'],list) and len(value['rows'])<=24
    if not value['enabled']:assert not value['rows'] and not value['overflow']
    seen={role:set() for role in ('server_primary','server_sibling')};previous=-1
    for row in value['rows']:
        assert set(row)=={'role','at_ms','events','response','old_present','original','current','abandon_rx','abandon_tx'}
        assert row['role'] in seen and type(row['old_present']) is bool
        at=row['at_ms'];assert type(at) in (int,float) and math.isfinite(at) and previous<=at<=elapsed;previous=at
        events=row['events'];assert isinstance(events,list) and 1<=len(events)<=10
        assert len(set(events))==len(events) and set(events)<=EVENTS
        assert not seen[row['role']]&set(events);seen[row['role']].update(events)
        assert row['response'] in ('submitted','acknowledged','stopped','ack_error')
        if 'response_final' in events:assert row['response']!='submitted'
        for key in ('abandon_rx','abandon_tx'):assert type(row[key]) is int and 0<=row[key]<2**64
        assert isinstance(row['current'],list) and len(row['current'])<=9
        for path in ([row['original']] if row['original'] is not None else [])+row['current']:
            assert set(path)==COUNTERS|{'source','selected','rtt_ms'}
            assert type(path['selected']) is bool
            assert path['source'] is None or (type(path['source']) is int and 0<=path['source']<sources)
            assert type(path['rtt_ms']) in (int,float) and math.isfinite(path['rtt_ms']) and path['rtt_ms']>=0
            for key in COUNTERS:assert type(path[key]) is int and 0<=path[key]<2**64
    return value
