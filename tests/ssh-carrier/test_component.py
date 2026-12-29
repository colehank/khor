"""Small source-machine controls; no product, SSH or user-data access."""
import copy
import importlib.util
from pathlib import Path
import unittest
import os
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('ssh_component', Path(__file__).with_name('component.py'))
component = importlib.util.module_from_spec(spec)
spec.loader.exec_module(component)


class VerdictControls(unittest.TestCase):
    def setUp(self):
        self.row = dict(passed=True, transport='fixed_service_stdio_not_ssh', source_input_calls=1, production_ssh_path=False,
                        original_receipt_queries=0, cancel_release_ms=200, final_release_ms=200,
                        **dict.fromkeys(component.REQUIRED, True))
        self.calls = [('Input', '1'), ('Read', None)]

    def test_positive_and_missing_is_not_zero(self):
        self.assertTrue(component.accepted(self.row, self.calls, b'X'))
        for row, calls, effect in ((None, self.calls, b'X'), (self.row, None, b'X'),
                                    (self.row, [], b'X'), (self.row, self.calls, None),
                                    (self.row, self.calls, b'XX'),
                                    (self.row, self.calls+[('Input', '1')], b'X')):
            self.assertFalse(component.accepted(row, calls, effect))

    def test_each_proof_required_and_same_original_resource_gate(self):
        for key in component.REQUIRED:
            row = copy.deepcopy(self.row); del row[key]
            self.assertFalse(component.accepted(row, self.calls, b'X'))
        for key in ('cancel_release_ms', 'final_release_ms'):
            for value in (None, -1, 8000, float('nan'), float('inf'), True):
                row = dict(self.row, **{key: value})
                self.assertFalse(component.accepted(row, self.calls, b'X'))
        for key, value in (('transport', 'ssh'), ('source_input_calls', True),
                           ('original_receipt_queries', 9), ('original_receipt_queries', None)):
            self.assertFalse(component.accepted(dict(self.row, **{key:value}), self.calls, b'X'))

    def test_public_create_scope_requires_no_internal_endpoint(self):
        public = dict(id='session', generation='generation', host_pid=1, shell_pid=2, protocol=1)
        self.assertEqual(component.session_scope(public), dict(id='session', generation='generation'))
        for value in ({'id':'session'}, {'id':'session', 'generation':None},
                      {'id':'session', 'generation':''}):
            with self.assertRaises((KeyError, ValueError)): component.session_scope(value)

    def test_transport_evidence_cannot_cross_modes(self):
        row = dict(self.row, transport=component.PRIVATE_SSH, production_ssh_path=True)
        self.assertFalse(component.accepted(row, self.calls, b'X'))
        self.assertTrue(component.accepted(row, self.calls, b'X', component.PRIVATE_SSH))
        row['production_ssh_path'] = False
        self.assertFalse(component.accepted(row, self.calls, b'X', component.PRIVATE_SSH))

    def test_errors_do_not_export_private_exception_text(self):
        for error in (OSError('private host/path'), ValueError('private service command'),
                      RuntimeError('secret'), TimeoutError('private alias')):
            value = component.error_class(error)
            self.assertNotIn(str(error), value)
            self.assertIn(value, ('fixture_io_error', 'fixture_format_error',
                                  'runtime_fixture_error', 'deadline'))


class PrivateEnvironmentControls(unittest.TestCase):
    def test_explicit_private_home_account_mapping_and_scope(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory).resolve()
            args = SimpleNamespace(root=home/'run', qa_home=home, private_ssh=True)
            with patch.dict(os.environ, HOME=str(home)), patch.object(component.pwd, 'getpwuid',
                    return_value=SimpleNamespace(pw_dir=str(home))):
                self.assertEqual(component.environment(args), (home/'run', home, component.PRIVATE_SSH))
                self.assertFalse(args.root.exists())  # preflight itself performs no writes
                with patch.dict(os.environ, HOME=str(home/'different')):
                    with self.assertRaises(ValueError): component.environment(args)
                with patch.object(component.pwd, 'getpwuid', return_value=SimpleNamespace(pw_dir='/')):
                    with self.assertRaises(ValueError): component.environment(args)
                args.root = home.parent/'outside'
                with self.assertRaises(ValueError): component.environment(args)
                args.root = home/'run'
                home.chmod(0o755)
                with self.assertRaises(ValueError): component.environment(args)
                home.chmod(0o700)
                alias = home/'alias'; alias.symlink_to(home, target_is_directory=True)
                args.qa_home = alias
                with self.assertRaises(ValueError): component.environment(args)

    def test_no_implicit_private_mode(self):
        args = SimpleNamespace(root=Path('/synthetic-new-run'), qa_home=Path('/'), private_ssh=False)
        with self.assertRaises(ValueError): component.environment(args)
        args.qa_home = None
        self.assertEqual(component.environment(args)[2], component.NOT_SSH)
        args.private_ssh = True
        with self.assertRaises(ValueError): component.environment(args)


if __name__ == '__main__': unittest.main()
