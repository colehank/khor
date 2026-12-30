"""Pure timing/cleanup controls. Never launch a Runtime, Shell or network client."""
import subprocess
import unittest
import threading
from unittest.mock import Mock,MagicMock
from workspace_pty import WorkspacePTY,overlaps,require_overlap

class PTYControls(unittest.TestCase):
    def test_all_real_operation_kinds_must_overlap_directory_intervals(self):
        events=[dict(kind=kind,interval=(10,20)) for kind in ('write_ready','input','receipt','read')]
        require_overlap(events,[(15,25)])
        for missing in ('write_ready','input','receipt','read'):
            with self.subTest(missing=missing),self.assertRaises(AssertionError):
                require_overlap([event for event in events if event['kind']!=missing],[(15,25)])
        with self.assertRaises(AssertionError):require_overlap(events,[(20,25)])
        with self.assertRaises(AssertionError):require_overlap([],[(15,25)])
    def test_started_task_or_adjacent_operations_are_not_concurrency(self):
        self.assertFalse(overlaps((1,2),(2,3)))
        self.assertFalse(overlaps((1,1),(0,2)))
        self.assertTrue(overlaps((1,3),(2,4)))
    def test_runtime_cleanup_always_runs_after_owned_client_timeout(self):
        fixture=WorkspacePTY.__new__(WorkspacePTY);fixture.lab=Mock();fixture.lab.root=MagicMock();fixture.client=Mock();fixture.lock=threading.Lock();fixture.events=[];fixture.sequence=0
        fixture.client.poll.return_value=None
        fixture.client.wait.side_effect=[subprocess.TimeoutExpired('synthetic-owned-cli',5),0]
        with self.assertRaises(RuntimeError):fixture.cleanup()
        fixture.client.kill.assert_called_once();fixture.lab.cleanup.assert_called_once()
    def test_runtime_cleanup_runs_even_if_client_stop_raises(self):
        fixture=WorkspacePTY.__new__(WorkspacePTY);fixture.lab=Mock();fixture.lab.root=MagicMock();fixture.client=Mock();fixture.lock=threading.Lock();fixture.events=[];fixture.sequence=0
        fixture.client.poll.return_value=None;fixture.client.send_signal.side_effect=OSError('synthetic')
        with self.assertRaises(OSError):fixture.cleanup()
        fixture.lab.cleanup.assert_called_once()

if __name__=='__main__':unittest.main()
