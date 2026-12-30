"""Single-Relay collector controls: synthetic records, mock binary, owned loopback."""
import copy
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from single_relay_cause import observation,phase_times,run,main,CASES


def record(case='single_healthy'):
    stages=['relay_started','sibling_original_stream_open','original_budget_begin','primary_read_begin','primary_dispatched']
    stages+=['healthy_no_fault'] if case=='single_healthy' else (['relay_stop_begin','relay_stopped','same_origin_restarted'] if case=='single_restart' else ['primary_path_close_unsupported'] if case=='single_path_loss' else ['primary_connection_close_begin','primary_connection_closed'])
    stages+=['sibling_dispatched','sibling_reply','primary_read_returned','cleanup_finished']
    return dict(case=case,passed=case=='single_healthy',primary='reply' if case=='single_healthy' else 'deadline',sibling='reply',
                primary_dispatches=1,sibling_dispatches=1,fault_injected=case in ('single_restart','single_connection_loss'),fault_status='not_requested' if case=='single_healthy' else 'unsupported' if case=='single_path_loss' else 'injected',
                original_open=True,sibling_open=True,identity_preserved=True,probe_eligible=True,probe_pool_only_eligible=False,strict_native_auto_eligible=False,legacy_native_auto_eligible=False,probe_attempts=0,
                cleanup_ok=True,trace_overflow=False,elapsed_ms=len(stages)+1,native_auto_hint=True,registrations_before=2,registrations_after=4 if case=='single_restart' else 2,
                events=[dict(at_ms=i,stage=stage) for i,stage in enumerate(stages)])


def wire(value):return json.dumps({'single_relay_cause':value},separators=(',',':')).encode()


class SingleControls(unittest.TestCase):
    def test_native_auto_observation_qualification_is_not_an_actual_probe_or_pool_capability(self):
        value=record()
        value['probe_eligible']=True
        self.assertEqual(observation(wire(value),'single_healthy'),value)
        # An old None/False qualification assertion cannot establish this newer contract.
        old=copy.deepcopy(value);old['probe_eligible']=False
        for key in ('probe_pool_only_eligible','strict_native_auto_eligible','legacy_native_auto_eligible'):old.pop(key,None)
        with self.assertRaises(AssertionError):observation(wire(old),'single_healthy')
        for key,bad in (('probe_eligible',False),('probe_pool_only_eligible',True),
            ('strict_native_auto_eligible',True),('legacy_native_auto_eligible',True),('probe_attempts',1)):
            changed=copy.deepcopy(value);changed[key]=bad
            with self.subTest(key=key),self.assertRaises(AssertionError):observation(wire(changed),'single_healthy')

    def test_actual_red_and_independent_sibling_are_retained(self):
        for case in CASES.values():
            value=observation(b'private URL identity token\n'+wire(record(case)),case)
            self.assertEqual(value['passed'],case=='single_healthy');self.assertEqual(value['sibling'],'reply')
            self.assertNotIn('private',json.dumps(value))
        value=record();value['cleanup_ok']=False;value['passed']=False
        self.assertFalse(observation(wire(value),'single_healthy')['passed'])

    def test_unknown_sensitive_missing_duplicate_and_false_proof_fail(self):
        for kind in ('extra','stage','clock','dispatch','size','fake_pass','unknown_probe','missing_sibling','late'):
            value=record()
            if kind=='extra':value['token']='private'
            elif kind=='stage':value['events'][0]['stage']='private'
            elif kind=='clock':value['events'][0]['at_ms']=float('nan')
            elif kind=='dispatch':value['primary_dispatches']=2
            elif kind=='size':value['events']*=7
            elif kind=='fake_pass':value['identity_preserved']=False
            elif kind=='unknown_probe':value['probe_attempts']=True
            elif kind=='missing_sibling':value['events']=[row for row in value['events'] if row['stage']!='sibling_reply']
            else:
                value['elapsed_ms']=6000
                for row in value['events']:
                    if row['stage'] in ('primary_read_returned','cleanup_finished'):row['at_ms']=6000
            with self.subTest(kind=kind),self.assertRaises(AssertionError):observation(wire(value),'single_healthy')
        for data in (b'',wire(record())+b'\n'+wire(record())):
            with self.assertRaises(AssertionError):observation(data,'single_healthy')
        with self.assertRaises(AssertionError):observation(wire(record()),'single_restart')

    def test_mock_collection_keeps_real_statuses_and_scope_counters(self):
        def fake_run(command,**kwargs):
            case=CASES[command[1].split('::')[-1]];value=record(case)
            path=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',path.read_bytes()))
            self.assertEqual(words[2],1);words[11]=2;words[12]=1;path.write_bytes(struct.pack('<14Q',*words))
            return subprocess.CompletedProcess(command,0 if value['passed'] else 1,b'',wire(value))
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run) as runner:
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory))
            self.assertEqual(runner.call_count,len(CASES));self.assertFalse(report['passed'])
            self.assertEqual(report['cases']['single_restart']['returncode'],1)
            self.assertEqual(report['cases']['single_restart']['observation']['sibling'],'reply')
            self.assertEqual(report['pty_input_receipt'],'not_exercised')
            for row in report['cases'].values():
                self.assertNotIn('collection_failure',row);self.assertEqual(row['excluded_receiver_accepts'],0)
                self.assertGreaterEqual(row['elapsed_ms'],0)
            self.assertGreaterEqual(report['total_elapsed_ms'],0)

    def test_missing_binary_or_library_fails_before_root_or_subprocess(self):
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.sys.platform','linux'),patch('single_relay_cause.subprocess.run') as runner:
            root=Path(directory)/'must-not-exist'
            for binary,library in ((Path(directory)/'missing',Path(sys.executable)),(Path(sys.executable),Path(directory)/'missing')):
                with patch.object(sys,'argv',['single_relay_cause.py','--test-bin',str(binary),'--tcp-scope',str(library),'--root',str(root)]):
                    with self.assertRaises(FileNotFoundError):main()
                self.assertFalse(root.exists())
            runner.assert_not_called()

    def test_unexpected_denied_attempt_is_not_hidden_by_zero_exit(self):
        def fake_run(command,**kwargs):
            case=CASES[command[1].split('::')[-1]]
            path=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',path.read_bytes()))
            words[11]=2;words[12]=2;path.write_bytes(struct.pack('<14Q',*words))
            value=record(case)
            return subprocess.CompletedProcess(command,0 if value['passed'] else 1,b'',wire(value))
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run):
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory))
            row=report['cases']['single_healthy']
            self.assertFalse(report['passed']);self.assertEqual(row['returncode'],0)
            self.assertEqual(row['collection_failure'],'IsolationUnexpectedAttempt')
            self.assertEqual(row['unexpected_denied_attempts'],1)


    def test_phase_times_do_not_call_unsupported_or_connection_close_a_relay_outage(self):
        for case in ('single_healthy','single_path_loss','single_connection_loss'):
            times=phase_times(record(case))
            self.assertIsNone(times['relay_stop_ms']);self.assertIsNone(times['relay_application_gap_ms'])
            self.assertIsNone(times['relay_stop_to_primary_reply_ms'])
            self.assertEqual(times['primary_connection_close_ms'],1 if case=='single_connection_loss' else None)
        value=record('single_restart');times=phase_times(value)
        self.assertEqual(times['relay_application_gap_ms'],1);self.assertEqual(times['relay_stop_ms'],1)
        self.assertIsNone(times['relay_stop_to_primary_reply_ms']) # Actual primary deadline stays a deadline.
        self.assertGreater(times['relay_stop_to_sibling_reply_ms'],0)
        value['primary']='reply'
        self.assertGreater(phase_times(value)['relay_stop_to_primary_reply_ms'],0)
        value['events'].append(dict(at_ms=1,stage='relay_stopped'))
        with self.assertRaises(AssertionError):phase_times(value)



if __name__=='__main__':unittest.main()
