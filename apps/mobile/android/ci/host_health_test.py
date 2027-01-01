"""Owned host-health controls use synthetic /proc files; no ADB or emulator."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import Mock,patch
import host_health as health
import system_ime as ime


class HostHealthControls(unittest.TestCase):
    def fixture(self,root):
        proc=root/'proc';(proc/'42').mkdir(parents=True);(proc/'self').mkdir()
        (proc/'42/stat').write_text('42 (PRIVATE_NAME) '+' '.join(['S']+['0']*18+['123']+['0']*5))
        (proc/'meminfo').write_text('PRIVATE_IGNORED: PRIVATE\nMemTotal: 8000 kB\nMemAvailable: 2000 kB\nSwapTotal: 1000 kB\nSwapFree: 800 kB\n')
        (proc/'self/cgroup').write_text('0::/PRIVATE_CGROUP\n')
        sysfs=root/'sysfs';group=sysfs/'PRIVATE_CGROUP';group.mkdir(parents=True)
        (group/'memory.events').write_text('low 0\nhigh 2\nmax 3\noom 4\noom_kill 1\n')
        (group/'memory.current').write_text('1024');(group/'memory.max').write_text('4096')
        return proc,sysfs,dict(pid=42,start=123,cgroup=health.cgroup(proc,sysfs))

    def test_owned_live_exited_reused_and_zombie_are_distinct_without_private_text(self):
        with tempfile.TemporaryDirectory() as directory:
            proc,sysfs,anchor=self.fixture(Path(directory))
            for mutate,wanted in ((None,'same_alive'),('reused','identity_changed'),('zombie','zombie'),('missing','not_present')):
                if mutate=='reused':anchor['start']=122
                elif mutate=='zombie':
                    anchor['start']=123
                    path=proc/'42/stat';path.write_text(path.read_text().replace(') S ',') Z '))
                elif mutate=='missing':(proc/'42/stat').unlink()
                value=health.snapshot(anchor,'first-adb-failure',proc=proc,sysfs=sysfs)
                self.assertEqual(value['owned_process'],wanted)
                self.assertNotIn('PRIVATE',json.dumps(value));self.assertNotIn('pid',value)
                self.assertEqual(value['app_health'],'unobserved');self.assertEqual(value['adb_server_health'],'unobserved')

    def test_cgroup_delta_is_scope_bound_not_proof_the_owned_process_was_oom_killed(self):
        with tempfile.TemporaryDirectory() as directory:
            proc,sysfs,anchor=self.fixture(Path(directory));path=sysfs/'PRIVATE_CGROUP/memory.events'
            path.write_text('high 2\nmax 3\noom 5\noom_kill 2\n')
            value=health.snapshot(anchor,'first-adb-failure',proc=proc,sysfs=sysfs)
            self.assertEqual((value['cgroup_oom_delta'],value['cgroup_oom_kill_delta']),(1,1))
            self.assertEqual(value['owned_process'],'same_alive')
            anchor['cgroup']['identity']='/DIFFERENT'
            value=health.snapshot(anchor,'first-adb-failure',proc=proc,sysfs=sysfs)
            self.assertNotIn('cgroup_oom_kill_delta',value)
            self.assertEqual(value['cgroup_counter_relation'],'changed_or_missing')

    def test_counter_reset_missing_metrics_and_exit_status_stay_explicit(self):
        with tempfile.TemporaryDirectory() as directory:
            proc,sysfs,anchor=self.fixture(Path(directory))
            (sysfs/'PRIVATE_CGROUP/memory.events').write_text('oom 0\noom_kill 0\n')
            (proc/'meminfo').unlink()
            value=health.snapshot(anchor,'before-cleanup',proc=proc,sysfs=sysfs,exit_status=137)
            self.assertEqual(value['cgroup_counter_relation'],'counter_reset')
            self.assertNotIn('host_memory_available_kib',value);self.assertEqual(value['owned_exit_status'],137)
            self.assertEqual(health.snapshot(None,'first-adb-failure',proc=proc,sysfs=sysfs)['owned_process'],'unobserved')

    def test_private_anchor_rejects_symlink_and_broad_permissions(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);root.chmod(0o700);path=root/'anchor'
            path.write_text(json.dumps(dict(pid=42,start=123,cgroup=None)));path.chmod(0o600)
            self.assertEqual(health.load(path)['pid'],42)
            link=root/'link';link.symlink_to(path)
            with self.assertRaises(OSError):health.load(link)
            path.chmod(0o644)
            with self.assertRaises(ValueError):health.load(path)

    def test_first_failure_only_has_no_adb_retry_and_preserves_original_gate_error(self):
        observed=Mock(return_value=dict(scope='owned-hosted-avd-health',owned_process='not_present'))
        output=io.StringIO();probe=health.FailureHealth({},observe=observed)
        run=Mock(return_value=subprocess.CompletedProcess([],255,b'PRIVATE'*100,b''))
        with contextlib.redirect_stdout(output):
            for _ in range(2):
                with self.assertRaises(ime.EvidenceFailure) as failure:
                    ime.adb_command('PRIVATE_SERIAL',('shell','dumpsys','input_method'),run=run,on_failure=probe.failure)
                self.assertEqual(failure.exception.label,'adb-command')
        self.assertEqual(run.call_count,2) # Exactly the caller's two operations, no diagnostic command.
        observed.assert_called_once();self.assertNotIn('PRIVATE',output.getvalue())
        self.assertEqual(sum(json.loads(line).get('scope')=='owned-hosted-avd-health' for line in output.getvalue().splitlines()),1)

    def test_success_never_samples_and_diagnostic_error_does_not_replace_primary(self):
        hook=Mock(side_effect=RuntimeError('PRIVATE'))
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(ime.adb_command('unused',('shell','other'),run=Mock(return_value=subprocess.CompletedProcess([],0,b'yes',b'')),on_failure=hook),'yes')
            hook.assert_not_called()
            with self.assertRaises(ime.EvidenceFailure) as failure:
                ime.adb_command('unused',('shell','other'),run=Mock(return_value=subprocess.CompletedProcess([],1,b'',b'')),on_failure=hook)
        self.assertEqual(failure.exception.label,'adb-command')

    def test_entry_arms_cleanup_before_health_and_preserves_all_original_limits(self):
        source=Path(__file__).with_name('emulator.sh').read_text()
        self.assertLess(source.index('trap cleanup EXIT'),source.index('host_health.py" start'))
        self.assertIn('-memory 3072',source);self.assertIn('-cores 2',source)
        self.assertIn('timeout 2m python3 "$android/ci/system_ime.py"',source)
        self.assertNotIn('adb reconnect',source);self.assertNotIn('adb kill-server',source)
        self.assertNotIn('subprocess',Path(health.__file__).read_text())


    def test_cleanup_health_cannot_mask_original_shell_failure(self):
        source=Path(__file__).with_name('emulator.sh').read_text()
        cleanup=source[source.index('cleanup() {'):source.index('trap cleanup EXIT')]
        harness="""set -euo pipefail
pid=999
work=synthetic
android=synthetic
KHOR_ANDROID_HEALTH_ANCHOR=synthetic
kill() { return 1; }
wait() { return 137; }
python3() { return 1; }
awk() { return 0; }
"""+cleanup+"\ntrap cleanup EXIT\nexit 7\n"
        result=subprocess.run(['bash','-c',harness],capture_output=True,timeout=5)
        self.assertEqual(result.returncode,7)
        self.assertEqual(result.stdout,b'');self.assertEqual(result.stderr,b'')


if __name__=='__main__':unittest.main()
