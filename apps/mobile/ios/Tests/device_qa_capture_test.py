"""Synthetic runner controls only: no Simulator, device, network or product process."""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import remote_smoke
from journal_capture import CaptureError, capture
from interrupted_input_summary import PROOFS


def document():
    return dict(schema=1,actual_route='unavailable',first_network_packet_ms=None,events=[
        dict(event='inputDispatch',elapsed_ms=1),
        dict(event='response',elapsed_ms=4,operation='input',selected_path_after_response='ip',
             successful_response_ms=2,first_read=False,aggregated_reads=0),
        dict(event='receiptConfirmed',elapsed_ms=5)])


class RunnerCaptureTest(unittest.TestCase):
    @contextmanager
    def runner(self,root,value):
        data=root/'app';docs=data/'Documents';docs.mkdir(parents=True)
        support=data/'Library/Application Support';support.mkdir(parents=True)
        journal=support/'device-qa.json'
        journal.write_text(json.dumps(value))
        (docs/'remote-result').write_text('PASS')
        (docs/'revoke').write_bytes(b'')
        (docs/'slow-input-controls.json').write_bytes(b'{}')
        interruptions=dict(schema=1,controlled_backend=True,real_network=False,checks=[
            dict(name=name,passed=True,native_error=False,proofs=dict.fromkeys(sorted(keys),True))
            for name,keys in PROOFS.items()])
        (docs/'interrupted-input-controls.json').write_text(json.dumps(interruptions))
        (docs/'remote.png').write_bytes(b'synthetic image placeholder')
        runtime=root/'runtime';runtime.mkdir();(runtime/'side-effect').write_bytes(b'X')
        lab=SimpleNamespace(root=runtime,call=lambda _:dict(session=dict(shell_pid=7)))
        @contextmanager
        def devices(*_):yield dict(selection={}),lab,dict(id='synthetic',shell_pid=7),lambda *_:None,None
        with ExitStack() as stack:
            stack.enter_context(patch.object(remote_smoke,'devices',devices))
            stack.enter_context(patch.object(remote_smoke,'simulator',return_value=str(data)))
            stack.enter_context(patch.object(remote_smoke,'capture_slow_controls'))
            stack.enter_context(patch.object(remote_smoke.subprocess,'run'))
            stack.enter_context(patch.object(Path,'home',return_value=root/'home'))
            stack.enter_context(patch('builtins.print'))
            yield docs,journal

    def test_explicit_mode_preserves_valid_content_free_snapshot(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);out=root/'evidence'
            with self.runner(root,document()):remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
            self.assertTrue((out/'device-qa.json').exists(),'explicit QA runner discarded journal')
            self.assertEqual(json.loads((out/'device-qa.json').read_bytes()),document())

    def test_required_interruption_report_cannot_be_bypassed_by_old_native_pass(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);out=root/'evidence'
            with self.runner(root,document()) as (docs,_):
                (docs/'interrupted-input-controls.json').unlink()
                with self.assertRaisesRegex(RuntimeError,'^missing interrupted-input controls$'):
                    remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                remote_smoke.subprocess.run.assert_called_once()

    def test_schema_two_timing_is_captured_without_weakening_scalar_validation(self):
        timing=dict(clock='process_monotonic_relative_us',output_causality='unproven',
            presentation='main_thread_vt_frame_not_pixels',rows=[],evicted=0,
            unobserved_commits=0,rejected_commits=0,discarded_commits=0,interrupted_presentations=0)
        for private in (False,True):
            with self.subTest(private=private), tempfile.TemporaryDirectory() as directory:
                root=Path(directory);out=root/'evidence';value=dict(document(),schema=2,input_timing=dict(timing))
                if private:value['input_timing']['body']='synthetic private text'
                with self.runner(root,value):
                    if private:
                        with self.assertRaises(CaptureError):remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                    else:remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                self.assertEqual((out/'device-qa.json').exists(),not private)
                self.assertTrue((out/'interrupted-input-controls.json').is_file())

    def test_explicit_mode_refuses_unknown_body_fields_without_exporting_them(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);out=root/'evidence'
            value=dict(document(),body='synthetic private terminal text')
            with self.runner(root,value):
                with self.assertRaises(RuntimeError):remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
            self.assertFalse((out/'device-qa.json').exists())
            self.assertEqual(json.loads((out/'device-qa-capture-failure.json').read_bytes())['native_acceptance'],'passed')

    def test_ordinary_mode_does_not_require_or_export_journal(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);out=root/'evidence'
            with self.runner(root,dict(body='synthetic unreviewed data')):
                remote_smoke.main('owned-synthetic',root/'bins',out)
            self.assertFalse((out/'device-qa.json').exists())

    def test_explicit_mode_rejects_missing_empty_oversize_duplicate_and_private_rows(self):
        for kind in ('missing','empty','oversize','duplicate','private_row'):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as directory:
                root=Path(directory);out=root/'evidence'
                with self.runner(root,document()) as (_,journal):
                    if kind=='missing':journal.unlink()
                    elif kind=='empty':journal.write_text(json.dumps(dict(document(),events=[])))
                    elif kind=='oversize':journal.write_bytes(b'x'*65537)
                    elif kind=='duplicate':journal.write_text(json.dumps(document())[:-1]+',"schema":1}')
                    else:
                        value=document();value['events'][0]['body']='synthetic private text'
                        journal.write_text(json.dumps(value))
                    with self.assertRaises(CaptureError) as caught:
                        remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                    self.assertNotIn('private',str(caught.exception))
                self.assertFalse((out/'device-qa.json').exists())

    def test_source_must_be_an_owned_single_link_regular_file_without_symlink(self):
        for kind in ('symlink','hardlink','directory'):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as directory:
                root=Path(directory);out=root/'evidence'
                with self.runner(root,document()) as (_,journal):
                    target=root/'synthetic-source';target.write_text(json.dumps(document()))
                    journal.unlink()
                    if kind=='symlink':journal.symlink_to(target)
                    elif kind=='hardlink':os.link(target,journal)
                    else:journal.mkdir()
                    with self.assertRaises(CaptureError):remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                self.assertFalse((out/'device-qa.json').exists())

    def test_private_exclusive_artifact_and_honest_snapshot_scope(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);out=root/'evidence'
            with self.runner(root,document()) as (_,journal):
                remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                original=(out/'device-qa.json').read_bytes()
                self.assertEqual((out/'device-qa.json').stat().st_mode&0o777,0o600)
                with self.assertRaises(CaptureError):capture(journal.parent,out)
                self.assertEqual((out/'device-qa.json').read_bytes(),original)
            metadata=json.loads((out/'device-qa-capture.json').read_bytes())
            self.assertFalse(metadata['physical_device'])
            self.assertTrue(metadata['snapshot_only'])
            self.assertEqual(metadata['scope'],'synthetic_remote_and_controlled_actors')
            self.assertEqual(metadata['journal']['original_input_receipt'],'not_supplied_by_journal')

    def test_failure_retention_preserves_original_native_failure(self):
        for valid in (True,False):
            with self.subTest(valid=valid), tempfile.TemporaryDirectory() as directory:
                root=Path(directory);out=root/'evidence'
                value=document() if valid else dict(document(),body='synthetic private text')
                with self.runner(root,value) as (docs,_):
                    (docs/'remote-result').write_text('FAIL original synthetic stage')
                    with self.assertRaisesRegex(RuntimeError,'^FAIL original synthetic stage$'):
                        remote_smoke.main('owned-synthetic',root/'bins',out,device_qa=True)
                    remote_smoke.subprocess.run.assert_called_once()
                self.assertEqual((out/'device-qa.json').exists(),valid)
                if not valid:
                    failed=json.loads((out/'device-qa-capture-failure.json').read_bytes())
                    self.assertEqual(failed['category'],'invalid')
                    self.assertFalse(failed['raw_exported'])
                    self.assertEqual(failed['native_acceptance'],'failed')


if __name__=='__main__':unittest.main()
