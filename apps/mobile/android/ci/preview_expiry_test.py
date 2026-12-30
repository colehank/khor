"""Pure controls, no runner import or device access."""
import unittest
import json
import ast
import shlex
from types import SimpleNamespace
from unittest.mock import Mock
import tempfile
from pathlib import Path
from preview_expiry import classify, grant_deadline

BODY = {'text': 'Android UI preview', 'content-desc': ''}
DONE = {'text': '完成', 'content-desc': ''}
TERMINAL = {'text': '', 'content-desc': '终端'}
DENIED = {'text': '文件授权或版本已变化，终端仍可用', 'content-desc': ''}

class PreviewExpiryControls(unittest.TestCase):
    def test_open_before_and_after_deadline_is_not_clear(self):
        for expired in (False, True):
            self.assertFalse(classify([BODY, DONE], expired))

    def test_crossing_deadline_requires_a_fresh_post_deadline_sample(self):
        self.assertFalse(classify([DENIED, TERMINAL], False, crossed=True))
        self.assertTrue(classify([DENIED, TERMINAL], True))
        for rows in ([], [TERMINAL], [{'text':'暂时无法核实文件'}, TERMINAL],
                     [{'text':'终端授权已失效'}], [DENIED, TERMINAL, DONE]):
            with self.assertRaises(RuntimeError):
                classify(rows, False, crossed=True)

    def test_only_expired_file_denial_with_live_terminal_passes(self):
        self.assertTrue(classify([DENIED, TERMINAL], True))

    def test_early_close_transient_revoke_or_page_restart_never_pass(self):
        for rows, expired in (([DENIED, TERMINAL], False),
                              ([TERMINAL], True), ([], True),
                              ([{'text':'暂时无法核实文件'} , TERMINAL], True),
                              ([{'text':'终端授权已失效'}], True),
                              ([DENIED, TERMINAL, DONE], True)):
            with self.assertRaises(RuntimeError):
                classify(rows, expired)

class GrantControls(unittest.TestCase):
    def record(self):
        return {'publications': [{'kind':'file', 'id':'document',
            'source':str(Path('synthetic').resolve()), 'grants':[
                {'subject':'actor', 'issued_ms':100, 'until_ms':15100}]}]}

    def test_deadline_comes_from_exact_owned_publication(self):
        self.assertEqual(grant_deadline(json.dumps(self.record()), 'actor', Path('synthetic')), 15100)

    def test_missing_duplicate_wrong_source_and_lifetime_rejected(self):
        for mutation in ('missing','duplicate','source','duration','boolean'):
            record = self.record()
            entry = record['publications'][0]
            if mutation == 'missing': entry['grants'] = []
            if mutation == 'duplicate': entry['grants'] *= 2
            if mutation == 'source': entry['source'] = 'other'
            if mutation == 'duration': entry['grants'][0]['until_ms'] += 1
            if mutation == 'boolean': entry['grants'][0]['issued_ms'] = True
            with self.assertRaises(RuntimeError):
                grant_deadline(json.dumps(record), 'actor', Path('synthetic'))

    def test_effect_uses_one_quoted_submission_without_replay(self):
        tree = ast.parse(Path(__file__).with_name('workbench.py').read_text())
        fn = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'effect_once')
        for contents in (b'X', b'XX'):
            with tempfile.TemporaryDirectory() as name:
                root = Path(name)
                (root / 'preview-x').write_bytes(contents)
                adb = Mock()
                scope = dict(adb=adb, tap=Mock(), visible=lambda _: [{}], shlex=shlex)
                exec(compile(ast.Module(body=[fn], type_ignores=[]), '<effect>', 'exec'), scope)
                if contents == b'X': scope['effect_once'](SimpleNamespace(root=root), 'preview-x', 'X')
                else:
                    with self.assertRaises(AssertionError):
                        scope['effect_once'](SimpleNamespace(root=root), 'preview-x', 'X')
                self.assertEqual(adb.call_count, 2)
                self.assertEqual(adb.call_args_list[0].args,
                    ('shell','input','text', "'printf%sX%s>>%spreview-x'"))
                self.assertEqual(adb.call_args_list[1].args[-1], 'KEYCODE_ENTER')

    def test_measured_interval_has_no_ui_actions_or_policy_writes(self):
        tree = ast.parse(Path(__file__).with_name('workbench.py').read_text())
        fn = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'open_preview_expiry')
        loop = next(n for n in fn.body if isinstance(n, ast.While))
        calls = {n.func.id for n in ast.walk(loop) if isinstance(n, ast.Call) and isinstance(n.func, ast.Name)}
        self.assertFalse(calls & {'run','press','tap','launch','text'})
        self.assertIn('classify', calls)

if __name__ == '__main__': unittest.main()
