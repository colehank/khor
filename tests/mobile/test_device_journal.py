import unittest
from device_journal import reduce_document, unique


def document(rows):
    return dict(schema=1, actual_route='unavailable', first_network_packet_ms=None, events=rows)


def row(event, time=0, **extra):
    return dict(event=event, elapsed_ms=time, **extra)


def response(time=1, **extra):
    return row('response', time, operation='read', selected_path_after_response='unknown',
               first_read=True, aggregated_reads=0, **extra)


class JournalTests(unittest.TestCase):
    def test_boundaries_do_not_share_response(self):
        result = reduce_document(document([row('foreground'), row('pathChanged'),
            response(successful_response_ms=0)]))
        boundaries = result['boundaries']
        self.assertEqual(boundaries[0]['uncertainty'], 'overlapping_boundary')
        self.assertIsNone(boundaries[0]['first_subsequent_record'])
        self.assertEqual(boundaries[1]['event_index'], 1)
        self.assertEqual(boundaries[1]['first_subsequent_record']['successful_response_ms'], 0)
        self.assertEqual(boundaries[1]['uncertainty'], 'dispatch_time_unknown_bounded_history')

    def test_inactive_and_missing_sample(self):
        result = reduce_document(document([row('foreground'), row('inactive'),
            response(successful_response_ms=1), row('foreground', 2)]))
        self.assertEqual([b['uncertainty'] for b in result['boundaries']],
                         ['inactive_interruption', 'no_sample'])

    def test_rotated_history_never_proves_original_receipt(self):
        result = reduce_document(document([row('receiptConfirmed', 500)]))
        self.assertEqual(result['history'], 'bounded_may_be_rotated')
        self.assertEqual(result['original_input_receipt'], 'not_supplied_by_journal')

    def test_missing_native_evidence(self):
        result = reduce_document(document([row('foreground'), response()]))
        self.assertEqual(result['boundaries'][0]['uncertainty'], 'no_sample')

    def test_invalid_cross_fields(self):
        cases = [row('response'), row('foreground', operation='read'),
                 dict(response(), operation=None), dict(response(), first_read=None),
                 dict(response(), selected_path_after_response='ip'),
                 dict(response(), successful_response_ms=None),
                 dict(response(), operation='file'), dict(response(), aggregated_reads=True),
                 dict(response(), payload='private')]
        for value in cases:
            with self.subTest():
                with self.assertRaises(ValueError):
                    reduce_document(document([value]))
        with self.assertRaises(ValueError):
            reduce_document(document([row('foreground', 2), row('inactive', 1)]))
        with self.assertRaises(ValueError):
            reduce_document(document([response()] * 129))
        with self.assertRaises(ValueError):
            unique([('schema', 1), ('schema', 1)])


if __name__ == '__main__':
    unittest.main()
