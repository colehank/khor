"""Bounded controller negative controls. No binaries, devices or real network."""
import contextlib
import io
import json
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

import device_handoff as qa


class ControllerTests(unittest.TestCase):
    def test_invalid_origin_is_rejected_without_echo_or_fixture_creation(self):
        with tempfile.TemporaryDirectory() as parent:
            root = Path(parent) / "must-not-exist"
            secret = "private-negative-control"
            result = subprocess.run([sys.executable, "-BS", str(Path(qa.__file__)), "phone",
                                     "--bin", "absent-binaries", "--root", str(root),
                                     "--actor", "a" * 64, "--relay-origin",
                                     "https://user:" + secret + "@relay.example"],
                                    capture_output=True, text=True, timeout=5)
            self.assertEqual(result.returncode, 1)
            self.assertNotIn(secret, result.stdout + result.stderr)
            self.assertEqual(json.loads(result.stdout)["error"], "ValueError")
            self.assertFalse(root.exists())

    def test_only_public_device_ids_and_explicit_https_origins(self):
        self.assertEqual(qa.actor_id("ab" * 32), "ab" * 32)
        for value in ("", "a" * 63, "A" * 64, "secret-file", "a" * 65):
            with self.subTest(value=value), self.assertRaises(ValueError):
                qa.actor_id(value)
        for value in ("https://relay.example", "https://relay.example:443/", "https://[::1]:443"):
            self.assertEqual(qa.relay_origin(value), value)
        for value in ("http://relay.example", "https://user@relay.example", "https://relay.example/path",
                      "https://relay.example/?token=x", "https://relay.example/#x",
                      "https://relay.example:99999", "https://relay.example:bad", "https://relay.example:", "https://relay.example/."):
            with self.subTest(value=value), self.assertRaises(ValueError):
                qa.relay_origin(value)

    def test_existing_root_is_never_adopted_or_dispatched(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            marker = root / "preserve"
            marker.write_bytes(b"unchanged")
            fixture = qa.Fixture(Path("synthetic-bin"), root)
            with patch.object(qa.subprocess, "Popen") as launch, self.assertRaises(FileExistsError):
                fixture.start()
            self.assertFalse(launch.called)
            fixture.close()
            self.assertEqual(marker.read_bytes(), b"unchanged")

    def test_no_wildcard_interface_or_implicit_relay_fallback(self):
        for address in ("0.0.0.0", "::", "not-an-ip"):
            with self.assertRaises(ValueError):
                qa.Fixture(Path("synthetic-bin"), Path("absent-root"), listen=address)
        with self.assertRaises(ValueError):
            qa.Fixture(Path("synthetic-bin"), Path("absent-root"), origin="http://relay.example")

    def receipt_fixture(self, parent):
        root = Path(parent) / "runtime"
        receipts = root / "sessions" / "synthetic" / "receipts"
        for directory in (root, root / "sessions", receipts.parent, receipts):
            directory.mkdir(mode=0o700)
        session = dict(id="synthetic", generation="generation")
        record = dict(generation="generation", digest="a" * 64, state="intent_bound",
                      offered=dict(intent="private-synthetic-intent", state="delivered"))
        path = receipts / "1"
        qa.private_json(path, record)
        lab = Mock(root=root)
        lab.target = lambda session, **fields: dict(session=session["id"], generation=session["generation"], **fields)
        lab.endpoint.return_value = {"private": "synthetic"}
        reply = dict(ok=True, value=dict(request="1", intent=record["offered"]["intent"],
                                        receipt=dict(generation="generation", digest="a" * 64, state="delivered")))
        return lab, session, record, path, reply

    def test_original_receipts_are_read_only_and_bound(self):
        with tempfile.TemporaryDirectory() as parent:
            lab, session, _, _, reply = self.receipt_fixture(parent)
            with patch.object(qa, "wire", return_value=reply) as invoke:
                self.assertEqual(qa.verify_receipts(lab, session), 1)
            action = invoke.call_args.args[1]
            self.assertEqual(set(action), {"ReceiptOffered"})
            self.assertEqual(action["ReceiptOffered"]["request"], "1")
            self.assertIn("deadline", invoke.call_args.kwargs)
            self.assertFalse(lab.input.called)

    def test_actual_mobile_terminal_legacy_receipt_keeps_its_original_number(self):
        # terminal::Action::Input is forwarded as Op::Input, not InputOffered.
        # Serde omits `offered` for this production route. It must use Receipt.
        with tempfile.TemporaryDirectory() as parent:
            lab, session, record, path, _ = self.receipt_fixture(parent)
            record.pop("offered")
            record["state"] = "delivered"
            path.unlink()
            qa.private_json(path, record)
            with patch.object(qa, "wire", return_value=dict(ok=True, value=record)) as invoke:
                self.assertEqual(qa.verify_receipts(lab, session), 1)
            self.assertEqual(invoke.call_args.args[1], {"Receipt": dict(
                session=session["id"], generation=session["generation"], request="1")})
            self.assertFalse(lab.input.called)

    def test_intent_bound_record_cannot_fall_back_to_a_legacy_receipt(self):
        with tempfile.TemporaryDirectory() as parent:
            lab, session, _, _, _ = self.receipt_fixture(parent)
            legacy = dict(generation=session["generation"], digest="a" * 64, state="delivered")
            with patch.object(qa, "wire", return_value=dict(ok=True, value=legacy)) as invoke, \
                    self.assertRaises(RuntimeError):
                qa.verify_receipts(lab, session)
            self.assertEqual(set(invoke.call_args.args[1]), {"ReceiptOffered"})

    def test_legacy_wrong_digest_generation_or_unknown_reply_is_not_confirmation(self):
        for field in ("generation", "digest", "state"):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as parent:
                lab, session, record, path, _ = self.receipt_fixture(parent)
                record.pop("offered")
                record["state"] = "delivered"
                path.unlink()
                qa.private_json(path, record)
                changed = dict(record, **{field: "other"})
                with patch.object(qa, "wire", return_value=dict(ok=True, value=changed)) as invoke, \
                        self.assertRaises(RuntimeError):
                    qa.verify_receipts(lab, session)
                self.assertEqual(set(invoke.call_args.args[1]), {"Receipt"})

    def test_legacy_pending_or_malformed_offered_record_never_falls_back(self):
        for mutation in ("pending", "missing_intent", "null_binding", "extra_field"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as parent:
                lab, session, record, path, _ = self.receipt_fixture(parent)
                if mutation == "pending":
                    record.pop("offered")
                    record["state"] = "unknown"
                elif mutation == "missing_intent":
                    record["offered"].pop("intent")
                elif mutation == "null_binding":
                    record["offered"] = None
                else:
                    record["unexpected"] = True
                path.unlink()
                qa.private_json(path, record)
                with patch.object(qa, "wire") as invoke, self.assertRaises(RuntimeError):
                    qa.verify_receipts(lab, session)
                self.assertFalse(invoke.called)

    def test_wrong_number_intent_generation_digest_or_unknown_is_not_confirmation(self):
        for field in ("request", "intent", "generation", "digest", "state", "ok"):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as parent:
                lab, session, _, _, reply = self.receipt_fixture(parent)
                if field == "ok":
                    reply["ok"] = False
                elif field in ("request", "intent"):
                    reply["value"][field] = "other"
                else:
                    reply["value"]["receipt"][field] = "other"
                with patch.object(qa, "wire", return_value=reply), self.assertRaises(RuntimeError):
                    qa.verify_receipts(lab, session)

    def test_pending_record_and_symlink_never_query_or_send(self):
        for mutation in ("pending", "symlink", "wrong_generation"):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as parent:
                lab, session, record, path, _ = self.receipt_fixture(parent)
                if mutation == "pending":
                    record["offered"]["state"] = "unknown"
                    path.unlink()
                    qa.private_json(path, record)
                elif mutation == "wrong_generation":
                    record["generation"] = "other"
                    path.unlink()
                    qa.private_json(path, record)
                else:
                    other = path.with_name("outside")
                    path.rename(other)
                    path.symlink_to(other)
                with patch.object(qa, "wire") as invoke, self.assertRaises((RuntimeError, OSError)):
                    qa.verify_receipts(lab, session)
                self.assertFalse(invoke.called)

    def test_late_receipt_does_not_extend_eight_second_observation(self):
        with tempfile.TemporaryDirectory() as parent:
            lab, session, _, _, reply = self.receipt_fixture(parent)
            with patch.object(qa, "wire", return_value=reply), \
                    patch.object(qa.time, "monotonic", side_effect=[0, 0, 8]), self.assertRaises(TimeoutError):
                qa.verify_receipts(lab, session)

    def test_effect_missing_duplicate_or_symlink_is_not_success(self):
        with tempfile.TemporaryDirectory() as parent:
            root = Path(parent)
            (root / "runtime").mkdir()
            effect = root / "runtime" / "khor-qa-effect"
            for value in (b"", b"XX", b"X\n"):
                effect.write_bytes(value)
                with self.assertRaises(RuntimeError):
                    qa.check_effect(root)
            effect.write_bytes(b"X")
            qa.check_effect(root)
            effect.unlink()
            effect.symlink_to(root / "other")
            with self.assertRaises(OSError):
                qa.check_effect(root)

    def test_cancelled_pair_never_grants(self):
        fixture = Mock(report={"verified": [], "operator_attested": []})
        with patch("builtins.input", return_value="cancel"), contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaises(RuntimeError):
            qa.phone(fixture, "a" * 64)
        self.assertFalse(fixture.grant.called)

    def test_phone_only_observes_and_never_dispatches_input_or_reconnect(self):
        fixture = Mock(report={"verified": [], "operator_attested": []})
        fixture.verify.return_value = 2
        with patch("builtins.input", side_effect=["paired", "input", "roamed", "denied"]), \
                contextlib.redirect_stdout(io.StringIO()):
            qa.phone(fixture, "a" * 64)
        self.assertEqual([call[0] for call in fixture.method_calls],
                         ["pair", "grant", "verify", "verify", "revoke", "verify"])
        self.assertEqual(fixture.report["physical_network"], "operator_attested_not_instrumented")

    def test_extra_input_during_recovery_is_failure(self):
        fixture = Mock(report={"verified": [], "operator_attested": []})
        fixture.verify.side_effect = [1, 2]
        with patch("builtins.input", side_effect=["paired", "input", "roamed"]), \
                contextlib.redirect_stdout(io.StringIO()), self.assertRaises(RuntimeError):
            qa.phone(fixture, "a" * 64)

    def test_gateway_stop_error_cannot_skip_session_cleanup(self):
        fixture = qa.Fixture(Path("synthetic-bin"), Path("absent-root"))
        fixture.gateway = Mock()
        fixture.gateway.terminate.side_effect = OSError("synthetic stop failure")
        fixture.lab = Mock(processes=[])
        fixture.cleanup_owner = Mock()
        fixture.cleanup_owner.cleanup.return_value = dict(confirmed=0, ended=0, failures=[])
        with self.assertRaises(OSError):
            fixture.close()
        self.assertTrue(fixture.cleanup_owner.cleanup.called)

    def test_missing_original_end_is_never_cleanup_success(self):
        fixture = qa.Fixture(Path("synthetic-bin"), Path("absent-root"))
        fixture.session = dict(id="original")
        fixture.lab = Mock(processes=[])
        fixture.cleanup_owner = Mock()
        fixture.cleanup_owner.cleanup.return_value = dict(confirmed=0, ended=0, failures=[])
        with self.assertRaises(RuntimeError):
            fixture.close()

    def test_recovery_refuses_a_replaced_root(self):
        with tempfile.TemporaryDirectory() as parent:
            root = Path(parent)
            qa.private_json(root / "owner.json", dict(identity=[0, 0], spec=qa.spec_for(root)))
            with patch.object(qa.FixtureCleanup, "cleanup") as clean, self.assertRaises(RuntimeError):
                qa.recover(Path("synthetic-bin"), root)
            self.assertFalse(clean.called)



    def test_declared_command_accepts_only_exact_ordered_partition_digests(self):
        expected = b"abc\r"
        for parts in ([expected], [b"a", b"bc", b"\r"], [b"ab", b"c\r"]):
            qa.verify_declared_input([(i + 1, hashlib.sha256(part).hexdigest()) for i, part in enumerate(parts)], expected)

    def test_corrections_extra_commands_reorder_and_missing_bytes_cannot_pass(self):
        expected = b"abc\r"
        for parts in ([b"x", b"\x7f", expected], [b"bad;", expected], [b"a", b"c", b"b", b"\r"],
                      [b"ab", b"\r"], [expected, b"\r"], [b"abc\n"]):
            with self.subTest(count=len(parts)),self.assertRaises(RuntimeError):
                qa.verify_declared_input([(i + 1, hashlib.sha256(part).hexdigest()) for i, part in enumerate(parts)], expected)

    def test_missing_or_nonoriginal_sequence_cannot_be_a_complete_input(self):
        digest=hashlib.sha256(b"abc").hexdigest()
        for chunks in ([],[(2,digest)],[(0,digest)],[(1,digest),(1,digest)]):
            with self.assertRaises(RuntimeError):qa.verify_declared_input(chunks,b"abc")

    def test_strict_match_runs_after_actual_original_receipt_query(self):
        with tempfile.TemporaryDirectory() as parent:
            lab,session,record,path,_=self.receipt_fixture(parent)
            record.pop('offered');record['state']='delivered'
            record['digest']=hashlib.sha256(b'ab\r').hexdigest()
            path.unlink();qa.private_json(path,record)
            with patch.object(qa,'wire',return_value=dict(ok=True,value=record)) as invoke:
                self.assertEqual(qa.verify_receipts(lab,session,expected_input=b'ab\r'),1)
            self.assertEqual(invoke.call_args.args[1]['Receipt']['request'],'1')
            with patch.object(qa,'wire',return_value=dict(ok=True,value=record)),self.assertRaises(RuntimeError):
                qa.verify_receipts(lab,session,expected_input=b'ab\n')
            self.assertFalse(lab.input.called)

    def test_final_command_validation_cannot_cross_original_observation_deadline(self):
        with tempfile.TemporaryDirectory() as parent:
            lab,session,record,path,_=self.receipt_fixture(parent)
            record.pop('offered');record['state']='delivered';record['digest']=hashlib.sha256(b'a').hexdigest()
            path.unlink();qa.private_json(path,record)
            with patch.object(qa,'wire',return_value=dict(ok=True,value=record)), \
                    patch.object(qa.time,'monotonic',side_effect=[0,0,0,8]), self.assertRaises(TimeoutError):
                qa.verify_receipts(lab,session,expected_input=b'a')

if __name__ == "__main__":
    unittest.main()
