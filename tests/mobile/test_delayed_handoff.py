"""Pure controls; never starts an App, product process, device or connection."""
import base64
from contextlib import contextmanager
import io
import json
import re
import tempfile
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import delayed_handoff as qa

TASK = dict(node='node', store='store', task='task')
REFERENCE = dict(task=TASK, artifact='response', version='a' * 64)
RUN = dict(id='run', phase='completed', task_revision=2, input_version='b' * 64,
           operation='1', artifacts=[dict(reference=REFERENCE), dict(reference=dict(REFERENCE, artifact='report'))])


def confirmed(value): return dict(state='confirmed', value=value)


class Calls:
    def __init__(self, replacement=None):
        self.store = Path('/unused/device')
        self.actions = []
        self.replies = [confirmed([TASK]), confirmed(dict(progress=dict(task=TASK,
            phase='results_available', latest_run=RUN))), confirmed(RUN), dict(state='denied'),
            confirmed(dict(reference=REFERENCE, bytes_base64=base64.b64encode(qa.BODY).decode())),
            dict(state='denied'), dict(state='denied'), confirmed([])]
        if replacement:
            for index, value in replacement.items(): self.replies[index] = value
    def run(self, *args): return dict(id='reader')
    def call(self, node, action):
        self.actions.append(action['op'])
        return self.replies.pop(0)


class DelayedControls(unittest.TestCase):
    def run_reader(self, client):
        events = []
        def receive(_stream, event, *_args):
            return dict(event=event, node='node') if event == 'reader_ready' else dict(event=event)
        def send(_stream, event, **values): events.append((event, values))
        args = SimpleNamespace(bins=Path('/unused'), root=Path('/unused'), relay_origin='https://relay.invalid')
        with patch.object(qa, 'CLI', return_value=client), patch.object(qa, 'actor_id', side_effect=lambda value:value), \
             patch.object(qa, 'receive', side_effect=receive), patch.object(qa, 'send', side_effect=send), \
             patch.object(qa.sys, 'stdin', io.StringIO()), patch.object(qa.sys, 'stdout', io.StringIO()), \
             patch.object(qa.FixtureCleanup, '_load', return_value=dict(schema=1, actor='reader', root=[1,2], store=[1,2])), \
             patch.object(qa.FixtureCleanup, '_directory', return_value=(1,2)):
            qa.reader(args)
        return events

    def test_real_reader_path_uses_discovery_and_only_reads_after_explicit_signal(self):
        client = Calls(); events = self.run_reader(client)
        self.assertEqual(client.actions, ['discover', 'context', 'run', 'body', 'body', 'body', 'context', 'discover'])
        self.assertEqual([event for event, _ in events], ['original_observed', 'body_read', 'body_denied', 'reader_closed'])
        self.assertEqual(events[0][1]['task'], TASK)
        self.assertEqual(events[0][1]['run'], RUN)
        self.assertNotIn('bytes_base64', json.dumps(events))

    def test_transport_errors_and_empty_unconfirmed_results_do_not_count_as_denial(self):
        for index in (3, 5, 6):
            for reply in ({'state':'unknown'}, {'state':'unavailable'}, {'state':'rejected'}, confirmed(None)):
                with self.subTest(index=index, reply=reply), self.assertRaises(RuntimeError):
                    self.run_reader(Calls({index:reply}))
        with self.assertRaises(RuntimeError): self.run_reader(Calls({0:dict(state='unavailable')}))

    def test_body_bytes_and_reference_are_checked_in_the_same_reader_path(self):
        for value in (dict(reference=REFERENCE, bytes_base64=base64.b64encode(b'wrong synthetic bytes').decode()),
                      dict(reference=dict(REFERENCE, artifact='different'), bytes_base64=base64.b64encode(qa.BODY).decode())):
            with self.assertRaises(RuntimeError): self.run_reader(Calls({4:confirmed(value)}))

    def test_replacement_task_run_and_artifact_cannot_satisfy_executor_pin(self):
        qa.check_original(TASK, RUN, TASK, RUN)
        for field, value in [('id','replacement'), ('operation','2'), ('input_version','c'*64),
                             ('artifacts',[]), ('phase','working')]:
            changed = dict(RUN, **{field:value})
            with self.assertRaises(RuntimeError): qa.check_original(TASK, changed, TASK, RUN)
        with self.assertRaises(RuntimeError): qa.check_original(dict(TASK, task='replacement'), RUN, TASK, RUN)

    def test_only_actual_elapsed_gap_can_pass_and_hours_are_not_claimed_for_short_control(self):
        short = qa.gap_observation(10, 65, 300, now=lambda:76)
        self.assertEqual(short, dict(gap_seconds=66, hours_observed=False))
        self.assertTrue(qa.gap_observation(10, 3600, 10800, now=lambda:3611)['hours_observed'])
        for now in (10, 74.99, 310, 999):
            with self.assertRaises(RuntimeError): qa.gap_observation(10, 65, 300, now=lambda:now)
        for minimum, maximum in ((64,300), (300,300), (65,86401)):
            with self.assertRaises(RuntimeError): qa.gap_observation(0, minimum, maximum, now=lambda:100)

    def test_private_wire_excludes_content_secrets_and_refuses_a_tty(self):
        for field in qa.FORBIDDEN:
            with self.assertRaises(RuntimeError): qa.safe_channel(dict(nested=[{field:'synthetic'}]))
        stream = io.StringIO(); qa.send(stream, 'ready', node='synthetic-public-id')
        self.assertEqual(json.loads(stream.getvalue())['event'], 'ready')
        with patch.object(stream, 'isatty', return_value=True), self.assertRaises(RuntimeError):
            qa.send(stream, 'ready')
        with self.assertRaises(RuntimeError): qa.send(io.StringIO(), 'ready', node='x' * 17000)

    def test_reader_cannot_adopt_an_unowned_existing_store(self):
        args = SimpleNamespace(bins=Path('/unused'), root=Path('/unused'), relay_origin='https://relay.invalid')
        with patch.object(qa.sys, 'stdin', io.StringIO()), patch.object(qa.sys, 'stdout', io.StringIO()), \
             patch.object(qa.FixtureCleanup, '_load', side_effect=RuntimeError('missing owned fixture')), \
             patch.object(qa, 'CLI') as cli, self.assertRaises(RuntimeError):
            qa.reader(args)
        cli.assert_not_called()

    def test_a_late_control_reply_does_not_create_another_window(self):
        with patch.object(qa.time, 'monotonic', side_effect=[10, 41]), \
             patch.object(qa, 'read_event', return_value=dict(event='ready')), self.assertRaises(RuntimeError):
            qa.receive(io.StringIO(), 'ready', 30)

    def test_closed_pipe_is_reaped_and_unconfirmed_shutdown_stays_a_failure(self):
        class Closed:
            def close(self): raise BrokenPipeError()
        class Process:
            stdin = Closed()
            terminated = killed = False
            def __init__(self, timeout=False): self.timeout = timeout
            def wait(self, timeout):
                if self.timeout: raise subprocess.TimeoutExpired('synthetic', timeout)
                return 0
            def terminate(self): self.terminated = True
            def kill(self): self.killed = True; self.timeout = False
        qa.stop(Process())
        process = Process(timeout=True)
        with self.assertRaises(RuntimeError): qa.stop(process)
        self.assertTrue(process.terminated and process.killed)

    def test_native_selection_matches_the_original_frozen_pin(self):
        selection = qa.creator_selection('creator', 'executor', dict(id='shell', generation='generation'),
                                         dict(resource='file', generation='file-generation'))
        source = (qa.ROOT / 'apps/mobile/ios/Tests/DetachedTests.swift').read_text()
        attachment = re.search(r'pin.selection.attachment == "([^"]+)"', source).group(1)
        self.assertEqual(selection['attachment'], attachment)
        self.assertEqual(selection['attachment'], 'mobile-view')
        self.assertEqual((selection['bind'], selection['hint']), ('relay', 'relay'))
        self.assertTrue(selection['write'])

    def test_native_failure_keeps_only_fixed_step_and_is_saved_before_cleanup(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'detached-result').write_text('FAIL pin')
            with patch.object(qa, 'exercise', side_effect=RuntimeError('private diagnostic must not escape')), \
                 self.assertRaises(qa.NativeFailure) as captured:
                qa.native_exercise('owned', root, {}, {}, 'submit')
            record = qa.failure_record(captured.exception, 'native_submit')
            qa.save_failure(root, record)
            self.assertEqual(record['native_step'], 'pin')
            self.assertEqual(record['native_result'], 'failed')
            class Simulator:
                def close(self): raise RuntimeError('private simulator error')
            with patch.object(qa, 'stop', side_effect=TimeoutError('private process error')):
                closed = qa.cleanup_owned(Simulator(), object(), object())
            record.update(closed); qa.save_failure(root, record)
            saved = json.loads((root / 'outer-failure.json').read_text())
            self.assertEqual(saved['phase'], 'native_submit')
            self.assertEqual(saved['native_step'], 'pin')
            self.assertTrue(all(saved[key] for key in ('simulator_cleanup_failed','reader_cleanup_failed','executor_cleanup_failed')))
            self.assertFalse(saved['cleanup_confirmed'])
            self.assertNotIn('private', json.dumps(saved))

    def test_native_unknown_step_and_command_failure_do_not_expose_text_or_claim_success(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'detached-result').write_text('FAIL private data not a fixed step')
            self.assertEqual(qa.native_status(root), dict(native_result='failed', native_step='unrecognized'))
            (root / 'detached-result').write_text('PASS')
            error = subprocess.CalledProcessError(1, ['xcrun','simctl','terminate','private-id'])
            with patch.object(qa, 'exercise', side_effect=error), self.assertRaises(qa.NativeFailure) as captured:
                qa.native_exercise('owned', root, {}, {}, 'submit')
            self.assertEqual(captured.exception.observation['native_command'], 'terminate')
            self.assertFalse(qa.failure_record(captured.exception, 'native_submit')['passed'])
            self.assertNotIn('private-id', json.dumps(captured.exception.observation))

    def test_creator_acceptance_before_get_remains_valid_without_another_window(self):
        class Entered:
            def __init__(self): self.calls = 0
            def is_set(self): self.calls += 1; return self.calls >= 2
        original = dict(event='creator_stopped', accepted={'original':True}, terminated=True)
        with patch.object(qa.select, 'select', return_value=([io.StringIO()],[],[])), \
             patch.object(qa, 'receive', return_value=original) as receive:
            observed = qa.wait_creator(Entered(), [0], ['/detached'], io.StringIO(), clock=lambda:1)
        self.assertEqual(observed, original)
        receive.assert_called_once()
        class Never:
            def is_set(self): return False
        with patch.object(qa.select, 'select', return_value=([io.StringIO()],[],[])), \
             patch.object(qa, 'receive', side_effect=EOFError()), self.assertRaises(EOFError):
            qa.wait_creator(Never(), [], [], io.StringIO(), clock=lambda:1)
        class AlreadyEntered:
            def is_set(self): return True
        with patch.object(qa.select, 'select', return_value=([io.StringIO()],[],[])), \
             patch.object(qa, 'receive', return_value=original) as receive:
            self.assertEqual(qa.wait_creator(AlreadyEntered(), [0], ['/detached'], io.StringIO(), clock=lambda:1), original)
        receive.assert_called_once()
        with self.assertRaises(RuntimeError):
            qa.wait_creator(AlreadyEntered(), [0], ['/detached'], io.StringIO(), clock=lambda:13)

    def test_actual_outer_saves_native_failure_before_a_failing_cleanup(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory); root = parent / 'owned'; container = parent / 'app'
            class Sim:
                device = None
                model = 'synthetic'
                app = 'synthetic-app'
                def call(self, action, *args):
                    if action == 'create': return '00000000-0000-0000-0000-000000000001'
                    if action == 'get_app_container': return str(container)
                    return ''
                def close(self): raise RuntimeError('synthetic cleanup problem')
            class Local:
                def __init__(self, bins, location, store, origin, **fields):
                    self.root, self.store, self.network = location, store, location / 'network.json'
                def run(self, name, action, *args):
                    if action == 'init':
                        self.store.mkdir(mode=0o700, parents=True)
                        return dict(id='reader' if self.root.name == 'reader' else 'creator')
                    if action == '--network':
                        return dict(entries=[dict(kind='file', resource='file', generation='file-generation')])
                    return {}
            owner = SimpleNamespace(stdin=io.StringIO(), stdout=io.StringIO())
            def receive(stream, event, *args):
                if event == 'executor_ready': return dict(node='executor')
                if event == 'creator_ready': return dict(node='executor', session=dict(id='shell', generation='generation'), route={})
                raise AssertionError('unexpected stage')
            def exercise(sim, docs, *args, **fields):
                (docs / 'detached-result').write_text('FAIL pin')
                raise RuntimeError('private native payload')
            def cleanup(*args):
                saved = json.loads((root / 'outer-failure.json').read_text())
                self.assertEqual(saved['native_step'], 'pin')
                self.assertEqual(saved['phase'], 'native_submit')
                return dict(simulator_cleanup_failed=True, reader_cleanup_failed=False, executor_cleanup_failed=True)
            args = SimpleNamespace(command=['--','synthetic-child'], root=root, bins=parent,
                app=parent/'unused-app', model='synthetic', relay_origin='https://relay.invalid',
                minimum_gap=65, maximum_gap=300)
            with patch.object(qa, 'Simulator', return_value=Sim()), patch.object(qa, 'CLI', Local), \
                 patch.object(qa.subprocess, 'Popen', return_value=owner), patch.object(qa, 'receive', side_effect=receive), \
                 patch.object(qa, 'send'), patch.object(qa, 'actor_id', side_effect=lambda value:value), \
                 patch.object(qa, 'exercise', side_effect=exercise), patch.object(qa, 'cleanup_owned', side_effect=cleanup), \
                 patch.object(qa.signal, 'signal'), self.assertRaises(qa.NativeFailure):
                qa.outer(args)
            saved = json.loads((root / 'outer-failure.json').read_text())
            self.assertEqual(saved['native_step'], 'pin')
            self.assertTrue(saved['executor_cleanup_failed'])
            self.assertNotIn('private', json.dumps(saved))
            self.assertFalse((root / 'delayed-summary.json').exists())

    def test_help_bootstrap_needs_no_product_binary_or_sdk(self):
        result = subprocess.run([sys.executable, '-BS', str(Path(qa.__file__)), '--help'],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0)
        self.assertIn('--minimum-gap', result.stdout)
        self.assertNotIn('Traceback', result.stderr)


class TaskExitControls(unittest.TestCase):
    def exercise_exit(self, helper):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            calls = []
            class Target:
                server_port = 1
                def serve_forever(self): pass
                def shutdown(self): pass
                def server_close(self): pass
            class Worker:
                def start(self): pass
                def join(self, **fields): pass
                def is_alive(self): return False
            class Fixture:
                binary = root / 'bins'
                store = root / 'executor'
                actor = 'creator'
                node_id = 'executor'
                origin = 'https://relay.invalid'
                env = dict(HOME='synthetic-home', TMPDIR='synthetic-tmp')
                def run(self, binary, *args):
                    calls.append((binary, *args))
                    if args[0] == 'init': return dict(id='exit')
                    if args[0] == 'publish-exit': return dict(generation='exit-generation')
                    return {}
            fixture = Fixture(); fixture.root = root
            process = SimpleNamespace(stdout=io.StringIO(json.dumps(dict(id='exit',addresses=[]))+'\n'))
            import ios_discovery as original
            with patch.object(original.http.server, 'ThreadingHTTPServer', return_value=Target()), \
                 patch.object(original.threading, 'Thread', return_value=Worker()), \
                 patch.object(original.subprocess, 'Popen', return_value=process) as popen, \
                 patch.object(original.select, 'select', return_value=([process.stdout],[],[])), \
                 patch.object(original.desktop, 'stop_children'):
                with helper(fixture): pass
            return calls, popen.call_args

    def test_creator_exit_uses_real_task_service_with_strict_relay(self):
        calls, launched = self.exercise_exit(qa.exit_resource)
        self.assertEqual(Path(launched.args[0][0]).name, 'khor-task')
        self.assertTrue(any(binary == 'khor-task' and args[0] == 'init' for binary,*args in calls))
        self.assertEqual(launched.args[0][1:3], ['--network', str(Path(launched.args[0][4]).parent/'network.json')])
        self.assertEqual(launched.args[0][-1], 'relay')
        self.assertEqual(launched.kwargs['env'], dict(HOME='synthetic-home', TMPDIR='synthetic-tmp'))

    def executor_failure(self, target_entered, observed=('/detached',)):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / 'owned'
            class Fixture:
                node_id = 'executor'
                session = dict(id='session', generation='generation')
                def __init__(self, *args, **fields):
                    self.root = root; self.store = root/'executor'
                    self.lab = SimpleNamespace(root=root/'runtime')
                def start(self):
                    root.mkdir(mode=0o700)
                    path = self.lab.root/'sessions/session'; path.mkdir(parents=True)
                    (path/'session.json').write_text('{}')
                def pair(self,*args): pass
                def grant(self): pass
                def run(self,*args): return {}
                def close(self): qa.private_json(root/'fixture-cleanup.json', dict(confirmed=1,ended=1,failures=[]))
            def receive(*args):
                if not target_entered: raise EOFError()
                return dict(creator='creator',reader='reader')
            def send(stream, event, **fields):
                if event == 'creator_ready': raise RuntimeError('synthetic stage failure')
            @contextmanager
            def resource(*args): yield {}, None, None, list(observed), [0]
            args = SimpleNamespace(bins=root/'bins',root=root,relay_origin='https://relay.invalid')
            with patch.object(qa, 'Fixture', Fixture), patch.object(qa, 'receive', side_effect=receive), \
                 patch.object(qa, 'send', side_effect=send), patch.object(qa, 'actor_id', side_effect=lambda value:value), \
                 patch.object(qa, 'owner_rpc', return_value=lambda action:dict(identity=dict(generation='store'))), \
                 patch.object(qa, 'exit_resource', resource), patch.object(qa.signal, 'signal'), \
                 patch.object(qa.sys, 'stdin', io.StringIO()), patch.object(qa.sys, 'stdout', io.StringIO()), \
                 self.assertRaises((RuntimeError,EOFError)):
                qa.executor(args)
            return json.loads((root/'executor-summary.json').read_text())

    def test_original_exit_default_stays_route_only(self):
        calls, launched = self.exercise_exit(qa.ordinary_exit_resource)
        self.assertEqual(Path(launched.args[0][0]).name, 'khor-route')
        self.assertFalse(any(binary == 'khor-task' for binary,*args in calls))
        self.assertEqual(launched.args[0][-1], 'relay')

    def test_target_runner_keeps_isolated_env_and_closed_reply_classes(self):
        fixture = SimpleNamespace(binary=Path('/synthetic-bin'), env=dict(HOME='isolated', TMPDIR='isolated-tmp'))
        for state in ('confirmed','denied','rejected','unknown','private-unrecognized'):
            report = {}
            reply = SimpleNamespace(returncode=0, stdout=json.dumps(dict(state=state,value={})).encode(), stderr=b'private output')
            with patch.object(qa.subprocess, 'run', return_value=reply) as run:
                invoke = qa.target_invoker(fixture, report)
                if state == 'confirmed': self.assertEqual(invoke('initialize',Path('/owned'),Path('/action'))['state'],state)
                else:
                    with self.assertRaises(RuntimeError): invoke('initialize',Path('/owned'),Path('/action'))
            self.assertEqual(run.call_args.kwargs['env'], fixture.env)
            self.assertEqual(report['target_reply_state'], state if state != 'private-unrecognized' else 'invalid')
            self.assertNotIn('private', json.dumps(report))
        report = {}
        with patch.object(qa.subprocess, 'run', side_effect=subprocess.TimeoutExpired('private command',15)), self.assertRaises(RuntimeError):
            qa.target_invoker(fixture,report)('configure',Path('/owned'),Path('/action'))
        self.assertEqual(report['target_failure_kind'],'command_timeout')
        self.assertEqual(report['target_stage'],'configure')
        self.assertIsNone(report['target_cli_exit'])

    def test_observed_empty_target_is_an_explicit_zero(self):
        report = self.executor_failure(True, observed=())
        self.assertEqual(report['gets'], 0)
        self.assertTrue(report['gets_observed'])

    def test_unreached_target_is_unobserved_not_zero(self):
        self.assertIsNone(self.executor_failure(False)['gets'])

    def test_failure_after_get_keeps_the_actual_observed_count(self):
        self.assertEqual(self.executor_failure(True)['gets'], 1)


if __name__ == '__main__': unittest.main()
