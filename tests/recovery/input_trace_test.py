import json
import unittest
from input_trace import summarize


def event(stage, elapsed=0, operation='input', **extra):
    return json.dumps({'qa_input': dict(operation=operation, event=stage, elapsed_us=elapsed, **extra)})


class InputTraceTests(unittest.TestCase):
    def test_pair_only_fixed_schema_and_no_raw_logs(self):
        lines = ['private arbitrary log', event('client_authorize_begin', 10),
                 event('client_authorize_end', 40), event('unknown', 99),
                 event('pty_begin', cookie='must-not-appear'), event('pty_begin', -1),
                 event('pty_begin', True), event('pty_begin', 2**64),
                 event('pty_begin', operation='private'), '[]']
        result = summarize(lines)
        self.assertEqual(len(result['events']), 2)
        self.assertEqual(result['durations'], [dict(operation='input', stage='client_authorize', duration_us=30)])
        self.assertNotIn('private', json.dumps(result))
        self.assertNotIn('must-not-appear', json.dumps(result))

    def test_incomplete_or_reversed_pairs_do_not_fabricate_durations(self):
        self.assertEqual(summarize([event('pty_end'), event('pty_begin', 30), event('pty_end', 20)])['durations'], [])

    def test_budget_and_read_limit(self):
        self.assertEqual(len(summarize([event('client_reply')] * 300)['events']), 256)
        self.assertEqual(summarize(['x'] * 4096 + [event('client_reply')])['events'], [])


if __name__ == '__main__':
    unittest.main()
