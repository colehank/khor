"""Synthetic ps snapshots only: no processes, signals, windows or Runtime access."""
import ast
from pathlib import Path
import signal
import subprocess
import types
import unittest


class CleanupTests(unittest.TestCase):
    def invoke(self, name, snapshots):
        source = Path(__file__).with_name(name + '.py')
        tree = ast.parse(source.read_text())
        function = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == 'stop_pid')
        now = [0.0]
        signals = []
        history = []
        remaining = iter(snapshots)
        last = [snapshots[-1]]

        def run(*args, **kwargs):
            try:
                last[0] = next(remaining)
            except StopIteration:
                pass
            code, text = last[0]
            history.append(text)
            return subprocess.CompletedProcess(args[0], code, text, '')

        def sleep(seconds):
            now[0] += seconds

        scope = {'subprocess': types.SimpleNamespace(run=run),
                 'time': types.SimpleNamespace(monotonic=lambda: now[0], sleep=sleep),
                 'os': types.SimpleNamespace(kill=lambda pid, value: signals.append((pid, value))),
                 'signal': signal}
        exec(compile(ast.Module(body=[function], type_ignores=[]), str(source), 'exec'), scope)
        try:
            scope['stop_pid'](123, '/owned/report.json')
        except Exception as error:
            return error, signals, now[0], history
        return None, signals, now[0], history

    def test_all_three_cleanup_functions(self):
        for name in ('grids', 'raw', 'grid_performance'):
            cases = [
                ('already gone', [(1, '')], None, 0),
                ('zombie', [(0, 'Z (khor-desktop)')], None, 0),
                ('exit argv missing', [(0, 'R'), (1, '')], None, 0),
                ('exit comm only', [(0, 'R (khor-desktop)'), (0, 'Z (khor-desktop)')], None, 0),
                ('owned signal once', [(0, 'R /bin/khor --report /owned/report.json'), (0, 'R'), (1, '')], None, 1),
                ('unrelated live', [(0, 'R /bin/other')], RuntimeError, 0),
                ('replacement after signal', [(0, 'R /bin/khor /owned/report.json'), (0, 'R /bin/other')], RuntimeError, 1),
                ('replacement during exit wait', [(0, 'R'), (0, 'R /bin/other'), (1, '')], RuntimeError, 0),
                ('ambiguous stays alive', [(0, 'R (khor-desktop)')], RuntimeError, 0),
                ('empty successful ps', [(0, '')], RuntimeError, 0),
                ('ps failure', [(2, '')], subprocess.CalledProcessError, 0),
                ('owned never exits', [(0, 'R /bin/khor /owned/report.json')], TimeoutError, 1),
            ]
            for label, snapshots, expected, count in cases:
                with self.subTest(harness=name, case=label):
                    error, sent, elapsed, history = self.invoke(name, snapshots)
                    if expected is None:
                        self.assertIsNone(error)
                    else:
                        self.assertIsInstance(error, expected)
                    self.assertEqual(sent, [(123, signal.SIGTERM)] * count)
                    self.assertLess(elapsed, 10.1)
                    if label in ('ambiguous stays alive', 'empty successful ps'):
                        self.assertLess(elapsed, 1.1)
                    if label in ('unrelated live', 'replacement during exit wait'):
                        self.assertEqual(history[-1], 'R /bin/other')


if __name__ == '__main__':
    unittest.main()
