"""Source-only manifest/cfg controls. Cargo resolution/native tests run on build hosts."""
import hashlib
from pathlib import Path
import re
import tomllib
import unittest

ROOT=Path(__file__).resolve().parents[2]
SOURCE=(ROOT/'apps/desktop/src/terminal_grid.rs').read_text()
MANIFEST=tomllib.loads((ROOT/'apps/desktop/Cargo.toml').read_text())


def evaluate(expression,target,features,test=False):
    # The small cfg subset in this file only, parsed from actual source predicates.
    tokens=re.findall(r'"[^"]*"|[A-Za-z_][A-Za-z_0-9]*|[(),=]',expression)
    position=0
    def take():
        nonlocal position
        value=tokens[position];position+=1;return value
    def item():
        word=take()
        if word in ('any','all','not'):
            assert take()=='(';values=[]
            while tokens[position]!=')':
                values.append(item())
                if tokens[position]==',':take()
            take()
            if word=='not':assert len(values)==1;return not values[0]
            return any(values) if word=='any' else all(values)
        if word=='test':return test
        assert take()=='='
        value=take().strip('"')
        if word=='target_os':return target==value
        assert word=='feature'
        return value in features
    value=item();assert position==len(tokens);return value


class SelectionControls(unittest.TestCase):
    def test_actual_cfg_matrix_selects_one_factory(self):
        expressions=re.findall(r'#\[cfg\(([^\]]+)\)\]\nmod selected',SOURCE)
        self.assertEqual(len(expressions),2)
        for target in ('macos','windows','linux'):
            for features in (set(),{'ghostty-vt'},{'alacritty-compat'},{'ghostty-vt','alacritty-compat'}):
                selected=[evaluate(e,target,features) for e in expressions]
                expected='ghostty-vt' in features or target=='macos' and 'alacritty-compat' not in features
                self.assertEqual(selected,[expected,not expected],(target,features))
    def test_macos_normal_dependency_has_no_alacritty(self):
        self.assertNotIn('alacritty_terminal',MANIFEST['dependencies'])
        mac=MANIFEST['target']['cfg(target_os = "macos")']['dependencies']
        self.assertTrue(mac['alacritty_terminal']['optional'])
        self.assertEqual(mac['khor-terminal']['features'],['ghostty-vt'])
    def test_non_macos_default_keeps_compat_without_ghostty_target(self):
        other=MANIFEST['target']['cfg(not(target_os = "macos"))']['dependencies']
        self.assertFalse(other['alacritty_terminal'].get('optional',False))
        self.assertNotIn('khor-terminal',other)
        self.assertNotIn('default',MANIFEST['features'])
    def test_old_dependency_is_explicit_or_test_only_on_macos(self):
        self.assertEqual(MANIFEST['features']['alacritty-compat'],['dep:alacritty_terminal'])
        self.assertIn('alacritty_terminal',MANIFEST['dev-dependencies'])
        expression=re.search(r'#\[cfg\(([^\]]+)\)\]\nmod alacritty',SOURCE).group(1)
        self.assertFalse(evaluate(expression,'macos',set()))
        self.assertFalse(evaluate(expression,'macos',{'ghostty-vt'}))
        self.assertTrue(evaluate(expression,'macos',set(),test=True))
        self.assertTrue(evaluate(expression,'macos',{'alacritty-compat'}))
    def test_unix_comparison_windows_no_zig_test_default_preserved(self):
        self.assertEqual(MANIFEST['target']['cfg(unix)']['dev-dependencies']['khor-terminal']['features'],['ghostty-vt'])
        self.assertEqual(MANIFEST['dependencies']['vte'],'=0.15.0')
    def test_compatibility_implementation_retained_byte_for_byte(self):
        text=(ROOT/'apps/desktop/src/terminal_grid/alacritty.rs').read_text()
        body=text[text.index('pub struct Grid'):]
        self.assertEqual(hashlib.sha256(body.encode()).hexdigest(),'b1ed5b46f1cc7be508b74a70167e5423b32066dca2b8f4cdebeab845acd09ce5')
    def test_qa_uses_factory_name_not_separate_feature_guess(self):
        mac=(ROOT/'apps/desktop/src/macos.rs').read_text()
        self.assertIn('"terminal_engine":khor_desktop::terminal_grid::engine_name()',mac)
        self.assertIn('selected::NAME',SOURCE)
        self.assertIn('pub use selected::new_engine;',SOURCE)
        self.assertIn('GhosttyEngine::new(columns, lines)',SOURCE)
    def test_apple_resource_contract_and_lightweight_fallback_entry(self):
        decision=(ROOT/'docs/decisions/0016-terminal-engine.md').read_text()
        self.assertIn('ghostty-vt-1.0.1.xcframework.zip',decision)
        self.assertIn('c0f9631277f726154c8f521954d17cdc41aac4626fc0df8cf925a19ee58e829b',decision)
        self.assertIn('GHOSTTY_RELEASE_DIR',decision)
        script=(ROOT/'tests/ci/macos-desktop.sh').read_text()
        self.assertIn('cargo test --locked -p khor-desktop\n',script)
        self.assertIn('cargo test --locked -p khor-desktop --features alacritty-compat --lib terminal_grid::selection_tests',script)
        self.assertNotIn('zig build',script)
        self.assertNotIn('setup-zig',script)

    def test_all_alacritty_declarations_keep_same_pin(self):
        rows=[MANIFEST['dev-dependencies']['alacritty_terminal']]+[values['dependencies']['alacritty_terminal']
            for values in MANIFEST['target'].values() if 'alacritty_terminal' in values.get('dependencies',{})]
        self.assertEqual(len(rows),3)
        self.assertTrue(all(r['rev']=='4c129667ce56611becdc82de6e28218c80e2e88f' and r['default-features'] is False for r in rows))


if __name__=='__main__':unittest.main()
