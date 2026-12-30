import copy
import json
from pathlib import Path
import tempfile
import unittest
from interrupted_input_summary import PROOFS,capture_interruption_controls


def document(passed=False):
    return dict(schema=1,controlled_backend=True,real_network=False,checks=[
        dict(name=name,passed=passed,native_error=False,proofs=dict.fromkeys(sorted(keys),passed))
        for name,keys in PROOFS.items()])


class InterruptionCaptureTests(unittest.TestCase):
    def check_document(self,value):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);source=root/'docs';source.mkdir();out=root/'evidence'
            (source/'interrupted-input-controls.json').write_text(json.dumps(value))
            capture_interruption_controls(source,out)
            return json.loads((out/'interrupted-input-controls.json').read_bytes())

    def test_every_success_requires_all_scope_and_no_replay_proofs(self):
        self.assertEqual(self.check_document(document(True)),document(True))
        for index,row in enumerate(document(True)['checks']):
            for key in row['proofs']:
                for missing in (False,True):
                    value=document(True)
                    if missing:value['checks'][index]['proofs'].pop(key)
                    else:value['checks'][index]['proofs'][key]=False
                    with self.subTest(name=row['name'],key=key,missing=missing):
                        with self.assertRaises(ValueError):self.check_document(value)

    def test_red_all_fields_kept_and_native_error_never_becomes_green(self):
        value=document();value['checks'][1]['native_error']=True
        self.assertEqual(self.check_document(value),value)
        value=document(True);value['checks'][1]['native_error']=True
        with self.assertRaises(ValueError):self.check_document(value)

    def test_privacy_types_schema_and_duplicate_keys_fail(self):
        bad=[]
        for key,value in [('private','text'),('schema',True),('real_network',True),('checks',[])]:
            bad.append(dict(document(),**{key:value}))
        for key,value in [('identity','private'),('prefix_held',1),('prefix_held','private')]:
            sample=document();sample['checks'][0]['proofs'][key]=value;bad.append(sample)
        sample=document();sample['checks'][1]=copy.deepcopy(sample['checks'][0]);bad.append(sample)
        for value in bad:
            with self.assertRaises(ValueError):self.check_document(value)
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);(root/'interrupted-input-controls.json').write_text('{"schema":1,"schema":1}')
            with self.assertRaises(ValueError):capture_interruption_controls(root,root/'out')
            self.assertFalse((root/'out').exists())

    def test_no_clobber_and_no_symlink_source(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);source=root/'docs';source.mkdir();out=root/'out'
            (source/'interrupted-input-controls.json').write_text(json.dumps(document()))
            capture_interruption_controls(source,out)
            with self.assertRaises(FileExistsError):capture_interruption_controls(source,out)
            (source/'interrupted-input-controls.json').unlink()
            (source/'interrupted-input-controls.json').symlink_to(out/'interrupted-input-controls.json')
            with self.assertRaises(OSError):capture_interruption_controls(source,root/'other')


if __name__=='__main__':unittest.main()
