"""Pure actual-reply classification for the isolated native RED fixture."""
import importlib.util
from pathlib import Path
import sys
import unittest
ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'apps/mobile/ios/Tests'))
spec=importlib.util.spec_from_file_location('artifact_refusal',ROOT/'apps/mobile/ios/Tests/artifact_refusal_smoke.py')
qa=importlib.util.module_from_spec(spec);spec.loader.exec_module(qa)


class RefusalControls(unittest.TestCase):
    def test_only_explicit_actual_not_visible_reply_proves_refusal(self):
        qa.explicit_denial(dict(state='denied',error='not_visible',value=None))
        for value in ({},dict(state='unknown'),dict(state='rejected',error='not_visible'),
                      dict(state='denied'),dict(state='denied',error='storage'),
                      dict(state='denied',error='not_visible',value={'private':'data'})):
            with self.subTest(value=value),self.assertRaises(RuntimeError):qa.explicit_denial(value)


if __name__=='__main__':unittest.main()
