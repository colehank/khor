import json
from pathlib import Path
import tempfile
import unittest
from phone_discovery_console import PrivateProvider, locator, marker_state

NODE='executor'
TASK=dict(node=NODE,store='store',task='original')


class ConsoleTest(unittest.TestCase):
    def test_only_locators_not_verdicts_permissions_or_replacement_devices(self):
        self.assertEqual(json.loads(locator(json.dumps(TASK),NODE)),TASK)
        self.assertEqual(locator(json.dumps(TASK)+'\noriginal-run',NODE,with_run=True).splitlines()[1],'original-run')
        with self.assertRaises(RuntimeError):
            locator(json.dumps(dict(TASK,task='replacement'))+'\nrun',NODE,with_run=True,expected_task=TASK)
        for text in ('PASS',json.dumps(dict(passed=True)),json.dumps(dict(TASK,grant='secret')),
                     json.dumps(dict(TASK,node='another')),json.dumps(TASK)+'\nrun'):
            with self.assertRaises((ValueError,RuntimeError)):locator(text,NODE)

    def test_empty_attestations_and_private_files_are_exclusive(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);root.chmod(0o700);owner=PrivateProvider(root)
            try:
                owner.write('operator-paired')
                self.assertEqual((root/'operator-paired').read_bytes(),b'')
                self.assertEqual((root/'operator-paired').stat().st_mode&0o777,0o600)
                with self.assertRaises(FileExistsError):owner.write('operator-paired')
                with self.assertRaises(RuntimeError):owner.write('result.json','PASS')
            finally:owner.close()

    def test_replaced_directory_or_symlink_cannot_redirect_operator_writes(self):
        with tempfile.TemporaryDirectory() as directory:
            base=Path(directory);root=base/'p';root.mkdir(mode=0o700);owner=PrivateProvider(root)
            try:
                retired=base/'retired';root.rename(retired);root.mkdir(mode=0o700)
                with self.assertRaises(RuntimeError):owner.write('operator-offline')
                self.assertFalse((root/'operator-offline').exists())
            finally:owner.close()
            link=base/'alias';link.symlink_to(root)
            with self.assertRaises(RuntimeError):PrivateProvider(link)

    def test_only_fixed_provider_markers_and_failures_enter_console_state(self):
        markers,failed=marker_state(b'operator-paired\nprivate arbitrary log\n{"stage":"native_start"}\n')
        self.assertEqual(markers,{'operator-paired'});self.assertFalse(failed)
        self.assertTrue(marker_state(b'{"event":"failed","private":"secret"}')[1])
        with self.assertRaises(RuntimeError):marker_state(b'x'*65537)


if __name__=='__main__':unittest.main()
