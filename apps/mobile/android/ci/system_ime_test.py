"""Parser and physical-device refusal controls only; never issue ADB commands."""
import sys
sys.dont_write_bytecode = True
import unittest
import system_ime as ime
import subprocess
import contextlib
import io
import json
from pathlib import Path
from unittest.mock import Mock, patch
from system_ime import require_activity_report, EvidenceFailure, PACKAGE, emulator_only, isolated_avd, owned_probe, require_ime_owner, tap_ime_key, evidence_summary, report_evidence, exact_failure, wait_state, automation_target, InputConnectionGuard, KeyboardGeometryGuard, continuous_automation, prepare_editor, prepare_keyboard, tree_signature, gboard_diagnostics


class SystemImeControls(unittest.TestCase):
    def initial_context_frame(self, *, window=None, row=None, method=None):
        return '\n'.join(('KHOR_IME_WINDOW_V1',window if window is not None else 'mCurrentFocus='+PACKAGE+'/SystemImeActivity',
            'KHOR_IME_STATE_V1',json.dumps(self.activity_state() if row is None else row),
            'KHOR_IME_METHOD_V1',self.ime_state()+self.served_connection() if method is None else method,'KHOR_IME_END_V1'))

    def test_initial_post_tree_context_uses_one_ordered_read_only_adb(self):
        adb=Mock(return_value=self.initial_context_frame())
        window,row,method=ime.initial_context(adb)
        self.assertIn('mCurrentFocus=',window)
        self.assertEqual(row,self.activity_state())
        self.assertEqual(method,(self.ime_state()+self.served_connection()).strip('\n'))
        self.assertEqual(adb.call_count,1)
        self.assertEqual(adb.call_args.args[0],'shell')
        command=adb.call_args.args[1]
        self.assertTrue(command.startswith('set -eu;'))
        self.assertLess(command.index('dumpsys window'),command.index('run-as '+PACKAGE+' cat files/system-ime.json'))
        self.assertLess(command.index('cat files/system-ime.json'),command.index('dumpsys input_method'))
        self.assertNotIn('input tap',command)

    def test_initial_context_rejects_bad_frames_without_a_second_query(self):
        frame=self.initial_context_frame()
        for bad in (frame.replace('KHOR_IME_END_V1',''),frame+'\nextra',
                    frame.replace('KHOR_IME_STATE_V1','KHOR_IME_METHOD_V1'),
                    frame.replace('KHOR_IME_WINDOW_V1','KHOR_IME_WINDOW_V1\nKHOR_IME_WINDOW_V1'),
                    self.initial_context_frame(row=[])):
            adb=Mock(return_value=bad)
            with self.subTest(kind='frame'),self.assertRaises(EvidenceFailure) as caught:ime.initial_context(adb)
            self.assertEqual(caught.exception.label,'initial-context-protocol')
            self.assertEqual(adb.call_count,1)
        adb=Mock(side_effect=EvidenceFailure('adb-command'))
        with self.assertRaises(EvidenceFailure) as caught:ime.initial_context(adb)
        self.assertEqual(caught.exception.label,'adb-command')
        self.assertEqual(adb.call_count,1)

    def test_batched_post_tree_still_rejects_window_connection_owner_and_state_changes(self):
        connected=self.ime_state()+self.served_connection()
        cases=(dict(window='mCurrentFocus=other/.Other'),
               dict(method=connected.replace('@abc123','@def456')),
               dict(method=connected.replace('mCurId=system.keyboard/.LatinIME','mCurId=other/.IME')),
               dict(row=self.activity_state(events=1)),dict(row=self.activity_state(pause=1)),
               dict(row=self.activity_state(readonly=True)),dict(row=self.activity_state(accepting=False)))
        for change in cases:
            guard=InputConnectionGuard();guard.check(connected)
            adb=Mock(return_value=self.initial_context_frame(**change))
            focused=Mock();snapshot=Mock();tree=Mock(return_value=self.tree())
            with self.subTest(change=tuple(change)),contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure):
                ime.initial_keyboard_observation(adb,focused,snapshot,tree,'system.keyboard/.LatinIME',guard,
                    context=lambda:ime.initial_context(adb),deadline=10)
            self.assertEqual(adb.call_count,1)
            self.assertEqual(tree.call_count,1)
            focused.assert_not_called();snapshot.assert_not_called()
            self.assertEqual(guard.original,'abc123')

    def test_batched_reads_keep_two_fresh_trees_and_the_same_absolute_budget(self):
        connected=self.ime_state()+self.served_connection()
        for budget in (5.1,5.0):
            now=[0.0];events=[];guard=InputConnectionGuard();guard.check(connected)
            def tree(request):
                events.append('whole-tree');now[0]+=2
                return self.tree()
            def adb(*args):
                events.append('post-tree-context');now[0]+=.5
                return self.initial_context_frame()
            def query(request):
                return ime.initial_keyboard_observation(adb,Mock(),Mock(),tree,'system.keyboard/.LatinIME',guard,
                    context=lambda:ime.initial_context(adb),deadline=budget)
            with contextlib.redirect_stdout(io.StringIO()),patch('system_ime.time.monotonic',side_effect=lambda:now[0]):
                if budget==5.1:
                    result=prepare_keyboard(query,budget,clock=lambda:now[0],pause=lambda _:None)
                    self.assertEqual(result,tree_signature(self.tree()))
                else:
                    with self.assertRaises(EvidenceFailure) as caught:
                        prepare_keyboard(query,budget,clock=lambda:now[0],pause=lambda _:None)
                    self.assertEqual(caught.exception.label,'virtual-tree-late')
            self.assertEqual(events,['whole-tree','post-tree-context']*2)
            self.assertEqual(now[0],5.0)

    def test_input_entry_diagnostics_are_bounded_counts_only(self):
        row = self.activity_state(composing_calls=2, commit_calls=0, finish_calls=1, key_calls=0)
        summary = evidence_summary(row)
        self.assertEqual(summary['composing_calls'], 2)
        row.update(commit_retired_calls=3, submit_context_calls=0, accepted_calls=0, editor_created_calls=2)
        safe=evidence_summary(row)
        self.assertEqual(safe['commit_retired_calls'],3)
        self.assertEqual(safe['editor_created_calls'],2)
        self.assertNotIn('text',safe)
        for value in (-1, 10001, True, 'private'):
            self.assertEqual(evidence_summary(dict(row, commit_calls=value))['commit_calls'], 'out-of-range')

    @staticmethod
    def activity_state(**fields):
        row = dict(stage='tap-editor', focused=True, ime_active=True, accepting=True, ime_visible=True,
                   readonly=False, bytes=0, events=0, resume=1, pause=0, stop=0)
        row.update(fields)
        return row

    def test_commit_diagnostics_distinguish_counts_connection_and_stage_without_passing(self):
        for changes, expected in (({}, 'exact-no-submission'),
                                  (dict(bytes=1, events=1), 'exact-partial-submission'),
                                  (dict(bytes=2, events=2), 'exact-partial-submission'),
                                  (dict(bytes=3, events=1), 'exact-stage-not-committed'),
                                  (dict(bytes=3, events=1, stage='committed'), 'exact-late-submission'),
                                  (dict(accepting=False), 'exact-connection-changed'),
                                  (dict(bytes=3, events=0), 'exact-evidence-inconsistent')):
            with self.subTest(expected=expected):
                self.assertEqual(exact_failure(self.activity_state(**changes)), expected)

    def test_evidence_report_excludes_text_components_unknown_stages_and_unbounded_values(self):
        secret = 'private-negative-control'
        row = self.activity_state(stage=secret, text=secret, keyboard=secret, bytes=1000000, events=-1,
                                  focused=secret, resume=True)
        safe = evidence_summary(row)
        self.assertEqual(safe['stage'], 'unknown')
        self.assertEqual(safe['bytes'], 'out-of-range')
        output = io.StringIO()
        with contextlib.redirect_stdout(output): report_evidence(secret, row)
        self.assertNotIn(secret, output.getvalue())
        self.assertEqual(json.loads(output.getvalue())['evidence'], 'unknown')

    def test_snapshot_returning_exact_commit_after_original_deadline_is_not_accepted(self):
        now = [0.0]
        row = self.activity_state(stage='committed', bytes=3, events=1)
        def snapshot():
            now[0] = .2  # One blocking snapshot crosses the .1s original bound.
            return row
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure) as caught:
            wait_state(snapshot, lambda r: r['stage'] == 'committed' and r['bytes'] == 3 and r['events'] > 0,
                       seconds=.1, failure='exact-commit-timeout', clock=lambda: now[0], pause=lambda _: None)
        self.assertEqual(caught.exception.label, 'exact-late-submission')

    def test_timely_exact_commit_passes_but_partial_or_deadline_tick_never_does(self):
        committed = self.activity_state(stage='committed', bytes=3, events=1)
        predicate = lambda row: row['stage'] == 'committed' and row['bytes'] == 3 and row['events'] > 0
        self.assertIs(wait_state(lambda: committed, predicate, clock=lambda: 0), committed)
        for elapsed, row, expected in ((.1, committed, 'exact-late-submission'),
                                        (.2, self.activity_state(bytes=2, events=2), 'exact-partial-submission')):
            now = [0.0]
            def snapshot():
                now[0] = elapsed
                return row
            with contextlib.redirect_stdout(io.StringIO()), self.subTest(expected=expected), \
                    self.assertRaises(EvidenceFailure) as caught:
                wait_state(snapshot, predicate, seconds=.1, failure='exact-commit-timeout',
                           clock=lambda: now[0], pause=lambda _: None)
            self.assertEqual(caught.exception.label, expected)

    @staticmethod
    def ime_state(current='system.keyboard/.LatinIME', selected='system.keyboard/.LatinIME', user='0'):
        # Synthetic structure follows Android 16 IMMS and its binding controller,
        # not a dump from any device. No real component, client or window data.
        return ('Input Method Manager Service state:\n'
                '  mCurrentImeUserId=0\n'
                '  UserId=' + user + '\n'
                '    mBindingController:\n'
                '      mSelectedMethodId=' + selected + '\n'
                '      mCurId=' + current + '\n'
                '      mHasMainConnection=true\n'
                '      mCurMethod=synthetic-bound-invoker\n'
                '    mCurClient=synthetic-host\n')

    def test_api36_current_connected_ime_is_recognized(self):
        require_ime_owner(self.ime_state(), 'system.keyboard/.LatinIME')

    def test_stale_legacy_field_cannot_hide_another_current_keyboard(self):
        state = self.ime_state(current='other.keyboard/.IME') + '  mCurMethodId=system.keyboard/.LatinIME\n'
        with self.assertRaises(EvidenceFailure):
            require_ime_owner(state, 'system.keyboard/.LatinIME')

    def test_selected_setting_without_actual_binding_never_proves_ownership(self):
        state = self.ime_state()
        for changed in (state.replace('      mCurId=system.keyboard/.LatinIME\n', ''),
                        state.replace('mCurId=system.keyboard/.LatinIME', 'mCurId=null'),
                        state.replace('mHasMainConnection=true', 'mHasMainConnection=false'),
                        state.replace('mCurMethod=synthetic-bound-invoker', 'mCurMethod=null'),
                        state.replace('    mBindingController:', '    unsupported:'),
                        '  mCurMethodId=system.keyboard/.LatinIME\n'):
            with self.subTest(state=changed), self.assertRaises(EvidenceFailure) as caught:
                require_ime_owner(changed, 'system.keyboard/.LatinIME')
            self.assertIn(caught.exception.label, {'ime-user-unconfirmed', 'ime-binding-unconfirmed'})

    def test_only_current_user_and_unique_controller_can_supply_the_binding(self):
        state = self.ime_state()
        for changed in (self.ime_state(user='10'),
                        state + '  mCurrentImeUserId=10\n',
                        state + '  UserId=0\n    mBindingController:\n',
                        state.replace('      mCurId=', '      mCurId=system.keyboard/.LatinIME\n      mCurId='),
                        state.replace('    mCurClient=', '    mBindingController:\n    mCurClient=')):
            with self.subTest(state=changed), self.assertRaises(EvidenceFailure):
                require_ime_owner(changed, 'system.keyboard/.LatinIME')
        # The actual current user may be nonzero. Other user state cannot
        # override the uniquely selected user's bounded controller section.
        other = self.ime_state(current='other.keyboard/.IME', selected='other.keyboard/.IME', user='10')
        other = other.split('  UserId=')[1]
        require_ime_owner(state + '  UserId=' + other, 'system.keyboard/.LatinIME')
        require_ime_owner(self.ime_state(user='10').replace('mCurrentImeUserId=0', 'mCurrentImeUserId=10'),
                          'system.keyboard/.LatinIME')

    def test_last_moment_focus_connection_or_bound_ime_change_prevents_touch(self):
        xml = self.target()
        for changed in ('none', 'focus', 'connection', 'binding'):
            calls = []
            def adb(*args):
                calls.append(args)
                if args == ('shell', 'dumpsys', 'input_method'):
                    return self.ime_state(current='other.keyboard/.IME' if changed == 'binding' else 'system.keyboard/.LatinIME')
                return ''
            def focus():
                calls.append(('focus',))
                if changed == 'focus': raise EvidenceFailure('activity-focus')
            def snapshot():
                calls.append(('connection',))
                return changed != 'connection'
            try:
                with contextlib.redirect_stdout(io.StringIO()):
                    tap_ime_key(adb, focus, bool, snapshot, xml, 'system.keyboard/.LatinIME', 'a')
            except EvidenceFailure:
                self.assertNotEqual(changed, 'none')
            else:
                self.assertEqual(changed, 'none')
            taps = [call for call in calls if call[:4] == ('shell', 'input', 'touchscreen', 'tap')]
            self.assertEqual(len(taps), 1 if changed == 'none' else 0)
            if taps:
                self.assertEqual(calls, [('focus',), ('connection',), ('shell', 'dumpsys', 'input_method'),
                                         ('shell', 'input', 'touchscreen', 'tap', '20', '30')])

    def test_failed_post_dump_connection_reports_current_state_and_current_owner_without_tap(self):
        xml = self.target(request='space')
        calls, output = [], io.StringIO()
        def adb(*args):
            calls.append(args)
            return self.ime_state()
        row = self.activity_state(bytes=2, events=2, ime_visible=False)
        with contextlib.redirect_stdout(output), self.assertRaises(EvidenceFailure) as caught:
            tap_ime_key(adb, lambda: None, lambda state: state['ime_visible'], lambda: row,
                        xml, 'system.keyboard/.LatinIME', 'space')
        self.assertEqual(caught.exception.label, 'ime-connection-changed')
        report = next(json.loads(line) for line in output.getvalue().splitlines() if json.loads(line).get('evidence') == 'pre-touch-space')
        self.assertEqual(report['evidence'], 'pre-touch-space')
        self.assertEqual(report['state']['bytes'], 2)
        self.assertFalse(report['state']['ime_visible'])
        self.assertTrue(report['host_focus_verified'])
        self.assertEqual(report['ownership'], {'verified': True, 'status': 'confirmed'})
        self.assertEqual(calls, [('shell', 'dumpsys', 'input_method')])
        self.assertNotIn('system.keyboard', output.getvalue())

    def test_history_and_outside_fields_cannot_supply_missing_controller_data(self):
        state = self.ime_state().replace('      mCurId=system.keyboard/.LatinIME\n', '')
        for suffix in ('      mCurId=system.keyboard/.LatinIME\n',
                       '  mStartInputHistory:\n      mCurId=system.keyboard/.LatinIME\n',
                       '    mCurMethodId=system.keyboard/.LatinIME\n'):
            with self.subTest(suffix=suffix), self.assertRaises(EvidenceFailure):
                require_ime_owner(state + suffix, 'system.keyboard/.LatinIME')

    def test_ownership_failure_taxonomy_never_contains_component_or_raw_dump(self):
        for state, expected in (('', 'ime-user-unconfirmed'),
                                (self.ime_state().replace('mCurId=system.keyboard/.LatinIME', 'mCurId=null'), 'ime-binding-unconfirmed'),
                                (self.ime_state(current='other.keyboard/.IME'), 'ime-ownership'),
                                (self.ime_state().replace('      mCurId=', '      mCurId=system.keyboard/.LatinIME\n      mCurId='), 'ime-binding-ambiguous')):
            with self.subTest(expected=expected), self.assertRaises(EvidenceFailure) as caught:
                require_ime_owner(state, 'system.keyboard/.LatinIME')
            self.assertEqual(caught.exception.label, expected)

    def test_physical_and_implicit_targets_are_rejected(self):
        emulator_only('emulator-5554')
        for value in ('', 'physical123', '127.0.0.1:5555', 'emulator-5554;input', 'emulator-5554-extra'):
            with self.subTest(value=value), self.assertRaises(EvidenceFailure): emulator_only(value)

    def test_only_named_temporary_avd_is_accepted(self):
        isolated_avd('KhorIsolated\nOK', '/tmp/runner/khor-android.fixture/avd', '/tmp/runner')
        for name, home, root, label in (
                ('Other\nOK', '/tmp/runner/khor-android.fixture/avd', '/tmp/runner', 'isolated-avd-name'),
                ('KhorIsolated', '/tmp/unowned/avd', '/tmp/runner', 'isolated-avd-home'),
                ('KhorIsolated', '/tmp/runner/avd', '/tmp/runner', 'isolated-avd-home'),
                ('KhorIsolated', '', '/tmp/runner', 'isolated-avd-home'),
                ('KhorIsolated', '/tmp/runner/khor-android.fixture/avd', '', 'isolated-avd-home')):
            with self.subTest(label=label), self.assertRaises(EvidenceFailure) as caught:
                isolated_avd(name, home, root)
            self.assertEqual(caught.exception.label, label)

    def test_only_successfully_installed_owned_package_is_cleaned(self):
        for installed, install_result, raises, expected in (
                (True, 'Success', False, 'target-package-exists'),
                (False, 'Failure', False, 'install-unconfirmed'),
                (False, 'Success', True, 'adb-command'),
                (False, 'Success', False, None)):
            calls = []
            def adb(*args):
                calls.append(args)
                if args[:4] == ('shell', 'pm', 'list', 'packages'):
                    return 'package:' + PACKAGE if installed else ''
                if args[0] == 'install':
                    if raises: raise EvidenceFailure('adb-command')
                    return install_result
                return 'Success'
            try:
                with owned_probe(adb, Path('/synthetic/probe.apk')):
                    calls.append(('exercise',))
            except EvidenceFailure as error:
                self.assertEqual(error.label, expected)
            else: self.assertIsNone(expected)
            cleaned = ('uninstall', PACKAGE) in calls
            self.assertEqual(cleaned, expected is None)
            self.assertEqual(('shell', 'am', 'force-stop', PACKAGE) in calls, cleaned)
            self.assertEqual(('exercise',) in calls, cleaned)
            if installed: self.assertFalse(any(c[0] == 'install' for c in calls))

    def test_package_query_and_install_timeout_do_not_grant_cleanup_ownership(self):
        for query in ('unconfirmed-query', ''):
            calls = []
            def adb(*args):
                calls.append(args)
                if args[0] == 'install': raise subprocess.TimeoutExpired('synthetic-install', 25)
                return query
            expected = EvidenceFailure if query else subprocess.TimeoutExpired
            with self.assertRaises(expected):
                with owned_probe(adb, Path('/synthetic/probe.apk')): self.fail('must not exercise')
            self.assertFalse(any(c[0] == 'uninstall' or c[:3] == ('shell', 'am', 'force-stop') for c in calls))
            self.assertEqual(any(c[0] == 'install' for c in calls), not bool(query))

    def test_owned_package_is_cleaned_on_exercise_failure_and_cleanup_failure_is_not_green(self):
        for exercise_failure in (True, False):
            calls = []
            def adb(*args):
                calls.append(args)
                if args[0] == 'install': return 'Success'
                if args[0] == 'uninstall': raise EvidenceFailure('adb-command')
                return ''
            with self.assertRaises(EvidenceFailure) as caught:
                with owned_probe(adb, Path('/synthetic/probe.apk')):
                    if exercise_failure: raise EvidenceFailure('exact-commit-timeout')
            self.assertEqual(caught.exception.label, 'exact-commit-timeout' if exercise_failure else 'owned-package-cleanup')
            self.assertIn(('uninstall', PACKAGE), calls)

    @staticmethod
    def target(request='a', **changes):
        value = dict(request=request, status='key-ready', provider='latin-key', key=[10, 20, 30, 40],
                     window=[0, 0, 100, 100], display=0, rotation=0, touch_exploration=False)
        value.update(changes)
        return value

    def test_geometry_is_bounded_owned_visible_and_never_permits_touch_exploration(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(automation_target(self.target(), 'a'), (20, 30))
        for changes in (dict(request='b'), dict(status='key-occluded'), dict(key=[-1, 20, 30, 40]),
                        dict(key=[10, 20, 10, 40]), dict(key=[10, 20, 101, 40]), dict(display=1),
                        dict(rotation=True), dict(touch_exploration=True), dict(status='private-label')):
            with self.subTest(changes=changes), self.assertRaises(EvidenceFailure):
                automation_target(self.target(**changes), 'a')
        for status in ('window-missing', 'window-ambiguous', 'key-missing', 'key-ambiguous',
                       'key-outside-window', 'key-occluded', 'touch-exploration-enabled', 'observer-failed'):
            with self.subTest(status=status), self.assertRaises(EvidenceFailure) as caught:
                automation_target(self.target(status=status), 'a')
            self.assertEqual(caught.exception.label, status)

    def test_editor_readiness_observes_without_repeating_actions(self):
        now = [0.0]
        rows = iter([self.target(request='editor', status='editor-window-missing'),
                     self.target(request='editor', provider='terminal-view',editor_identity_confirmed=True,window_focused=True),
                     self.target(request='editor', provider='terminal-view',editor_identity_confirmed=True,window_focused=True)])
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(prepare_editor(lambda: next(rows), 'editor', 1,
                clock=lambda: now[0], pause=lambda n: now.__setitem__(0, now[0] + n)), (20, 30))
        for status in ('editor-window-ambiguous', 'editor-node-disabled-or-invisible', 'observer-query-failed'):
            with self.assertRaises(EvidenceFailure) as caught:
                prepare_editor(lambda: self.target(request='editor', status=status), 'editor', 1,
                               clock=lambda: 0)
            self.assertEqual(caught.exception.label, status)
        now[0] = 0
        with self.assertRaises(EvidenceFailure) as caught:
            prepare_editor(lambda: self.target(request='editor', status='editor-window-missing'),
                           'editor', .2, clock=lambda: now[0],
                           pause=lambda n: now.__setitem__(0, now[0] + n))
        self.assertEqual(caught.exception.label, 'editor-readiness-timeout')

    def test_editor_target_provider_is_separate_from_real_ime_keys_and_has_fixed_failures(self):
        for request in ('editor', 'editor-readonly'):
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(automation_target(self.target(request=request, provider='terminal-view'), request), (20, 30))
            with self.assertRaises(EvidenceFailure):
                automation_target(self.target(request=request), request)
            for status in ('editor-window-missing', 'editor-window-ambiguous', 'editor-node-missing',
                           'editor-node-ambiguous', 'editor-node-disabled-or-invisible'):
                with self.subTest(status=status), self.assertRaises(EvidenceFailure) as caught:
                    automation_target(self.target(request=request, status=status), request)
                self.assertEqual(caught.exception.label, status)
        with self.assertRaises(EvidenceFailure):
            automation_target(self.target(provider='terminal-view'), 'a')

    @staticmethod
    def tree(**changes):
        value = dict(request='keyboard', status='tree-ready', window=[0, 0, 100, 100], display=0,
                     rotation=0, touch_exploration=False, accessibility_enabled=True, include_unimportant=True,
                     interactive_windows=True, nodes=40, virtual_keys=30, generic_views=2, buttons=3,
                     literal_class_keys=0, text_entry_keys=30, text_entry_without_click=0,
                     non_entry_click_actions=3, clickable_without_action=0,
                     keys=[[0, 10, 20, 30], [30, 40, 50, 60], [10, 70, 90, 90]])
        value.update(changes)
        return value

    @classmethod
    def gboard_tree(cls, **changes):
        # Entirely synthetic observed rectangles, never a fallback tap template.
        layout = [None] * 27
        for letters, left, top in (('qwertyuiop', 10, 100), ('asdfghjkl', 60, 200), ('zxcvbnm', 160, 300)):
            for index, letter in enumerate(letters):
                x = left + index * 100
                layout[ord(letter) - ord('a')] = [x, top, x + 80, top + 80]
        layout[26] = [260, 400, 760, 480]
        return cls.tree(window=[0, 0, 1080, 600], virtual_keys=0, text_entry_keys=0,
                        geometry_mode='gboard-observed-qwerty', ime_family='gboard-package',
                        layout=layout, row_matches=[10, 9, 7], row_layouts=[1, 1, 1],
                        recognized_labels=27, unknown_click_labels=15,
                        idle_confirmed=True, cache_cleared=True,
                        root_children=1, null_children=0, foreign_nodes=0, enabled_click_nodes=42,
                        visible_click_nodes=42, eligible_click_nodes=42,
                        layout_count=1, space_kind='space-token', letter_case='lower',
                        row_rejections=['none'] * 3, layout_rejection='none',
                        row_geometry=[[50, 140, 100, 80, 10, 100, 990, 180, 80, 80],
                                      [100, 240, 100, 80, 60, 200, 940, 280, 80, 80],
                                      [200, 340, 100, 80, 160, 300, 840, 380, 80, 80]],
                        observed_window=[0, 0, 1080, 600], fixed_keys_truncated=False,
                        fixed_keys=[dict(name=chr(97 + i) if i < 26 else 'space',
                                         kind='letter' if i < 26 else 'space-token',
                                         case='lower' if i < 26 else 'not-letter', bounds=key) for i, key in enumerate(layout)],
                        keys=[layout[0], layout[1], layout[26]], **changes)

    def test_gboard_complete_observed_layout_does_not_require_missing_text_entry_role(self):
        row = self.gboard_tree()
        # This does not accept a clickable toolbar: the observer must attest
        # the exact current system Gboard, all 27 observed bounds, and layout.
        prepared = tree_signature(row)
        self.assertEqual(prepared[3], tuple(tuple(key) for key in row['keys']))

    def test_gboard_proof_cannot_be_borrowed_by_other_ime_or_incomplete_geometry(self):
        row = self.gboard_tree()
        for change in (dict(ime_family='other-preinstalled'), dict(geometry_mode='public-text-entry'),
                       dict(row_matches=[10, 8, 7]), dict(row_layouts=[1, 2, 1]),
                       dict(layout_count=2), dict(space_kind='unobserved'), dict(letter_case='upper'),
                       dict(row_layouts=[True, 1, 1]), dict(layout=row['layout'][:-1]),
                       dict(idle_confirmed=False), dict(cache_cleared=False)):
            with self.subTest(change=tuple(change)), self.assertRaises(EvidenceFailure):
                value = dict(row, **change)
                tree_signature(value)
        with self.assertRaises(EvidenceFailure):
            # A generic clickable provider cannot masquerade as a Gboard key.
            automation_target(dict(row, request='a', status='key-ready', key=row['keys'][0], provider='latin-key'), 'a')

    def test_gboard_full_layout_stability_includes_keys_that_are_never_tapped(self):
        row = self.gboard_tree()
        guard = KeyboardGeometryGuard(tree_signature(row))
        target = dict(row, request='a', status='key-ready', key=row['keys'][0], provider='gboard-qwerty-key')
        guard.check(target)
        target['layout'] = [key[:] for key in row['layout']]
        target['layout'][2][0] += 1  # c is not a/b/space, but the full layout is pinned.
        with self.assertRaises(EvidenceFailure) as caught: guard.check(target)
        self.assertEqual(caught.exception.label, 'keyboard-geometry-changed')

    def test_gboard_failed_layout_or_coverage_never_reaches_a_touch(self):
        for status in ('qwerty-incomplete', 'qwerty-ambiguous', 'qwerty-case-unsupported',
                       'qwerty-key-covered', 'key-occluded'):
            adb = Mock()
            row = self.gboard_tree()
            target = dict(row, request='a', status=status)
            with contextlib.redirect_stdout(io.StringIO()), self.subTest(status=status), self.assertRaises(EvidenceFailure) as caught:
                tap_ime_key(adb, Mock(), lambda _: True, Mock(), target, 'synthetic/.Ime', 'a')
            self.assertEqual(caught.exception.label, status)
            adb.assert_not_called()

    def test_gboard_family_and_bounded_counts_are_reported_without_raw_labels(self):
        row = self.gboard_tree()
        row.update(recognized_labels=27, unknown_click_labels=15,
                        idle_confirmed=True, cache_cleared=True,
                        root_children=1, null_children=0, foreign_nodes=0, enabled_click_nodes=42,
                        visible_click_nodes=42, eligible_click_nodes=42, raw_label='private-negative-control')
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            prepared = prepare_keyboard(lambda _: row, 1, family='gboard-package', clock=lambda: 0, pause=lambda _: None)
        self.assertEqual(prepared, tree_signature(row))
        self.assertNotIn('private-negative-control', output.getvalue())
        report = next(json.loads(line)['state'] for line in output.getvalue().splitlines()
                      if json.loads(line).get('evidence') == 'virtual-tree')
        self.assertEqual(report['row_matches'], [10, 9, 7])
        self.assertEqual(report['geometry_mode'], 'gboard-observed-qwerty')
        with self.assertRaises(EvidenceFailure) as caught:
            prepare_keyboard(lambda _: row, 1, family='aosp-latin-package', clock=lambda: 0, pause=lambda _: None)
        self.assertEqual(caught.exception.label, 'ime-family-changed')

    def test_expanded_real_edge_rectangles_remain_the_pinned_touch_targets(self):
        row = self.gboard_tree()
        row['layout'][0][0] = 0  # a's IME hit region extends left; do not synthesize its center.
        row['layout'][11][2] += 60  # l extends right.
        row['fixed_keys'][0]['bounds'] = row['layout'][0]
        row['fixed_keys'][11]['bounds'] = row['layout'][11]
        row['keys'] = [row['layout'][0], row['layout'][1], row['layout'][26]]
        guard = KeyboardGeometryGuard(tree_signature(row))
        target = dict(row, request='a', status='key-ready', key=row['layout'][0], provider='gboard-qwerty-key')
        self.assertEqual(automation_target(target, 'a', emit=False), (70, 240))
        guard.check(target)
        target['key'] = [60, 200, 140, 280]  # Never replace it with the interior-grid rectangle.
        with self.assertRaises(EvidenceFailure): guard.check(target)

    def test_fixed_geometry_diagnostics_retain_only_supported_tokens_and_bounded_causes(self):
        row = self.gboard_tree()
        secret = 'private-negative-control'
        row.update(raw_label=secret, candidate=secret)
        row['fixed_keys'][0]['raw_description'] = secret
        safe = gboard_diagnostics(row)
        self.assertEqual(len(safe['fixed_keys']), 27)
        self.assertEqual(safe['row_geometry'][1][2], 100)
        self.assertNotIn(secret, json.dumps(safe))
        for change in (dict(row_rejections=['none', secret, 'none']), dict(layout_rejection=secret),
                       dict(fixed_keys=[dict(name=secret, kind='letter', case='lower', bounds=[0, 0, 1, 1])]),
                       dict(row_geometry=[[100000] * 10] * 3), dict(fixed_keys_truncated=1)):
            with self.subTest(change=tuple(change)), self.assertRaises(EvidenceFailure):
                gboard_diagnostics(dict(row, **change))
        row['fixed_keys'][-1]['kind'] = 'english-us-token'
        self.assertEqual(gboard_diagnostics(row)['fixed_keys'][-1]['kind'], 'english-us-token')

    def test_per_key_empty_tree_waits_for_two_new_complete_trees_before_one_touch(self):
        base = self.gboard_tree()
        incomplete = dict(base, request='a', status='qwerty-incomplete', recognized_labels=0,
                          unknown_click_labels=0, enabled_click_nodes=0, visible_click_nodes=0, eligible_click_nodes=0,
                          row_matches=[0, 0, 0], row_layouts=[0, 0, 0], layout_count=0,
                          fixed_keys=[], layout_rejection='rows-incomplete', row_rejections=['missing-label'] * 3)
        ready = dict(base, request='a', status='key-ready', key=base['layout'][0], provider='gboard-qwerty-key')
        reports = iter((incomplete, ready, ready))
        observed, taps = [], []
        keyboard = 'com.google.android.inputmethod.latin/.LatinIME'
        def target():
            row = next(reports)
            observed.append(row['status'])
            return row
        def adb(*args):
            if args == ('shell', 'dumpsys', 'input_method'):
                return self.ime_state(current=keyboard, selected=keyboard)
            if args[:4] == ('shell', 'input', 'touchscreen', 'tap'):
                self.assertEqual(observed, ['qwerty-incomplete', 'key-ready', 'key-ready'])
                taps.append(args)
                return ''
            self.fail('unexpected test command')
        with contextlib.redirect_stdout(io.StringIO()), patch('system_ime.time.monotonic', return_value=0), patch('system_ime.time.sleep'):
            tap_ime_key(adb, Mock(), lambda _: True, self.activity_state, target, keyboard, 'a',
                        geometry=KeyboardGeometryGuard(tree_signature(base)), deadline=10, family='gboard-package')
        self.assertEqual(len(taps), 1)

    def test_missing_tree_after_a_never_reuses_the_old_b_bounds_or_replays_a(self):
        base = self.gboard_tree()
        row = dict(base, request='b', status='qwerty-incomplete', row_matches=[0, 0, 0],
                   row_layouts=[0, 0, 0], layout_count=0, row_rejections=['missing-label'] * 3,
                   layout_rejection='rows-incomplete')
        # Deliberately leave a prior layout/key in the fake report: neither is
        # evidence of a current complete tree and neither may cause a touch.
        row['key'] = base['layout'][1]
        keyboard = 'com.google.android.inputmethod.latin/.LatinIME'
        calls, now, reads = [], [0.0], []
        def adb(*args):
            calls.append(args)
            return self.ime_state(current=keyboard, selected=keyboard)
        def target(): reads.append(1); return row
        output = io.StringIO()
        with contextlib.redirect_stdout(output), patch('system_ime.time.monotonic', side_effect=lambda: now[0]),                 patch('system_ime.time.sleep', side_effect=lambda value: now.__setitem__(0, now[0] + value)),                 self.assertRaises(EvidenceFailure) as caught:
            tap_ime_key(adb, Mock(), lambda _: True, self.activity_state, target, keyboard, 'b',
                        geometry=KeyboardGeometryGuard(tree_signature(base)), deadline=.12, family='gboard-package')
        self.assertEqual(caught.exception.label, 'qwerty-layout-timeout')
        self.assertTrue(all(call[:3] == ('shell', 'dumpsys', 'input_method') for call in calls))
        counts = next(json.loads(line) for line in output.getvalue().splitlines() if json.loads(line).get('evidence') == 'virtual-tree-counts')
        self.assertEqual(counts['phase'], 'b')
        self.assertEqual(counts['state']['incomplete_qwerty'], len(reads))
        self.assertFalse(counts['state']['stable'])

    def test_per_key_wait_immediately_rejects_owner_connection_ambiguity_and_cover_changes(self):
        keyboard = 'com.google.android.inputmethod.latin/.LatinIME'
        for failure in ('ime-ownership', 'input-connection-changed', 'qwerty-ambiguous', 'key-occluded'):
            base = self.gboard_tree()
            row = dict(base, request='a', status='qwerty-incomplete' if failure.startswith(('ime-', 'input-')) else failure)
            target = Mock(return_value=row)
            adb = Mock(return_value=self.ime_state(current='other.keyboard/.IME' if failure == 'ime-ownership' else keyboard, selected=keyboard))
            connection = Mock()
            if failure == 'input-connection-changed': connection.check.side_effect = EvidenceFailure(failure)
            with contextlib.redirect_stdout(io.StringIO()), self.subTest(failure=failure),                     patch('system_ime.time.monotonic', return_value=0), self.assertRaises(EvidenceFailure) as caught:
                tap_ime_key(adb, Mock(), lambda _: True, self.activity_state, target, keyboard, 'a', connection,
                            KeyboardGeometryGuard(tree_signature(base)), deadline=10, family='gboard-package')
            self.assertEqual(caught.exception.label, failure)
            self.assertEqual(target.call_count, 1)
            self.assertTrue(all(call.args[:3] == ('shell', 'dumpsys', 'input_method') for call in adb.call_args_list))

    def test_late_or_newly_changed_complete_layout_cannot_reach_touch(self):
        keyboard = 'com.google.android.inputmethod.latin/.LatinIME'
        for late in (False, True):
            base = self.gboard_tree()
            changed = dict(base, request='a', status='key-ready', provider='gboard-qwerty-key')
            changed['layout'] = [key[:] for key in base['layout']]
            changed['layout'][0][0] += 1
            changed['key'] = changed['layout'][0]
            now, reads = [0.0], []
            def target():
                reads.append(1)
                if late: now[0] = 10
                return changed
            adb = Mock(return_value=self.ime_state(current=keyboard, selected=keyboard))
            with contextlib.redirect_stdout(io.StringIO()), patch('system_ime.time.monotonic', side_effect=lambda: now[0]),                     patch('system_ime.time.sleep'), self.subTest(late=late), self.assertRaises(EvidenceFailure) as caught:
                tap_ime_key(adb, Mock(), lambda _: True, self.activity_state, target, keyboard, 'a',
                            geometry=KeyboardGeometryGuard(tree_signature(base)), deadline=10, family='gboard-package')
            self.assertEqual(caught.exception.label, 'virtual-tree-late' if late else 'keyboard-geometry-changed')
            self.assertEqual(len(reads), 1 if late else 2)
            self.assertTrue(all(call.args[:3] == ('shell', 'dumpsys', 'input_method') for call in adb.call_args_list))

    @staticmethod
    def served_connection(identity='abc123'):
        return ('  mServedInputConnection=RemoteInputConnectionImpl{connection=dev.khor.rebuild.terminal.TerminalInput@'
                + identity + ' mDeactivateRequested=false mServedView=dev.khor.rebuild.terminal.TerminalView{synthetic}}\n')

    def test_initial_binding_transition_discards_tree_then_requires_two_new_consistent_trees(self):
        keyboard = 'system.keyboard/.LatinIME'
        connected = self.ime_state() + self.served_connection()
        pending = connected.replace('mCurId=' + keyboard, 'mCurId=null').replace('mCurMethod=synthetic-bound-invoker', 'mCurMethod=null')
        guard = InputConnectionGuard()
        guard.check(connected)
        states = iter((self.activity_state(), self.activity_state(ime_visible=False),
                       self.activity_state(), self.activity_state()))
        adb = Mock(side_effect=(connected, pending, connected, connected))
        observe = Mock(side_effect=[self.tree()] * 4)
        now = [0.0]
        def query(_):
            return ime.initial_keyboard_observation(adb, Mock(), lambda: next(states), observe, keyboard, guard)
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            result = prepare_keyboard(query, 1, clock=lambda: now[0], pause=lambda dt: now.__setitem__(0, now[0] + dt))
        self.assertEqual(result, tree_signature(self.tree()))
        self.assertEqual(observe.call_count, 4)
        report = json.loads(output.getvalue().splitlines()[-1])
        self.assertEqual(report['state']['ime_preparing'], 1)
        self.assertTrue(report['state']['stable'])
        self.assertEqual(guard.original, 'abc123')
        self.assertTrue(all(call.args == ('keyboard',) for call in observe.call_args_list))
        self.assertTrue(all(call.args == ('shell', 'dumpsys', 'input_method') for call in adb.call_args_list))

    def test_initial_pending_never_hides_changed_connection_owner_or_lifecycle(self):
        keyboard = 'system.keyboard/.LatinIME'
        connected = self.ime_state() + self.served_connection()
        bad = (connected.replace('@abc123', '@def456'),
               connected.replace('mCurId=' + keyboard, 'mCurId=other.keyboard/.IME'),
               connected.replace('      mCurId=' + keyboard + '\n', ''),
               connected.replace('mHasMainConnection=true', 'mHasMainConnection=unknown'),
               connected.replace(self.served_connection(), ''))
        for method in bad:
            guard = InputConnectionGuard(); guard.check(connected)
            observe = Mock(return_value=self.tree())
            with self.subTest(kind='method'), self.assertRaises(EvidenceFailure):
                ime.initial_keyboard_observation(Mock(return_value=method), Mock(),
                    lambda: self.activity_state(ime_visible=False), observe, keyboard, guard)
            self.assertEqual(observe.call_count, 1)
        for change in (dict(bytes=1), dict(events=1), dict(pause=1), dict(resume=2), dict(stop=1),
                       dict(readonly=True), dict(focused=False), dict(accepting=False), dict(ime_visible='unknown')):
            guard = InputConnectionGuard(); guard.check(connected)
            with self.subTest(change=change), self.assertRaises(EvidenceFailure):
                ime.initial_keyboard_observation(Mock(return_value=connected), Mock(),
                    lambda: self.activity_state(**change), Mock(return_value=self.tree()), keyboard, guard)

    def test_initial_pending_does_not_mask_unsafe_tree_or_repin_absent_original(self):
        connected = self.ime_state() + self.served_connection()
        method = connected.replace('mCurMethod=synthetic-bound-invoker', 'mCurMethod=null')
        for status in ('key-ambiguous', 'key-occluded', 'qwerty-key-covered', 'observer-not-enabled'):
            guard = InputConnectionGuard(); guard.check(connected)
            row = self.tree(status=status)
            with contextlib.redirect_stdout(io.StringIO()):
                result = ime.initial_keyboard_observation(Mock(return_value=method), Mock(),
                    lambda: self.activity_state(ime_visible=False), Mock(return_value=row),
                    'system.keyboard/.LatinIME', guard)
            self.assertEqual(result['status'], status)
            with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure):
                prepare_keyboard(lambda _: result, 1, clock=lambda: 0,
                    pause=lambda _: self.fail('unsafe initial tree retried'))
        guard = InputConnectionGuard()
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure):
            ime.initial_keyboard_observation(Mock(return_value=connected), Mock(), self.activity_state,
                Mock(return_value=self.tree()), 'system.keyboard/.LatinIME', guard)
        self.assertIsNone(guard.original)

    def test_initial_pending_cannot_be_selected_after_deadline_or_during_a_key(self):
        row = self.tree(status='observer-ime-preparing')
        now = [0.0]
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure) as caught:
            prepare_keyboard(lambda _: row, .1, clock=lambda: now[0], pause=lambda dt: now.__setitem__(0, now[0] + dt))
        self.assertEqual(caught.exception.label, 'initial-ime-ready-timeout')
        self.assertGreaterEqual(now[0], .1)
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure) as caught:
            prepare_keyboard(lambda _: row, 1, clock=lambda: 0,
                             pause=lambda _: self.fail('per-key IME loss was retried'), phase='a')
        self.assertEqual(caught.exception.label, 'observer-protocol')

    def test_keyboard_must_have_two_fresh_stable_whole_trees_before_any_touch(self):
        now = [0.0]
        rows = iter((self.tree(status='virtual-keys-missing', virtual_keys=0, text_entry_keys=0),
                     self.tree(), self.tree(rotation=1), self.tree(rotation=1)))
        requests = []
        def query(request):
            requests.append(request)
            return next(rows)
        with contextlib.redirect_stdout(io.StringIO()):
            prepared = prepare_keyboard(query, 1, clock=lambda: now[0], pause=lambda dt: now.__setitem__(0, now[0] + dt))
        self.assertEqual(requests, ['keyboard'] * 4)
        self.assertEqual(prepared, tree_signature(self.tree(rotation=1)))
        guard = KeyboardGeometryGuard(prepared)
        guard.check(self.target(rotation=1, key=[0, 10, 20, 30]))
        with self.assertRaises(EvidenceFailure):
            guard.check(self.target(rotation=1, key=[1, 10, 21, 30]))

    def test_virtual_tree_timeout_is_not_key_selection_and_never_gets_a_fresh_budget(self):
        for status, label in (('window-missing', 'virtual-tree-window-timeout'),
                              ('virtual-keys-missing', 'virtual-tree-keys-timeout'),
                              ('key-description-unsupported', 'virtual-tree-description-timeout')):
            now = [0.0]
            with self.subTest(status=status), contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure) as caught:
                prepare_keyboard(lambda _: self.tree(status=status), .1, clock=lambda: now[0],
                                 pause=lambda dt: now.__setitem__(0, now[0] + dt))
            self.assertEqual(caught.exception.label, label)
            self.assertEqual(now[0], .1)
        now = [0.0]
        def late(_):
            now[0] = 1.0
            return self.tree()
        with self.assertRaises(EvidenceFailure) as caught:
            prepare_keyboard(late, 1, clock=lambda: now[0], pause=lambda _: None)
        self.assertEqual(caught.exception.label, 'virtual-tree-late')

    def test_ambiguous_occluded_unconfigured_or_exploration_tree_never_retries(self):
        for change, label in ((dict(status='key-ambiguous'), 'key-ambiguous'),
                              (dict(status='key-occluded'), 'key-occluded'),
                              (dict(touch_exploration=True), 'touch-exploration-enabled'),
                              (dict(include_unimportant=False), 'observer-not-enabled'),
                              (dict(interactive_windows=False), 'observer-not-enabled'),
                              (dict(accessibility_enabled=False), 'observer-not-enabled')):
            calls = []
            def query(request):
                calls.append(request)
                return self.tree(**change)
            with self.subTest(change=change), contextlib.redirect_stdout(io.StringIO()), self.assertRaises(EvidenceFailure) as caught:
                prepare_keyboard(query, 1, clock=lambda: 0, pause=lambda _: self.fail('unsafe tree retried'))
            self.assertEqual(caught.exception.label, label)
            self.assertEqual(calls, ['keyboard'])
        for changes in (dict(virtual_keys=0), dict(keys=[[0, 10, 20, 30]] * 3), dict(keys=[[0, 10, 101, 30]] * 3)):
            with self.subTest(changes=changes), self.assertRaises(EvidenceFailure):
                tree_signature(self.tree(**changes))

    def test_text_entry_role_is_distinct_from_literal_class_and_non_entry_actions(self):
        # Optimized runtime class strings are not a role proof. Only metadata
        # counters are public; candidate/toolbar labels never reach this report.
        private = 'private-control-text-not-exported'
        rows = iter((self.tree(raw_class=private, description=private), self.tree(raw_class=private, description=private)))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            prepare_keyboard(lambda _: next(rows), 1, clock=lambda: 0, pause=lambda _: None)
        self.assertNotIn(private, output.getvalue())
        report = json.loads(output.getvalue().splitlines()[0])['state']
        self.assertEqual(report['virtual_keys'], 30)
        self.assertEqual(report['literal_class_keys'], 0)
        self.assertEqual(report['non_entry_click_actions'], 3)
        self.assertNotIn('label', report)
        for change in (dict(text_entry_keys=0), dict(text_entry_without_click=31),
                       dict(non_entry_click_actions=2049), dict(clickable_without_action=True)):
            with self.subTest(change=change), self.assertRaises(EvidenceFailure):
                prepare_keyboard(lambda _: self.tree(**change), 1, clock=lambda: 0,
                                 pause=lambda _: self.fail('inconsistent metadata retried'))

    def test_orientation_or_ime_window_change_never_reuses_an_old_key_position(self):
        guard = KeyboardGeometryGuard()
        guard.check(self.target())
        guard.check(self.target(request='b', key=[40, 20, 60, 40]))
        for changes in (dict(window=[0, 1, 100, 101]), dict(rotation=1), dict(display=1)):
            with self.subTest(changes=changes), self.assertRaises(EvidenceFailure):
                guard.check(self.target(**changes))

    def test_input_connection_identity_is_required_stable_and_never_logged(self):
        guard = InputConnectionGuard()
        original = '  mServedInputConnection=RemoteInputConnectionImpl{connection=dev.khor.rebuild.terminal.TerminalInput@abc123 mDeactivateRequested=false mServedView=dev.khor.rebuild.terminal.TerminalView{view-flags}}\n'
        guard.check(original)
        guard.check(original.replace('view-flags', 'updated-view-flags'))
        for state in ('', original + original, '  mServedInputConnection=null\n', original.replace('false', 'true'),
                      original.replace('@abc123', '@def456')):
            with self.subTest(state=state), self.assertRaises(EvidenceFailure) as caught:
                guard.check(state)
            self.assertIn(caught.exception.label, ('input-connection-unconfirmed', 'input-connection-changed'))
            self.assertNotIn('abc123', str(caught.exception))

    def test_one_observer_connection_serves_fresh_queries_and_cleans_up_on_failure(self):
        process = Mock()
        process.poll.return_value = None
        reports = iter((dict(request='startup', status='ready', sequence=0),
                        dict(self.target(), sequence=1),
                        dict(self.target(), sequence=1),  # stale reply is not reused
                        dict(self.target(), sequence=2)))
        calls = []
        def adb(*args):
            calls.append(args)
            if args[-2:] == ('ls', 'files'): return 'ime-automation.json'
            if args[-2:] == ('cat', 'files/ime-automation.json'): return json.dumps(next(reports))
            return ''
        with patch('system_ime.subprocess.Popen', return_value=process) as launch, \
                patch('system_ime.time.monotonic', return_value=0), patch('system_ime.time.sleep'):
            with self.assertRaisesRegex(RuntimeError, 'controlled-body-failure'):
                with continuous_automation(adb, 'emulator-5554', 'system.keyboard/.LatinIME', 10) as query:
                    self.assertEqual(query('a')['sequence'], 1)
                    self.assertEqual(query('a')['sequence'], 2)
                    raise RuntimeError('controlled-body-failure')
        launch.assert_called_once()
        command = launch.call_args.args[0]
        self.assertIn('instrument', command)
        self.assertIn('10000', command)  # one original deadline, not per-key timers
        self.assertNotIn('uiautomator', command)
        self.assertIn(('shell', 'run-as', PACKAGE, 'touch', 'files/ime-request-stop'), calls)
        # Startup proves the atomic report exists. Subsequent polls must read
        # it freshly without another ADB process solely to list that same file.
        self.assertEqual(sum(call[-2:] == ('ls', 'files') for call in calls), 1)
        self.assertEqual(sum(call[-2:] == ('cat', 'files/ime-automation.json') for call in calls), 4)
        self.assertFalse(any('touchscreen' in call for call in calls))
        process.wait.assert_called_once_with(timeout=2)

    def test_fresh_steady_report_still_obeys_original_deadline(self):
        process, clock, calls = Mock(), [0], []
        process.poll.return_value = None
        reads = 0
        def adb(*args):
            nonlocal reads
            calls.append(args)
            if args[-2:] == ('ls', 'files'): return 'ime-automation.json'
            if args[-2:] == ('cat', 'files/ime-automation.json'):
                reads += 1
                if reads == 1: return json.dumps(dict(request='startup', status='ready', sequence=0))
                clock[0] = 11
                return json.dumps(dict(self.target(), sequence=1))
            return ''
        with patch('system_ime.subprocess.Popen', return_value=process), \
                patch('system_ime.time.monotonic', side_effect=lambda: clock[0]):
            with self.assertRaises(EvidenceFailure) as caught:
                with continuous_automation(adb, 'emulator-5554', 'system.keyboard/.LatinIME', 10) as query:
                    query('a')
        self.assertEqual(caught.exception.label, 'observer-deadline')
        self.assertEqual(sum(call[-2:] == ('ls', 'files') for call in calls), 1)
        process.wait.assert_called_once_with(timeout=2)

    def test_missing_established_report_fails_without_restarting_or_extra_poll(self):
        process, calls = Mock(), []
        process.poll.return_value = None
        reads = 0
        def adb(*args):
            nonlocal reads
            calls.append(args)
            if args[-2:] == ('ls', 'files'): return 'ime-automation.json'
            if args[-2:] == ('cat', 'files/ime-automation.json'):
                reads += 1
                if reads == 1: return json.dumps(dict(request='startup', status='ready', sequence=0))
                raise EvidenceFailure('adb-command')
            return ''
        with patch('system_ime.subprocess.Popen', return_value=process) as launch, \
                patch('system_ime.time.monotonic', return_value=0):
            with self.assertRaises(EvidenceFailure) as caught:
                with continuous_automation(adb, 'emulator-5554', 'system.keyboard/.LatinIME', 10) as query:
                    query('a')
        self.assertEqual(caught.exception.label, 'adb-command')
        self.assertEqual(reads, 2)
        self.assertEqual(sum(call[-2:] == ('ls', 'files') for call in calls), 1)
        launch.assert_called_once()
        process.wait.assert_called_once_with(timeout=2)

    def test_late_observer_startup_reply_never_extends_original_deadline(self):
        process = Mock()
        def adb(*args):
            if args[-2:] == ('ls', 'files'): return 'ime-automation.json'
            if args[-2:] == ('cat', 'files/ime-automation.json'):
                return json.dumps(dict(request='startup', status='ready', sequence=0))
            return ''
        with patch('system_ime.subprocess.Popen', return_value=process), \
                patch('system_ime.time.monotonic', side_effect=(0, 0, 0, 11)):
            with self.assertRaises(EvidenceFailure) as caught:
                with continuous_automation(adb, 'emulator-5554', 'system.keyboard/.LatinIME', 10):
                    self.fail('late observer was accepted')
        self.assertEqual(caught.exception.label, 'observer-deadline')
        process.wait.assert_called_once_with(timeout=2)

    def test_candidate_or_onboarding_button_is_not_a_real_latin_key(self):
        for provider in ('android.widget.Button', 'candidate', None):
            with self.subTest(provider=provider), self.assertRaises(EvidenceFailure):
                automation_target(self.target(provider=provider), 'a')




class ActivityFailurePriorityTest(unittest.TestCase):
    def test_wrong_input_remains_primary_before_next_touch(self):
        with contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(EvidenceFailure) as caught:
                require_activity_report({'stage': 'FAIL-wrong-input', 'focused': False})
        self.assertEqual(caught.exception.label, 'activity-wrong-input')


class InitialChangeDiagnosticsTest(unittest.TestCase):
    def test_object_lifecycle_scope_and_visibility_are_independent_evidence(self):
        base=dict(resume=1,pause=0,stop=0,ime_visible=True,authorize_reset_calls=1,
                  hold_reset_calls=0,clear_reset_calls=1,sink_reset_calls=0)
        visibility=ime.initial_change_summary(base,dict(base,ime_visible=False))
        self.assertTrue(visibility['visibility_changed'])
        self.assertFalse(visibility['input_object_changed'])
        self.assertFalse(visibility['lifecycle_changed'])
        self.assertFalse(visibility['authorization_scope_reset'])
        object_change=ime.initial_change_summary(base,dict(base,ime_visible=False),object_changed=True)
        self.assertTrue(object_change['input_object_changed'])
        self.assertFalse(object_change['lifecycle_changed'])
        self.assertTrue(ime.initial_change_summary(base,dict(base,pause=1))['lifecycle_changed'])
        self.assertTrue(ime.initial_change_summary(base,dict(base,clear_reset_calls=2))['authorization_scope_reset'])
        self.assertEqual(ime.initial_change_summary({},base)['authorization_scope_reset'],'unobserved')

    def test_visibility_only_is_pending_but_real_object_replacement_still_fails_without_repin(self):
        fixture=SystemImeControls()
        connected=fixture.ime_state()+fixture.served_connection()
        for replaced in (False,True):
            guard=InputConnectionGuard();guard.check(connected)
            original=guard.original
            method=connected.replace('@abc123','@def456') if replaced else connected
            observer=Mock(return_value=fixture.tree())
            adb=Mock(return_value=method)
            with self.subTest(replaced=replaced),contextlib.redirect_stdout(io.StringIO()):
                if replaced:
                    with self.assertRaises(EvidenceFailure) as caught:
                        ime.initial_keyboard_observation(adb,Mock(),lambda:fixture.activity_state(ime_visible=False),
                            observer,'system.keyboard/.LatinIME',guard)
                    self.assertEqual(caught.exception.label,'input-connection-changed')
                else:
                    result=ime.initial_keyboard_observation(adb,Mock(),lambda:fixture.activity_state(ime_visible=False),
                        observer,'system.keyboard/.LatinIME',guard)
                    self.assertEqual(result['status'],'observer-ime-preparing')
            self.assertEqual(guard.original,original)
            observer.assert_called_once_with('keyboard')
            self.assertEqual(adb.call_count,1)
            self.assertEqual(adb.call_args.args,('shell','dumpsys','input_method'))

    def test_new_counters_are_bounded_and_never_export_unknown_fields(self):
        row=dict(authorize_reset_calls=1,hold_reset_calls=True,clear_reset_calls=10001,
                 sink_reset_calls=-1,private_instance='never-output')
        result=evidence_summary(row)
        self.assertEqual(result['authorize_reset_calls'],1)
        for key in ('hold_reset_calls','clear_reset_calls','sink_reset_calls'):
            self.assertEqual(result[key],'out-of-range')
        self.assertNotIn('private_instance',result)


class InitialEditorLayoutRedTest(unittest.TestCase):
    @staticmethod
    def editor(status='key-ready',**changes):
        row=dict(request='editor',status=status,provider='terminal-view',key=[0,0,1080,2400],
                 window=[0,0,1080,2400],display=0,rotation=0,touch_exploration=False,
                 editor_identity_confirmed=True,window_focused=True)
        row.update(changes)
        return row

    def test_same_owned_initial_animation_waits_for_two_strict_stable_trees_without_touch(self):
        now=[0.0]
        moving=self.editor('editor-startup-layout',key=[0,3,1080,2403],window=[0,16,1080,2416])
        observed=Mock(side_effect=[moving,self.editor(),self.editor()])
        with contextlib.redirect_stdout(io.StringIO()):
            point=prepare_editor(observed,'editor',1,clock=lambda:now[0],
                pause=lambda seconds:now.__setitem__(0,now[0]+seconds))
        self.assertEqual(point,(540,1200))
        self.assertEqual(observed.call_count,3)
        self.assertGreater(now[0],0)
        self.assertLess(now[0],1)

    def test_startup_label_never_allows_general_overflow_other_instance_or_ime_key(self):
        for changed in [dict(key=[1,3,1081,2403]),dict(key=[0,3,1080,2390]),
                        dict(key=[0,0,1080,2400],window=[0,40,1080,2440]),
                        dict(editor_identity_confirmed=False),dict(window_focused=False),
                        dict(display=1),dict(touch_exploration=True),dict(request='a')]:
            query=Mock(return_value=self.editor('editor-startup-layout',**changed))
            with self.subTest(changed=changed),contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure):
                prepare_editor(query,changed.get('request','editor'),1,clock=lambda:0)
            self.assertEqual(query.call_count,0 if changed.get('request')=='a' else 1)
        for request in ('editor-readonly','a'):
            query=Mock(return_value=self.editor('editor-startup-layout',request=request))
            with self.subTest(request=request),self.assertRaises(EvidenceFailure):
                prepare_editor(query,request,1,clock=lambda:0)
            self.assertEqual(query.call_count,0 if request=='a' else 1)

    def test_unconfirmed_ready_editor_identity_must_not_be_touched(self):
        query=Mock(return_value=self.editor(editor_identity_confirmed=False))
        with contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure):
            prepare_editor(query,'editor',1,clock=lambda:0)
        self.assertEqual(query.call_count,1)


class InitialEditorDeadlineTest(unittest.TestCase):
    def test_animation_pending_cannot_extend_absolute_budget_or_authorize_touch(self):
        now=[0.0]
        row=InitialEditorLayoutRedTest.editor('editor-startup-layout',key=[0,3,1080,2403],window=[0,16,1080,2416])
        query=Mock(return_value=row)
        with contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure) as caught:
            prepare_editor(query,'editor',.3,clock=lambda:now[0],pause=lambda n:now.__setitem__(0,now[0]+n))
        self.assertEqual(caught.exception.label,'editor-readiness-timeout')
        self.assertEqual(now[0],.3)
        self.assertEqual(query.call_count,2)

    def test_two_trees_cannot_hide_changed_rotation_or_general_geometry(self):
        for change in [dict(rotation=1),dict(window=[0,0,1081,2400]),dict(key=[0,30,1080,2430],window=[0,30,1080,2430])]:
            query=Mock(side_effect=[InitialEditorLayoutRedTest.editor(),InitialEditorLayoutRedTest.editor(**change)])
            now=[0.0]
            with contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure):
                prepare_editor(query,'editor',1,clock=lambda:now[0],pause=lambda n:now.__setitem__(0,now[0]+n))
            self.assertEqual(query.call_count,2)


class AdbDiagnosticTest(unittest.TestCase):
    def test_failure_never_exports_command_serial_or_system_text_and_runs_once(self):
        secret = b'PRIVATE_SYSTEM_TEXT_AND_ID'
        result = subprocess.CompletedProcess([], 7, secret, secret)
        run = Mock(return_value=result); output = io.StringIO()
        with contextlib.redirect_stdout(output), self.assertRaises(EvidenceFailure) as caught:
            ime.adb_command('PRIVATE_SERIAL', ('shell','dumpsys','input_method'), run=run, clock=Mock(side_effect=[1,1.25]))
        self.assertEqual(caught.exception.label,'adb-command')
        row = json.loads(output.getvalue())
        self.assertEqual((row['command'],row['category'],row['exit_code'],row['elapsed_ms']),('input-method','remote-exit',7,250))
        self.assertNotIn('PRIVATE',output.getvalue())
        run.assert_called_once_with(['adb','-s','PRIVATE_SERIAL','shell','dumpsys','input_method'],capture_output=True,timeout=25)

    def test_composite_failing_substage_is_fixed_and_ambiguous_marker_is_unobserved(self):
        for phase in ('window','state','method'):
            err = ('PRIVATE\nKHOR_IME_FAILURE_V1:'+phase+':9\n').encode()
            row = ime.adb_failure_summary('initial-context',subprocess.CompletedProcess([],9,b'PRIVATE',err),.3)
            self.assertEqual(row['substage'],phase)
            self.assertNotIn('PRIVATE',json.dumps(row))
        for err in (b'KHOR_IME_FAILURE_V1:identity:9\n', b'KHOR_IME_FAILURE_V1:method:0\n',
                    b'KHOR_IME_FAILURE_V1:method:9999\n', b'KHOR_IME_FAILURE_V1:method:1\n'*2):
            self.assertEqual(ime.adb_failure_summary('initial-context',subprocess.CompletedProcess([],1,b'',err),0)['substage'],'unobserved')

    def test_error_categories_are_fixed_and_permissions_keep_original_failure(self):
        for text,kind in [(b'Permission denied','permission'),(b'error: device offline','device-offline'),
                (b'no devices/emulators found','device-missing'),(b'error: closed','transport-closed'),
                (b'error: timed out','service-timeout'),(b'PRIVATE_ARBITRARY_TEXT','remote-exit')]:
            with self.subTest(kind=kind):
                row=ime.adb_failure_summary('input-method',subprocess.CompletedProcess([],1,b'',text),0)
                self.assertEqual(row['category'],kind)
        normal_dump=ime.adb_failure_summary('input-method',subprocess.CompletedProcess([],1,b'normal field: closed device offline',b'PRIVATE'),0)
        self.assertEqual(normal_dump['category'],'remote-exit')
        with contextlib.redirect_stdout(io.StringIO()),self.assertRaises(EvidenceFailure) as caught:
            ime.adb_command('unused',('shell','dumpsys','window'),run=Mock(return_value=subprocess.CompletedProcess([],1,b'',b'Permission denied')))
        self.assertEqual(caught.exception.label,'adb-permission')

    def test_timeout_launch_and_signal_have_no_second_call_or_private_exception_text(self):
        for error,kind in [(subprocess.TimeoutExpired(['PRIVATE'],25,output=b'PRIVATE',stderr=b'PRIVATE'),'timeout'),
                (OSError('PRIVATE'),'launch')]:
            run=Mock(side_effect=error); output=io.StringIO()
            with contextlib.redirect_stdout(output),self.assertRaises(type(error)):
                ime.adb_command('PRIVATE',('shell','dumpsys','input_method'),run=run,clock=Mock(side_effect=[0,25]))
            self.assertEqual(json.loads(output.getvalue())['category'],kind)
            self.assertNotIn('PRIVATE',output.getvalue());run.assert_called_once()
        row=ime.adb_failure_summary('other',subprocess.CompletedProcess([],-9,b'',b''),0)
        self.assertEqual((row['category'],row['exit_code']),('signal',-9))

    def test_success_is_unchanged_silent_and_not_retried(self):
        output=io.StringIO();run=Mock(return_value=subprocess.CompletedProcess([],0,b'  exact-data\n',b''))
        with contextlib.redirect_stdout(output):
            value=ime.adb_command('unused',('shell','run-as',PACKAGE,'cat','files/system-ime.json'),run=run)
        self.assertEqual(value,'exact-data');self.assertEqual(output.getvalue(),'');run.assert_called_once()

    def test_pre_touch_method_failure_remains_visible_and_cannot_reach_a_touch(self):
        for failure in ('adb-command','adb-permission'):
            adb=Mock(side_effect=EvidenceFailure(failure));output=io.StringIO()
            row=SystemImeControls.activity_state(bytes=1,events=1)
            with contextlib.redirect_stdout(output),self.assertRaises(EvidenceFailure) as caught:
                tap_ime_key(adb,Mock(),lambda r:True,Mock(return_value=row),SystemImeControls.target('b'),
                    'system.keyboard/.LatinIME','b')
            self.assertEqual(caught.exception.label,failure)
            reports=[json.loads(line) for line in output.getvalue().splitlines()]
            report=next(r for r in reports if r.get('evidence')=='pre-touch-b')
            self.assertEqual(report['ownership'],dict(verified=False,status=failure))
            self.assertEqual(report['state']['bytes'],1)
            adb.assert_called_once_with('shell','dumpsys','input_method')

    def test_composite_command_stops_at_the_first_failed_read_without_executing_later_reads(self):
        # Exercise only the fixed shell structure with local synthetic functions;
        # no adb/device/system service is invoked by this pure test.
        if sys.platform == 'win32':self.skipTest('POSIX shell structure')
        adb=Mock(return_value=SystemImeControls().initial_context_frame())
        ime.initial_context(adb);command=adb.call_args.args[1]
        command=command.replace('dumpsys window','probe window').replace('run-as '+PACKAGE+' cat files/system-ime.json','probe state').replace('dumpsys input_method','probe method')
        for phase,earlier in [('window',[]),('state',['window']),('method',['window','state'])]:
            prefix="probe() { printf '%s\\n' \"$1\"; [ \"$1\" != "+phase+" ]; }; "
            result=subprocess.run(['/bin/sh','-c',prefix+command],capture_output=True,check=False)
            self.assertEqual(result.returncode,1)
            self.assertIn(('KHOR_IME_FAILURE_V1:'+phase+':1').encode(),result.stderr)
            observed=[line for line in result.stdout.decode().splitlines() if line in ('window','state','method')]
            self.assertEqual(observed,earlier+[phase])


if __name__ == '__main__': unittest.main()
