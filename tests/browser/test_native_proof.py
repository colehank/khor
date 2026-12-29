import os
from pathlib import Path
import tempfile
import unittest
from retry_view import confirm_late_release, proof_image


class ProofControls(unittest.TestCase):
    def test_cancelled_target_write_is_not_late_response_evidence(self):
        confirm_late_release(True)
        for value in (False,None,1):
            with self.assertRaises(AssertionError):confirm_late_release(value)
    def test_missing_blank_public_or_symlink_file_cannot_pass(self):
        with tempfile.TemporaryDirectory() as root:
            p=Path(root)/'owned.png'
            p.write_bytes(b'\x89PNG\r\n\x1a\n'+b'x'*120);p.chmod(0o600)
            proof_image(p)
            p.chmod(0o644)
            with self.assertRaises(AssertionError):proof_image(p)
            p.chmod(0o600)
            link=Path(root)/'link.png';link.symlink_to(p)
            with self.assertRaises(AssertionError):proof_image(link)
            p.write_bytes(b'')
            with self.assertRaises(AssertionError):proof_image(p)


if __name__=='__main__':unittest.main()
