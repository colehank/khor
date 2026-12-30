"""Pure controls only; never starts a runtime, PTY or sampler thread."""
import hashlib
from pathlib import Path
import tempfile
import unittest
import threading
from types import SimpleNamespace
from unittest.mock import Mock
from unittest.mock import patch
import soak


def counts():
    return dict(input_attempts=0, confirmed_inputs=0, successful_reads=0, read_attempts=0)


class SoakControls(unittest.TestCase):
    def test_effects_require_exact_order_count_and_original_shell(self):
        self.assertEqual(soak.effects('1 42\n2 42\n', 2, 42), 2)
        for value in ('1 42\n1 42\n', '2 42\n1 42\n', '1 43\n2 43\n', '1 42\n', '1 42\n2 42\n3 42\n'):
            with self.subTest(value=value), self.assertRaises(AssertionError):
                soak.effects(value, 2, 42)

    def test_trends_isolate_pid_epochs_phases_and_single_points(self):
        def row(t, phase, pid, start, pss, cpu):
            return dict(elapsed_seconds=t, phase=phase, role='node', pid=pid, start_ticks=start,
                metrics=dict(pss_kib=pss, threads=2, fds=8, cpu_ticks=cpu,
                    voluntary_ctxt_switches=cpu, nonvoluntary_ctxt_switches=0))
        rows = [row(0, 'active', 10, 'old', 100, 40), row(10, 'active', 10, 'old', 120, 60),
                row(11, 'active', 10, 'new', 80, 1), row(12, 'final_idle', 10, 'new', 75, 2)]
        result = soak.trend(rows)
        self.assertEqual(len(result), 3)
        self.assertEqual(result[0]['pss_slope_kib_per_second'], 2)
        self.assertEqual(result[0]['cpu_ticks_delta'], 20)
        self.assertIsNone(result[1]['pss_slope_kib_per_second'])
        self.assertEqual(result[1]['cpu_ticks_delta'], 0)
        rows[0]['window'] = 1
        rows[1]['window'] = 2
        separate = soak.trend(rows)
        self.assertEqual(len(separate), 4)
        self.assertTrue(all(v['pss_slope_kib_per_second'] is None for v in separate))

    def test_normal_pending_result_uses_only_original_receipt_and_eight_reads(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'effects.log'
            session = dict(id='original', generation='epoch', shell_pid=42)
            class Lab:
                target = staticmethod(lambda s, **kw: dict(session=s['id'], generation=s['generation'], **kw))
                sessions = []
                endpoint = staticmethod(lambda: {})
            calls = []
            digest = None
            def wire(endpoint, action, **kwargs):
                nonlocal digest
                calls.append(next(iter(action)))
                if 'Input' in action:
                    digest = hashlib.sha256(bytes(action['Input']['bytes'])).hexdigest()
                    path.write_text('1 42\n')
                    return dict(ok=False, value=dict(operation='input', state='unknown', request='1', reconcile=dict(Receipt=dict(session='original', generation='epoch', request='1'))))
                if 'Receipt' in action:
                    return dict(ok=True, value=dict(generation='epoch', digest=digest, state='delivered'))
                read = calls.count('Read')
                body = b'SOAK 1 42\r\n' if read == 1 else b''
                start = 0 if read == 1 else len(b'SOAK 1 42\r\n')
                return dict(ok=True, value=dict(start=start, next=start + len(body), bytes=list(body), gap=False, exited=False))
            totals = counts()
            with patch('soak.wire', side_effect=wire):
                cursor, result = soak.cycle(Lab(), session, 1, path, 0, totals)
            self.assertEqual(calls, ['Input', 'Receipt'] + ['Read'] * 8)
            self.assertEqual(totals['input_attempts'], 1)
            self.assertEqual(totals['confirmed_inputs'], 1)
            self.assertEqual(result['reads'], 8)
            self.assertEqual(cursor, len(b'SOAK 1 42\r\n'))

    def test_restart_is_normal_lifecycle_with_same_scope_receipt_and_no_input(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'sessions' / 'original').mkdir(parents=True)
            session = dict(id='original', generation='epoch', host_pid=40, shell_pid=42)
            owner = Mock()
            replacement = SimpleNamespace(pid=20)
            sampler = SimpleNamespace(lock=threading.Lock(), set_role=Mock())
            current = {'pid': 10}
            def ready():
                current['pid'] = 20
            receipt = dict(generation='epoch', state='delivered', digest=hashlib.sha256(soak.command(1).encode()).hexdigest())
            calls = []
            def call(action):
                calls.append(action)
                return dict(session=session) if 'History' in action else receipt
            lab = SimpleNamespace(root=root, endpoint=lambda: dict(current), start=Mock(return_value=replacement),
                ready=ready, call=call, target=lambda s, **kw: dict(session=s['id'], generation=s['generation'], **kw))
            result, row = soak.restart_node(lab, sampler, owner, session, 1, Path('/owned/node-v2'))
            owner.terminate.assert_called_once()
            owner.kill.assert_not_called()
            self.assertEqual(result.pid, 20)
            self.assertEqual([next(iter(v)) for v in calls], ['History', 'Receipt'])
            self.assertEqual(row['old_node_pid'], 10)
            sampler.set_role.assert_called_once_with('node', 20)

    def test_sampler_does_not_adopt_a_reused_owned_pid(self):
        with tempfile.TemporaryDirectory() as directory:
            sampler = soak.Sampler(Path(directory), 5)
            sampler.roles = {'node': (10, 'original-start')}
            sampler.published = 0
            with patch('soak.identity', return_value='replacement-start'), patch('soak.metrics') as metrics:
                sampler.sample()
            metrics.assert_not_called()
            self.assertEqual(len(sampler.failures), 1)
            self.assertNotIn('metrics', sampler.rows[0])
            self.assertEqual(sampler.rows[0]['error'], 'owned_metrics_unavailable')

    def test_unknown_initial_transport_is_not_replayed(self):
        class Lab:
            target = staticmethod(lambda s, **kw: dict(session='original', generation='epoch', **kw))
            endpoint = staticmethod(lambda: {})
            sessions = []
        calls = []
        def failed(endpoint, action, **kwargs):
            calls.append(action)
            raise TimeoutError('controlled')
        totals = counts()
        with patch('soak.wire', side_effect=failed), self.assertRaises(TimeoutError):
            soak.cycle(Lab(), dict(shell_pid=42), 1, Path('unused'), 0, totals)
        self.assertEqual(len(calls), 1)
        self.assertIn('Input', calls[0])
        self.assertEqual(totals['input_attempts'], 1)
        self.assertEqual(totals['confirmed_inputs'], 0)


if __name__ == '__main__':
    unittest.main()
