"""Pure coordination boundary tests. These do not establish a GUI/service pass."""
import unittest
from task_discovery_gui import validate_ready, confirmed_listing, denied_preview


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


class EvidenceTests(unittest.TestCase):
    def test_only_authenticated_unexpired_empty_reply_counts_as_empty(self):
        good=dict(discovery_confirmed=True,discovering=False,discovered_tasks=0)
        self.assertTrue(confirmed_listing(good,0))
        for update in [dict(discovery_confirmed=False),dict(discovering=True),
                       dict(discovered_tasks=False),dict(discovered_tasks=1)]:
            self.assertFalse(confirmed_listing(dict(good,**update),0))
        for state in [{},dict(discovering=False,discovered_tasks=0),
                      dict(good,discovery_confirmed=None)]:
            self.assertFalse(confirmed_listing(state,0))

    def test_timeout_expiry_and_missing_body_are_not_authorization_denials(self):
        good=dict(body_denied=True,checking=False,preview=False,phase='completed')
        self.assertTrue(denied_preview(good))
        for update in [dict(body_denied=False),dict(body_denied=None),dict(checking=True),
                       dict(preview=True),dict(phase=None)]:
            self.assertFalse(denied_preview(dict(good,**update)))
        self.assertFalse(denied_preview(dict(checking=False,preview=False,phase='completed')))


if __name__ == '__main__':
    unittest.main()
