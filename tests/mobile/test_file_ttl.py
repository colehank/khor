"""Natural-expiry fixture controls only; no binaries, clocks or devices altered."""
import ast
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

import file_ttl as qa


class NaturalExpiryControls(unittest.TestCase):
    def test_terminal_binding_cannot_pollute_the_original_task_query_envelope(self):
        # khor_transport_task explicitly rejects selection.task.is_some();
        # only khor_transport_open may receive this exact binding.
        task = dict(node="executor", store="store", task="original-task")
        selection = dict(actor="phone", node="executor", session="original-shell", generation="generation",
                         file=dict(resource="qa-document", generation="file-generation"))
        launch = dict(version=1, store="private-client", network=False, selection=selection)
        original = deepcopy(launch)
        binding = dict(task=task, node="executor", session="original-shell", generation="generation", revision=1)
        terminal = qa.bound_terminal_launch(launch, binding, task)
        self.assertEqual(terminal["selection"]["task"], binding)
        self.assertEqual(launch, original, "terminal attach contaminated the later original Task inspect")
        self.assertIsNot(terminal, launch)
        terminal["selection"]["file"]["generation"] = "changed-terminal-copy"
        terminal["selection"]["task"]["task"]["store"] = "changed-terminal-copy"
        self.assertEqual(launch, original)
        self.assertEqual(binding["task"]["store"], "store")

    def test_terminal_open_refuses_another_task_shell_revision_or_prebound_query(self):
        task = dict(node="executor", store="store", task="original-task")
        launch = dict(selection=dict(node="executor", session="original-shell", generation="generation"))
        binding = dict(task=task, node="executor", session="original-shell", generation="generation", revision=1)
        for changed in (dict(binding, task=dict(task, task="other-task")),
                        dict(binding, task=dict(task, store="other-store")),
                        dict(binding, node="other-executor"), dict(binding, session="other-shell"),
                        dict(binding, generation="other-generation"), dict(binding, revision=2),
                        dict(binding, revision=True), None):
            with self.subTest(binding=changed), self.assertRaises(RuntimeError):
                qa.bound_terminal_launch(launch, changed, task)
        prebound = deepcopy(launch)
        prebound["selection"]["task"] = binding
        with self.assertRaises(RuntimeError):
            qa.bound_terminal_launch(prebound, binding, task)

    def test_unavailable_timeout_stale_or_revoked_is_never_file_expiry_evidence(self):
        bridge = object.__new__(qa.Bridge)
        view = SimpleNamespace(handle=1, route=1)
        for code in (-1, -2, -5, -7, -8, -9):
            bridge.call = Mock(return_value=SimpleNamespace(code=code, length=0))
            if code == -9:
                self.assertIsNone(bridge.act(view, "file", offset=0, expected=-9))
            else:
                with self.subTest(code=code), self.assertRaises(AssertionError):
                    bridge.act(view, "file", offset=0, expected=-9)

    def fixture(self, parent):
        root = Path(parent).resolve()
        store, runtime = root / "executor", root / "runtime"
        store.mkdir(mode=0o700)
        runtime.mkdir(mode=0o700)
        sessions = runtime / "sessions"
        sessions.mkdir(mode=0o700)
        session = sessions / "original"
        session.mkdir(mode=0o700)
        qa.private_json(session / "session.json", dict(id="original", generation="generation"))
        source = root / "synthetic.txt"
        source.write_bytes(qa.BODY)
        grant = dict(subject="phone", admission="admission", gateway="gateway", id="grant",
                     issued_ms=1000, until_ms=1000 + qa.TTL_MS)
        record = dict(node="executor", gateway="gateway", publications=[dict(kind="file", id="qa-document",
                      generation="generation", source=str(source), grants=[grant])])
        qa.private_json(store / "catalog.json", record)
        process = Mock()
        process.poll.return_value = None
        fixture = SimpleNamespace(root=root, store=store, actor="phone", node_id="executor",
                                  session=dict(id="original"), gateway=process,
                                  lab=SimpleNamespace(root=runtime, processes=[process]),
                                  ttl_clock=(time.time() * 1000, time.monotonic()))
        return fixture, record

    @staticmethod
    def rewrite(fixture, record):
        path = fixture.store / "catalog.json"
        path.unlink()
        qa.private_json(path, record)

    def test_same_grant_and_same_source_are_observed_without_mutation(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture, record = self.fixture(parent)
            snapshot = qa.GrantSnapshot(fixture)
            snapshot.unchanged(fixture)
            self.assertEqual(snapshot.grant["id"], "grant")
            self.assertEqual(qa.publication(fixture)[0], record)

    def test_regrant_republication_epoch_file_or_session_replacement_is_not_expiry(self):
        for mutation in ("id", "until", "generation", "epoch", "source", "session", "gateway-exit"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as parent:
                fixture, record = self.fixture(parent)
                snapshot = qa.GrantSnapshot(fixture)
                if mutation == "id": record["publications"][0]["grants"][0]["id"] = "replacement"
                elif mutation == "until": record["publications"][0]["grants"][0]["until_ms"] += 1
                elif mutation == "generation": record["publications"][0]["generation"] = "replacement"
                elif mutation == "epoch": record["gateway"] = "replacement"
                elif mutation == "source":
                    replacement = fixture.root / "replacement"
                    replacement.write_bytes(qa.BODY)
                    replacement.replace(fixture.root / "synthetic.txt")
                elif mutation == "session":
                    (fixture.lab.root / "sessions/original/session.json").write_text('{"id":"different"}')
                else: fixture.gateway.poll.return_value = 1
                if mutation in {"id", "until", "generation", "epoch"}: self.rewrite(fixture, record)
                with self.assertRaises(RuntimeError): snapshot.unchanged(fixture)

    def test_missing_ambiguous_or_changed_grant_is_rejected(self):
        for mutation in ("missing", "duplicate", "wrong-subject", "wrong-lifetime", "extra-field", "bool-time"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as parent:
                fixture, record = self.fixture(parent)
                grants = record["publications"][0]["grants"]
                if mutation == "missing": grants.clear()
                elif mutation == "duplicate": grants.append(deepcopy(grants[0]))
                elif mutation == "wrong-subject": grants[0]["subject"] = "other"
                elif mutation == "wrong-lifetime": grants[0]["until_ms"] += 1
                elif mutation == "extra-field": grants[0]["unexpected"] = True
                else: grants[0]["issued_ms"] = True
                self.rewrite(fixture, record)
                with self.assertRaises(RuntimeError): qa.GrantSnapshot(fixture)

    def test_existing_grant_never_gets_refreshed_to_make_the_test_pass(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture, _ = self.fixture(parent)
            fixture.run = Mock()
            with self.assertRaises(RuntimeError): qa.issue_once(fixture)
            self.assertFalse(fixture.run.called)

    def test_wall_and_monotonic_must_both_reach_the_original_deadline(self):
        now = [10.0]
        pauses = []
        def pause(seconds):
            pauses.append(seconds)
            now[0] += seconds
        waited = qa.wait_expiry(dict(until_ms=10100), wall=lambda: now[0], clock=lambda: now[0], pause=pause)
        self.assertGreaterEqual(waited, 100)
        self.assertTrue(pauses)

    def test_already_expired_baseline_and_clock_jumps_are_not_success(self):
        with self.assertRaises(RuntimeError):
            qa.wait_expiry(dict(until_ms=10000), wall=lambda: 10, clock=lambda: 10, pause=lambda _: None)
        for jump in (2, -2):
            mono, wall = [10.0], [10.0]
            def pause(seconds):
                mono[0] += seconds
                wall[0] += seconds + jump
            with self.subTest(jump=jump), self.assertRaises(RuntimeError):
                qa.wait_expiry(dict(until_ms=10100), wall=lambda: wall[0], clock=lambda: mono[0], pause=pause)

    def test_clock_before_gateway_start_is_also_pinned(self):
        qa.clock_consistent((10000, 10), wall=lambda: 10.15, clock=lambda: 10.15)
        with self.assertRaises(RuntimeError):
            qa.clock_consistent((10000, 10), wall=lambda: 10.15, clock=lambda: 10)

    def test_control_path_has_one_issuer_and_no_restart_revoke_or_republication(self):
        tree = ast.parse(Path(qa.__file__).read_text())
        for name in ("headless", "simulator"):
            function = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == name)
            issuers = [node for node in ast.walk(function) if isinstance(node, ast.Call)
                       and isinstance(node.func, ast.Name) and node.func.id == "issue_once"]
            self.assertEqual(len(issuers), 1)
            self.assertFalse(any(isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                                 and node.func.attr in {"restart", "revoke", "grant", "create"}
                                 for node in ast.walk(function)))
        forbidden = {"revoke-terminal", "publish-resource", "serve", "unpublish"}
        self.assertFalse(any(isinstance(node, ast.Constant) and isinstance(node.value, str) and node.value in forbidden
                             for node in ast.walk(tree)))


if __name__ == "__main__":
    unittest.main()
