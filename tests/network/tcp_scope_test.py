import struct
import tempfile
from pathlib import Path
import unittest
from tcp_scope import TcpScope


class ScopeControls(unittest.TestCase):
    def test_owned_scope_is_exclusive_bounded_and_has_no_address_output(self):
        with tempfile.TemporaryDirectory() as parent:
            path=Path(parent)/'scope'
            scope=TcpScope(path,[12345,23456,12345])
            self.assertEqual(path.stat().st_mode & 0o777,0o600)
            self.assertEqual(scope.counters(),dict(allowed=0,denied=0,port80=0))
            self.assertEqual(struct.unpack('<14Q',path.read_bytes())[2],2)
            with self.assertRaises(FileExistsError):TcpScope(path,[12345])
            for values in ([0],[65536],[True],list(range(1,10))):
                with self.assertRaises(AssertionError):TcpScope(Path(parent)/'invalid',values)
            path.write_bytes(b'incomplete')
            with self.assertRaises(AssertionError):scope.counters()

    def test_child_environment_is_explicit_and_never_inherits_a_preload_or_proxy(self):
        with tempfile.TemporaryDirectory() as parent:
            root=Path(parent);library=root/'owned.so';library.write_bytes(b'fixture')
            scope=TcpScope(root/'scope',[12345])
            environment=scope.environment(library,dict(LD_PRELOAD='other',HTTPS_PROXY='private',OTHER='retained'))
            self.assertEqual(environment['LD_PRELOAD'],str(library.resolve()))
            self.assertNotIn('HTTPS_PROXY',environment)
            self.assertEqual(environment['OTHER'],'retained')


if __name__=='__main__':unittest.main()
