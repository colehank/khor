"""Pure controller/negative controls; no device, binary or network use."""
import ast
import hashlib
import io
import json
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import Mock, patch

import taskref_handoff as qa


class HandoffTests(unittest.TestCase):
    def test_provider_eof_before_ready_reports_preparation_and_owned_exit_code(self):
        process = Mock(stdout=io.StringIO(''))
        process.poll.return_value = 1
        with patch.object(qa.select, "select", return_value=([process.stdout], [], [])), \
                self.assertRaises(qa.ProviderPreparationError) as caught:
            qa.provider_ready(process, 300)
        self.assertEqual(caught.exception.reason, "closed_before_mobile_ready")
        self.assertEqual(caught.exception.exit_code, 1)

    def test_preparation_waitpid_race_uses_only_the_original_remaining_budget(self):
        process = Mock(stdout=io.StringIO(''))
        process.poll.return_value = None
        process.wait.return_value = 7
        now = iter([0, 0, 299])
        with patch.object(qa.select, "select", return_value=([process.stdout], [], [])), \
                self.assertRaises(qa.ProviderPreparationError) as caught:
            qa.provider_ready(process, 300, clock=lambda: next(now))
        process.wait.assert_called_once_with(timeout=1)
        self.assertEqual(caught.exception.exit_code, 7)
        process.terminate.assert_not_called()

    def test_prepare_timeout_without_observed_exit_keeps_unknown_and_does_not_wait_more(self):
        process = Mock(stdout=io.StringIO(''))
        process.poll.return_value = None
        with patch.object(qa.select, "select", return_value=([], [], [])), \
                self.assertRaises(qa.ProviderPreparationError) as caught:
            qa.provider_ready(process, 300)
        self.assertEqual(caught.exception.reason, "preparation_timeout")
        self.assertIsNone(caught.exception.exit_code)
        process.wait.assert_not_called()

    def test_eof_at_exhausted_deadline_never_allocates_another_wait(self):
        process = Mock(stdout=io.StringIO(''))
        process.poll.return_value = None
        process.wait.side_effect = qa.subprocess.TimeoutExpired('owned-provider', 0)
        clock = iter([0, 0, 301])
        with patch.object(qa.select, "select", return_value=([process.stdout], [], [])), \
                self.assertRaises(qa.ProviderPreparationError) as caught:
            qa.provider_ready(process, 300, clock=lambda: next(clock))
        process.wait.assert_called_once_with(timeout=0)
        self.assertIsNone(caught.exception.exit_code)

    def test_zero_exit_or_bad_preparation_message_is_never_ready_and_never_leaks_payload(self):
        secret = "private-negative-control"
        for payload, code in (('', 0), (secret + '\n', 1), ('{"event":"' + secret + '"}\n', -15),
                              ('{"event":"mobile_ready","unexpected":"' + secret + '"}\n', 1)):
            process = Mock(stdout=io.StringIO(payload))
            process.poll.return_value = code
            with patch.object(qa.select, "select", return_value=([process.stdout], [], [])), \
                    self.assertRaises(qa.ProviderPreparationError) as caught:
                qa.provider_ready(process, 300)
            report = qa.failure_report(caught.exception)
            self.assertEqual(report['phase'], 'provider_preparation')
            self.assertEqual(report['exit_code'], code)
            self.assertNotIn(secret, json.dumps(report))

    def test_late_ready_is_rejected_without_new_wait_and_timely_ready_is_unchanged(self):
        for now, error in (([0, 0, 300], True), ([0, 0, 299], False)):
            process = Mock(stdout=io.StringIO('{"event":"mobile_ready"}\n'))
            process.poll.return_value = None
            clock = iter(now)
            with patch.object(qa.select, "select", return_value=([process.stdout], [], [])):
                if error:
                    with self.assertRaises(qa.ProviderPreparationError):
                        qa.provider_ready(process, 300, clock=lambda: next(clock))
                else:
                    self.assertEqual(qa.provider_ready(process, 300, clock=lambda: next(clock)), {'event': 'mobile_ready'})
            process.wait.assert_not_called()

    def test_actual_engine_report_cannot_be_replaced_by_requested_features(self):
        with tempfile.TemporaryDirectory() as parent:
            path = Path(parent) / "report.json"
            path.write_text(json.dumps(dict(terminal_engine="libghostty-vt")))
            qa.actual_engine(path)
            for value in ({}, dict(terminal_engine="alacritty"), dict(requested_features="ghostty-vt")):
                path.write_text(json.dumps(value))
                with self.assertRaises(RuntimeError):
                    qa.actual_engine(path)

    def test_reference_is_locator_only_and_pinned_to_current_executor_store(self):
        value = dict(node="executor", store="generation", task="ios-created")
        self.assertIs(qa.task_reference(value, "executor", "generation"), value)
        for changed in (dict(value, node="other"), dict(value, store="stale"),
                        dict(value, run="do-not-select"), dict(value, task="bad_id"),
                        dict(value, task="../other"), [], None):
            with self.subTest(value=changed), self.assertRaises(RuntimeError):
                qa.task_reference(changed, "executor", "generation")

    def test_dynamic_highwater_is_used_without_allocating_a_new_input(self):
        self.assertEqual(qa.next_request({"offer": {"sequence": 351}}), 351)
        for value in (None, {}, {"sequence": 0}, {"sequence": True}, {"sequence": "351"},
                      {"sequence": 2**64}):
            with self.subTest(value=value), self.assertRaises(RuntimeError):
                qa.next_request({"offer": value})

    def test_exact_original_receipt_and_no_input_dispatch(self):
        session = dict(id="original", generation="generation")
        receipt = dict(generation="generation", state="delivered",
                       digest=hashlib.sha256((qa.DESKTOP_LINE + "\r").encode()).hexdigest())
        lab = Mock()
        lab.receipt_delivered.return_value = receipt
        self.assertEqual(qa.desktop_receipt(lab, session, 351), receipt)
        lab.receipt_delivered.assert_called_once_with(session, 351)
        self.assertFalse(lab.input.called)
        for field in ("generation", "state", "digest"):
            lab.receipt_delivered.return_value = dict(receipt, **{field: "other"})
            with self.subTest(field=field), self.assertRaises(RuntimeError):
                qa.desktop_receipt(lab, session, 351)

    def test_old_writer_must_be_revoked_and_denied_before_new_write_grant(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture = Mock(store=Path(parent) / "executor", actor="phone", session=dict(id="shell"))
            fixture.lab.root = Path(parent)
            fixture.verify.return_value = 4
            calls = []
            fixture.run.side_effect = lambda *args: calls.append(args)
            def denied():
                self.assertEqual(calls, [("khor-peer", "revoke-terminal", fixture.store, "phone", "shell")])
                calls.append(("old-denied",))
            qa.transfer_writer(fixture, "reader", 4, denied)
            self.assertEqual([call[1] if len(call) > 1 else call[0] for call in calls],
                             ["revoke-terminal", "old-denied", "revoke-terminal", "grant-terminal"])
            self.assertEqual(calls[-1][-3:], ("reader", "shell", "write"))

    def test_missing_old_denial_or_extra_input_never_grants_new_writer(self):
        for failure in ("no-denial", "extra-input", "effect"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as parent:
                fixture = Mock(store=Path(parent) / "executor", actor="phone", session=dict(id="shell"))
                fixture.lab.root = Path(parent)
                fixture.verify.return_value = 5 if failure == "extra-input" else 4
                if failure == "effect":
                    (Path(parent) / "forbidden-mobile-effect").write_bytes(b"BAD")
                denied = Mock(side_effect=RuntimeError("not denied") if failure == "no-denial" else None)
                with self.assertRaises(RuntimeError):
                    qa.transfer_writer(fixture, "reader", 4, denied)
                self.assertFalse(any(call.args[1] == "grant-terminal" for call in fixture.run.call_args_list))

    def test_role_events_are_bounded_and_cannot_skip_readonly_or_withdrawal(self):
        with patch.object(qa.select, "select", return_value=([1], [], [])):
            self.assertEqual(qa.read_event(io.StringIO('{"event":"observed"}\n'), "observed"), {"event": "observed"})
            for raw in ('{"event":"transferred"}\n', '[]\n', 'x' * 16385):
                with self.subTest(raw=raw[:30]), self.assertRaises((RuntimeError, ValueError)):
                    qa.read_event(io.StringIO(raw), "observed")
        sequence = [event for _, _, event in qa.EVENTS]
        self.assertLess(sequence.index("observed"), sequence.index("transferred"))
        self.assertLess(sequence.index("revoked"), sequence.index("cleared"))
        self.assertEqual(sequence[-1], "provider_closed")

    def test_failed_mobile_checkpoint_cannot_be_hidden_by_ready(self):
        with tempfile.TemporaryDirectory() as parent:
            root = Path(parent)
            (root / "ready").touch()
            (root / "failed").touch()
            with self.assertRaises(RuntimeError):
                qa.wait_checkpoint(root / "ready", failure=root / "failed")

    def test_only_the_exclusively_created_simulator_can_be_deleted(self):
        simulator = qa.Simulator(Path("explicit-test-app"), "explicit-model")
        with patch.object(simulator, "call") as call:
            simulator.close()
        self.assertFalse(call.called)
        simulator.device = "owned-new-uuid"
        with patch.object(simulator, "call") as call:
            simulator.close()
        self.assertEqual([args.args for args in call.call_args_list],
                         [("shutdown", "owned-new-uuid"), ("delete", "owned-new-uuid")])

    def test_native_mobile_command_matches_controller_and_marker_is_not_echo(self):
        source = qa.REPO / "apps/mobile/ios/Tests/TaskRefHandoffTests.swift"
        literal = re.search(r'let line = (".*")', source.read_text()).group(1)
        self.assertEqual(json.loads(literal), qa.MOBILE_LINE)
        self.assertNotIn("KHOR_TASK_GUI_SYNTHETIC", qa.MOBILE_LINE)
        self.assertEqual(qa.MOBILE_LINE.count(" >> khor-qa-effect"), 1)

    def test_provider_never_submits_binds_starts_or_creates_a_task_or_shell(self):
        tree = ast.parse(Path(qa.__file__).read_text())
        provider = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == "provider")
        actions = [node for node in ast.walk(provider) if isinstance(node, ast.Dict)]
        operations = []
        for action in actions:
            for key, value in zip(action.keys, action.values):
                if isinstance(key, ast.Constant) and key.value == "op" and isinstance(value, ast.Constant):
                    operations.append(value.value)
        self.assertEqual(set(operations), {"info", "inspect", "progress_access"})
        self.assertFalse(any(isinstance(node, ast.Attribute) and node.attr in {"create", "input", "write"}
                             for node in ast.walk(provider)))


if __name__ == "__main__":
    unittest.main()
