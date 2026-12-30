"""Execute only build.sh's configuration preamble; no compiler/SDK/device call."""
import os
from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / 'apps/mobile/ios/build.sh'


def wiring(mode):
    # Stop before the first build command. Stub its sole directory creation;
    # execute the real case/output-path/feature selection without file writes.
    prefix, _ = SCRIPT.read_text().split('\ncargo build --locked --target', 1)
    body = 'mkdir() { return 0; }\n' + prefix + r'''
printf '%s\n' "$sdk" "$app" "$features"
printf '%s\n' ${extra[@]+"${extra[@]}"}
'''
    process = subprocess.run(['bash', '-c', body, str(SCRIPT), mode], cwd=ROOT,
                             env=dict(PATH=os.environ['PATH'], CARGO_TARGET_DIR='/synthetic-khor-target'),
                             capture_output=True, text=True, timeout=5, check=True)
    rows = process.stdout.splitlines()
    extra = [row for row in rows[3:] if row]
    definitions = {extra[index + 1] for index, item in enumerate(extra) if item == '-D'}
    files = {item for item in extra if item.endswith('.swift')}
    return rows[0], rows[1], rows[2], definitions, files


class IosFixtureWiring(unittest.TestCase):
    def test_handoff_and_ttl_use_disjoint_test_files_defines_and_artifacts(self):
        handoff = wiring('task-handoff-fixture')
        self.assertEqual(handoff[0], 'iphonesimulator')
        self.assertEqual(handoff[1], '/synthetic-khor-target/khor-ios/task-handoff-fixture/KhorTerminal.app')
        self.assertEqual(handoff[2], 'native')
        self.assertEqual(handoff[3], {'KHOR_TASK_TEST', 'KHOR_TASK_HANDOFF_TEST'})
        self.assertEqual(handoff[4], {'apps/mobile/ios/Tests/TaskTests.swift', 'apps/mobile/ios/Tests/TaskRefHandoffTests.swift'})
        for mode in ('file-ttl-test', 'file-ttl-fixture'):
            ttl = wiring(mode)
            self.assertEqual(ttl[0], 'iphonesimulator')
            self.assertEqual(ttl[1], '/synthetic-khor-target/khor-ios/file-ttl-fixture/KhorTerminal.app')
            self.assertEqual(ttl[2], 'native')
            self.assertEqual(ttl[3], {'KHOR_TASK_TEST', 'KHOR_FILE_TTL_TEST'})
            self.assertEqual(ttl[4], {'apps/mobile/ios/Tests/FileTtlTests.swift'})
            self.assertNotEqual(ttl[1], handoff[1])

    def test_artifact_refusal_is_separate_and_does_not_enable_other_apps(self):
        for mode in ('artifact-refusal-test','artifact-refusal-fixture'):
            sdk,path,features,definitions,files=wiring(mode)
            self.assertEqual((sdk,features),('iphonesimulator','native'))
            self.assertEqual(path,'/synthetic-khor-target/khor-ios/artifact-refusal-fixture/KhorTerminal.app')
            self.assertEqual(definitions,{'KHOR_DETACHED_TEST','KHOR_ARTIFACT_REFUSAL_TEST'})
            self.assertEqual(files,{'apps/mobile/ios/Tests/DetachedTests.swift','apps/mobile/ios/Tests/ArtifactRefusalTests.swift'})
        for mode in ('detached-fixture','creator-fixture','device','device-qa','simulator'):
            _,_,_,definitions,files=wiring(mode)
            self.assertNotIn('KHOR_ARTIFACT_REFUSAL_TEST',definitions)
            self.assertNotIn('apps/mobile/ios/Tests/ArtifactRefusalTests.swift',files)

    def test_original_task_gate_keeps_its_original_dispatch(self):
        for mode in ('task-test', 'task-fixture'):
            sdk, _, features, definitions, files = wiring(mode)
            self.assertEqual((sdk, features), ('iphonesimulator', 'native'))
            self.assertEqual(definitions, {'KHOR_TASK_TEST'})
            self.assertEqual(files, {'apps/mobile/ios/Tests/TaskTests.swift'})

    def test_non_qa_device_and_simulator_include_no_test_defines_or_files(self):
        for mode, expected_sdk in (('device', 'iphoneos'), ('simulator', 'iphonesimulator')):
            sdk, _, features, definitions, files = wiring(mode)
            self.assertEqual((sdk, features), (expected_sdk, 'native'))
            self.assertEqual(definitions, set())
            self.assertEqual(files, set())

    def test_device_qa_is_diagnostics_only_without_fixture_entry(self):
        sdk, _, features, definitions, files = wiring('device-qa')
        self.assertEqual((sdk, features), ('iphoneos', 'native,device-qa'))
        self.assertEqual(definitions, {'KHOR_DEVICE_QA'})
        self.assertEqual(files, set())


if __name__ == '__main__':
    unittest.main()
