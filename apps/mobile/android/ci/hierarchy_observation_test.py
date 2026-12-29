"""Execute the observation boundary in isolation, without importing device runners."""
import ast
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import Mock
import xml.etree.ElementTree as ET


class HierarchyObservationControls(unittest.TestCase):
    def boundary(self, adb):
        tree = ast.parse(Path(__file__).with_name('workbench.py').read_text())
        nodes = [n for n in tree.body if isinstance(n, (ast.FunctionDef, ast.ClassDef))
                 and n.name in ('snapshot', 'HierarchyObservationFailure')]
        scope = dict(adb=adb, subprocess=subprocess, sys=sys, ET=ET, TREE='synthetic', PACKAGE='synthetic')
        exec(compile(ast.Module(body=nodes, type_ignores=[]), '<boundary>', 'exec'), scope)
        return scope

    def test_each_failed_observation_is_classified_without_output_or_retry(self):
        error = subprocess.CalledProcessError(1, ['private'], output=b'private')
        for results, label in (([error, ''], 'hierarchy-dump'),
                               (['', error, ''], 'hierarchy-read'),
                               (['', '<', ''], 'hierarchy-parse'),
                               (['', '<hierarchy/>', error], 'hierarchy-cleanup'),
                               ([error, error], 'hierarchy-dump')):
            adb = Mock(side_effect=results)
            scope = self.boundary(adb)
            with self.assertRaises(scope['HierarchyObservationFailure']) as caught:
                scope['snapshot']()
            self.assertEqual(str(caught.exception), label)
            self.assertEqual(adb.call_count, len(results))

    def test_success_still_requires_app_owned_nodes_and_cleanup(self):
        adb = Mock(side_effect=['', '<hierarchy><node package="foreign"/><node package="synthetic"/></hierarchy>', ''])
        self.assertEqual(self.boundary(adb)['snapshot'](), [{'package': 'synthetic'}])
        self.assertEqual(adb.call_count, 3)
