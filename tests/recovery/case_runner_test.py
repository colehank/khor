import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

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

if __name__=='__main__':unittest.main()
