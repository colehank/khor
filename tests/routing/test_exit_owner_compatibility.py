"""Pure ordinary parser/preflight/child-home checks; no product executable runs."""
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location('exit_owner_compatibility',
    Path(__file__).with_name('exit_owner_compatibility.py'))
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class NormalCompatibility(unittest.TestCase):
    def binaries(self, root, same=False):
        a, b = root / 'old', root / 'new'
        a.mkdir(); b.mkdir()
        (a / 'khor-route').write_bytes(b'old fixture, never executed')
        (b / 'khor-route').write_bytes(b'old fixture, never executed' if same else b'new fixture, never executed')
        return a, b

    def test_old_ready_known_fields(self):
        value = json.loads('{"id":"synthetic","addresses":["127.0.0.1:9"]}')
        self.assertEqual(MODULE.ready_address(value, 'synthetic'), '127.0.0.1:9')

    def test_new_ready_additive_metadata_keeps_existing_field_parser(self):
        value = dict(id='synthetic', addresses=['127.0.0.1:9', '[::1]:9'], exit_administration='bound')
        self.assertEqual(MODULE.ready_address(value, 'synthetic'), '127.0.0.1:9')

    def test_same_build_preflight_creates_no_state_and_runs_nothing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory); a, b = self.binaries(root, same=True)
            state = root / 'state'
            with mock.patch.object(MODULE.subprocess, 'run') as run, mock.patch.object(MODULE.subprocess, 'Popen') as start:
                with self.assertRaisesRegex(MODULE.CheckError, 'distinct_route_builds_required'):
                    MODULE.preflight(a, b, state)
                run.assert_not_called(); start.assert_not_called()
            self.assertFalse(state.exists())

    def test_existing_evidence_is_retained_without_execution(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory); a, b = self.binaries(root)
            state = root / 'state'; state.mkdir(); marker = state / 'marker'; marker.write_bytes(b'keep')
            with mock.patch.object(MODULE.subprocess, 'Popen') as start:
                with self.assertRaises(FileExistsError):
                    MODULE.preflight(a, b, state)
                start.assert_not_called()
            self.assertEqual(marker.read_bytes(), b'keep')
            self.assertEqual(list(state.iterdir()), [marker])

    def test_distinct_actual_file_hashes_are_recorded_without_execution(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory); a, b = self.binaries(root)
            old, new, hashes = MODULE.preflight(a, b, root / 'state')
            self.assertEqual(old, a / 'khor-route'); self.assertEqual(new, b / 'khor-route')
            self.assertNotEqual(hashes['old'], hashes['new'])
            self.assertEqual(set(hashes), {'old', 'new'})
            self.assertFalse((root / 'state').exists())

    def test_child_home_is_isolated_and_parent_environment_is_unchanged(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory)
            before = (os.environ.get('HOME'), os.environ.get('TMPDIR'))
            lab = MODULE.Lab(parent / 'evidence', parent)
            self.assertEqual(lab.env['HOME'], str(parent / 'evidence/home'))
            self.assertEqual(Path(lab.env['TMPDIR']).parent, parent)
            self.assertEqual((os.environ.get('HOME'), os.environ.get('TMPDIR')), before)
            temporary = lab.temporary
            lab.cleanup()
            self.assertFalse(temporary.exists())
            self.assertTrue((parent / 'evidence/home').is_dir())


if __name__ == '__main__':
    unittest.main()
