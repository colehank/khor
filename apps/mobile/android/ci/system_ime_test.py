"""Parser and physical-device refusal controls only; never issue ADB commands."""
import sys
sys.dont_write_bytecode = True
import unittest
import subprocess
import contextlib
import io
import json
from pathlib import Path
from system_ime import EvidenceFailure, PACKAGE, emulator_only, isolated_avd, key_node, owned_probe, require_ime_owner, tap_ime_key, evidence_summary, report_evidence, exact_failure, wait_state


class SystemImeControls(unittest.TestCase):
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
        xml = '<hierarchy>' + self.node() + '</hierarchy>'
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
        xml = '<hierarchy>' + self.node(label='Space') + '</hierarchy>'
        calls, output = [], io.StringIO()
        def adb(*args):
            calls.append(args)
            return self.ime_state()
        row = self.activity_state(bytes=2, events=2, ime_visible=False)
        with contextlib.redirect_stdout(output), self.assertRaises(EvidenceFailure) as caught:
            tap_ime_key(adb, lambda: None, lambda state: state['ime_visible'], lambda: row,
                        xml, 'system.keyboard/.LatinIME', 'space')
        self.assertEqual(caught.exception.label, 'ime-connection-changed')
        report = json.loads(output.getvalue())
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
    def node(package='system.keyboard', label='a', enabled='true', clickable='true', bounds='[10,20][30,40]', cls='ordinary.Button'):
        return '<node class="' + cls + '" package="' + package + '" content-desc="' + label + '" enabled="' + enabled + '" clickable="' + clickable + '" bounds="' + bounds + '"/>'

    def test_candidate_or_onboarding_button_is_not_a_real_latin_key(self):
        # The same IME owns candidate/onboarding UI; package+clickable is
        # insufficient evidence that this target is a physical keyboard key.
        with self.assertRaises(EvidenceFailure):
            key_node('<hierarchy>' + self.node(cls='android.widget.Button') + '</hierarchy>',
                     'system.keyboard', 'a')

    def test_only_actual_interactive_keyboard_nodes_supply_coordinates(self):
        node = self.node()
        self.assertEqual(key_node('<hierarchy>' + node + '</hierarchy>', 'system.keyboard', 'a'), (20, 30))
        self.assertEqual(key_node('<hierarchy>' + self.node(label='Space') + '</hierarchy>', 'system.keyboard', 'space'), (20, 30))
        self.assertEqual(key_node('<hierarchy>' + self.node(clickable='false', cls='com.android.inputmethod.keyboard.Key') + '</hierarchy>', 'system.keyboard', 'a'), (20, 30))
        for bad in (self.node(package='owned.app'), self.node(enabled='false'),
                    self.node(clickable='false'), self.node(package='owned.app', clickable='false', cls='com.android.inputmethod.keyboard.Key'), self.node(bounds='[0,0][0,0]'),
                    self.node(label='English (US)'), self.node(label='prefilled text'), node + node):
            with self.subTest(node=bad), self.assertRaises(EvidenceFailure):
                key_node('<hierarchy>' + bad + '</hierarchy>', 'system.keyboard', 'a')

    def test_failure_labels_are_fixed_and_distinct(self):
        for xml, expected in (
                ('<hierarchy/>', 'ime-window-missing'),
                ('<hierarchy>' + self.node(clickable='false') + '</hierarchy>', 'virtual-keys-missing'),
                ('<hierarchy>' + self.node(label='English (US)') + '</hierarchy>', 'key-description-unsupported'),
                ('<hierarchy>' + self.node(label='Space') * 2 + '</hierarchy>', 'key-ambiguous')):
            with self.subTest(expected=expected), self.assertRaises(EvidenceFailure) as caught:
                key_node(xml, 'system.keyboard', 'space')
            self.assertEqual(caught.exception.label, expected)


if __name__ == '__main__': unittest.main()
