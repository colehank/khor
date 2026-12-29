"""Parser and physical-device refusal controls only; never issue ADB commands."""
import sys
sys.dont_write_bytecode = True
import unittest
import subprocess
from pathlib import Path
from system_ime import EvidenceFailure, PACKAGE, emulator_only, isolated_avd, key_node, owned_probe, require_ime_owner


class SystemImeControls(unittest.TestCase):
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
