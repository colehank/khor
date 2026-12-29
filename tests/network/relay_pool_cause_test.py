"""Negative controls for the exported causal trace; no product process."""
import copy
import json
import unittest
import subprocess
import tempfile
from pathlib import Path
from unittest.mock import patch
from relay_pool_cause import observation,positive_evidence,selected_cases,collect,CASES,POSITIVE_TESTS


class CauseControls(unittest.TestCase):
    def record(self):
        return dict(case='automatic_baseline',passed=False,business_reply=False,cleanup_ok=True,trace_overflow=False,
                    original_dispatches=1,events=[dict(at_ms=0,role='fixture',stage='relay_stopped',relay_index=0,count=0),
                    dict(at_ms=5000,role='fixture',stage='original_read_deadline',relay_index=0,count=0)])
    def parse(self,value):return observation(json.dumps({'native_pool_cause':value},separators=(',',':')).encode(),'automatic_baseline')
    def test_real_red_is_retained_and_raw_non_json_stderr_is_not_exported(self):
        raw=b'untrusted address identity credential body\n'+json.dumps({'native_pool_cause':self.record()},separators=(',',':')).encode()+b'\nError: private reason'
        value=observation(raw,'automatic_baseline')
        self.assertFalse(value['passed']);self.assertEqual(value,self.record())
        self.assertNotIn('untrusted',json.dumps(value));self.assertNotIn('private',json.dumps(value))
    def test_business_failure_and_cleanup_or_overflow_failure_remain_separate(self):
        for key,value in (('cleanup_ok',False),('trace_overflow',True)):
            record=self.record();record[key]=value
            parsed=self.parse(record)
            self.assertFalse(parsed['business_reply']);self.assertFalse(parsed['passed'])
            self.assertEqual(parsed[key],value)

    def test_unknown_sensitive_fields_or_stages_missing_case_and_duplicate_case_fail(self):
        for kind in ('extra','event_extra','stage','role','index','count','clock_back','clock_nan','dispatch','size'):
            value=copy.deepcopy(self.record())
            if kind=='extra':value['token']='must-never-export'
            elif kind=='event_extra':value['events'][0]['address']='must-never-export'
            elif kind=='stage':value['events'][0]['stage']='untrusted-stage'
            elif kind=='role':value['events'][0]['role']='untrusted-role'
            elif kind=='index':value['events'][0]['relay_index']=2
            elif kind=='count':value['events'][0]['count']=True
            elif kind=='clock_back':value['events'][1]['at_ms']=-1
            elif kind=='clock_nan':value['events'][1]['at_ms']=float('nan')
            elif kind=='dispatch':value['original_dispatches']=2
            else:value['events']*=65
            with self.subTest(kind=kind),self.assertRaises(AssertionError):self.parse(value)
        raw=json.dumps({'native_pool_cause':self.record()},separators=(',',':')).encode()
        for data in (b'',raw+b'\n'+raw):
            with self.assertRaises(AssertionError):observation(data,'automatic_baseline')
        with self.assertRaises(AssertionError):observation(raw,'explicit_withdraw_control')

    def positive_record(self,case):
        value=self.record();value.update(case=case,passed=True,business_reply=True)
        stages=[('fixture','original_budget_begin',1),('fixture','same_endpoint_identity',1),
                ('caller','original_connection_retained',1)]
        if case in ('known_home_guarded_original','automatic_guarded_original'):
            stages += [('caller',stage,1) for stage in ('relay_prepare_result','carrier_quiet_observed','native_report_result')]
            if case=='known_home_guarded_original':stages += [(role,'explicit_withdraw_end',0) for role in ('caller','target')]
        else:stages += [('fixture','healthy_no_fault',1),('caller','prepare_expired_rejected',1),('caller','prepare_wrong_peer_rejected',1)]
        stages += [('target','original_dispatch',1),('fixture','original_read_succeeded',1),
                   ('target','original_target_still_open',1),('fixture','cleanup_finished',1)]
        value['events']=[dict(at_ms=i,role=role,stage=stage,relay_index=None,count=count) for i,(role,stage,count) in enumerate(stages)]
        return value

    def test_fixed_positive_selection_and_explicit_raw_scope(self):
        self.assertEqual(tuple(selected_cases('positive')),POSITIVE_TESTS)
        self.assertEqual(selected_cases('investigation'),CASES)
        with self.assertRaises(AssertionError):selected_cases('arbitrary_filter')
        for case in selected_cases('positive').values():
            proof=positive_evidence(self.positive_record(case))
            self.assertEqual(proof['original_dispatches'],1)
            self.assertEqual(proof['pty_input_receipt'],'not_exercised')
            self.assertEqual(proof['pty_effect'],'not_exercised')
            self.assertGreaterEqual(proof['original_read_elapsed_ms'],0)

    def test_positive_gate_cannot_hide_red_or_unexercised_guard(self):
        with self.assertRaises(AssertionError):positive_evidence(self.record())
        for change in ('business','guard','dispatch','cleanup','close','late','withdraw','target_closed'):
            value=self.positive_record('automatic_guarded_original')
            if change=='business':value['business_reply']=False
            elif change=='guard':value['events']=[row for row in value['events'] if row['stage']!='native_report_result']
            elif change=='dispatch':value['original_dispatches']=0
            elif change=='cleanup':value['cleanup_ok']=False
            elif change=='late':
                for row in value['events']:
                    if row['stage']=='original_read_succeeded':row['at_ms']=5000
            elif change=='target_closed':
                for row in value['events']:
                    if row['stage']=='original_target_still_open':row['count']=0
            else:value['events'].append(dict(at_ms=1,role='caller',stage='original_close_begin' if change=='close' else 'explicit_withdraw_end',relay_index=0,count=0))
            with self.subTest(change=change),self.assertRaises(AssertionError):positive_evidence(value)

    def test_collector_keeps_actual_exits_and_measures_all_selected_cases(self):
        def fake_run(command,**kwargs):
            name=command[1];case=CASES[name]
            value=self.positive_record(case) if name in POSITIVE_TESTS else self.record()
            value['case']=case
            return subprocess.CompletedProcess(command,0 if value['passed'] else 1,b'',json.dumps({'native_pool_cause':value},separators=(',',':')).encode())
        for suite,expected in (('positive',True),('investigation',False)):
            with tempfile.TemporaryDirectory() as directory,patch('relay_pool_cause.subprocess.run',side_effect=fake_run) as runner:
                report=collect(Path('/synthetic/not-executed'),Path(directory),{},suite)
                self.assertEqual(report['passed'],expected)
                self.assertEqual(runner.call_count,len(selected_cases(suite)))
                self.assertEqual(set(report['cases']),set(selected_cases(suite).values()))
                self.assertGreaterEqual(report['total_elapsed_ms'],0)
                for row in report['cases'].values():self.assertGreaterEqual(row['elapsed_ms'],0)
                if suite=='investigation':self.assertEqual(report['cases']['automatic_baseline']['returncode'],1)
                else:self.assertTrue(all('positive_evidence' in row for row in report['cases'].values()))


    def test_zero_exit_without_required_guard_evidence_stays_red(self):
        def fake_run(command,**kwargs):
            value=self.positive_record(CASES[command[1]])
            if value['case']=='automatic_guarded_original':
                value['events']=[row for row in value['events'] if row['stage']!='native_report_result']
            return subprocess.CompletedProcess(command,0,b'',json.dumps({'native_pool_cause':value},separators=(',',':')).encode())
        with tempfile.TemporaryDirectory() as directory,patch('relay_pool_cause.subprocess.run',side_effect=fake_run):
            report=collect(Path('/synthetic/not-executed'),Path(directory),{},'positive')
        self.assertFalse(report['passed'])
        row=report['cases']['automatic_guarded_original']
        self.assertEqual(row['returncode'],0);self.assertEqual(row['collection_failure'],'AssertionError')
        self.assertTrue(row['observation']['passed']);self.assertNotIn('positive_evidence',row)



if __name__=='__main__':unittest.main()
