"""Offline cleanup evidence controls; never starts a product process."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'runtime'))
from cleanup_diagnostics import cleanup_context, note_failure
from fixture_cleanup import require_cleanup
import fixture_cleanup_test as cleanup_model


class CleanupEvidenceTests(unittest.TestCase):
    def test_fixed_bounded_private_report(self):
        with tempfile.TemporaryDirectory() as temporary:
            root=Path(temporary);root.chmod(0o700)
            report=dict(registered=1,confirmed=1,ended=1,not_accepted=0,
                        failures=['RuntimeError'],failure_details=[{'stage':'recovery_stop','error':'RuntimeError','private':'SECRET'}],
                        owned_node_exit=0,private='SECRET')
            path=root/'fixture-cleanup.json';path.write_text(json.dumps(report));path.chmod(0o600)
            summary=cleanup_context(root)
            self.assertEqual(summary['failure_details'],[{'stage':'recovery_stop','error':'RuntimeError'}])
            self.assertEqual(summary['ended'],1)
            self.assertNotIn('SECRET',json.dumps(summary))
            report.update(registered=True,owned_node_exit=True,failure_details=[{'stage':'SECRET','error':'RuntimeError'}]*100)
            path.write_text(json.dumps(report))
            summary=cleanup_context(root)
            self.assertNotIn('registered',summary);self.assertNotIn('owned_node_exit',summary)
            self.assertEqual(summary['failure_details'],[])
            path.chmod(0o644)
            self.assertFalse(cleanup_context(root)['record_available'])
            path.chmod(0o600)
            path.write_text('['*1100+'0'+']'*1100)
            self.assertFalse(cleanup_context(root)['record_available'])
            path.write_text('{"ended":1,"ended":0}')
            self.assertFalse(cleanup_context(root)['record_available'])
            path.write_bytes(b' '*32769)
            self.assertFalse(cleanup_context(root)['record_available'])
            path.unlink();path.symlink_to(root/'other')
            self.assertFalse(cleanup_context(root)['record_available'])

    def test_unknown_error_never_exposes_text_and_details_are_bounded(self):
        report={'failures':[]}
        for _ in range(100):note_failure(report,'end',Exception('SECRET'))
        self.assertEqual(len(report['failures']),100)
        self.assertEqual(len(report['failure_details']),64)
        self.assertEqual(report['failure_details'][0],{'stage':'end','error':'OtherError'})
        self.assertNotIn('SECRET',json.dumps(report))

    def test_final_stop_refusal_stays_red_with_exact_stage(self):
        model=cleanup_model.CleanupTests()
        with tempfile.TemporaryDirectory() as temporary:
            fixture,_=model.fixture(temporary);original=fixture.cleanup
            def cleanup(*args,**kwargs):
                invoke=fixture._invoke;stops=[0]
                def wrapped(action,timeout):
                    if action=='Stop':
                        stops[0]+=1
                        if stops[0]==2:raise RuntimeError('SECRET')
                    return invoke(action,timeout)
                fixture._invoke=wrapped
                return original(*args,**kwargs)
            fixture.cleanup=cleanup
            report,_,_=model.run_case(fixture)
            self.assertEqual((report['confirmed'],report['ended']),(1,1))
            self.assertEqual(report['failure_details'],[{'stage':'recovery_stop','error':'RuntimeError'}])
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_fixture_loads_from_one_staged_file_without_sibling_imports(self):
        import subprocess
        source=Path(__file__).resolve().parents[1]/'runtime'/'fixture_cleanup.py'
        with tempfile.TemporaryDirectory() as temporary:
            staged=Path(temporary)/'fixture_cleanup.py'
            staged.write_bytes(source.read_bytes())
            code="""import importlib.util,json,sys
spec=importlib.util.spec_from_file_location('khor_infra_fixture_cleanup',sys.argv[1])
module=importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
report={'failures':[]}
module.note_failure(report,'end',RuntimeError('PRIVATE_SENTINEL'))
assert report['failure_details']==[{'stage':'end','error':'RuntimeError'}]
assert 'PRIVATE_SENTINEL' not in json.dumps(report)
assert module.FixtureCleanup and module.require_cleanup
"""
            result=subprocess.run([sys.executable,'-B','-S','-c',code,str(staged)],
                                  cwd=temporary,capture_output=True,text=True)
            self.assertEqual(result.returncode,0,result.stderr)

    def test_real_popen_send_signal_suppresses_disappeared_process(self):
        # Exercise CPython's actual implementation without spawning/signalling.
        import subprocess
        process=object.__new__(subprocess.Popen)
        process.pid=123;process.returncode=None;process._child_created=False
        process.poll=Mock(return_value=None)
        with patch('subprocess.os.kill',side_effect=ProcessLookupError) as kill:
            process.send_signal(2)
        process.poll.assert_called_once();kill.assert_called_once_with(123,2)


if __name__=='__main__':unittest.main()
