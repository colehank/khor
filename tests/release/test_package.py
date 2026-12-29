import copy
import fnmatch
import tomllib
import tempfile
import unittest
from pathlib import Path
from check_package import check, digest
from materials import ROOT, inventory


class WorkspaceLayoutTest(unittest.TestCase):
    def test_workspace_globs_only_select_manifests(self):
        workspace = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']
        excluded = workspace.get('exclude', [])
        for member in workspace['members']:
            for path in ROOT.glob(member):
                relative = path.relative_to(ROOT).as_posix()
                if any(fnmatch.fnmatchcase(relative, pattern) for pattern in excluded):
                    continue
                with self.subTest(member=relative):
                    self.assertTrue((path / 'Cargo.toml').is_file(),
                                    'Python-only checks belong under tests, not a Cargo member glob')


class PackageTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root/'binary').write_bytes(b'fixture, not executable')
        (self.root/'LICENSE').write_text('fixture license')
        self.m = dict(schema=1, stage='candidate', platform='fixture', features=['fixture'],
                      source_commit='fixture', locks=inventory()['locks'],
                      files={n:digest(self.root/n) for n in ('binary','LICENSE')},
                      components=[dict(kind='native', source='fixture://test', status='pending',
                                       files=['binary','LICENSE'], license_files=['LICENSE'])],
                      unresolved=['fixture unresolved'], evidence={})

    def reject(self, mutate):
        m = copy.deepcopy(self.m)
        mutate(m)
        with self.assertRaises((ValueError, KeyError)):
            check(self.root, m, ROOT)

    def test_candidate_reports_unresolved(self):
        self.assertEqual(check(self.root,self.m,ROOT)['unresolved'], ['fixture unresolved'])

    def test_distribution_cannot_relabel_candidate(self):
        self.reject(lambda m:m.update(stage='distribution'))

    def test_missing_evidence_rejected(self):
        m=self.m;m.update(stage='distribution',unresolved=[])
        m['components'][0]['status']='reviewed'
        with self.assertRaises(ValueError):check(self.root,m,ROOT)

    def test_distribution_evidence_integrity(self):
        source = self.root/'source'
        source.mkdir()
        from materials import LOCKS
        for name in LOCKS:
            q=source/name;q.parent.mkdir(parents=True,exist_ok=True)
            q.write_bytes((ROOT/name).read_bytes())
        evidence=source/'evidence.txt';evidence.write_text('fixture evidence, not actual acceptance')
        # Keep source evidence outside the extracted package.
        package=self.root/'package';package.mkdir()
        for name in ('binary','LICENSE'):
            (self.root/name).rename(package/name)
        self.m.update(stage='distribution',unresolved=[])
        self.m['components'][0]['status']='reviewed'
        self.m['evidence']={k:dict(path='evidence.txt',sha256=digest(evidence)) for k in
            ('resolved_graph','native_links','resource_scan','build','tests','approval','rollback')}
        self.assertEqual(check(package,self.m,source)['stage'],'distribution')
        evidence.write_text('changed')
        with self.assertRaises(ValueError):check(package,self.m,source)

    def test_changed_lock_rejected(self):
        self.reject(lambda m:m['locks'].pop())

    def test_changed_bytes_rejected(self):
        (self.root/'binary').write_bytes(b'tampered')
        with self.assertRaises(ValueError):check(self.root,self.m,ROOT)

    def test_extra_file_rejected(self):
        (self.root/'unlisted-font').write_bytes(b'font')
        with self.assertRaises(ValueError):check(self.root,self.m,ROOT)

    def test_unattributed_file_rejected(self):
        self.reject(lambda m:m['components'][0]['files'].remove('binary'))

    def test_symlink_rejected(self):
        (self.root/'link').symlink_to(self.root/'binary')
        with self.assertRaises(ValueError):check(self.root,self.m,ROOT)

    def test_license_outside_package_rejected(self):
        self.reject(lambda m:m['components'][0].update(license_files=['../LICENSE']))

if __name__ == '__main__':unittest.main()
