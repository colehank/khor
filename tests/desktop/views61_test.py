"""Offline acceptance controls: no app launch, Runtime or OS process enumeration."""
import copy
from pathlib import Path
import ast
import unittest
from views61_evidence import DRAFT, SessionFrames, validate, view_ready


class Evidence(unittest.TestCase):
    def setUp(self):
        terminal = {'session': 'synthetic', 'generation': 'original', 'host_pid': 11, 'shell_pid': 12,
                    'fixture_draft_present': True, 'input_bytes': len(DRAFT), 'retired': False,
                    'stream_confirmed': True, 'output_bytes': 500, 'grid_open': False,
                    'input_focused': True, 'view_focused': True}
        self.before = {'pid': 10, 'view_count': 1, 'active_session': terminal}
        self.after = copy.deepcopy(self.before)
        self.after['refresh_view'] = {'serial': 4, 'mode': 'text', 'refresh_pending': True, 'dispatched': True}
        self.first = {'pid': 12, 'running': True, 'ticks': 1, 'starts': 1, 'unexpected': 0}
        self.last = {**self.first, 'ticks': 2}
    def check(self, mode='text', withdrawn=False):
        return validate(self.before, self.after, self.first, self.last, mode, 4, withdrawn)
    def test_initial_null_is_waiting_then_session_loss_is_strict(self):
        frames = SessionFrames()
        frames.bind({'id': 'synthetic', 'generation': 'original', 'host_pid': 11, 'shell_pid': 12})
        for mode in ('text', 'vt', 'records'):
            self.assertIsNone(frames.observe({'active_session': None}))
            self.assertFalse(view_ready(None, mode))
        frames.observe(self.before)
        with self.assertRaisesRegex(RuntimeError, 'original_session_disappeared'):
            frames.observe({'active_session': None})
        with self.assertRaisesRegex(RuntimeError, 'original_session_disappeared'):
            frames.observe({})
    def test_loading_frame_does_not_establish_usable_session(self):
        frames = SessionFrames()
        frames.bind({'id': 'synthetic', 'generation': 'original', 'host_pid': 11, 'shell_pid': 12})
        loading = copy.deepcopy(self.before)
        loading['active_session']['stream_confirmed'] = False
        frames.observe(loading)
        self.assertFalse(view_ready(loading['active_session'], 'text'))
        self.assertIsNone(frames.observe({'active_session': None}))
        frames.observe(self.before)
        self.assertTrue(view_ready(self.before['active_session'], 'text'))
    def test_malformed_or_wrong_scope_is_never_a_startup_placeholder(self):
        frames = SessionFrames()
        frames.bind({'id': 'synthetic', 'generation': 'original', 'host_pid': 11, 'shell_pid': 12})
        for value in ({}, [], False, {'session': 'other'}):
            with self.subTest(value=value), self.assertRaises(RuntimeError):
                frames.observe({'active_session': value})
        for value in (False, [], 'loading'):
            with self.assertRaises(RuntimeError): view_ready(value, 'text')
    def test_normal_original_work(self):
        self.assertTrue(self.check()['work_advanced'])
    def test_idle_and_ended_do_not_pass(self):
        for key, value in [('ticks', 1), ('running', False), ('starts', 2), ('unexpected', 1), ('pid', 13)]:
            with self.subTest(key=key):
                saved = self.last.copy()
                self.last[key] = value
                with self.assertRaises(RuntimeError): self.check()
                self.last = saved
    def test_other_window_process_scope_or_lost_draft_rejected(self):
        for key in ('session', 'generation', 'host_pid', 'shell_pid', 'fixture_draft_present', 'input_bytes'):
            original = self.after['active_session'][key]
            self.after['active_session'][key] = None
            with self.subTest(key=key), self.assertRaises(RuntimeError): self.check()
            self.after['active_session'][key] = original
        for key in ('pid', 'view_count'):
            self.after[key] += 1
            with self.assertRaises(RuntimeError): self.check()
            self.after[key] -= 1
    def test_stale_serial_or_not_pending_or_not_dispatched_rejected(self):
        for key, value in [('serial', 3), ('refresh_pending', False), ('dispatched', False), ('mode', 'vt')]:
            saved = self.after['refresh_view'].copy()
            self.after['refresh_view'][key] = value
            with self.subTest(key=key), self.assertRaises(RuntimeError): self.check()
            self.after['refresh_view'] = saved
    def test_actual_vt_and_focus_required(self):
        self.after['refresh_view']['mode'] = 'vt'
        state = self.after['active_session']
        state.update(grid_open=True, grid_loading=False, grid={'nonblank': 20})
        self.after['terminal_engine'] = 'libghostty-vt'
        self.check('vt')
        for key, value in [('grid_loading', True), ('view_focused', False), ('grid', {'nonblank': 0})]:
            saved = copy.deepcopy(state)
            state[key] = value
            with self.subTest(key=key), self.assertRaises(RuntimeError): self.check('vt')
            state.clear(); state.update(saved)
    def test_fresh_records_and_actual_withdraw_are_distinct(self):
        self.after['refresh_view']['mode'] = 'records'
        state = self.after['active_session']
        state.update(profile='cli-records', visible=True, fixture_profile0=True)
        self.check('records')
        with self.assertRaises(RuntimeError): self.check('records', True)
        state.update(visible=False, retired=True, output_bytes=0, fixture_profile0=False)
        self.check('records', True)
        with self.assertRaises(RuntimeError): self.check('records')
        for key, value in [('output_bytes', 1), ('visible', True), ('retired', False), ('fixture_profile0', True)]:
            saved = state.copy(); state[key] = value
            with self.subTest(key=key), self.assertRaises(RuntimeError): self.check('records', True)
            state.clear(); state.update(saved)
    def test_driver_has_no_global_input_or_metadata_mutation(self):
        root = Path(__file__).parent
        for name in ('views61.py', 'views61_workload.py'):
            tree = ast.parse((root / name).read_text())
            literals = [n.value for n in ast.walk(tree) if isinstance(n, ast.Constant) and isinstance(n.value, str)]
            self.assertFalse(any(value in literals for value in ('osascript', 'System Events', 'ControlledProxy')))
        source = (root / 'views61.py').read_text()
        self.assertEqual(source.count("'CliObservationConfigure':"), 1)
        self.assertEqual(source.count("'CliObservationWithdraw':"), 1)
        self.assertEqual(source.count("'Create':"), 1)


if __name__ == '__main__':
    unittest.main()
