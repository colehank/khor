#!/usr/bin/env python3
"""Unknown is not success, and looking up the original receipt is not input retry."""
import copy
import unittest
from unittest.mock import patch
import receipt

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')


class ReceiptConfirmation(unittest.TestCase):
    def setUp(self):
        self.now = 0.
        self.lookups = []
        self.initial = {'ok': True, 'value': {'generation': 'original-generation', 'digest': 'original-digest', 'state': 'unknown'}}
        self.clock = patch.object(receipt.time, 'monotonic', lambda: self.now)
        self.sleep = patch.object(receipt.time, 'sleep', self.advance)
        self.clock.start(); self.sleep.start()
        self.addCleanup(self.clock.stop); self.addCleanup(self.sleep.stop)

    def advance(self, amount):
        self.now += amount

    def confirm(self, initial=None, query=None):
        def lookup(request, remaining):
            self.lookups.append((request, remaining))
            return query(request, remaining) if query else self.initial
        return receipt.confirm_delivery(initial if initial is not None else self.initial, '1', 'original-generation', 'original-digest', 5., lookup)

    def test_unknown_then_original_delivered_uses_only_receipt_queries(self):
        delivered = copy.deepcopy(self.initial); delivered['value']['state'] = 'delivered'
        def query(request, remaining):
            self.advance(.1)
            return self.initial if len(self.lookups) == 1 else delivered
        self.assertEqual(self.confirm(query=query)['state'], 'delivered')
        self.assertEqual([x[0] for x in self.lookups], ['1', '1'])
        self.assertLess(self.lookups[1][1], self.lookups[0][1])

    def test_repeated_unknown_does_not_reset_the_original_deadline(self):
        with self.assertRaises(TimeoutError):
            self.confirm()
        self.assertLessEqual(self.now, 5.)
        self.assertGreater(self.now, 4.9)
        self.assertLessEqual(len(self.lookups), 100)

    def test_rejection_and_unsupported_states_are_never_retried(self):
        for state in ['expired', 'not_accepted', 'intent_bound', 'rejected', None]:
            value = copy.deepcopy(self.initial); value['value']['state'] = state
            with self.assertRaises(AssertionError): self.confirm(value)
        with self.assertRaises(AssertionError): self.confirm({'ok': False, 'value': 'receipt expired or unknown'})
        self.assertEqual(self.lookups, [])

    def test_both_first_response_and_lookup_must_match_generation_and_digest(self):
        for key in ['generation', 'digest']:
            wrong = copy.deepcopy(self.initial); wrong['value'][key] = 'different'; wrong['value']['state'] = 'delivered'
            with self.assertRaises(AssertionError): self.confirm(wrong)
            with self.assertRaises(AssertionError): self.confirm(query=lambda *_: wrong)

    def test_lookup_rejection_is_not_a_delivered_receipt(self):
        with self.assertRaises(AssertionError):
            self.confirm(query=lambda *_: {'ok': False, 'value': 'revoked'})
        self.assertEqual(len(self.lookups), 1)

    def test_late_delivered_does_not_extend_the_input_budget(self):
        delivered = copy.deepcopy(self.initial); delivered['value']['state'] = 'delivered'
        def late(*_):
            self.advance(5.)
            return delivered
        with self.assertRaises(TimeoutError): self.confirm(query=late)


if __name__ == '__main__':
    unittest.main()
