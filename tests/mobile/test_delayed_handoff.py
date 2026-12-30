"""Pure controls; never starts an App, product process, device or connection."""
import base64
import io
import json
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

    def test_help_bootstrap_needs_no_product_binary_or_sdk(self):
        result = subprocess.run([sys.executable, '-BS', str(Path(qa.__file__)), '--help'],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0)
        self.assertIn('--minimum-gap', result.stdout)
        self.assertNotIn('Traceback', result.stderr)


if __name__ == '__main__': unittest.main()
