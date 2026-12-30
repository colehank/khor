"""Pure evidence controls, no native process or system input."""
import ast
import copy
from pathlib import Path
import unittest
from viewport62_evidence import readonly, controller, right_endpoint, grid_pair
from viewport62 import WIDTHS


class Evidence(unittest.TestCase):
    def setUp(self):
        self.before = {'pid': 10, 'view_count': 1, 'terminal_engine': 'libghostty-vt', 'active_session': {
            'session': 'synthetic', 'generation': 'original', 'host_pid': 11, 'shell_pid': 12,
            'retired': False, 'stream_confirmed': True, 'grid_open': True, 'grid_loading': False,
            'grid_dimensions': [80, 24], 'grid_scroll_max_x': 280, 'grid_scroll_x': 0,
            'input_focused': True, 'raw_control': {'held': False, 'pending': False, 'queued_bytes': 0}}}
        self.after = copy.deepcopy(self.before)
        self.after['active_session']['grid_scroll_x'] = -280
        self.info = {'held': False, 'controller_epoch': 1, 'geometry': {'columns': 80, 'rows': 24}}
    def test_unclamped_and_partial_frames_are_not_the_right_endpoint(self):
        for offset in (-10000, -48):
            frame = copy.deepcopy(self.after)
            frame['active_session']['grid_scroll_x'] = offset
            with self.subTest(offset=offset):
                self.assertIsNone(right_endpoint(frame))
    def test_endpoint_preserves_the_exact_observed_frame(self):
        self.assertIs(right_endpoint(self.after), self.after)
        partial = copy.deepcopy(self.after)
        partial['active_session']['grid_scroll_x'] = -48
        with self.assertRaises(RuntimeError):
            readonly(self.before, partial, self.info, self.info, True)
    def test_controller_pair_keeps_the_exact_matching_frame(self):
        matched = grid_pair(self.after, self.info)
        self.assertIs(matched['frame'], self.after)
        self.assertIs(matched['info'], self.info)
        for altered in ({**self.info, 'held': True},
                        {**self.info, 'geometry': {'columns': 40, 'rows': 12}}):
            self.assertIsNone(grid_pair(self.after, altered))
        loading = copy.deepcopy(self.after)
        loading['active_session']['grid_loading'] = True
        self.assertIsNone(grid_pair(loading, self.info))
    def test_near_endpoint_and_nonfinite_are_not_exact_endpoints(self):
        for offset in (-279, -279.5, float('nan'), float('-inf')):
            frame = copy.deepcopy(self.after)
            frame['active_session']['grid_scroll_x'] = offset
            with self.subTest(offset=offset):
                self.assertIsNone(right_endpoint(frame))
    def test_normal_readonly_scroll(self):
        self.assertTrue(readonly(self.before, self.after, self.info, self.info, True)['horizontal_scroll_observed'])
    def test_no_actual_scroll_or_extent_cannot_pass(self):
        for key, value in [('grid_scroll_x', 0), ('grid_scroll_max_x', 0), ('grid_scroll_x', -400)]:
            saved = copy.deepcopy(self.after)
            self.after['active_session'][key] = value
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                readonly(self.before, self.after, self.info, self.info, True)
            self.after = saved
    def test_observer_geometry_epoch_or_control_change_rejected(self):
        for key, value in [('held', True), ('controller_epoch', 2), ('geometry', {'columns': 40, 'rows': 24})]:
            changed = {**self.info, key: value}
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                readonly(self.before, self.after, self.info, changed, True)
    def test_same_window_and_original_pty_required(self):
        for key in ('session', 'generation', 'host_pid', 'shell_pid', 'retired', 'stream_confirmed'):
            changed = copy.deepcopy(self.after)
            changed['active_session'][key] = None
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                readonly(self.before, changed, self.info, self.info, True)
        for key in ('pid', 'view_count'):
            changed = copy.deepcopy(self.after); changed[key] += 1
            with self.assertRaises(RuntimeError): readonly(self.before, changed, self.info, self.info, True)
    def held(self):
        self.after['active_session']['raw_control']['held'] = True
        return {**self.info, 'held': True}
    def test_normal_control_and_blocked_mode_contract(self):
        info = self.held()
        for phase in ('acquired', 'blocked-text', 'blocked-records', 'resized'):
            controller(self.before, self.after, info, phase)
        for key, value in [('grid_open', False), ('profile', 'cli-records')]:
            saved = copy.deepcopy(self.after)
            self.after['active_session'][key] = value
            with self.assertRaises(RuntimeError): controller(self.before, self.after, info, 'blocked-text')
            self.after = saved
    def test_unconfirmed_release_cannot_allow_switch(self):
        self.after['active_session']['grid_open'] = False
        controller(self.before, self.after, self.info, 'released-text')
        self.after['active_session']['raw_control']['held'] = True
        with self.assertRaises(RuntimeError): controller(self.before, self.after, self.info, 'released-text')
    def test_unexpected_pending_input_or_mismatched_geometry_rejected(self):
        info = self.held()
        for key, value in [('pending', True), ('queued_bytes', 1)]:
            self.after['active_session']['raw_control'][key] = value
            with self.assertRaises(RuntimeError): controller(self.before, self.after, info, 'acquired')
            self.after['active_session']['raw_control'][key] = False if key == 'pending' else 0
        with self.assertRaises(RuntimeError):
            controller(self.before, self.after, {**info, 'geometry': {'columns': 40, 'rows': 12}}, 'resized')
    def test_wide_fixture_accounts_for_existing_sidebar_budget(self):
        self.assertEqual(WIDTHS, {'narrow': 400, 'wide': 1024})
        # Retained native 820px observation: 146px still overflowed. Increasing
        # only the fixture width must cover that measured deficit; max_x=0
        # remains a real native gate, never inferred from this arithmetic.
        self.assertGreater(WIDTHS['wide'] - 820, 146)
        root = Path(__file__).resolve().parents[2]
        rust = (root / 'apps/desktop/src/session_view.rs').read_text()
        self.assertIn('if mode == "narrow" { 400. } else { 1024. }', rust)
    def test_only_owned_window_qa_resize_no_business_input(self):
        root = Path(__file__).resolve().parents[2]
        source = (root / 'tests/desktop/viewport62.py').read_text()
        ast.parse(source)
        self.assertNotIn('InputControlled', source)
        self.assertNotIn('InputOffered', source)
        self.assertNotIn('ResizeTerminal', source)
        self.assertNotIn('osascript', source)
        rust = (root / 'apps/desktop/src/session_view.rs').read_text()
        begin = rust.index('    #[cfg(feature = "qa")]\n    pub fn command(')
        end = rust.index('    #[cfg(feature = "qa")]\n    pub fn snapshot(', begin)
        self.assertIn('window.resize(gpui::size(px(width), px(500.)))', rust[begin:end])
        self.assertEqual(rust.count('.get("viewport62")'), 1)


if __name__ == '__main__': unittest.main()
