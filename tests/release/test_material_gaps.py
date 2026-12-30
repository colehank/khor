import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from material_gaps import report

SECRET = 'operator-secret'
REGISTRY = 'registry+https://' + SECRET + ':credential@registry.invalid/index'


class GapTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'Cargo.toml').write_text('[workspace]\nmembers=["apps/*"]\nexclude=[]\n[workspace.package]\nversion="1"\n')
        (self.root / 'Cargo.lock').write_text('version=4\n[[package]]\nname="registry-package"\nversion="1"\nsource=' + json.dumps(REGISTRY) + '\n')
        self.packages = []
        self.members = []
        self.rows = []

    def add(self, name, relative, source=None, member=False, declared=True):
        identity = 'captured-' + str(len(self.packages)) + SECRET
        manifest = '/captured/' + SECRET + '/repo/' + relative
        package = dict(id=identity, name=name, version='1', source=source, manifest_path=manifest)
        self.packages.append(package)
        if member:self.members.append(identity)
        if declared:
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('[package]\nname=' + json.dumps(name) + '\nversion="1"\n')
        self.rows.append(dict(name=name, version='1', source=None if source is None else 'sha256:' + hashlib.sha256(source.encode()).hexdigest(),
            materials=[], unresolved=[], status='unreviewed', artifacts=[]))

    def inputs(self):
        metadata = json.dumps(dict(packages=self.packages, workspace_members=self.members,
            workspace_root='/captured/' + SECRET + '/repo')).encode()
        inventory = json.dumps(dict(schema=1, packages=self.rows,
            evidence=dict(metadata_sha256=hashlib.sha256(metadata).hexdigest()))).encode()
        return inventory, metadata

    def run_report(self):
        return report(*self.inputs(), self.root)

    def test_membership_and_manifest_prove_workspace_not_name_prefix(self):
        self.add('third-party-looking-name', 'apps/member/Cargo.toml', member=True)
        self.add('khor-lookalike', 'vendor/unregistered/Cargo.toml')
        result = self.run_report()
        self.assertEqual([r['source_class'] for r in result['gaps']], ['workspace_member', 'local_path_unresolved'])
        self.assertNotIn(SECRET, json.dumps(result))
        self.assertNotIn(self.temp.name, json.dumps(result))
        self.assertEqual(sorted(i for group in result['action_groups'] for i in group['inventory_rows']), [0, 1])

    def test_registry_requires_exact_source_fingerprint_and_lock(self):
        self.add('registry-package', 'unused/Cargo.toml', source=REGISTRY, declared=False)
        result = self.run_report()
        self.assertEqual(result['gaps'][0]['source_class'], 'registry')
        self.assertNotIn(SECRET, json.dumps(result))
        self.assertNotIn('credential', json.dumps(result))
        self.packages[0]['source'] = 'registry+https://different.invalid/index'
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'unresolved')
        self.rows[0]['source'] = 'sha256:' + hashlib.sha256(self.packages[0]['source'].encode()).hexdigest()
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'unresolved')
        self.packages[0]['source'] = REGISTRY
        self.rows[0]['source'] = 'sha256:' + hashlib.sha256(REGISTRY.encode()).hexdigest()
        (self.root / 'Cargo.lock').write_text('version=4\npackage=[]\n')
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'unresolved')

    def test_registered_path_is_third_party_even_with_null_source(self):
        self.add('khor-vendor-name', 'vendor/native/Cargo.toml')
        review = self.root / 'docs/architecture/evidence'
        review.mkdir(parents=True)
        (review / 'vendor-reviews.json').write_text(json.dumps(dict(reviews=['docs/architecture/evidence/native.json'])))
        (review / 'native.json').write_text(json.dumps(dict(path='vendor/native', name='khor-vendor-name', version='1')))
        result = self.run_report()
        self.assertEqual(result['gaps'][0]['source_class'], 'third_party_vendored')
        self.assertEqual(result['local_third_party'][0]['status'], 'unreviewed')

    def test_captured_paths_are_not_followed_and_ambiguous_identity_stays_unknown(self):
        self.add('local', 'apps/member/Cargo.toml', member=True)
        self.packages[0]['manifest_path'] = '/outside/' + SECRET + '/Cargo.toml'
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'local_path_unresolved')
        self.packages.append(dict(self.packages[0], id='other'))
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'unresolved')
        self.assertNotIn(SECRET, json.dumps(self.run_report()))

    def test_different_batch_and_reviewed_input_are_rejected(self):
        self.add('local', 'apps/member/Cargo.toml', member=True)
        inventory, metadata = self.inputs()
        with self.assertRaisesRegex(ValueError, 'metadata_hash'):
            report(inventory, metadata + b' ', self.root)
        self.rows[0]['status'] = 'reviewed'
        with self.assertRaisesRegex(ValueError, 'review_status'):
            self.run_report()

    def test_notice_gap_is_not_a_legal_requirement_or_a_root_file_claim(self):
        self.add('local', 'apps/member/Cargo.toml', member=True)
        self.rows[0]['materials'] = [dict(text='private license body that must not be copied')]
        self.rows[0]['unresolved'] = ['declared license material missing or outside package; manual collection required']
        result = self.run_report()
        row = result['gaps'][0]
        self.assertEqual(row['missing'], ['declared_material_unavailable_or_outside_package'])
        self.assertEqual(row['notice_review'], 'not_supplied_not_a_notice_requirement_verdict')
        self.assertNotIn('private license body', json.dumps(result))
        self.assertEqual(result['status'], 'unreviewed')

    def test_source_symlink_is_not_followed(self):
        self.add('local', 'apps/member/Cargo.toml', member=True)
        manifest = self.root / 'apps/member/Cargo.toml'
        manifest.unlink()
        manifest.symlink_to('/outside/' + SECRET)
        self.assertEqual(self.run_report()['gaps'][0]['source_class'], 'local_path_unresolved')
        self.assertNotIn(SECRET, json.dumps(self.run_report()))


if __name__ == '__main__':
    unittest.main()
