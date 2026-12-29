import unittest
from unittest.mock import patch
from outage_matrix import validate_outcome, lease, launch_owned, require_alive, port_closed, final_gets_valid
import subprocess
import errno
from unittest.mock import Mock


class MatrixControl(unittest.TestCase):
    def test_failure_is_not_recovery(self):
        for case in ('one-way','half-close'):
            validate_outcome(case,b'HTTP/1.1 200 OK\r\n\r\nmarker',1)
            for data,elapsed in ((b'',1),(b'marker',31)):
                with self.assertRaises(AssertionError):validate_outcome(case,data,elapsed)
    def test_no_path_must_fail_bounded_without_body(self):
        validate_outcome('no-path',b'',30)
        for data,elapsed in ((b'marker',1),(b'',33)):
            with self.assertRaises(AssertionError):validate_outcome('no-path',data,elapsed)
    def test_denied_lease_does_not_produce_credentials(self):
        from pathlib import Path
        with patch('outage_matrix.socket.socket') as sock, patch('outage_matrix.http.client.HTTPResponse') as response:
            response.return_value.status=403
            active,status=lease(Path('/exclusive/test'),{})
            self.assertIsNone(active);self.assertEqual(status,403)
            sock.return_value.close.assert_called_once()

    def test_child_stdin_is_owned_not_inherited_eof(self):
        with patch('outage_matrix.subprocess.Popen') as popen:
            launch_owned(['/explicit/fixture','http'],None)
            self.assertIs(popen.call_args.kwargs['stdin'],subprocess.PIPE)
            self.assertIs(popen.call_args.kwargs['stdout'],subprocess.PIPE)
    def test_exited_child_never_counts_as_healthy(self):
        alive=Mock();alive.poll.return_value=None
        dead=Mock();dead.poll.return_value=0
        require_alive([alive])
        with self.assertRaises(RuntimeError):require_alive([alive,dead])
    def test_only_connection_refused_proves_port_closed(self):
        for status,expected in ((0,False),(errno.ECONNREFUSED,True),(errno.ETIMEDOUT,False),(errno.EACCES,False)):
            with patch('outage_matrix.socket.socket') as stream:
                stream.return_value.__enter__.return_value.connect_ex.return_value=status
                self.assertEqual(port_closed('127.0.0.1:12345'),expected)
    def test_late_extra_get_fails_shutdown_count(self):
        self.assertTrue(final_gets_valid(2))
        for count in (0,1,3,4): self.assertFalse(final_gets_valid(count))


if __name__=='__main__':unittest.main()
