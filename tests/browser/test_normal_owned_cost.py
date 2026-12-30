import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch, Mock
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

    def test_defaults_and_finite_bounded_cycles(self):
        from types import SimpleNamespace
        self.assertEqual(cost.options(SimpleNamespace(interval=1)),(1,1))
        self.assertEqual(cost.options(SimpleNamespace(interval=1,cycles=5)),(5,3))
        for values in (dict(cycles=6),dict(cycles=0),dict(cycles=5,stable_samples=1),dict(interval=float('nan')),dict(interval=float('inf'))):
            args=dict(interval=1,cycles=1);args.update(values)
            with self.assertRaises(cost.CheckError):cost.options(SimpleNamespace(**args))

    def test_distribution_is_observation_only(self):
        result=cost.distribution([100,40,105])
        self.assertEqual(result,dict(samples=3,minimum=40,p50=100,p95=105,maximum=105))
        for values in ([],[float('nan')],[-1]):
            with self.assertRaises(cost.CheckError):cost.distribution(values)

    def test_exact_get_each_cycle(self):
        cost.cycle_counts(5,4,5)
        for before,after in ((3,5),(4,6),(4,4)):
            with self.assertRaises(cost.CheckError):cost.cycle_counts(5,before,after)

    def test_five_cycles_same_process_without_real_gui_network_or_sampler(self):
        from types import SimpleNamespace
        import io
        for cycle_count in (1,5):
            self.mock_cycles(cycle_count)

    def mock_cycles(self,cycle_count):
        from types import SimpleNamespace
        import io
        with tempfile.TemporaryDirectory() as directory:
            parent=Path(directory).resolve();root=parent/'run'
            binary=parent/'desktop';binary.write_bytes(b'synthetic')
            args=SimpleNamespace(interval=1,cycles=cycle_count,stable_samples=None,root=root,desktop=binary,sampler=binary)
            current=dict(pid=100,active_task='synthetic-task',result='synthetic-result',command_serial=0)
            child=Mock(pid=100);child.poll.return_value=None;child.wait.return_value=0
            target_class=[];opened=[];closed=[];sample_calls=[]
            server=Mock(server_port=12345)
            thread=Mock();thread.is_alive.return_value=False
            def server_factory(address,handler):target_class.append(handler);return server
            def publish(): (root/'gui.json').write_text(json.dumps(current))
            def launch(*a,**kw):publish();return child
            def wait(read,predicate,label,seconds=10):
                command=root/'commands.json'
                if command.exists():
                    cmd=json.loads(command.read_text())
                    if cmd['serial']!=current['command_serial']:
                        current['command_serial']=cmd['serial'];action=cmd['browser_action']
                        if action=='show':current['browser']=dict(manager=False,client=False)
                        elif action=='open':
                            index=len(opened)+1;opened.append(index)
                            cache=root/'cache';cache.mkdir(exist_ok=True);(cache/'profile').write_text('owned')
                            current['browser']=self.browser(pid=200+index,marker=str(cache/f'run{index}/Browser.app/Contents/MacOS/khor-browser'))
                            current['browser']['manager']=False
                            handler=SimpleNamespace(path='/normal',send_response=lambda *_:None,send_header=lambda *_:None,end_headers=lambda:None,wfile=io.BytesIO())
                            target_class[0].do_GET(handler)
                        elif action=='close':
                            closed.append(len(opened));current['browser']['client']=False
                            (root/'cache/profile').unlink()
                        publish()
                value=read();self.assertTrue(predicate(value),label);return value
            def sample(sampler,output,specs,previous=None,closed=False):
                sample_calls.append((output.name,closed))
                if closed:return dict(closed_subset_verified=True)
                return dict(owned=[dict(pid=pid,sample=dict(start_abstime=pid,physical_bytes=100,resident_bytes=90),
                    interval=dict(cpu_percent_one_core=0)) for pid,marker in specs])
            with patch.object(cost.sys,'platform','darwin'),patch.object(cost.http.server,'ThreadingHTTPServer',side_effect=server_factory),patch.object(cost.threading,'Thread',return_value=thread),patch.object(cost.subprocess,'Popen',side_effect=launch),patch.object(cost,'wait',side_effect=wait),patch.object(cost,'sample',side_effect=sample),patch.object(cost,'gone',return_value=True),patch.object(cost.time,'sleep'):
                # Workspace close has no ack; normal wait then marks the child reaped.
                child.wait.side_effect=lambda **kw:(setattr(child.poll,'return_value',0) or 0)
                result=cost.run(args)
            self.assertTrue(result['passed'],result.get('failure'))
            self.assertEqual(opened,list(range(1,cycle_count+1)));self.assertEqual(closed,opened)
            self.assertEqual(result['target_gets'],cycle_count)
            self.assertEqual(len(sample_calls),10 if cycle_count==1 else 86)
            if cycle_count>1:
                self.assertEqual(len(result['cycles']),cycle_count)
                self.assertTrue(all(c['helper_exit_verified'] and c['cache_entries_after_close']==0 for c in result['cycles']))
                self.assertEqual(result['cycles'][0]['phases']['opened-helper']['distributions']['footprint_bytes']['samples'],3)
            else:
                self.assertNotIn('cycles',result)
                self.assertNotIn('distributions',result['measured_subset']['before-open'])
                self.assertIn(('helper-closed.json',True),sample_calls)
            child.terminate.assert_not_called();child.kill.assert_not_called()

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
