import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import normal_owned_cost as cost
from owned_cost import context_digest


class NormalOwnedCostTests(unittest.TestCase):
    def browser(self, pid=321, marker='/exclusive/cache/run/Browser.app/Contents/MacOS/khor-browser'):
        return dict(client=True, page=dict(content='Ready'), qa_native_process=[pid, marker])

    def report(self, specs):
        return dict(schema=2, mode='sample', subset_valid=True, complete=False, closed_subset_verified=None,
                    owned=[dict(pid=pid, context_sha256=context_digest(pid, marker), sample=dict(
                        physical_bytes=100, resident_bytes=90, user_ticks=1, system_ticks=2,
                        start_abstime=7, monotonic_ns=3, timebase_numer=125, timebase_denom=3),
                        interval=dict(interval_ns=1_000_000_000)) for pid, marker in specs])

    def test_registered_ready_client_only(self):
        self.assertEqual(cost.helper_identity(self.browser(), Path('/exclusive/cache'))[0], 321)
        for change in [dict(client=False), dict(page=dict(content='Loading')),
                       dict(qa_native_process=None), dict(qa_native_process=[True, '/exclusive/cache/x'])]:
            value=self.browser(); value.update(change)
            with self.assertRaises(cost.CheckError):
                cost.helper_identity(value, Path('/exclusive/cache'))

    def test_same_name_outside_own_cache_is_not_attributed(self):
        for marker in ['/other/cache/run/Browser.app/Contents/MacOS/khor-browser',
                       '/exclusive/cache-two/run/Browser.app/Contents/MacOS/khor-browser',
                       '/exclusive/cache/run/not-the-helper']:
            with self.assertRaises(cost.CheckError):
                cost.helper_identity(self.browser(marker=marker), Path('/exclusive/cache'))

    def sample(self, root, report, previous=None, closed=False, returncode=0):
        output=root/'out.json'; output.write_text(json.dumps(report))
        specs=[(321, '/exclusive/cache/run/Browser.app/Contents/MacOS/khor-browser')]
        with patch.object(cost.subprocess, 'run', return_value=subprocess.CompletedProcess([], returncode)) as run:
            result=cost.sample(root/'sampler', output, specs, previous, closed)
            command=run.call_args.args[0]
            self.assertEqual(command.count('--owned'), 1)
            self.assertIn('321:'+specs[0][1], command)
            self.assertNotIn('ps', command)
            self.assertIn('-BS', command)
            self.assertEqual(run.call_args.kwargs['timeout'], 30)
            return result

    def test_reuses_sampler_for_one_explicit_owned_pid(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            report=self.report([(321, '/exclusive/cache/run/Browser.app/Contents/MacOS/khor-browser')])
            self.assertFalse(self.sample(root, report)['complete'])

    def test_complete_or_unconfirmed_output_cannot_pass(self):
        for change in [dict(complete=True), dict(subset_valid=False), dict(owned=[]), dict(mode='closed')]:
            with tempfile.TemporaryDirectory() as directory:
                report=self.report([(321, '/exclusive/cache/run/Browser.app/Contents/MacOS/khor-browser')])
                report.update(change)
                with self.assertRaises((cost.CheckError, ValueError)):
                    self.sample(Path(directory), report)

    def test_failed_sampler_and_short_or_missing_interval_cannot_pass(self):
        for mode in ['exit', 'short', 'missing']:
            with tempfile.TemporaryDirectory() as directory:
                root=Path(directory)
                report=self.report([(321, '/exclusive/cache/run/Browser.app/Contents/MacOS/khor-browser')])
                if mode=='short': report['owned'][0]['interval']['interval_ns']=999_999_999
                if mode=='missing': report['owned'][0].pop('interval')
                with self.assertRaises(cost.CheckError):
                    self.sample(root, report, root/'previous.json', returncode=1 if mode=='exit' else 0)

    def test_closed_subset_requires_explicit_confirmation(self):
        for verified in [False, None, True]:
            with tempfile.TemporaryDirectory() as directory:
                root=Path(directory)
                report=dict(mode='closed', complete=False, subset_valid=True, closed_subset_verified=verified)
                if verified is True:
                    self.assertTrue(self.sample(root, report, root/'previous.json', True)['closed_subset_verified'])
                else:
                    with self.assertRaises(cost.CheckError):
                        self.sample(root, report, root/'previous.json', True)

    def test_same_pid_wrong_run_context_is_not_a_valid_sample(self):
        with tempfile.TemporaryDirectory() as directory:
            report=self.report([(321, '/other-run/Browser.app/Contents/MacOS/khor-browser')])
            with self.assertRaises(ValueError):
                self.sample(Path(directory), report)

    def test_no_product_or_process_start_on_existing_root(self):
        with tempfile.TemporaryDirectory() as directory:
            args=type('Args', (), dict(interval=1.0, root=Path(directory)))()
            with patch.object(cost.sys, 'platform', 'darwin'), patch.object(cost.subprocess, 'Popen') as start:
                with self.assertRaisesRegex(cost.CheckError, 'evidence_root_already_exists'):
                    cost.run(args)
                start.assert_not_called()


if __name__=='__main__':
    unittest.main()
