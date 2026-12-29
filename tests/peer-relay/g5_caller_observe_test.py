import fcntl
import os
import threading
import unittest
from types import SimpleNamespace
from g5_caller_observe import pipe_size, queued_bytes, publication


class CallerObservation(unittest.TestCase):
    @unittest.skipUnless(hasattr(fcntl,'F_SETPIPE_SZ'),'Linux owned pipe sizing only')
    def test_capacity_and_bytes_are_real_owned_pipe_evidence(self):
        reader,writer=os.pipe()
        try:
            with os.fdopen(reader,'rb',buffering=0) as output:
                child=SimpleNamespace(stdout=output)
                capacity=pipe_size(child)
                self.assertEqual(capacity,4096)
                self.assertEqual(queued_bytes(child),0)
                self.assertEqual(os.write(writer,b'x'*capacity),capacity)
                self.assertEqual(queued_bytes(child),capacity)
                self.assertEqual(len(os.read(reader,capacity)),capacity)
                self.assertEqual(queued_bytes(child),0)
        finally:os.close(writer)

    def test_missing_saturated_or_partial_publication_is_not_zero(self):
        trace=SimpleNamespace(changed=threading.Condition(),error=None,lifecycle_incomplete=False,lifecycle_observations=[])
        self.assertIsNone(publication(trace))
        trace.lifecycle_observations=[dict(stage='action_started',operation='read',elapsed_us=1),dict(stage='action_reply',operation='read',elapsed_us=21)]
        value=publication(trace)
        self.assertTrue(value['action_reply_seen']);self.assertFalse(value['response_published_seen'])
        self.assertIsNone(value['source_publication_ms'])
        trace.lifecycle_observations.append(dict(stage='response_published',operation='read',elapsed_us=1021))
        self.assertEqual(publication(trace)['source_publication_ms'],1)
        trace.lifecycle_incomplete=True
        self.assertIsNone(publication(trace))
