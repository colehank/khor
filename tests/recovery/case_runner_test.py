import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from phases import classification, launch_failure

class StartupEvidence(unittest.TestCase):
    def test_preinitialization_exception_preserves_exit_and_traceback(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory); script=root/'broken.py'
            script.write_text("raise OSError('PRIVATE_SENTINEL')\n")
            output=subprocess.run([sys.executable,'-B','-S',str(Path(__file__).with_name('case_runner.py')),str(root/'record.json'),str(script)],capture_output=True)
            self.assertNotEqual(output.returncode,0)
            self.assertIn(b'PRIVATE_SENTINEL',output.stderr)
            record=json.loads((root/'record.json').read_text())
            self.assertEqual(record,{'phase':'verify_bootstrap','error':'OSError'})
            self.assertNotIn('PRIVATE_SENTINEL',json.dumps(record))

    def test_assertion_phase_is_retained_without_private_text(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory); script=root/'broken.py'
            script.write_text("phase='fixture_cleanup'\nraise AssertionError('PRIVATE_SENTINEL')\n")
            output=subprocess.run([sys.executable,'-B','-S',str(Path(__file__).with_name('case_runner.py')),str(root/'record.json'),str(script)],capture_output=True)
            self.assertNotEqual(output.returncode,0)
            self.assertEqual(json.loads((root/'record.json').read_text()),{'phase':'fixture_cleanup','error':'AssertionError'})

class Classification(unittest.TestCase):
    def test_untrusted_shapes(self):
        for value in [[],None,True,{'phase':[],'error':{}},{'phase':1,'error':False}]:
            self.assertEqual(classification(value),{'phase':'child_exit_without_record'})
        self.assertEqual(classification({'phase':'paired','error':'OSError'}),{'phase':'paired','error':'OSError'})

    def test_launch_and_missing_record_are_failures(self):
        self.assertEqual(launch_failure(),{'record_available':False,'phase':'child_launch','error':'OSError'})
        self.assertEqual(classification({}),{'phase':'child_exit_without_record'})

    def test_existing_failure_record_is_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory); script=root/'broken.py';record=root/'record.json'
            record.write_text('{"phase":"input_reply","error":"AssertionError"}')
            script.write_text("phase='fixture_cleanup'\nraise RuntimeError('cleanup')\n")
            output=subprocess.run([sys.executable,'-B','-S',str(Path(__file__).with_name('case_runner.py')),str(record),str(script)],capture_output=True)
            self.assertNotEqual(output.returncode,0)
            self.assertEqual(json.loads(record.read_text()),{'phase':'input_reply','error':'AssertionError'})

if __name__=='__main__':unittest.main()
