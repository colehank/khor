"""Preflight rejection tests; no supplied fixture executable is ever run."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT=Path(__file__).with_name('rollback.py')
NAMES=('khor-task','khor-peer','khor-route','khor-node','khor-session-host')

class Preflight(unittest.TestCase):
    def test_same_builds_refused_without_state_creation(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d);a=root/'a';a.mkdir()
            for name in NAMES:(a/name).write_bytes(b'not executable')
            state=root/'state'
            r=subprocess.run([sys.executable,'-S',str(SCRIPT),'--first',str(a),'--second',str(a),'--root',str(state)],capture_output=True,text=True)
            self.assertNotEqual(r.returncode,0)
            self.assertIn('builds must differ',r.stderr)
            self.assertFalse(state.exists())

    def test_existing_state_refused_unchanged(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d);a=root/'a';b=root/'b';a.mkdir();b.mkdir()
            for directory in (a,b):
                for name in NAMES:(directory/name).write_bytes(directory.name.encode())
            state=root/'state';state.mkdir();marker=state/'marker';marker.write_bytes(b'keep')
            r=subprocess.run([sys.executable,'-S',str(SCRIPT),'--first',str(a),'--second',str(b),'--root',str(state)],capture_output=True,text=True)
            self.assertNotEqual(r.returncode,0)
            self.assertIn('FileExistsError',r.stderr)
            self.assertEqual(marker.read_bytes(),b'keep')
            self.assertEqual(list(state.iterdir()),[marker])

if __name__=='__main__':unittest.main()
