"""Pure refusal controls; no network, namespace, binary build or user resources."""
from pathlib import Path
from copy import deepcopy
import json
import unittest
import g6_pending as qa


def value(case='empty-first-v4'):
    other=case=='pool-other-empty';target=6 if case.endswith('v6') else 4
    progress=[0,0,0];progress[1 if target==4 else 2]=2
    return dict(schema=1,case=case,passed=True,
        scope='other_empty_half_does_not_mark_idle_original' if other else 'unwritten_original_stream_first_write_after_native_admission',
        same_original_connections=True,same_authenticated_peers=True,no_reconnect=True,
        original_fin_confirmed_before_empty=True,stream_unchanged=True,
        original_empty_before_preparation=not other,other_connection_distinct=other,other_connection_empty=other,
        preparation_not_business=True,application_before_first_write=1,
        original_stream_tx_before_preparation=3,original_stream_tx_before_first_write=3,
        original_opened_families=[True,True] if other else [target==4,target==6],
        original_idle_ip_closed=1 if other else 0,original_idle_ip_count=1,original_idle_ip_limit=1 if other else 2,
        target_family=target,caller_rx_progress=progress,server_rx_progress=progress,
        within_original_five_seconds=True,reply_us=1000,write_elapsed_us=1100,operation_elapsed_us=200000,
        request_calls=2,application_requests_received=2,request_errors=0,
        real_pool_sources=2 if case.startswith('pool-') else 1,
        event_count=4,event_limit=64,event_streams_complete=True,watch_joined=True,cleanup_confirmed=True)


def output(v):
    return b'G6_DUAL_RESULT='+json.dumps(v).encode()+b'\nG6_DUAL_TRACE_OVERFLOW=0\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 100 filtered out; finished in 0.50s\n'


class PendingControls(unittest.TestCase):
    def test_initial_nat_round_is_not_replaced_by_path_inventory_or_extra_probe(self):
        source=(Path(__file__).resolve().parents[2]/'crates/network/src/p2p/recovery_tests/dual_stack/pending.rs').read_text()
        self.assertNotIn('.remote_info(',source)
        self.assertNotIn('.prepare_alternative_path(',source)
        self.assertNotIn('.reprobe_direct_after_activity(',source)
        self.assertLess(source.index('pending = Some(Stream::open(&connection, deadline)'),
            source.index('gate.mode(if other'))
        self.assertIn('let deadline = operation_started + Duration::from_secs(5);',source)
        self.assertIn('events.caller_opened[usize::from(wanted == 6)]',source)
        self.assertIn('&& ip_count(&connection) <= 2',source)
        self.assertIn('original target native open event not consumed before first write',source)
        self.assertIn('original native IP set not bounded before first write',source)

    def test_native_producer_delimits_result_without_relaxing_anchored_parser(self):
        source=(Path(__file__).resolve().parents[2]/'crates/network/src/p2p/recovery_tests/dual_stack/pending.rs').read_text()
        self.assertIn('println!("\\nG6_DUAL_RESULT={result}");',source)
        prefix=b'test p2p::recovery_tests::dual_stack::same_native_endpoint_crosses_families_without_redial ... '
        raw=output(value())
        with self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):
            qa.network_result(prefix+raw,0,'empty-first-v4')
        self.assertEqual(qa.network_result(prefix+b'\n'+raw,0,'empty-first-v4'),value())
        with self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):
            qa.network_result(raw+raw,0,'empty-first-v4')

    def test_all_owned_empty_stream_scopes_accept_only_complete_real_business(self):
        for case in qa.CASES:
            v=value(case);self.assertEqual(qa.network_result(output(v),0,case),v)

    def test_wait_or_preparation_and_sibling_cannot_replace_original_io(self):
        for key,new in [('preparation_not_business',False),('application_before_first_write',0),
            ('original_stream_tx_before_first_write',4),('request_calls',3),('application_requests_received',1),
            ('stream_unchanged',False),('caller_rx_progress',[0,0,0]),('server_rx_progress',[0,1,1])]:
            v=value();v[key]=new
            with self.subTest(key=key),self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):qa.validate(v,v['case'])

    def test_other_empty_connection_cannot_lend_a_marker_to_idle_original(self):
        for key,new in [('other_connection_distinct',False),('other_connection_empty',False),
            ('original_empty_before_preparation',True),('original_opened_families',[True,False]),
            ('original_idle_ip_closed',0),('original_idle_ip_count',2),('real_pool_sources',1)]:
            v=value('pool-other-empty');v[key]=new
            with self.subTest(key=key),self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):qa.validate(v,v['case'])

    def test_original_absolute_budget_cleanup_identity_and_event_loss_fail(self):
        for key,new in [('operation_elapsed_us',5000000),('reply_us',300000),('within_original_five_seconds',False),
            ('same_original_connections',False),('same_authenticated_peers',False),('no_reconnect',False),
            ('cleanup_confirmed',False),('watch_joined',False),('event_streams_complete',False),('event_count',65)]:
            v=value();v[key]=new
            with self.subTest(key=key),self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):qa.validate(v,v['case'])

    def test_original_frozen_case_success_or_duplicate_marker_cannot_pass(self):
        v=value()
        for raw,code,case in [(output(v),1,v['case']),(output(v),0,'steady-monitor-v4-v6'),
            (output(v)+output(v),0,v['case']),
            (output(v).replace(b'G6_DUAL_TRACE_OVERFLOW=0',b'G6_DUAL_TRACE_OVERFLOW=1'),0,v['case'])]:
            with self.subTest(code=code,case=case),self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):qa.network_result(raw,code,case)

    def test_native_counts_are_not_boolean_and_missing_target_does_not_skip(self):
        for key,new in [('request_calls',True),('operation_elapsed_us',True),('target_family',0),
            ('original_opened_families',[1,False]),('event_limit',65),('original_fin_confirmed_before_empty',False)]:
            v=value();v[key]=new
            with self.subTest(key=key),self.assertRaises((ValueError,AssertionError,qa.qa.IsolationFailure)):qa.validate(v,v['case'])

if __name__=='__main__':unittest.main()
