"""Offline regression checks for channel routing and connection reset diagnostics."""
import unittest
from unittest.mock import patch
import channels
import h365_sdk
from offline_login3 import OfflineLogin


class Channels(unittest.TestCase):
    def test_community_build_never_contacts_a_channel(self):
        with patch('urllib.request.urlopen', side_effect=AssertionError('unexpected request')) as send:
            for key in channels.CHANNELS:
                login = OfflineLogin.__new__(OfflineLogin)
                login.ch = channels.get_channel(key)
                ok, reason = login.sdk_login()
                self.assertFalse(ok)
                self.assertIn('SDK', reason)
            send.assert_not_called()

    def test_unregistered_channel_has_no_implicit_destination(self):
        with self.assertRaises(ValueError):
            channels.get_channel('unregistered-demo')

    def test_last_host_can_differ_from_first(self):
        hosts = ['https://first.invalid', 'https://last.invalid']
        with patch.object(h365_sdk, '_req', return_value=(None, 'WinError 10054')) as send:
            outcome = h365_sdk.login_full('demo@example.invalid','test-only',domains=hosts)
        self.assertEqual(send.call_count, 2)
        self.assertFalse(outcome['ok'])
        self.assertIn(hosts[-1],outcome['msg'])
        self.assertIn('10054',outcome['msg'])
