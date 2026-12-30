"""Pure fixed-schema controls; never an Android/system-IME result."""
from copy import deepcopy
import unittest
from pinyin_inventory import summarize,BOOLS,require_instrumentation,PACKAGE


def complete():
    return dict(schema=1,engine='gboard',**{key:True for key in BOOLS})


class InventoryControls(unittest.TestCase):
    def test_declared_enabled_chinese_never_proves_offline_candidates_or_commit(self):
        result=summarize(complete())
        self.assertEqual(result['status'],'manual')
        for key in ('candidate_observed','candidate_visible','offline_lexicon_verified',
                    'system_candidate_verified','exact_commit_verified'):self.assertIs(result[key],False)

    def test_missing_components_are_explicit_and_incomplete_is_not_absence(self):
        for key,reason in [('inventory_complete','inventory_incomplete'),
                           ('selected_preinstalled','selected_system_ime_missing'),
                           ('chinese_keyboard_declared','declared_chinese_subtype_missing'),
                           ('chinese_keyboard_enabled','enabled_chinese_subtype_missing')]:
            value=complete();value[key]=False;result=summarize(value)
            self.assertEqual((result['status'],result['reason']),('missing',reason))

    def test_raw_labels_ids_extra_verdicts_and_type_coercion_are_rejected(self):
        for extra in ('locale','subtype','package','text','candidates','history','passed','system_candidate_verified'):
            with self.subTest(extra=extra),self.assertRaises(RuntimeError):summarize(dict(complete(),**{extra:'private'}))
        for key in BOOLS|{'schema','engine'}:
            value=complete();value[key]=1 if key in BOOLS else True
            with self.subTest(key=key),self.assertRaises(RuntimeError):summarize(value)

    def test_installed_apk_must_expose_exact_unique_instrumentation(self):
        for component in (PACKAGE+'/.SystemPinyinInventory',PACKAGE+'/'+PACKAGE+'.SystemPinyinInventory'):
            require_instrumentation('instrumentation:'+component+' (target='+PACKAGE+')')
        for value in ('', 'instrumentation:'+PACKAGE+'/.SystemImeAutomation (target='+PACKAGE+')',
                      'instrumentation:'+PACKAGE+'/.SystemPinyinInventory (target=other)',
                      ('instrumentation:'+PACKAGE+'/.SystemPinyinInventory (target='+PACKAGE+')\n')*2):
            with self.subTest(value=value),self.assertRaises(RuntimeError):require_instrumentation(value)

    def test_original_emulator_entry_invokes_inventory_after_all_original_gates(self):
        from pathlib import Path
        root=Path(__file__).resolve().parents[1]
        entry=(root/'ci/emulator.sh').read_text()
        self.assertLess(entry.index('"$android/ci/creator.py"'),entry.index('source "$android/ci/pinyin_inventory.sh"'))
        self.assertIn('if [[ ${KHOR_SYSTEM_IME_QA:-0} == 1 ]]',entry)
        import xml.etree.ElementTree as ET
        doc=ET.parse(root/'test/AndroidManifest.xml')
        ns='{http://schemas.android.com/apk/res/android}'
        rows=[row for row in doc.findall('instrumentation') if row.get(ns+'name')=='.SystemPinyinInventory']
        self.assertEqual(len(rows),1)
        self.assertEqual(rows[0].get(ns+'targetPackage'),PACKAGE)
        self.assertTrue((root/'test/dev/khor/rebuild/terminal/SystemPinyinInventory.java').is_file())

    def test_inconsistent_current_or_missing_selected_cannot_be_positive(self):
        for changes in (dict(current_subtype_known=False),dict(selected_known=False)):
            value=complete();value.update(changes)
            with self.assertRaises(RuntimeError):summarize(value)
        value=complete();value.update(selected_known=False,selected_preinstalled=False,engine='unknown',
                                     chinese_keyboard_declared=False,chinese_keyboard_enabled=False)
        self.assertEqual(summarize(value)['status'],'missing')


if __name__=='__main__':unittest.main()
