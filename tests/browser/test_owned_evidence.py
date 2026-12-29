import unittest
from owned_evidence import parse_sample, state


class EvidenceTest(unittest.TestCase):
    def test_owned_sample(self):
        row = '120 1.5 Tue Dec 29 16:00:00 2026 42 1 /private/owned-run/helper'
        self.assertEqual(parse_sample(row, '/private/owned-run')['rss_kib'], 120)
        with self.assertRaises(ValueError):
            parse_sample(row, '/private/other-run')

    def test_report_whitelist(self):
        result = state({'browser': {'status': 'blocked', 'active_exit': 'fixture', 'choices': ['secret'], 'url': 'secret'}})
        self.assertEqual(result['status'], 'blocked')
        self.assertNotIn('choices', result)
        self.assertNotIn('url', result)


if __name__ == '__main__':
    unittest.main()
