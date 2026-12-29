"""Pure verdict controls. No emulator, native library, storage or ADB is used."""
import os
from pathlib import Path
import unittest
from unittest.mock import patch
from creator import main, note_value, original_task, restored


def label(value, description=''):
    return {'class': 'android.widget.TextView', 'text': value, 'content-desc': description}


class CreatorControls(unittest.TestCase):
    def setUp(self):
        self.task = dict(node='original-node', store='original-store', task='original-task')
        self.run = dict(id='original-run', operation='42')
        self.rows = [label('任务库 ID'), label('original-store'), label('任务 ID'), label('original-task'),
                     label('原执行记录'), label('original-run'), label('原操作 42'),
                     label('版本 2 · 已完成'), label('查看原任务成果')]

    def test_exact_original_task_and_completed_run_is_required(self):
        self.assertEqual(original_task(self.rows, self.task['node']), self.task)
        restored(self.rows, self.task, self.run)
        for old, new in [('original-store', 'other-store'), ('original-task', 'other-task'),
                         ('original-run', 'other-run'), ('原操作 42', '原操作 43'),
                         ('版本 2 · 已完成', '版本 2 · 执行中'), ('查看原任务成果', '其他')]:
            changed = [dict(row, text=new) if row['text'] == old else row for row in self.rows]
            with self.subTest(field=old), self.assertRaises(RuntimeError):
                restored(changed, self.task, self.run)

    def test_recovery_must_not_offer_terminal_or_another_start(self):
        for extra in (label('打开终端'), label('绑定当前终端'), label('选择执行出口'), label('', '终端')):
            with self.subTest(extra=extra['text']), self.assertRaises(RuntimeError):
                restored(self.rows + [extra], self.task, self.run)

    def test_duplicate_empty_missing_and_wrong_class_metadata_never_passes(self):
        for rows in ([label('任务 ID')], [label('任务 ID'), label('')],
                     [label('任务 ID'), label('first'), label('任务 ID'), label('second')],
                     [label('任务 ID'), dict(label('value'), **{'class': 'android.widget.Button'})]):
            with self.subTest(count=len(rows)), self.assertRaises(RuntimeError):
                note_value(rows, '任务 ID')

    def test_non_hosted_or_physical_target_cannot_reach_adb(self):
        with patch('creator.require_hosted', side_effect=RuntimeError('fixed-policy')), patch('creator.adb') as adb:
            with self.assertRaises(RuntimeError): main(Path('/unused'), Path('/unused'), Path('/unused'))
            adb.assert_not_called()
        with patch('creator.require_hosted'), patch.dict(os.environ, ANDROID_SERIAL='physical-refused'), patch('creator.adb') as adb:
            with self.assertRaises(RuntimeError): main(Path('/unused'), Path('/unused'), Path('/unused'))
            adb.assert_not_called()


if __name__ == '__main__':
    unittest.main()
