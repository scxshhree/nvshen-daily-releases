"""Catch-up safety fixtures; no private stores or network calls."""

import importlib.util
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import nvshen_bot as NB

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("daily_catchup_fixture", ROOT / "tools/complete_daily_accounts.py")
C = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(C)


class DailyCatchupTests(unittest.TestCase):
    def setUp(self):
        self.codec = NB.Codec(json.loads((ROOT / "bot/protos.json").read_text(encoding="utf-8")))
        C.LOCAL.report = {"execute": True, "blockedCommands": []}
        C.LOCAL.counts = {}
        self.original = Mock()
        self.send = C.guarded_send(self.original)
        self.client = SimpleNamespace(codec=self.codec)

    def tearDown(self):
        C.LOCAL.report = None
        C.LOCAL.counts = {}

    def test_forbidden_actions_never_reach_transport(self):
        for command in (16638, 20008, 20062, 20207, 21312, 11081):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                self.send(self.client, command, b"")
        self.original.assert_not_called()

    def test_recruit_accepts_single_free_or_coupon_routes_only(self):
        for kind, count in ((1, 1), (4, 1), (2, 1), (1, 10)):
            body = self.codec.enc_fields(self.codec.send["23201"], {"recruit_type": kind, "times": count})
            if kind in (1, 4) and count == 1:
                self.send(self.client, 23201, body)
            else:
                with self.assertRaises(PermissionError):
                    self.send(self.client, 23201, body)
        self.assertEqual(self.original.call_count, 2)

    def test_equipment_is_single_lowest_tier_only(self):
        for base, count in ((40102, 1), (40402, 1), (40103, 1), (40102, 2)):
            body = self.codec.enc_fields(self.codec.send["11080"], {"base_id": base, "num": count})
            if base in (40102, 40402) and count == 1:
                self.send(self.client, 11080, body)
            else:
                with self.assertRaises(PermissionError):
                    self.send(self.client, 11080, body)
        self.assertEqual(self.original.call_count, 2)

    def test_readonly_inspection_does_not_allow_gameplay(self):
        C.LOCAL.report["execute"] = False
        for command in (10400, 20300, 20201, 23800):
            self.send(self.client, command, b"")
        for command in (23804, 23802, 10402, 20301, 13032, 23901):
            with self.assertRaises(PermissionError):
                self.send(self.client, command, b"")
        self.assertEqual(self.original.call_count, 4)

    def test_sweep_wire_guard_rejects_missing_malformed_or_zero_free_count(self):
        state = {"fid": 92, "max_id": 91, "count": 0, "buy_count": 0,
                 "info": [{"boss_id": 9301, "hp": 100}], "combat_info": []}
        # The current codec fills the remaining native scalar fields.
        state = self.codec.decode(21300, self.codec.enc_fields(self.codec.recv["21300"], state))
        for value in (None, {}, dict(state), dict(state, count=True)):
            self.client.frames = [] if value is None else [(21300, value)]
            with self.assertRaises(PermissionError):
                self.send(self.client, 21317, b"")
        self.original.assert_not_called()
        self.client.frames = [(21300, dict(state, count=1))]
        self.send(self.client, 21317, b"")
        self.original.assert_called_once()

    def test_resource_inspections_only_allow_exact_empty_read_requests(self):
        C.LOCAL.report["execute"] = False
        for command in (10500, 13006, 20200, 20208, 21300, 23805):
            self.send(self.client, command, b"")
            with self.assertRaises(PermissionError):
                self.send(self.client, command, b"\0")
        for command in (13004, 20203, 23806, 28704):
            with self.assertRaises(PermissionError):
                self.send(self.client, command, b"")
        self.assertEqual(self.original.call_count, 6)

    def test_inspection_requires_complete_native_typed_reply(self):
        C.validate_inspection(self.codec, 20208, {"had_combat_num": 1, "num_list": []})
        for value in (None, {}, {"had_combat_num": True, "num_list": []},
                      {"had_combat_num": 1, "num_list": [], "_trailing": 0}):
            with self.assertRaises(ValueError):
                C.validate_inspection(self.codec, 20208, value)
        with self.assertRaises(ValueError):
            C.validate_inspection(self.codec, 13004, {"code": 1, "msg": ""})

    def test_no_refresh_profile_blocks_refresh_at_transport(self):
        C.LOCAL.report["dispatchNoRefresh"] = True
        with self.assertRaises(PermissionError):
            self.send(self.client, 23804, b"")
        self.original.assert_not_called()

    def test_targets_filter_disabled_accounts_and_low_level_roles(self):
        accounts = [{"account": "fixture", "enabled": True}, {"account": "off", "enabled": False}]
        roles = {"fixture": {"roles": [{"name": "Main", "srv": "x", "lev": 100},
                   {"name": "Low", "srv": "x", "lev": 29}, {"name": "Alt", "srv": "y", "lev": 40}]},
                 "off": {"roles": [{"name": "Disabled", "srv": "x", "lev": 100}]}}
        with patch.object(C, "read", side_effect=[accounts, roles]):
            result = C.targets()
        self.assertEqual(len(result), 1)
        self.assertEqual([r["name"] for r in result[0][2]], ["Main", "Alt"])
        with patch.object(C, "read", side_effect=[accounts, roles]):
            self.assertEqual(len(C.targets(True)[0][2]), 1)

    def test_wrong_fresh_role_is_never_entered(self):
        import offline_login3 as OL
        import license_guard as LG
        args = SimpleNamespace(deadline="2099-01-01T00:00:00+08:00", execute=True)
        login = Mock()
        login.fetch_roles.return_value = [{"rid": 2, "name": "Other", "srv_id": "fixture"}]
        login._pending_cli = None
        with patch.object(OL, "OfflineLogin", return_value=login), patch.object(C, "write"), \
                patch.object(LG, "check") as guard:
            rows = C.run_group(1, {"account": "fixture", "password": "fixture-only"},
                [{"name": "Expected", "srv": "fixture", "rid": 1}], args, ROOT / "reports")
        self.assertFalse(rows[0]["complete"])
        self.assertIn("not uniquely returned", rows[0]["errorDetail"])
        login.connect.assert_not_called()
        guard.assert_not_called()

    def test_user_roster_is_exact_and_uses_only_user_confirmed_channels(self):
        accounts, cached, passwords = [], {}, {}
        for i, name in enumerate(C.USER_PRIMARY_NAMES):
            username = "fixture" + str(i)
            accounts.append({"account": username, "password": "fixture-only", "channel": "wrong", "enabled": False})
            cached[username] = {"roles": [{"rid": i + 1, "name": name, "srv": "fixture", "lev": 100},
                                         {"rid": i + 101, "name": "Low", "srv": "fixture", "lev": 10}]}
        fake_source = "DEFAULT_ACC = []"
        with patch.object(C, "read", side_effect=[accounts, cached, passwords]), \
                patch.object(Path, "read_text", return_value=fake_source):
            groups = C.user_primary_targets()
        self.assertEqual([rows[0]["name"] for _, _, rows in groups], list(C.USER_PRIMARY_NAMES))
        self.assertEqual(sum(account["channel"] == "h365" for _, account, _ in groups), 1)
        self.assertEqual(next(account["channel"] for _, account, rows in groups if rows[0]["name"] == "demo_user"), "gjx")
        self.assertTrue(all(len(rows) == 1 for _, _, rows in groups))

    def test_user_roster_missing_role_fails_closed_without_network(self):
        with patch.object(C, "read", side_effect=[[], {}, {}]), \
                patch.object(Path, "read_text", return_value="DEFAULT_ACC = []"):
            with self.assertRaises(RuntimeError):
                C.user_primary_targets()

    def test_conflicting_modes_fail_before_login(self):
        import sys
        for extra in (("--main-only", "--secondary-only"), ("--inspect", "23804"),
                      ("--dispatch-no-refresh", "--dispatch-refresh-diamonds"),
                      ("--inspect", "23800", "--execute")):
            with self.subTest(extra=extra), patch.object(sys, "argv", ["fixture", "--report-dir", "unused", *extra]):
                with self.assertRaises(SystemExit) as error:
                    C.main()
                self.assertEqual(error.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
