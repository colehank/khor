import json
from pathlib import Path
import tempfile
import unittest
from resolved_materials import inventory


def messages(event):
    return (json.dumps(event) + '\n' + json.dumps({'reason': 'build-finished', 'success': True})).encode()


class ResolvedMaterialsTests(unittest.TestCase):
    def test_observed_only_and_material_content(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'LICENSE').write_text('fixture license')
            package = {'id': 'private-id', 'name': 'fixture', 'version': '1',
                       'manifest_path': str(root / 'Cargo.toml'), 'source': None}
            metadata = json.dumps({'packages': [package, dict(package, id='unused', name='unused')],
                                   'resolve': {'nodes': []}}).encode()
            event = {'reason': 'compiler-artifact', 'package_id': 'private-id',
                     'target': {'kind': ['custom-build'], 'name': 'build-script-build'}}
            result = inventory(metadata, messages(event))
            self.assertEqual(len(result['packages']), 1)
            self.assertEqual(result['packages'][0]['materials'][0]['text'], 'fixture license')
            self.assertNotIn(directory, json.dumps(result))
            event['package_id'] = 'unknown'
            with self.assertRaisesRegex(ValueError, 'missing from metadata'):
                inventory(metadata, messages(event))
            package['license_file'] = '../outside'
            package['source'] = 'git+file:///private/location?token=secret'
            result = inventory(json.dumps({'packages': [package], 'resolve': {}}).encode(),
                               messages(dict(event, package_id='private-id')))
            self.assertNotIn('secret', json.dumps(result))
            self.assertNotIn('/private', json.dumps(result))
            self.assertTrue(any('outside package' in item for item in result['packages'][0]['unresolved']))
            for bad in (b'', json.dumps(dict(event, package_id='private-id')).encode(),
                        b'{"reason":"build-finished","success":false}',
                        b'{"reason":"build-finished","success":true}'):
                with self.assertRaises(ValueError):
                    inventory(metadata, bad)
