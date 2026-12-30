"""Synthetic local pipes/files only. No product, SDK, SSH or connection."""
import io
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
import handoff_channel as channel


def packet(event):return dict(event=event)


class HandoffChannelTests(unittest.TestCase):
    def pair(self):return channel.Protocol('synthetic','outer'),channel.Protocol('synthetic','executor')

    def phase_a(self,a,c):
        a.incoming(c.outgoing('data',packet('executor_ready')))
        c.incoming(a.outgoing('data',packet('identities')))
        a.incoming(c.outgoing('data',packet('creator_ready')))
        c.incoming(a.outgoing('data',packet('creator_stopped')))
        a.incoming(c.outgoing('data',packet('prepare_original')))
        c.incoming(a.outgoing('data',packet('creator_prepared')))
        a.incoming(c.outgoing('data',packet('phase_a_complete')))
        c.incoming(a.outgoing('a_ack'))

    def test_exact_two_batches_same_protocol_objects_and_original_exit(self):
        a,c=self.pair();self.phase_a(a,c)
        self.assertEqual((a.sent,a.received,c.sent,c.received),(4,4,4,4))
        self.assertTrue(a.ack and c.ack)
        for incoming,outgoing in zip(channel.EVENTS['outer'][3:],channel.EVENTS['executor'][4:]):
            c.incoming(a.outgoing('data',packet(incoming)))
            a.incoming(c.outgoing('data',packet(outgoing)))
        exit=c.outgoing('exit',dict(code=0));self.assertEqual(a.incoming(exit)['value'],dict(code=0))
        self.assertEqual((a.out_index,c.out_index),(8,9))
        self.assertEqual((a.sent,c.sent),(9,10))

    def test_no_automatic_begin_b_and_no_premature_success(self):
        a,c=self.pair()
        for protocol in (a,c):
            with self.assertRaises(channel.Invalid):protocol.outgoing('data',packet('begin_b'))
        a,c=self.pair()
        with self.assertRaises(channel.Invalid):c.outgoing('exit',dict(code=0))
        self.assertEqual(a.incoming(c.outgoing('exit',dict(code=17)))['value']['code'],17)

    def test_duplicate_out_of_order_cross_trial_and_private_fields_fail(self):
        a,c=self.pair();first=c.outgoing('data',packet('executor_ready'));a.incoming(first)
        with self.assertRaises(channel.Invalid):a.incoming(first)
        for change in (dict(run='different'),dict(seq=2),dict(side='outer')):
            a,c=self.pair();value=c.outgoing('data',packet('executor_ready'));value.update(change)
            with self.assertRaises(channel.Invalid):a.incoming(value)
        a,c=self.pair()
        with self.assertRaises(channel.Invalid):c.outgoing('data',dict(event='executor_ready',token='synthetic-secret'))

    def test_a_ack_is_not_continue_and_cannot_repeat(self):
        a,c=self.pair();self.phase_a(a,c)
        self.assertEqual(a.out_index,3);self.assertEqual(c.in_index,3)
        with self.assertRaises(channel.Invalid):a.outgoing('a_ack')
        c.incoming(a.outgoing('data',packet('begin_b')))
        with self.assertRaises(channel.Invalid):a.outgoing('data',packet('begin_b'))

    def test_frame_is_complete_before_exclusive_publication(self):
        with tempfile.TemporaryDirectory() as directory:
            path=Path(directory)/'packet.json';link=os.link
            def publish(temporary,destination):
                self.assertFalse(destination.exists())
                self.assertEqual(json.loads(temporary.read_text()),dict(synthetic=True))
                link(temporary,destination)
            with patch.object(channel.os,'link',side_effect=publish):channel.put(path,dict(synthetic=True))
            self.assertEqual(channel.read(path),dict(synthetic=True))
            self.assertEqual(list(Path(directory).iterdir()),[path])
            with self.assertRaises(FileExistsError):channel.put(path,dict(synthetic=False))
            self.assertEqual(channel.read(path),dict(synthetic=True))

    def test_private_exclusive_files_and_exact_once_manual_command(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';channel.initialize(root,'outer','synthetic')
            with self.assertRaises(FileExistsError):channel.initialize(root,'outer','synthetic')
            with self.assertRaises((channel.Invalid,FileNotFoundError)):channel.continue_once(root)
            channel.put(root/'outer-gap.json',dict(waiting=True))
            channel.put(root/'batch-a-done.json',dict(sent=4,received=4))
            channel.put(root/'batch-b-started.json',dict(started=True))
            fd=channel.fifo(root,'continue.fifo')
            try:
                channel.continue_once(root)
                self.assertEqual(os.read(fd,64),b'continue\n')
                with self.assertRaises(FileExistsError):channel.continue_once(root)
                with self.assertRaises(BlockingIOError):os.read(fd,64)
            finally:os.close(fd)

    def test_fifo_alone_never_creates_a_continue(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';channel.initialize(root,'outer','synthetic')
            fd=channel.fifo(root,'continue.fifo')
            try:self.assertEqual(select.select([fd],[],[],0)[0],[])
            finally:os.close(fd)
            self.assertFalse((root/'continue-command.json').exists())

    def test_public_logs_cannot_include_wire_identity_or_raw_error(self):
        self.assertEqual(channel.public(dict(phase_a_complete=True,waiting_for_explicit_continue=True)),
            dict(phase_a_complete=True,waiting_for_explicit_continue=True))
        self.assertEqual(channel.public(dict(target_stage='configure',target_reply_state='confirmed',passed=True))['passed'],True)
        for value in (dict(actor='synthetic-id'),dict(target_stage='private string'),dict(body='synthetic body')):
            with self.assertRaises(channel.Invalid):channel.public(value)

    def test_real_local_relay_transfers_a_without_manual_delay_or_ssh(self):
        # Actual relay process + its private mailbox, driven by synthetic pipes.
        # It does not invoke the product or imply native execution evidence.
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';channel.initialize(root,'outer','synthetic')
            script=str(Path(channel.__file__))
            relay=subprocess.Popen([sys.executable,'-BS',script,'relay','--exchange',str(root)],
                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            own=channel.Protocol('synthetic','executor')
            incoming=channel.fifo(root,'in.notify')
            def deliver(event):
                value=own.outgoing('data',packet(event))
                channel.put(root/'in'/f'{value["seq"]:04}.json',value);channel.notify(incoming)
                self.assertTrue(select.select([relay.stdout],[],[],2)[0])
                self.assertEqual(json.loads(relay.stdout.readline())['event'],event)
            def sent(event,number):
                relay.stdin.write((json.dumps(packet(event))+'\n').encode());relay.stdin.flush()
                until=time.monotonic()+2
                path=root/'out'/f'{number:04}.json'
                while not path.exists() and time.monotonic()<until:time.sleep(.005)
                self.assertTrue(path.exists());own.incoming(channel.read(path))
            try:
                deliver('executor_ready');sent('identities',1)
                deliver('creator_ready');sent('creator_stopped',2)
                deliver('prepare_original');sent('creator_prepared',3)
                deliver('phase_a_complete')
                until=time.monotonic()+2
                ack=root/'out/0004.json'
                while not ack.exists() and time.monotonic()<until:time.sleep(.005)
                self.assertTrue(ack.exists());self.assertEqual(channel.read(ack)['kind'],'a_ack')
                self.assertFalse((root/'out/0005.json').exists())
            finally:
                relay.stdin.close();relay.wait(timeout=5);os.close(incoming)
                relay.stdout.close();relay.stderr.close()
            self.assertNotEqual(relay.returncode,0)

    def test_actual_short_bridges_close_at_a_then_b_preserves_nonzero_exit(self):
        with tempfile.TemporaryDirectory() as directory:
            parent=Path(directory);a=parent/'outer';c=parent/'executor'
            channel.initialize(a,'outer','synthetic');channel.initialize(c,'executor','synthetic')
            af=channel.fifo(a,'out.notify');cf=channel.fifo(c,'out.notify')
            def store(root,side,seq,kind,value):
                channel.put(root/'out'/f'{seq:04}.json',dict(schema=1,run='synthetic',side=side,seq=seq,kind=kind,value=value))
                channel.notify(af if side=='outer' else cf)
            def pair(batch):
                ar,cw=os.pipe();cr,aw=os.pipe()
                script=str(Path(channel.__file__))
                left=subprocess.Popen([sys.executable,'-BS',script,'bridge','--exchange',str(a),'--batch',batch],stdin=ar,stdout=aw,stderr=subprocess.PIPE)
                right=subprocess.Popen([sys.executable,'-BS',script,'bridge','--exchange',str(c),'--batch',batch],stdin=cr,stdout=cw,stderr=subprocess.PIPE)
                for fd in (ar,cw,cr,aw):os.close(fd)
                return left,right
            def wait(path):
                until=time.monotonic()+3
                while not path.exists() and time.monotonic()<until:time.sleep(.005)
                self.assertTrue(path.exists())
            processes=[]
            try:
                for seq,event in enumerate(channel.EVENTS['outer'][:3],1):store(a,'outer',seq,'data',packet(event))
                for seq,event in enumerate(channel.EVENTS['executor'][:4],1):store(c,'executor',seq,'data',packet(event))
                left,right=pair('a');processes.extend((left,right))
                wait(a/'in/0004.json');wait(c/'in/0003.json')
                store(a,'outer',4,'a_ack',None)
                self.assertEqual(left.wait(timeout=3),0,left.stderr.read())
                self.assertEqual(right.wait(timeout=3),0,right.stderr.read())
                self.assertEqual(channel.read(a/'batch-a-done.json'),dict(sent=4,received=4))
                self.assertEqual(channel.read(c/'batch-a-done.json'),dict(sent=4,received=4))
                self.assertFalse((a/'out/0005.json').exists())
                self.assertFalse((a/'continue-command.json').exists())
                # This is an explicit synthetic B action, never a timer or A ack.
                for seq,event in enumerate(channel.EVENTS['outer'][3:],5):store(a,'outer',seq,'data',packet(event))
                for seq,event in enumerate(channel.EVENTS['executor'][4:],5):store(c,'executor',seq,'data',packet(event))
                left,right=pair('b');processes.extend((left,right))
                wait(c/'in/0009.json');wait(a/'in/0009.json')
                store(c,'executor',10,'exit',dict(code=17))
                self.assertEqual(left.wait(timeout=3),17,left.stderr.read())
                self.assertEqual(right.wait(timeout=3),17,right.stderr.read())
                self.assertEqual(channel.read(a/'in/0010.json')['value'],dict(code=17))
                self.assertFalse((a/'failed.json').exists())
            finally:
                os.close(af);os.close(cf)
                for process in processes:
                    if process.poll() is None:process.terminate();process.wait(timeout=3)
                    process.stderr.close()

    def test_unexpected_short_bridge_eof_is_failure_not_a_gap(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';channel.initialize(root,'outer','synthetic')
            result=subprocess.run([sys.executable,'-BS',str(Path(channel.__file__)),'bridge','--exchange',str(root),'--batch','a'],input=b'',capture_output=True,timeout=3)
            self.assertNotEqual(result.returncode,0)
            self.assertTrue((root/'failed.json').exists())
            self.assertFalse((root/'batch-a-done.json').exists())

    def test_foreground_supervisor_sends_one_manual_fifo_line_only(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';channel.initialize(root,'outer','synthetic')
            received=root/'synthetic-received'
            program=("import json,sys,select;from pathlib import Path;"
                "print(json.dumps(dict(phase_a_complete=True,waiting_for_explicit_continue=True)),flush=True);"
                "assert select.select([sys.stdin],[],[],3)[0];"
                "line=sys.stdin.readline();assert line=='continue\\n';"
                "Path(sys.argv[1]).write_text(line);print(json.dumps(dict(passed=True)),flush=True)")
            result=[]
            def run():
                try:result.append(channel.supervisor(root,[sys.executable,'-BS','-c',program,str(received)]))
                except BaseException as error:result.append(error)
            with patch.object(channel.sys,'stdout',io.StringIO()):
                thread=threading.Thread(target=run);thread.start()
                until=time.monotonic()+2
                while not (root/'outer-gap.json').exists() and time.monotonic()<until:time.sleep(.005)
                self.assertTrue((root/'outer-gap.json').exists())
                self.assertFalse(received.exists())
                channel.put(root/'batch-a-done.json',dict(sent=4,received=4))
                channel.put(root/'batch-b-started.json',dict(started=True))
                channel.continue_once(root)
                with self.assertRaises(FileExistsError):channel.continue_once(root)
                thread.join(timeout=5)
            self.assertFalse(thread.is_alive());self.assertEqual(result,[0])
            self.assertEqual(received.read_text(),'continue\n')
            self.assertTrue(channel.read(root/'role-exit.json')['local_child_reaped'])

    def test_bootstrap_help_needs_no_sdk_product_or_remote(self):
        result=subprocess.run([sys.executable,'-BS',str(Path(channel.__file__)),'--help'],capture_output=True,text=True)
        self.assertEqual(result.returncode,0,result.stderr)
        self.assertIn('continue',result.stdout)


if __name__=='__main__':unittest.main()
