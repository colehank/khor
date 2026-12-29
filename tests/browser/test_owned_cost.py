import unittest
from unittest.mock import patch
import subprocess
from pathlib import Path
from owned_cost import interval, validate, sample, spec, gone, main, baseline, context_digest
import contextlib
import io
import json


def row(**changes):
    return dict(status='sampled', physical_bytes=50, resident_bytes=90,
                user_ticks=24, system_ticks=0, start_abstime=11, monotonic_ns=1000,
                timebase_numer=125,timebase_denom=3,**changes)


class CostTest(unittest.TestCase):
    def test_apple_silicon_clock_conversion(self):
        before=validate(row()); after=dict(before, user_ticks=48,monotonic_ns=3000)
        result=interval(before,after)
        self.assertEqual(result['cpu_ns'],1000)
        self.assertEqual(result['cpu_percent_one_core'],50)
    def test_reuse_regression_missing_never_zero(self):
        before=validate(row())
        for changes in ({'start_abstime':12},{'monotonic_ns':999},{'user_ticks':1},{'timebase_numer':1}):
            with self.assertRaises(ValueError): interval(before,dict(before,**changes))
        for bad in ({}, {'status':'unavailable'},dict(row(),physical_bytes=None),dict(row(),timebase_denom=0)):
            with self.assertRaises(ValueError): validate(bad)
    def test_only_explicit_pid_and_wrong_marker_blocks_sampler(self):
        ps=subprocess.CompletedProcess([],0,'120 1.5 Tue Dec 29 16:00:00 2026 42 1 /private/other/helper','')
        with patch('owned_cost.subprocess.run',return_value=ps) as run:
            with self.assertRaises(ValueError): sample(42,'/private/owned-run',Path('/sampler'))
            self.assertEqual(run.call_count,1)
            self.assertIn('42',run.call_args.args[0])
            self.assertNotIn('-axo',run.call_args.args[0])
    def test_closed_permission_is_unknown(self):
        with patch('owned_cost.os.kill',side_effect=PermissionError): self.assertIsNone(gone(42))
        with patch('owned_cost.os.kill',side_effect=ProcessLookupError): self.assertTrue(gone(42))
        with patch('owned_cost.os.kill',return_value=None): self.assertFalse(gone(42))
    def test_duplicate_and_unanchored_close_refuse_before_process_access(self):
        for argv in (
            ['cost','--owned','42:/private/owned-run','--owned','42:/private/owned-run','--output','unused'],
            ['cost','--owned','42:/private/owned-run','--closed','--output','unused'],
        ):
            with patch('owned_cost.sys.argv',argv), patch('owned_cost.subprocess.run') as run, contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit): main()
                run.assert_not_called()

    def valid_baseline(self):
        return dict(schema=2,mode='sample',subset_valid=True,complete=False,
                    closed_subset_verified=None,owned=[dict(pid=42,
                    context_sha256=context_digest(42,'/private/owned-run'),sample=validate(row()))])

    def test_baseline_requires_unique_real_same_context_samples(self):
        good=self.valid_baseline()
        self.assertEqual(set(baseline(good,[(42,'/private/owned-run')])),{42})
        bads=[{},[],None,False,dict(good,schema=1),dict(good,mode='closed'),
              dict(good,closed_subset_verified=True),dict(good,owned=[]),
              dict(good,owned=good['owned']*2)]
        for change in ({'pid':43},{'pid':True},{'context_sha256':'wrong'}, {'sample':{}}, {'absent':True}, {'error':'denied'}):
            bads.append(dict(good,owned=[dict(good['owned'][0],**change)]))
        for bad in bads:
            with self.subTest(bad=bad), self.assertRaises(ValueError): baseline(bad,[(42,'/private/owned-run')])
        with self.assertRaises(ValueError): baseline(good,[(42,'/private/different-run')])

    def test_invalid_previous_blocks_all_process_access_including_closed(self):
        for closed in (False,True):
            for value in ({},None,[],dict(self.valid_baseline(),mode='closed')):
                argv=['cost','--owned','42:/private/owned-run','--sampler','/sampler','--previous','baseline','--output','unused']+(['--closed'] if closed else [])
                with patch('owned_cost.sys.argv',argv), patch('owned_cost.Path.read_text',return_value=json.dumps(value)), patch('owned_cost.subprocess.run') as run, patch('owned_cost.os.kill') as kill, contextlib.redirect_stderr(io.StringIO()):
                    with self.assertRaises(SystemExit): main()
                    run.assert_not_called(); kill.assert_not_called()

    def test_individual_counter_regression_cannot_hide_in_sum(self):
        before=validate(dict(row(),system_ticks=100))
        for changes in ({'user_ticks':23,'system_ticks':200},{'user_ticks':200,'system_ticks':99}):
            with self.assertRaises(ValueError): interval(before,dict(before,monotonic_ns=3000,**changes))

    def test_spec_refuses_broad_targets(self):
        for bad in ('0:/private/owned-run','-1:/private/owned-run','42:short'):
            with self.assertRaises(ValueError): spec(bad)


if __name__=='__main__': unittest.main()
