"""Synthetic real-predicate/control execution. No ADB, Java build or clipboard access."""
import ast
import json
from pathlib import Path
import unittest
from reference_check import COPY, COPIED, FAILED, source_ready, copy_result, validate_reference, unchanged_sentinel


def control(text, kind='android.widget.Button', enabled='true', **fields):
    return dict(text=text, **{'class': kind}, clickable='true', enabled=enabled, **fields)


class ReferenceTests(unittest.TestCase):
    def test_failed_ci_form_snapshot_is_not_a_created_task_or_copy_success(self):
        rows = [control('目标', 'android.widget.EditText', **{'content-desc': '目标'}), control('继续')]
        self.assertFalse(source_ready(rows))
        self.assertEqual(copy_result(rows), 'form')
        self.assertFalse(source_ready([control(COPY, enabled='false')]))
        self.assertFalse(source_ready(rows + [control(COPY), control(COPIED)]))

    def invoke_copy(self, states):
        tree = ast.parse(Path(__file__).with_name('workbench.py').read_text())
        function = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == 'copy_reference')
        inputs = iter(states)
        actions, marks = [], []
        def observe(predicate):
            rows = next(inputs)
            if not predicate(rows): raise RuntimeError('synthetic unconfirmed state')
            return rows
        scope = dict(reference_state=observe, source_ready=source_ready, copy_result=copy_result,
                     mark=marks.append, press=actions.append, COPY=COPY)
        exec(compile(ast.Module(body=[function], type_ignores=[]), 'synthetic-copy', 'exec'), scope)
        failure = None
        try: scope['copy_reference']('copy-basic')
        except (RuntimeError, AssertionError) as error: failure = type(error)
        return actions, marks, failure

    def test_old_success_must_be_cleared_before_another_single_copy(self):
        source = [control(COPY)]
        copied = source + [control(COPIED)]
        actions, marks, error = self.invoke_copy([copied, source, copied])
        self.assertIsNone(error)
        self.assertEqual(actions, ['刷新任务', COPY])
        self.assertEqual(actions.count(COPY), 1)
        self.assertEqual(marks[-1], 'copy-basic-acknowledged')
        actions, marks, error = self.invoke_copy([copied, copied])
        self.assertEqual(error, RuntimeError)
        self.assertNotIn(COPY, actions)
        self.assertNotIn('copy-basic-acknowledged', marks)

    def test_copy_failure_or_missing_ack_is_not_retried_or_accepted(self):
        source = [control(COPY)]
        for next_rows in (source + [control(FAILED)], source):
            actions, marks, error = self.invoke_copy([source, next_rows])
            self.assertIsNotNone(error)
            self.assertEqual(actions, [COPY])
            self.assertNotIn('copy-basic-acknowledged', marks)

    def test_nonempty_sentinel_and_strict_reference_validation(self):
        sentinel = 'paste-marker-copy-expiry'
        self.assertTrue(unchanged_sentinel(sentinel, sentinel, sentinel))
        for before, after in [('目标', '目标'), ('', ''), (sentinel, '{}')]:
            self.assertFalse(unchanged_sentinel(before, after, sentinel))
        ref = dict(node='synthetic-node', store='synthetic-store', task='synthetic-task')
        self.assertEqual(validate_reference(json.dumps(ref), 'synthetic-node'), ref)
        for value in ('', sentinel, '{}', '[]', json.dumps(dict(ref, grant='synthetic'))):
            with self.assertRaises(AssertionError): validate_reference(value, 'synthetic-node')
        with self.assertRaises(AssertionError): validate_reference(json.dumps(ref), 'other-node')
        with self.assertRaises(AssertionError): validate_reference(json.dumps(ref), 'synthetic-node', dict(ref, task='other'))

    def test_expiry_waits_follow_resource_and_revocation_checks(self):
        source = Path(__file__).with_name('workbench.py').read_text()
        self.assertEqual(source.count('time.sleep(61)'), 2)
        tree = ast.parse(source)
        reference_group = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'reference_checks')
        exercise = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == 'exercise')
        self.assertEqual(sum(isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute) and n.func.attr == 'sleep' and n.args and isinstance(n.args[0], ast.Constant) and n.args[0].value == 61 for n in ast.walk(reference_group)), 2)
        self.assertFalse(any(isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute) and n.func.attr == 'sleep' and n.args and isinstance(n.args[0], ast.Constant) and n.args[0].value == 61 for n in ast.walk(exercise)))
        self.assertLess(source.index('mark("reference-terminal-withdrawal")'), source.index('reference_checks(selection["node"])'))
        self.assertLess(source.index('mark("reference-created-detail")'), source.index('press("绑定当前终端")'))
        self.assertIn('actor, 120000)', source)
        self.assertIn('timer.postDelayed(pending, 60_000)', Path(__file__).parents[1].joinpath(
            'app/dev/khor/rebuild/terminal/WorkbenchActivity.java').read_text())


if __name__ == '__main__':
    unittest.main()
