"""Pure coordination boundary tests. These do not establish a GUI/service pass."""
import unittest
from task_discovery_gui import validate_ready


class HandoffTests(unittest.TestCase):
    def test_route_only_handoff_accepts_isolated_routes(self):
        for hint, relay in [('127.0.0.1:1234', False), ('relay', True)]:
            validate_ready(dict(event='ready', node='executor', hint=hint,
                                creator_offline=True), 'reader', relay)

    def test_locator_credentials_and_non_offline_creator_fail_closed(self):
        good = dict(event='ready', node='executor', hint='127.0.0.1:1234', creator_offline=True)
        for extra in ['task', 'run', 'locator', 'binding', 'token', 'identity']:
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                validate_ready(dict(good, **{extra: 'forbidden'}), 'reader', False)
        for changed in [dict(creator_offline=False), dict(creator_offline=1), dict(node='reader'),
                        dict(hint='192.0.2.1:1234'), dict(hint='relay'), dict(event='other')]:
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                validate_ready(dict(good, **changed), 'reader', False)


if __name__ == '__main__':
    unittest.main()
