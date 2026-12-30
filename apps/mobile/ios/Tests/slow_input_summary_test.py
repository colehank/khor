import json
from pathlib import Path
import tempfile
import unittest
from remote_smoke import capture_slow_controls


def report():
    return dict(schema=1,controlled_backend=True,real_network=False,system_keyboard=False,
        product_session_and_pump=True,checks=[dict(name=name,passed=False,native_error=False) for name in
        ('blocked_confirmation_noop_boundaries','full_queue_preserves_accepted_prefix','overload_blocks_following_return','oversized_edit_blocks_following_return')])


class CaptureTest(unittest.TestCase):
    def test_real_red_metadata_is_preserved_without_relabel_or_overwrite(self):
        with tempfile.TemporaryDirectory() as directory:
            docs=Path(directory)/'docs';docs.mkdir();out=Path(directory)/'evidence'
            (docs/'slow-input-controls.json').write_text(json.dumps(report()))
            capture_slow_controls(docs,out)
            self.assertEqual(json.loads((out/'slow-input-controls.json').read_text()),report())
            with self.assertRaises(FileExistsError):capture_slow_controls(docs,out)

    def test_private_or_wrong_fields_cannot_be_exported(self):
        for change in (dict(secret='private'),dict(real_network=True),dict(system_keyboard=True),dict(schema=True),dict(checks=[]),dict(checks=[dict(name=[]),{}])):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);out=docs/'out'
                (docs/'slow-input-controls.json').write_text(json.dumps(dict(report(),**change)))
                with self.assertRaises(RuntimeError):capture_slow_controls(docs,out)
                self.assertFalse(out.exists())


if __name__=='__main__':unittest.main()
