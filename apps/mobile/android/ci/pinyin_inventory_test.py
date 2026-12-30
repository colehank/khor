"""Pure fixed-schema controls; never an Android/system-IME result."""
from copy import deepcopy
import unittest
from pinyin_inventory import summarize,BOOLS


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

    def test_inconsistent_current_or_missing_selected_cannot_be_positive(self):
        for changes in (dict(current_subtype_known=False),dict(selected_known=False)):
            value=complete();value.update(changes)
            with self.assertRaises(RuntimeError):summarize(value)
        value=complete();value.update(selected_known=False,selected_preinstalled=False,engine='unknown',
                                     chinese_keyboard_declared=False,chinese_keyboard_enabled=False)
        self.assertEqual(summarize(value)['status'],'missing')


if __name__=='__main__':unittest.main()
