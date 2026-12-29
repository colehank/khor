"""Offline-delivery controls; no native library, device or network is used."""
from copy import deepcopy
import contextlib
import io
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from detached import withdraw_source, resources
from offline_delivery import ReaderBoundary, ReconnectedReview, confirmed, original_artifact, original_receipt, pin_native_creator, pin_review, require_denied, unsupported_mobile_prepare, require_stale_revision_rejected, require_unknown_artifact_denied


class OfflineBoundaryControls(unittest.TestCase):
    def setUp(self):
        self.task = dict(node="executor", store="original-store", task="original-task")
        self.artifact = dict(reference=dict(task=self.task, artifact="original-artifact", version="version"),
                             run="original-run", task_revision=2, input_version="input")
        self.run = dict(id="original-run", task_revision=2, phase="completed", input_version="input",
                        artifacts=[self.artifact])

    def test_creator_exit_initializes_task_runtime_before_serving_admin_endpoint(self):
        for task_exit in (False, True):
            events = []
            binary, source = Path('/synthetic/bin'), Path('/synthetic/lab/source')
            def command(tool, *args):
                events.append((tool.name, args[0]))
                if args[0] == 'init': return dict(id=args[1].name)
                if args[0] == 'publish-exit': return dict(generation='exit-generation')
                return dict(synthetic=True)
            process, server = Mock(), Mock(server_port=1234)
            def serving(tool, home, root):
                events.append((tool.name, 'serve'))
                if task_exit: self.assertIn(('khor-task', 'init'), events[:-1])
                return process, '127.0.0.1:4321'
            with self.subTest(task_exit=task_exit), patch('detached.run', side_effect=command), \
                    patch('detached.serve', side_effect=serving), \
                    patch('detached.http.server.ThreadingHTTPServer', return_value=server), \
                    patch('detached.threading.Thread'):
                with resources(binary, source, dict(node='node', actor='actor'), task_exit=task_exit):
                    pass
            self.assertIn(('khor-task' if task_exit else 'khor-route', 'serve'), events)
            self.assertEqual(('khor-task', 'init') in events, task_exit)
            process.terminate.assert_called_once_with()
            process.wait.assert_called_once_with(timeout=10)
            server.shutdown.assert_called_once_with()
            server.server_close.assert_called_once_with()

    def test_native_creator_is_pinned_to_original_receipt_and_configured_target(self):
        run = dict(self.run, operation='42')
        accepted = dict(task=self.task, run=run['id'], attempt=dict(revision=2, operation=42))
        target = dict(node='actual-independent-target', resource='publisher',
                      generation='actual-configured-generation', capability='fixture_publish')
        prepared = dict(task=self.task, run=run['id'], artifact=self.artifact['reference'],
                        target=target, request='one-native-request', manifest='one-manifest', applicable=True)
        status = dict(applicable=True, manifest=dict(id='one-manifest', binding=dict(task=self.task,
            artifact=self.artifact['reference'], revision=2, input_version='input', target=target,
            initiator=dict(device='actual-creator'))))
        self.assertEqual(pin_native_creator(prepared, status, accepted, run, self.artifact, target,
                                            'actual-creator'), status['manifest'])
        for field, value in [('task', dict(self.task, task='other')), ('run', 'other'),
                             ('artifact', dict(self.artifact['reference'], artifact='other')),
                             ('target', dict(target, generation='other')), ('request', ''),
                             ('manifest', 'other'), ('applicable', False)]:
            with self.subTest(native_field=field), self.assertRaises(RuntimeError):
                pin_native_creator(dict(prepared, **{field: value}), status, accepted, run,
                                   self.artifact, target, 'actual-creator')
        for field, value in [('task', dict(self.task, task='other')), ('revision', 1),
                             ('input_version', 'other'), ('target', dict(target, node='other')),
                             ('artifact', dict(self.artifact['reference'], version='other')),
                             ('initiator', dict(device='reader'))]:
            wrong = deepcopy(status)
            wrong['manifest']['binding'][field] = value
            with self.subTest(binding_field=field), self.assertRaises(RuntimeError):
                pin_native_creator(prepared, wrong, accepted, run, self.artifact, target, 'actual-creator')
        with self.assertRaises(RuntimeError):
            pin_native_creator(prepared, dict(status, applicable=False), accepted, run,
                               self.artifact, target, 'actual-creator')
        with self.assertRaises(RuntimeError):
            pin_native_creator(prepared, status, dict(accepted, attempt=dict(revision=2, operation=43)),
                               run, self.artifact, target, 'actual-creator')

    def test_mobile_creator_uses_only_narrow_explicit_prepare_and_original_lookup(self):
        probe = ReconnectedReview(Path('/not-executed'), mobile_creator=True)
        probe.mobile_selection = dict(original=dict(task=self.task, run=self.run['id'],
            origin='original-submit', attempt=dict(revision=2, request='original-start', operation=42)),
            artifact=self.artifact['reference'], input_version=self.run['input_version'],
            target=dict(node='publisher'), request='original-manifest')
        frozen = deepcopy(probe.mobile_selection)
        calls = []
        manifest = dict(id='manifest', binding=dict(task=self.task))
        def call(op, **fields):
            calls.append((op, deepcopy(fields)))
            return dict(task=self.task, creator=dict(run=self.run['id'], applied=True,
                manifest=dict(manifest=manifest, applicable=True)))
        request = dict(task=self.task, revision=2, artifact=self.artifact['reference'],
                       target=dict(node='publisher'), request='original-manifest')
        prepared = probe.mobile_action(call, dict(op='coordination', action=dict(op='prepare', request=request)))
        self.assertEqual(prepared['value']['manifest'], manifest)
        self.assertEqual(calls[0][0], 'creator')
        self.assertIs(calls[0][1]['command']['confirmed'], True)
        probe.mobile_action(call, dict(op='coordination', action=dict(op='manifest_lookup', request='original-manifest')))
        self.assertEqual(calls[1][1]['command']['kind'], 'lookup')
        self.assertEqual(calls[1][1]['command']['selection']['request'], 'original-manifest')
        self.assertEqual(probe.mobile_selection, frozen)
        for action in (dict(op='coordination', action=dict(op='grant_approver')),
                       dict(op='coordination', action=dict(op='dispatch')), dict(op='body_check')):
            with self.assertRaises(RuntimeError): probe.mobile_action(call, action)
        bad = deepcopy(request); bad['task']['task'] = 'replacement'
        with self.assertRaises(RuntimeError):
            probe.mobile_action(call, dict(op='coordination', action=dict(op='prepare', request=bad)))
        self.assertEqual(len(calls), 2)

    def test_unknown_mobile_intent_requires_malformed_not_authorization_rejection(self):
        calls = []
        def native_call(op, expected=0, **fields):
            calls.append((op, expected, fields))
            # C ABI parse::<Intent> maps unknown operation to MALFORMED=-4.
            # Its zero-length result cannot prove any peer permission decision.
            self.assertEqual(expected, -4, 'unsupported Intent is MALFORMED, not REJECTED')
            return None
        request = dict(task=self.task, revision=2, artifact=self.artifact['reference'])
        unsupported_mobile_prepare(native_call, request)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0][0], 'coordination')
        self.assertEqual(calls[0][2]['action']['request'], request)

    def test_stale_revision_and_unknown_artifact_have_different_exact_service_contracts(self):
        require_stale_revision_rejected(dict(state='rejected'))
        require_unknown_artifact_denied(dict(state='denied'))
        for state in ('denied', 'unknown', 'confirmed', 'unavailable'):
            with self.subTest(layer='revision', state=state), self.assertRaises(RuntimeError):
                require_stale_revision_rejected(dict(state=state))
        for state in ('rejected', 'unknown', 'confirmed', 'unavailable'):
            with self.subTest(layer='artifact', state=state), self.assertRaises(RuntimeError):
                require_unknown_artifact_denied(dict(state=state))

    def test_only_explicit_denial_proves_reader_has_no_creator_authority(self):
        require_denied(dict(state="denied"))
        for reply in (None, {}, dict(state="confirmed"), dict(state="unknown"),
                      dict(state="rejected"), dict(state="unavailable")):
            with self.subTest(reply=reply), self.assertRaises(RuntimeError):
                require_denied(reply)

    def test_original_completed_task_version_run_and_artifact_cannot_be_substituted(self):
        saved = original_artifact(self.task, self.run, self.artifact)
        saved["task"]["task"] = "changed-copy"
        self.assertEqual(self.task["task"], "original-task")
        for change in (dict(phase="working"), dict(task_revision=3), dict(id="another-run"),
                       dict(input_version="another-input"), dict(artifacts=[])):
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                original_artifact(self.task, dict(self.run, **change), self.artifact)
        other = deepcopy(self.artifact)
        other["reference"]["task"]["store"] = "another-store"
        with self.assertRaises(RuntimeError):
            original_artifact(self.task, dict(self.run, artifacts=[other]), other)

    def test_reconnect_requires_the_original_receipt_and_exact_artifact_count(self):
        self.run['operation'] = '101'
        receipt = dict(id='original-run', revision=2, phase='completed', operation='101', artifacts=1)
        final = dict(detached=dict(receipt=receipt))
        self.assertEqual(original_receipt(final, self.run), receipt)
        for change in (dict(id='another-run'), dict(revision=3), dict(phase='working'),
                       dict(operation='102'), dict(artifacts=True), dict(artifacts=2)):
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                original_receipt(dict(detached=dict(receipt=dict(receipt, **change))), self.run)

    def test_no_cli_preparation_can_follow_a_substituted_or_unobserved_mobile_receipt(self):
        probe = ReconnectedReview(Path('/unavailable-binaries'))
        call = Mock()
        with self.assertRaises(RuntimeError):
            probe.recover(call, {}, None, None, None)
        probe.observed = True
        probe.run = dict(self.run, operation='101')
        with self.assertRaises(RuntimeError):
            probe.recover(call, dict(detached=dict(receipt=dict(id='different-run'))), None, None, None)
        call.assert_not_called()
        self.assertFalse(probe.finished)

    def test_unknown_or_denied_confirmation_never_becomes_an_approved_chain(self):
        for reply in ({}, dict(state='unknown', value={}), dict(state='denied', value={}),
                      dict(state='rejected', value={}), dict(state='confirmed')):
            with self.subTest(reply=reply), self.assertRaises(RuntimeError):
                confirmed(reply)
        self.assertEqual(confirmed(dict(state='confirmed', value=dict(original=True))), dict(original=True))

    def test_pending_and_approved_review_must_pin_the_same_original_manifest(self):
        binding = dict(artifact=self.artifact['reference'], revision=2, operation='original-operation',
                       content_digest='digest', byte_len=23, target=dict(node='target'))
        manifest = dict(id='original-manifest', binding=binding)
        row = dict(binding, manifest=manifest['id'], request='original-review', applicable=True,
                   outcome=dict(state='pending'))
        pin_review(row, manifest, 'original-review', 'pending')
        pin_review(dict(row, outcome=dict(state='approved', decision='decision')), manifest,
                   'original-review', 'approved')
        for change in (dict(manifest='another-manifest'), dict(request='another-review'), dict(revision=3),
                       dict(operation='another-operation'), dict(content_digest='another-digest'),
                       dict(byte_len=24), dict(target=dict(node='another-target')), dict(applicable=False)):
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                pin_review(dict(row, **change), manifest, 'original-review', 'pending')

    def test_current_creator_source_brackets_the_real_withdrawal_without_regrant(self):
        for route_current in (True, False):
            with self.subTest(route_current=route_current):
                source = [True]
                events = []
                probe = ReconnectedReview(Path('/unavailable-binaries'))
                probe.reviewed = True
                probe.artifact, probe.choice = self.artifact, dict(original='route')
                probe.prepare_request, probe.manifest = dict(request='prepare-once'), dict(original='manifest')
                probe.launch = dict(store='creator', selection=dict(node='executor', hint='loopback'))
                probe.query, probe.final = dict(original='request'), dict(original='receipt')
                def creator(action):
                    if action['op'] == 'body_check':
                        events.append('creator-live' if source[0] else 'creator-denied')
                        return (dict(state='confirmed', value=dict(reference=self.artifact['reference'], display_ms=5000))
                                if source[0] else dict(state='denied'))
                    self.assertEqual(action['action']['op'], 'manifest_lookup')
                    events.append('original-manifest-inactive')
                    return dict(state='confirmed', value=dict(manifest=probe.manifest, applicable=False))
                def revoke(op, **fields):
                    self.assertEqual((op, fields['allowed'], fields['reference']),
                                     ('body_access', False, self.artifact['reference']))
                    events.append('withdraw-original-source')
                    source[0] = False
                def routes(*args):
                    events.append('original-route-current')
                    return [probe.choice] if route_current else []
                probe.creator = creator
                probe.call = lambda *args, **kwargs: events.append('original-receipt') or probe.final
                with patch('offline_delivery.run', side_effect=routes), contextlib.redirect_stdout(io.StringIO()):
                    if route_current:
                        withdraw_source(revoke, self.artifact['reference'], probe.source_authority)
                    else:
                        with self.assertRaises(RuntimeError):
                            withdraw_source(revoke, self.artifact['reference'], probe.source_authority)
                self.assertEqual(events[:4], ['creator-live', 'withdraw-original-source', 'creator-denied', 'original-route-current'])
                self.assertEqual(probe.finished, route_current)
                self.assertFalse(source[0])
                if route_current:
                    self.assertEqual(events[4:], ['original-manifest-inactive', 'original-receipt'])

    def test_an_already_denied_creator_source_cannot_masquerade_as_new_withdrawal(self):
        probe = ReconnectedReview(Path('/unavailable-binaries'))
        probe.reviewed = True
        probe.artifact = self.artifact
        probe.creator = Mock(return_value=dict(state='denied'))
        revoke = Mock()
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(RuntimeError):
            withdraw_source(revoke, self.artifact['reference'], probe.source_authority)
        revoke.assert_not_called()
        self.assertFalse(probe.finished)

    def test_probe_uses_only_read_authority_and_never_starts_or_approves_work(self):
        calls = []
        def action(op, admin=False, expected="confirmed", **fields):
            calls.append((op, admin, expected, fields))
            return dict(initialized=True) if fields["action"]["op"] == "initialize" else dict(state="denied")
        probe = ReaderBoundary()
        with contextlib.redirect_stdout(io.StringIO()):
            probe(action, self.task, self.run, self.artifact, dict(exit=dict(node="exit")))
        self.assertTrue(probe.observed)
        self.assertEqual([row[3]["action"]["op"] for row in calls], ["initialize", "prepare", "prepare"])
        self.assertEqual([row[1] for row in calls], [True, False, True])
        self.assertEqual(calls[-1][2], "denied")
        with self.assertRaises(RuntimeError):
            probe(action, self.task, self.run, self.artifact, dict(exit=dict(node="exit")))

    def test_success_for_wrong_principal_is_a_red_control_not_a_pass(self):
        def action(op, **fields):
            return dict(initialized=True) if fields["action"]["op"] == "initialize" else dict(state="confirmed")
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(RuntimeError):
            ReaderBoundary()(action, self.task, self.run, self.artifact, dict(exit=dict(node="exit")))


if __name__ == "__main__":
    unittest.main()
