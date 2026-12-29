"""Pool sibling evidence controls: mock process, real owned loopback reservation only."""
import copy
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pool_sibling_observation import observation,phase_times,CASES,NATIVE_CASES,LATE_CASES,EXISTING_CASES,SOURCES
from single_relay_cause import run


def record(case='pool_three_sibling'):
    stages=['pool_started','original_budget_begin','primary_read_begin','sibling_read_begin','primary_dispatched',
            'sibling_dispatched','selected_relay_stop_begin','selected_relay_stopped',
            'primary_read_returned','sibling_read_returned','cleanup_begin','cleanup_finished']
    value=dict(case=case,sources=SOURCES[case],phase='completed',late_witness=None,control='product',manual_primary='not_requested',manual_sibling='not_requested',passed=True,primary='reply',sibling='reply',primary_dispatches=1,sibling_dispatches=1,
        fault_injected=True,selected_before=1,sibling_selected_before=1,selected_after=0,sibling_selected_after=2,
        target_selected_before=1,target_sibling_selected_before=1,target_selected_after=0,target_sibling_selected_after=2,
        caller_home_before=[1],target_home_before=[1],caller_home_after=[0],target_home_after=[2],
        original_open=True,sibling_open=True,target_original_open=True,target_sibling_open=True,identity_preserved=True,
        primary_probes=1,sibling_probes=1,post_deadline_profiled=False,transport_profiles=[],responses={phase:dict(primary='acknowledged',sibling='acknowledged') for phase in ('at_classification','final')},cleanup_ok=True,trace_overflow=False,elapsed_ms=20,
        events=[dict(stage=stage,at_ms=index) for index,stage in enumerate(stages)])
    return value


def wire(value):return json.dumps({'pool_sibling_cause':value},separators=(',',':')).encode()


class PoolSiblingControls(unittest.TestCase):
    def test_actual_replies_allow_different_connected_homes_without_inventing_failure(self):
        for case in CASES.values():
            value=record(case);self.assertEqual(observation(b'private identity\n'+wire(value),case),value)
            historical=copy.deepcopy(value);del historical['late_witness']
            self.assertEqual(observation(wire(historical),case),historical)
            self.assertNotEqual(value['caller_home_after'],value['target_home_after'])
            self.assertGreater(phase_times(value)['relay_stop_to_sibling_reply_ms'],0)

    def test_primary_red_and_sibling_partial_success_are_not_inverted(self):
        value=record();value.update(passed=False,primary='deadline',original_open=True)
        self.assertFalse(observation(wire(value),value['case'])['passed'])
        self.assertIsNone(phase_times(value)['relay_stop_to_primary_reply_ms'])
        self.assertEqual(value['sibling'],'reply')

    def test_missing_fault_closed_replacement_duplicate_late_and_private_fields_fail(self):
        for change in ('fault','closed','target_closed','identity','dispatch','dead_source','late','extra','missing','source','bool_index'):
            value=record()
            if change=='fault':value['fault_injected']=False
            elif change=='closed':value['sibling_open']=False
            elif change=='target_closed':value['target_sibling_open']=False
            elif change=='identity':value['identity_preserved']=False
            elif change=='dispatch':value['sibling_dispatches']=2
            elif change=='dead_source':value['sibling_selected_after']=1
            elif change=='late':
                value['elapsed_ms']=6000
                for row in value['events']:
                    if row['stage'] in ('sibling_read_returned','cleanup_begin','cleanup_finished'):row['at_ms']=6000
            elif change=='extra':value['address']='private'
            elif change=='missing':value['events']=[row for row in value['events'] if row['stage']!='sibling_dispatched']
            elif change=='source':value['target_selected_after']=3
            else:value['selected_after']=True
            with self.subTest(change=change),self.assertRaises(AssertionError):observation(wire(value),value['case'])
        for data in (b'',wire(record())+b'\n'+wire(record())):
            with self.assertRaises(AssertionError):observation(data,'pool_three_sibling')

    def test_fixed_three_four_collection_preserves_real_results_and_scope(self):
        def fake_run(command,**kwargs):
            case=CASES[command[1].split('::')[-1]];self.assertIn('::pool_siblings::',command[1])
            value=record(case)
            if value['sources']==3:value.update(passed=False,primary='deadline')
            scope=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',scope.read_bytes()))
            self.assertEqual(words[2],value['sources']);self.assertEqual(len(set(words[3:3+words[2]])),words[2])
            words[11]=4;words[12]=1;scope.write_bytes(struct.pack('<14Q',*words))
            return subprocess.CompletedProcess(command,0 if value['passed'] else 1,b'',wire(value))
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run) as runner:
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory),'pool-siblings')
            self.assertEqual(runner.call_count,2);self.assertFalse(report['passed'])
            self.assertEqual(report['cases']['pool_three_sibling']['returncode'],1)
            self.assertEqual(report['cases']['pool_four_sibling']['returncode'],0)
            for row in report['cases'].values():self.assertNotIn('collection_failure',row)
            self.assertEqual(report['pty_effect'],'not_exercised')
        with self.assertRaises(AssertionError):run(Path('/none'),Path('/none'),Path('/none'),'arbitrary')

    def test_enqueue_is_not_ack_and_post_deadline_profile_never_makes_a_pass(self):
        value=record();value.update(passed=False,sibling='deadline',post_deadline_profiled=True)
        value['responses']['at_classification']['sibling']='submitted'
        value['responses']['final']['sibling']='stopped'
        parsed=observation(wire(value),value['case'])
        self.assertFalse(parsed['passed']);self.assertEqual(parsed['responses']['final']['sibling'],'stopped')
        value['passed']=True
        with self.assertRaises(AssertionError):observation(wire(value),value['case'])
        value=record();value['responses']['final']['sibling']='private error'
        with self.assertRaises(AssertionError):observation(wire(value),value['case'])


    def test_profile_is_fixed_counter_only_and_rejects_private_or_invalid_fields(self):
        value=record()
        path=dict(source=1,stream_tx=2,stream_rx=1,udp_rx=4,lost_packets=0,rtt_ms=1.5)
        sample=dict(phase='at_classification',role='server_sibling',at_ms=10,original=path,current=[dict(path)],selected=2,closed=False,overflow=False)
        value['transport_profiles']=[sample]
        self.assertEqual(observation(wire(value),value['case'])['transport_profiles'],[sample])
        counters=dict(path_abandon_tx=1,path_abandon_rx=1,status_available_tx=2,status_available_rx=2,status_backup_tx=1,status_backup_rx=1)
        sample['control_totals']=dict(counters);path.update(counters);sample['current'][0].update(counters)
        self.assertEqual(observation(wire(value),value['case'])['transport_profiles'],[sample])
        bad=copy.deepcopy(value);bad['transport_profiles'][0]['control_totals']['path_abandon_rx']='private'
        with self.assertRaises(AssertionError):observation(wire(bad),bad['case'])
        for change in ('private','nan','negative','unknown_role','oversized'):
            bad=copy.deepcopy(value)
            if change=='private':bad['transport_profiles'][0]['original']['url']='private'
            elif change=='nan':bad['transport_profiles'][0]['original']['rtt_ms']=float('nan')
            elif change=='negative':bad['transport_profiles'][0]['original']['lost_packets']=-1
            elif change=='unknown_role':bad['transport_profiles'][0]['role']='private'
            else:bad['transport_profiles']*=13
            with self.subTest(change=change),self.assertRaises(AssertionError):observation(wire(bad),bad['case'])


    def native_record(self,case='pool_three_native_carrier'):
        value=record('pool_three_sibling' if SOURCES[case]==3 else 'pool_four_sibling')
        value.update(case=case,control='known_carrier_native',manual_primary='reported_accepted',manual_sibling='reported_accepted',primary_probes=0,sibling_probes=0)
        stages=['pool_started','original_budget_begin','primary_read_begin','sibling_read_begin','primary_dispatched','sibling_dispatched',
                'selected_relay_stop_begin','selected_relay_stopped','primary_response_write_begin','primary_response_submitted',
                'sibling_response_write_begin','sibling_response_submitted','both_responses_inflight',
                'primary_manual_prepare_begin','sibling_manual_prepare_begin','primary_manual_prepare_returned','sibling_manual_prepare_returned',
                'primary_manual_report_begin','sibling_manual_report_begin','primary_manual_report_returned','sibling_manual_report_returned',
                'primary_read_returned','sibling_read_returned','original_operations_classified','cleanup_begin','cleanup_finished']
        value['events']=[dict(stage=stage,at_ms=index) for index,stage in enumerate(stages)];value['elapsed_ms']=30
        return value

    def test_native_control_requires_real_both_replies_not_only_preparation_or_report(self):
        for case in NATIVE_CASES.values():self.assertTrue(observation(wire(self.native_record(case)),case)['passed'])
        for change in ('prepare_only','report_rejected','progress_race','finished','deadline','probe_used','missing_inflight','missing_submit'):
            value=self.native_record()
            if change=='prepare_only':value['manual_primary']='prepare_rejected'
            elif change=='report_rejected':value['manual_sibling']='reported_rejected'
            elif change=='progress_race':value['manual_primary']='progress_invalidated'
            elif change=='finished':value['manual_primary']='operation_finished'
            elif change=='deadline':value['sibling']='deadline'
            elif change=='probe_used':value['primary_probes']=1
            else:value['events']=[row for row in value['events'] if row['stage']!=('both_responses_inflight' if change=='missing_inflight' else 'sibling_response_submitted')]
            with self.subTest(change=change),self.assertRaises(AssertionError):observation(wire(value),value['case'])
        value=self.native_record();value.update(passed=False,sibling='deadline',manual_sibling='reported_rejected')
        self.assertFalse(observation(wire(value),value['case'])['passed'])

    def test_late_witness_keeps_false_prepare_but_requires_real_fresh_event(self):
        for case in LATE_CASES.values():
            value=self.native_record('pool_three_native_carrier' if SOURCES[case]==3 else 'pool_four_native_carrier')
            value.update(case=case,control='known_carrier_late_witness',late_witness={role:dict(prepare_reply=False,fresh_opened=True) for role in ('primary','sibling')})
            for role in ('primary','sibling'):
                value['events'].insert(next(i for i,row in enumerate(value['events']) if row['stage']==role+'_manual_report_begin'),dict(stage=role+'_manual_fresh_opened',at_ms=17))
            value['events'].sort(key=lambda row:row['at_ms'])
            self.assertTrue(observation(wire(value),case)['passed'])
            for failure in ('missing_event','no_witness','no_reply','lagged','private'):
                bad=copy.deepcopy(value)
                if failure=='missing_event':bad['events']=[row for row in bad['events'] if row['stage']!='primary_manual_fresh_opened']
                elif failure=='no_witness':bad['late_witness']['primary']['fresh_opened']=False
                elif failure=='no_reply':bad['late_witness']['primary']['prepare_reply']=None
                elif failure=='lagged':bad['manual_primary']='witness_lagged'
                else:bad['late_witness']['primary']['path_id']='private'
                with self.subTest(failure=failure),self.assertRaises(AssertionError):observation(wire(bad),case)
            value.update(passed=False,manual_primary='witness_lagged',primary='deadline')
            self.assertFalse(observation(wire(value),case)['passed'])

    def test_existing_witness_reprepare_is_separate_and_never_assumed_ready(self):
        for case in EXISTING_CASES.values():
            value=self.native_record('pool_three_native_carrier' if SOURCES[case]==3 else 'pool_four_native_carrier')
            value.update(case=case,control='known_carrier_existing_witness',late_witness={role:dict(prepare_reply=False,fresh_opened=True) for role in ('primary','sibling')},existing_prepare=dict(primary=True,sibling=True))
            for role in ('primary','sibling'):
                offset=next(i for i,row in enumerate(value['events']) if row['stage']==role+'_manual_report_begin')
                at=value['events'][offset]['at_ms']
                value['events'][offset:offset]=[dict(stage=role+'_manual_'+stage,at_ms=at) for stage in ('fresh_opened','existing_prepare_begin','existing_prepare_returned')]
            self.assertTrue(observation(wire(value),case)['passed'])
            for failed in (None,False,'private'):
                bad=copy.deepcopy(value);bad['existing_prepare']['primary']=failed
                with self.subTest(reply=failed),self.assertRaises(AssertionError):observation(wire(bad),case)
            value.update(passed=False,primary='deadline',manual_primary='existing_prepare_rejected')
            value['existing_prepare']['primary']=False
            self.assertFalse(observation(wire(value),case)['passed'])
            self.assertTrue(value['late_witness']['primary']['fresh_opened'])
            self.assertFalse(value['late_witness']['primary']['prepare_reply'])

    def test_late_suite_is_fixed_independent_and_keeps_failure_returncode(self):
        class Python38Dict(dict):
            def __or__(self, other):
                raise TypeError('Python 3.8 dictionaries do not support union')
        def fake_run(command,**kwargs):
            case=({**LATE_CASES, **EXISTING_CASES})[command[1].split('::')[-1]]
            value=self.native_record('pool_three_native_carrier' if SOURCES[case]==3 else 'pool_four_native_carrier')
            value.update(case=case,control='known_carrier_late_witness',passed=False,primary='deadline',manual_primary='witness_lagged',late_witness={role:dict(prepare_reply=False,fresh_opened=False) for role in ('primary','sibling')})
            scope=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',scope.read_bytes()));words[11]=4;words[12]=1
            scope.write_bytes(struct.pack('<14Q',*words))
            return subprocess.CompletedProcess(command,1,b'',wire(value))
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run) as runner, \
                patch.dict(globals(), LATE_CASES=Python38Dict(LATE_CASES), EXISTING_CASES=Python38Dict(EXISTING_CASES)):
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory),'pool-native-ready',True,True)
            self.assertEqual(runner.call_count,2);self.assertFalse(report['passed'])
            self.assertEqual(set(report['cases']),set(LATE_CASES.values()))
            for row in report['cases'].values():
                self.assertEqual(row['returncode'],1);self.assertNotIn('collection_failure',row)

    def test_native_selection_is_separate_and_does_not_replace_product_suite(self):
        def fake_run(command,**kwargs):
            case=NATIVE_CASES[command[1].split('::')[-1]];value=self.native_record(case)
            scope=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',scope.read_bytes()));words[11]=4;words[12]=1
            scope.write_bytes(struct.pack('<14Q',*words))
            return subprocess.CompletedProcess(command,0,b'',wire(value))
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run) as runner:
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory),'pool-native-controls')
            self.assertEqual(runner.call_count,2);self.assertTrue(report['passed'])
            self.assertEqual(set(report['cases']),set(NATIVE_CASES.values()));self.assertEqual(report['suite'],'pool-native-controls')
        self.assertEqual(len(CASES),2)



if __name__=='__main__':unittest.main()
