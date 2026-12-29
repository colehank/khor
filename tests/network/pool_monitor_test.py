"""Finite QA monitor batches; no network or product binary is executed."""
import copy
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pool_observation import PoolObservation,pool_monitor
from pool_sibling_observation_test import record,wire
from pool_sibling_observation import CASES
from single_relay_cause import run


def batch(**changes):
    value=dict(slot=2,protocol='terminal',complete=True,events=[
        dict(at_ms=100,stage='exchange_begin',outcome='pending',phase=0,budget_ms=None,delivery=1),
        dict(at_ms=350,stage='prepare_begin',outcome='pending',phase=2,budget_ms=750,delivery=1),
        dict(at_ms=1100,stage='prepare_return',outcome='rejected',phase=2,budget_ms=None,delivery=1),
        dict(at_ms=5100,stage='exchange_end',outcome='deadline',phase=2,budget_ms=None,delivery=1)])
    value.update(changes);return value


class MonitorControls(unittest.TestCase):
    def test_fixed_batch_preserves_actual_failure_and_cancel_without_success_inference(self):
        for outcome in ('deadline','cancelled','reply'):
            value=batch();value['events'][-1]['outcome']=outcome
            seen=PoolObservation(True);seen.observer('controller')({'pool_monitor':value},0)
            self.assertFalse(seen.snapshot()['invalid'])
            self.assertEqual(seen.snapshot()['monitor_evidence'],'observed')
            self.assertEqual(seen.snapshot()['events'][0]['monitor'],value)
            self.assertNotIn('passed',seen.snapshot())
        missing=PoolObservation(True).snapshot()
        self.assertEqual(missing['monitor_evidence'],'not_observed')
        incomplete=batch(complete=False);incomplete['events'].pop()
        self.assertFalse(pool_monitor(incomplete)['complete'])

    def test_off_and_private_unbounded_or_ambiguous_batches_fail_closed(self):
        disabled=PoolObservation();disabled.observer('controller')({'pool_monitor':batch()},0)
        self.assertTrue(disabled.snapshot()['invalid']);self.assertEqual(disabled.snapshot()['events'],[])
        for change in ('id','url','text','slot','boolean_slot','large','nan','reverse','phase','delivery','missing_end','wrong_outcome'):
            value=batch()
            if change in ('id','url'):value[change]='private'
            elif change=='text':value['events'][1]['text']='private'
            elif change=='slot':value['slot']=8
            elif change=='boolean_slot':value['slot']=True
            elif change=='large':value['events']*=17
            elif change=='nan':value['events'][1]['at_ms']=float('nan')
            elif change=='reverse':value['events'][1]['at_ms']=0
            elif change=='phase':value['events'][1]['phase']=4
            elif change=='delivery':value['events'][1]['delivery']=2**64
            elif change=='missing_end':value['events'].pop()
            else:value['events'][1]['outcome']='ready'
            with self.subTest(change=change),self.assertRaises(AssertionError):pool_monitor(value)
            seen=PoolObservation(True);seen.observer('target')({'pool_monitor':value},0)
            self.assertTrue(seen.snapshot()['invalid']);self.assertNotIn('private',json.dumps(seen.snapshot()))

    def test_rtt_input_mode_is_fixed_metadata_and_never_recovery_success(self):
        for mode,budget in (('legacy_elapsed',1041),('recovered_native',135.8)):
            value=batch();value['events'].insert(2,dict(at_ms=1000,stage='rtt_input',outcome=mode,phase=2,budget_ms=budget,delivery=1))
            self.assertEqual(pool_monitor(value),value)
            self.assertEqual(value['events'][-1]['outcome'],'deadline')
        value['events'][2]['outcome']='guaranteed_recovery'
        with self.assertRaises(AssertionError):pool_monitor(value)

    def test_native_collection_exports_batches_without_changing_original_outcome(self):
        def fake_run(command,**kwargs):
            case=CASES[command[1].split('::')[-1]];value=record(case)
            if value['sources']==3:value.update(passed=False,sibling='deadline')
            scope=Path(kwargs['env']['KHOR_TEST_TCP_SCOPE']);words=list(struct.unpack('<14Q',scope.read_bytes()))
            words[11]=4;words[12]=1;scope.write_bytes(struct.pack('<14Q',*words))
            monitor=json.dumps({'pool_monitor':batch()},separators=(',',':')).encode()
            return subprocess.CompletedProcess(command,0 if value['passed'] else 1,b'',wire(value)+b'\n'+monitor)
        with tempfile.TemporaryDirectory() as directory,patch('single_relay_cause.subprocess.run',side_effect=fake_run):
            report=run(Path('/synthetic/not-executed'),Path(sys.executable),Path(directory),'pool-siblings',True)
            self.assertFalse(report['passed'])
            self.assertEqual(report['cases']['pool_three_sibling']['returncode'],1)
            self.assertEqual(report['cases']['pool_four_sibling']['returncode'],0)
            for row in report['cases'].values():
                self.assertNotIn('collection_failure',row)
                self.assertEqual(row['monitor_observation']['evidence'],'observed')
                self.assertEqual(len(row['monitor_observation']['events']),1)


if __name__=='__main__':unittest.main()
