"""Offline source-chain refusal controls; never invokes Cargo."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class PublishedFixtureTests(unittest.TestCase):
    def test_invalid_archive_refused_before_lab_creation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / 'invalid.crate'
            archive.write_bytes(b'not the published Noq archive')
            lab = root / 'lab'
            result = subprocess.run([sys.executable, '-B', '-S',
                str(Path(__file__).with_name('upstream_cid.py')),
                '--crate', str(archive), '--lab', str(lab)], capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn('standard Noq archive checksum mismatch', result.stderr)
            self.assertFalse(lab.exists())


if __name__ == '__main__':
    unittest.main()
