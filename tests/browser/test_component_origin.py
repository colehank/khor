"""Static wiring guard; native OriginPolicy remains the authority."""
from pathlib import Path
import unittest


def check(source):
    required = (
        'let localURL = URL(string: "http://127.0.0.1:1/component-only")!',
        'let borrowedURL = URL(string: "http://borrowed.test:1/component-only")!',
        'let url = scenario == "early-retry" ? borrowedURL : localURL',
        'address: "127.0.0.1:1", authority: "borrowed.test:1"',
        'scenario == "early-retry" ? .borrowed(url, credentials) : .local(url)',
    )
    assert all(item in source for item in required)


class OriginControls(unittest.TestCase):
    def test_actual_probe_keeps_dns_origin_and_local_cases_separate(self):
        check(Path(__file__).with_name('component_state.swift').read_text())

    def test_numeric_origin_wrong_authority_or_local_reroute_is_rejected(self):
        source = Path(__file__).with_name('component_state.swift').read_text()
        for old, new in (
            ('http://borrowed.test:1/', 'http://127.0.0.1:1/'),
            ('authority: "borrowed.test:1"', 'authority: "127.0.0.1:1"'),
            ('? borrowedURL : localURL', '? borrowedURL : borrowedURL'),
        ):
            with self.assertRaises(AssertionError):
                check(source.replace(old, new))


if __name__ == '__main__':
    unittest.main()
