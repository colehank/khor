"""Pure negative controls: no binaries, sockets, processes or fault installation."""
import copy
import json
import unittest
from native_return_proof import check_sibling, confirm


class NativeReturnTests(unittest.TestCase):
    def fixture(self):
        original = {'ok': True, 'value': {'bytes': [65, 66], 'next': 2, 'start': 0, 'exited': False}}
        candidate = {'ok': True, 'value': {'bytes': [], 'exited': False}}
        actual = dict(ok=True, value=copy.deepcopy(original['value']),
                      _network={'after': {'mode': 'auto_direct_relay'}})
        flags = dict(original_hits=1, candidate_hits=1, elapsed_ms=123.5,
                     candidate_held=True, candidate_ready=False, barrier_errors=[],
                     sibling_isolated=True, carriers_restored=True)
        return original, candidate, actual, flags

    def test_exact_original_once_and_scalar_evidence(self):
        original, candidate, actual, flags = self.fixture()
        proof = confirm(original, candidate, actual, **flags)
        self.assertTrue(proof['exact_snapshot'])
        self.assertNotIn('passed', proof)  # Shared checks and cleanup must finish first.
        self.assertNotIn('bytes', json.dumps(proof))
        self.assertNotIn('value', json.dumps(proof))

    def test_equal_peer_snapshot_is_not_original_native_return(self):
        original, candidate, actual, flags = self.fixture()
        actual['_network']['after']['mode'] = 'peer_relay'
        with self.assertRaises(AssertionError):
            confirm(original, candidate, actual, **flags)

    def test_changed_snapshot_or_rejected_missing_node_replies_fail(self):
        for change in ('different_bytes', 'different_cursor', 'original_empty', 'original_refused', 'candidate_refused', 'actual_refused'):
            with self.subTest(change=change):
                original, candidate, actual, flags = self.fixture()
                if change == 'different_bytes': actual['value']['bytes'] = [67]
                elif change == 'different_cursor': actual['value']['next'] = 3
                elif change == 'original_empty': original['value']['bytes'] = []
                elif change == 'original_refused': original['ok'] = False
                elif change == 'candidate_refused': candidate['ok'] = False
                else: actual['ok'] = False
                with self.assertRaises(AssertionError):
                    confirm(original, candidate, actual, **flags)

    def test_replay_release_ready_error_and_budget_fail(self):
        changes = [('original_hits', 2), ('candidate_hits', 2), ('original_hits', 0),
                   ('candidate_hits', True), ('candidate_held', False), ('candidate_ready', True),
                   ('barrier_errors', ['BarrierTimeout']), ('sibling_isolated', False),
                   ('carriers_restored', False), ('elapsed_ms', 5000), ('elapsed_ms', -1),
                   ('elapsed_ms', float('nan')), ('elapsed_ms', float('inf'))]
        for field, value in changes:
            with self.subTest(field=field, value=value):
                original, candidate, actual, flags = self.fixture()
                flags[field] = value
                with self.assertRaises(AssertionError):
                    confirm(original, candidate, actual, **flags)

    def test_sibling_cannot_satisfy_either_selected_barrier(self):
        reply = {'ok': True, 'value': {'writable': True}}
        flags = dict(original_entered=False, candidate_entered=False, original_hits=0, candidate_hits=0)
        self.assertTrue(check_sibling(reply, **flags))
        for key in flags:
            changed = dict(flags, **{key: True if key.endswith('entered') else 1})
            with self.subTest(key=key), self.assertRaises(AssertionError):
                check_sibling(reply, **changed)
        with self.assertRaises(AssertionError):
            check_sibling({'ok': False}, **flags)
        with self.assertRaises(AssertionError):
            check_sibling({'ok': True, 'value': {'writable': False}}, **flags)


if __name__ == '__main__':
    unittest.main()
