"""Pure command-file controls; no GUI, device, binary or network."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import task_context_gui as qa


class OwnedWindow:
    def __init__(self,root,*,active=True,enabled=True,missing=False,lost=False,read_cost=0):
        self.window=qa.Window.__new__(qa.Window)
        self.window.commands=root/'commands.json';self.window.serial=0
        self.active=active;self.enabled=enabled;self.missing=missing;self.lost=lost
        self.now=0;self.read_cost=read_cost;self.serial=0;self.seen=[];self.ack=None
        self.window.read=self.read
    def read(self):
        self.now+=self.read_cost
        if self.window.commands.exists():
            command=json.loads(self.window.commands.read_bytes())
            if command['serial']>self.serial:
                self.serial=command['serial'];self.seen.append(command)
                if command.get('prepare_receipt') is True:self.active=True
                if 'receipt' in command:
                    if self.lost:self.active=False
                    self.ack=dict(serial=self.serial,guard_passed=self.enabled and self.active)
        value=dict(command_serial=self.serial,receipt_command=self.ack)
        if not self.missing:
            value['receipt_readiness']=dict(results_enabled=self.enabled,active=self.active,visible=True,
                                           ready=self.enabled and self.active)
        return value
    def clock(self):return self.now
    def sleep(self,seconds):self.now+=seconds
    def send(self):
        with patch.object(qa.time,'monotonic',self.clock),patch.object(qa.time,'sleep',self.sleep):
            self.window.send(receipt=dict(action='lookup',locator='synthetic-locator'))
    def business(self):return [row for row in self.seen if 'receipt' in row]


class ReadinessTests(unittest.TestCase):
    def test_inactive_window_is_prepared_once_before_single_lookup(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),active=False)
            owned.send()
            self.assertEqual(sum(row.get('prepare_receipt') is True for row in owned.seen),1)
            self.assertEqual(len(owned.business()),1)
            self.assertTrue(owned.ack['guard_passed'])

    def test_missing_results_never_writes_business_command(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),enabled=False)
            with self.assertRaises(RuntimeError):owned.send()
            self.assertEqual(owned.business(),[])

    def test_missing_ready_capability_is_not_treated_as_old_client_success(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),missing=True)
            with self.assertRaises((RuntimeError,TimeoutError)):owned.send()
            self.assertEqual(owned.business(),[])

    def test_focus_lost_at_consumption_is_failure_without_any_replay(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),lost=True)
            with self.assertRaises(RuntimeError):owned.send()
            self.assertEqual(len(owned.business()),1)
            self.assertFalse(owned.ack['guard_passed'])

    def test_late_ready_read_cannot_open_a_second_budget(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),read_cost=21)
            with self.assertRaises(TimeoutError):owned.send()
            self.assertEqual(owned.business(),[])

    def test_later_focus_loss_never_reactivates_or_replays(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory))
            owned.send();owned.active=False
            with self.assertRaises(RuntimeError):owned.send()
            self.assertEqual(len(owned.business()),1)
            self.assertFalse(any(row.get('prepare_receipt') for row in owned.seen))

    def test_state_read_shares_the_original_lookup_deadline(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory),active=False,read_cost=4)
            with patch.object(qa.time,'monotonic',owned.clock),patch.object(qa.time,'sleep',owned.sleep):
                owned.window.send(before=20,receipt=dict(action='lookup',locator='synthetic-locator'))
                with self.assertRaises(TimeoutError):
                    owned.window.wait(lambda value: True,before=20)
            self.assertEqual(len(owned.business()),1)
            self.assertEqual(owned.now,20)

    def test_focus_loss_while_waiting_for_context_is_explicit_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory));owned.send();owned.active=False
            with patch.object(qa.time,'monotonic',owned.clock),patch.object(qa.time,'sleep',owned.sleep):
                with self.assertRaises(RuntimeError):owned.window.state(lambda value: True)
            self.assertEqual(len(owned.business()),1)

    def test_inconsistent_ready_flag_cannot_replace_real_guard_fields(self):
        self.assertFalse(qa.Window.receipt_ready({'receipt_readiness':dict(results_enabled=True,
            active=False,visible=True,ready=True)}))

    def test_ready_window_sends_exactly_once_without_prepare(self):
        with tempfile.TemporaryDirectory() as directory:
            owned=OwnedWindow(Path(directory))
            owned.send()
            self.assertEqual(len(owned.business()),1)
            self.assertFalse(any(row.get('prepare_receipt') for row in owned.seen))


if __name__=='__main__':unittest.main()
