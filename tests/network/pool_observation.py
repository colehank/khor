"""Bounded whitelist-only timeline for owned Relay-pool acceptance children."""
import threading
import math
import time


class PoolObservation:
    def __init__(self, observe_routes=False):
        assert type(observe_routes) is bool
        self.observe_routes=observe_routes;self.route_limited=False
        self.origin=time.monotonic();self.lock=threading.Lock();self.rows=[]
        self.failed=False;self.cleaning=False;self.invalid=False;self.overflow=False

    def _append(self, role, event, fields):
        if len(self.rows)==128:self.overflow=True;return
        self.rows.append(dict(at_ms=(time.monotonic()-self.origin)*1000,role=role,event=event,
                              after_failure=self.failed,during_cleanup=self.cleaning,**fields))

    def mark(self, event):
        assert event in ('selected_read_begin','selected_read_returned','first_failure','cleanup_begin','cleanup_end')
        with self.lock:
            if event=='first_failure':self.failed=True
            if event=='cleanup_begin':self.cleaning=True
            self._append('fixture',event,{})

    def observer(self, role):
        assert role in ('controller','target')
        def observe(value, offset):
            # Unknown/raw stderr remains private; it never becomes exported text.
            if not isinstance(value,dict):return
            with self.lock:
                try:
                    fields={}
                    if 'pool_monitor' in value:
                        assert self.observe_routes
                        event='pool_monitor';fields=dict(monitor=pool_monitor(value[event]))
                    elif 'pool_route' in value:
                        assert self.observe_routes
                        row=pool_route(value['pool_route']);fields=dict(route=row)
                        if row['event']=='limit':self.route_limited=True
                        if row.get('overflow',False):self.route_limited=True
                        event='pool_route'
                    elif 'business_recovery_failure' in value:
                        event='business_recovery_failure';row=value[event]
                        for key,allowed in (
                            ('kind',('request_failed','deadline','permission_after_reply','permission_deadline')),
                            ('stage',('open_stream','write_request','read_unacknowledged','read_response')),
                            ('probe',('fresh_handshake','silent','unavailable','none_or_pending')),
                            ('path_report',('rejected','accepted','pending_or_cancelled','not_attempted')),
                        ):
                            assert row[key] in allowed;fields[key]=row[key]
                        assert type(row['probe_observations']) is int and 0<=row['probe_observations']<=3
                        assert row['redialed'] is False
                        fields['probe_observations']=row['probe_observations'];fields['redialed']=False
                    elif 'business_recovery' in value:
                        event='business_recovery';row=value[event]
                        assert row['path_report'] in ('accepted','rejected') and row['connection_preserved'] is True
                        fields=dict(path_report=row['path_report'],connection_preserved=True)
                    elif 'native_path_guard' in value:
                        event='native_path_guard';row=value[event]
                        assert row['accepted'] is False
                        assert row['reason'] in ('weak_closed','identity_or_connection_closed','connection_untracked',
                            'connection_handle_closed','path_not_registered','path_closed','server_side',
                            'no_new_stream_transmission','received_datagrams_changed','expired',
                            'no_established_alternative','generation_exhausted','close_refused')
                        fields=dict(accepted=False,reason=row['reason'])
                    else:return
                    assert type(offset) is int and 0<=offset<=128*1024
                    fields['stderr_offset']=offset
                    self._append(role,event,fields)
                except (AssertionError,KeyError,TypeError):self.invalid=True
        return observe

    def snapshot(self):
        with self.lock:
            return dict(events=[dict(row) for row in self.rows],invalid=self.invalid,overflow=self.overflow,
                        clock='local_monotonic_stderr_ingestion',limit=128,route_observation_enabled=self.observe_routes,route_limited=self.route_limited,
                        monitor_evidence='observed' if any(row['event']=='pool_monitor' for row in self.rows) else 'not_observed',
                        failure_evidence='observed' if any(row['event']=='business_recovery_failure' for row in self.rows) else 'not_observed')


def validate_pty_evidence(value):
    """Fixed business proof required for a real PTY pool pass, never inferred."""
    flags=('original_receipt_delivered','original_receipt_after_fault','original_shell_binding',
           'original_generation_digest','read_after_fault','revoke_read_denied','revoke_input_denied')
    assert set(value)==set(flags)|{'input_submissions','exact_effect_count'}
    assert type(value['input_submissions']) is int and value['input_submissions']==1
    assert type(value['exact_effect_count']) is int and value['exact_effect_count']==1
    assert all(value[key] is True for key in flags)
    return value


def selected_pool_source(reply, sources):
    """Validate an actual selected approved source for a frozen bounded pool."""
    assert type(sources) is int and sources in (2,3,4)
    assert reply['ok'] and reply['_network']['udp_bound']
    assert reply['_network']['mode']=='native_auto_relay_pool'
    paths=reply['_network']['after']['paths'];selected=[path for path in paths if path['selected']]
    assert len(selected)==1 and selected[0]['kind']=='relay'
    assert all(path['on_configured_relay'] for path in paths if path['kind']=='relay')
    assert not reply['_network']['after'].get('isolated',False)
    index=selected[0]['configured_relay_index']
    assert type(index) is int and 0<=index<sources
    return index


def pool_route(row):
    """Only bounded local enum/index/counter observations, never native identities."""
    assert isinstance(row,dict) and row['event'] in ('home','connection','connection_gone','limit','home_observation_ended','connection_observation_ended')
    at=row['at_ms'];assert type(at) in (float,int) and math.isfinite(at) and at>=0
    keys={'event','at_ms'}
    def index(value):assert value is None or (type(value) is int and 0<=value<=3)
    if row['event']=='home':
        keys|={'sources','overflow'};assert type(row['overflow']) is bool
        assert isinstance(row['sources'],list) and len(row['sources'])<=5
        for source in row['sources']:
            assert set(source)=={'source','connected'} and type(source['connected']) is bool;index(source['source'])
    elif row['event'].startswith('connection'):
        keys|={'slot','side','protocol'}
        assert type(row['slot']) is int and 0<=row['slot']<4
        assert row['side'] in ('client','server') and row['protocol'] in ('status','terminal')
        if row['event']=='connection':
            keys|={'paths','closed','overflow'}
            if 'checkpoint' in row:keys.add('checkpoint');assert type(row['checkpoint']) is bool
            assert type(row['closed']) is bool and type(row['overflow']) is bool
            assert isinstance(row['paths'],list) and len(row['paths'])<=9
            for path in row['paths']:
                assert set(path)=={'kind','source','local_source','selected','stream_tx','stream_rx','udp_rx'}
                assert path['kind'] in ('relay','ip','other') and type(path['selected']) is bool
                index(path['source']);index(path['local_source'])
                for field in ('stream_tx','stream_rx','udp_rx'):assert type(path[field]) is int and 0<=path[field]<2**64
    assert set(row)==keys
    return row


MONITOR_STAGES={
    'exchange_begin':{'pending'},
    'progress_reset':{'application','shared_delivery','after_prepare','after_probe_shared','carrier_or_shared'},
    'capacity_wait':{'pending'},
    'quiet_wait':{'initial_window','measured_quiet'},
    'rtt_input':{'recovered_native','legacy_elapsed'},
    'permission_begin':{'pending'},'permission_return':{'allowed'},
    'prepare_exit':{'budget','handoff'},
    'prepare_begin':{'pending'},'prepare_return':{'ready','rejected'},'prepare_refused':{'capacity_busy'},
    'probe_begin':{'pending'},'probe_return':{'fresh','silent','unavailable'},
    'probe_refused':{'capacity_busy','device_busy','closed','route_changed','hint_unavailable','post_device_busy','post_route_changed'},
    'monitor_confirm':{'transmitted','no_transmission'},
    'report_skipped':{'shared_progress','no_path'},
    'report_begin':{'pending'},'report_return':{'accepted','rejected'},
    'monitor_restart':{'report_rejected'},
    'monitor_exit':{'probe_budget','unframed','probe_unavailable','observations_exhausted','handoff','reported_wait','unconfirmed_wait','old_path_missing'},
    'wire_return':{'reply','unresponsive'},
    'exchange_end':{'reply','unresponsive','request_error','deadline','permission_error','permission_deadline','response_expired','cancelled'},
}

def pool_monitor(batch):
    """QA exchange slots are local ordinals, never connection identifiers."""
    assert isinstance(batch,dict) and set(batch)=={'slot','protocol','complete','events'}
    assert type(batch['slot']) is int and 0<=batch['slot']<8
    assert batch['protocol'] in ('status','terminal') and type(batch['complete']) is bool
    events=batch['events'];assert isinstance(events,list) and 1<=len(events)<=64
    previous=-1
    for row in events:
        assert set(row)=={'at_ms','stage','outcome','phase','budget_ms','delivery'}
        assert row['stage'] in MONITOR_STAGES and row['outcome'] in MONITOR_STAGES[row['stage']]
        at=row['at_ms'];assert type(at) in (int,float) and math.isfinite(at) and previous<=at;previous=at
        assert type(row['phase']) is int and 0<=row['phase']<=3
        assert type(row['delivery']) is int and 0<=row['delivery']<2**64
        budget=row['budget_ms'];assert budget is None or (type(budget) in (int,float) and math.isfinite(budget) and budget>=0)
    assert events[0]['stage']=='exchange_begin'
    if batch['complete']:assert events[-1]['stage']=='exchange_end'
    return batch
