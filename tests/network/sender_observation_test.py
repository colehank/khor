"""Finite synthetic export controls; no endpoint or test binary is started."""
import copy
import unittest
from sender_observation import COUNTERS,sender_observation
from pool_sibling_observation_test import record,wire
from pool_sibling_observation import observation


def stats(**changes):
    value=dict.fromkeys(COUNTERS,0);value.update(source=1,selected=False,rtt_ms=160,cwnd=12000)
    value.update(changes);return value


def timeline():
    return dict(enabled=True,poll_ms=50,pto_evidence='not_observed',overflow=False,rows=[
        dict(role='server_primary',at_ms=2300,events=['submitted','old_stream_sent','abandon_received','old_path_removed'],
             response='submitted',old_present=False,original=stats(stream_tx=2),current=[stats(source=2,selected=True,udp_rx=15)],abandon_rx=2,abandon_tx=2),
        dict(role='server_primary',at_ms=6000,events=['at_deadline'],response='submitted',old_present=False,
             original=stats(stream_tx=2),current=[stats(source=2,selected=True,udp_rx=20)],abandon_rx=2,abandon_tx=2),
        dict(role='server_primary',at_ms=7800,events=['old_loss','new_stream_sent','response_final'],response='stopped',old_present=False,
             original=stats(stream_tx=2,lost_packets=19),current=[stats(source=2,selected=True,stream_tx=1)],abandon_rx=2,abandon_tx=2),
        dict(role='server_primary',at_ms=8000,events=['after_deadline'],response='stopped',old_present=False,
             original=stats(stream_tx=2,lost_packets=19),current=[stats(source=2,selected=True,stream_tx=1)],abandon_rx=2,abandon_tx=2)])


class SenderControls(unittest.TestCase):
    def test_late_native_stream_never_infers_business_success_or_pto(self):
        value=timeline();self.assertEqual(sender_observation(value,3,8100),value)
        self.assertEqual(value['rows'][1]['original']['lost_packets'],0)
        self.assertEqual(value['rows'][-1]['response'],'stopped')
        self.assertEqual(value['pto_evidence'],'not_observed');self.assertNotIn('passed',value)
        disabled=dict(enabled=False,poll_ms=50,pto_evidence='not_observed',overflow=False,rows=[])
        self.assertEqual(sender_observation(disabled,3,0),disabled)

    def test_native_envelope_retains_original_deadline_despite_late_sender_progress(self):
        value=record();value.update(passed=False,primary='deadline',elapsed_ms=8100,sender_observation=timeline())
        parsed=observation(wire(value),value['case'])
        self.assertFalse(parsed['passed']);self.assertEqual(parsed['primary'],'deadline')
        self.assertEqual(parsed['sender_observation']['rows'][-1]['current'][0]['stream_tx'],1)

    def test_private_unbounded_and_fabricated_timer_fields_are_rejected(self):
        for change in ('id','url','text','timer','negative','nan','source','bool','large','duplicate','off','fake_ack'):
            value=timeline()
            if change in ('id','url'):value['rows'][0][change]='private'
            elif change=='text':value['rows'][0]['original']['body']='private'
            elif change=='timer':value['pto_evidence']='3900ms'
            elif change=='negative':value['rows'][0]['original']['cwnd']=-1
            elif change=='nan':value['rows'][0]['original']['rtt_ms']=float('nan')
            elif change=='source':value['rows'][0]['current'][0]['source']=3
            elif change=='bool':value['rows'][0]['current'][0]['udp_tx']=True
            elif change=='large':value['rows']*=7
            elif change=='duplicate':value['rows'][1]['events'].append('old_stream_sent')
            elif change=='off':value['enabled']=False
            else:value['rows'][0]['events'].append('response_final')
            with self.subTest(change=change),self.assertRaises(AssertionError):sender_observation(value,3,8100)


if __name__=='__main__':unittest.main()
