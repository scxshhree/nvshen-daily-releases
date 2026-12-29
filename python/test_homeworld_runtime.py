"""Homeworld fixtures use no real accounts, furniture changes or purchases."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import re
import socket
import struct
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import nvshen_bot as NB
import task_feature as TF


def suit(set_id=1, count=3, claimed=()):
    return {"set_id": set_id,
            "collect": [{"bid": set_id * 1000 + index} for index in range(count)],
            "reward": [{"id": rid} for rid in claimed]}


class HomeSession:
    def __init__(self, opened=False, suits=()):
        self.figure = {"is_finish": int(opened), "use_id": int(opened),
                       "max_soft": 200, "list": []}
        self.suits = {"list": copy.deepcopy(list(suits))}
        self.room = {"floor": 0, "acc_hook_time": 3600, "soft": 200, "list": []}
        self.balance = 10
        self.calls = []
        self.overrides = {}
        self.apply_claim = True
        self.apply_coin = True
        self.reset_time = True
        self.stop = False
        self.cancel_after = None
        self.targets = {"list": [{"rid": 42, "srv_id": "fixture"}]}

    def assets(self, **options):
        return {"home_coin": self.balance}

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, values))
        if command == self.cancel_after:
            self.stop = True
        if command in self.overrides:
            value = self.overrides[command]
            if isinstance(value, list):
                value = value.pop(0)
            if isinstance(value, Exception):
                raise value
            return copy.deepcopy(value)
        if command == 26004:
            return copy.deepcopy(self.figure)
        if command == 26013:
            return copy.deepcopy(self.suits)
        if command == 26019:
            return {"list": []}
        if command == 26020:
            return {"my_rank": 0, "my_score": 0, "rank_list": []}
        if command == 26001:
            return copy.deepcopy(self.room)
        if command == 26014:
            if self.apply_claim:
                for row in self.suits["list"]:
                    if row["set_id"] == values["id"] // 100:
                        row["reward"].append({"id": values["id"]})
            return {"code": 1, "id": values["id"], "msg": ""}
        if command == 26016:
            if self.apply_coin:
                self.balance += 16
            if self.reset_time:
                self.room["acc_hook_time"] = 0
            return {"code": 1, "msg": ""}
        if command == 26009:
            return copy.deepcopy(self.targets)
        if command == 26003:
            return {"code": 1, "rid": values["rid"],
                    "srv_id": values["srv_id"], "floor": values["floor"]}
        raise AssertionError("Unexpected fixture command: " + str(command))

    def commands(self):
        return [command for command, _ in self.calls]


class HomeworldRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None):
        params = {"claim": True, "claim_coin": True, "visit": False, "dry_run": False}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TF.time, "sleep"):
            return TF.mk_homeworld().run(
                SimpleNamespace(cli=object()),
                {"params": {"homeworld": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_invalid_open_state_never_means_unopened(self):
        for reply in (None, {}, {"is_finish": True}, {"is_finish": 2},
                      {"is_finish": 0, "_trailing": 1},
                      dict(HomeSession().figure, _dec_err="bad"),
                      dict(HomeSession().figure, use_id=True)):
            session = HomeSession()
            session.overrides[26004] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(session.commands(), [26004])

    def test_valid_unopened_state_is_normal_without_room_coin_or_visit(self):
        session = HomeSession()
        result = self.run_task(session, {"visit": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands(), [26004, 26013, 26019, 26020])

    def test_missing_or_invalid_suits_do_not_become_empty_rewards(self):
        for reply in (None, {}, {"list": None}, {"list": [], "_trailing": 1},
                      {"list": [suit(), suit()]},
                      {"list": [suit(set_id=99)]},
                      {"list": [dict(suit(), reward=[{"id": 201}])]},
                      {"list": [dict(suit(), collect=[{"bid": True}])]}):
            session = HomeSession(opened=True)
            session.overrides[26013] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertNotIn(26014, session.commands())
                self.assertNotIn(26016, session.commands())

    def test_unopened_home_can_still_collect_independently_eligible_suit(self):
        session = HomeSession(suits=[suit()])
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(26014), 1)
        self.assertEqual(session.commands().count(26013), 2)
        self.assertNotIn(26016, session.commands())

    def test_all_eligible_tiers_are_processed_not_silently_capped_at_six(self):
        session = HomeSession(suits=[suit(sid, 16) for sid in range(1, 6)])
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 20)
        self.assertEqual(session.commands().count(26014), 20)
        self.assertEqual(session.commands().count(26013), 21)

    def test_already_claimed_suit_is_not_reclaimed(self):
        session = HomeSession(suits=[suit(claimed=[101])])
        result = self.run_task(session)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertNotIn(26014, session.commands())

    def test_rejected_or_unknown_claim_does_not_continue_to_other_tiers(self):
        for reply in (None, {}, {"code": 0, "id": 101},
                      {"code": True, "id": 101}, {"code": 1, "id": 102},
                      {"result": 1, "id": 101},
                      {"code": 1, "id": 101, "_trailing": 1},
                      OSError("partial send")):
            session = HomeSession(suits=[suit(count=16)])
            session.overrides[26014] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(26014), 1)

    def test_accepted_but_unchanged_claim_is_not_confirmation(self):
        session = HomeSession(suits=[suit(count=16)])
        session.apply_claim = False
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(26014), 1)

    def test_partial_confirmed_claim_survives_later_failure(self):
        session = HomeSession(suits=[suit(count=16)])
        original = session.send

        def send(command, values=None, **options):
            if command == 26014 and values["id"] == 102:
                session.calls.append((command, values))
                return None
            return original(command, values, **options)

        session.send = send
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(26014), 2)

    def test_missing_overview_is_reported_not_silently_discarded(self):
        for command in (26019, 26020):
            session = HomeSession()
            session.overrides[command] = None
            with self.subTest(command=command):
                self.assertFalse(self.run_task(session).ok)

    def test_missing_or_invalid_room_prevents_coin_collection(self):
        for reply in (None, {}, {"acc_hook_time": True},
                      dict(HomeSession().room, _trailing=1)):
            session = HomeSession(opened=True)
            session.overrides[26001] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertNotIn(26016, session.commands())

    def test_coin_requires_actual_balance_increase_and_accumulation_reset(self):
        for apply_coin, reset in ((False, True), (True, False), (True, True)):
            session = HomeSession(opened=True)
            session.apply_coin, session.reset_time = apply_coin, reset
            with self.subTest(apply_coin=apply_coin, reset=reset):
                result = self.run_task(session)
                self.assertEqual(result.ok, apply_coin and reset, result.detail)
                self.assertEqual(result.done, int(apply_coin and reset))
                self.assertEqual(session.commands().count(26016), 1)

    def test_zero_accumulated_time_does_not_blindly_claim_coins(self):
        session = HomeSession(opened=True)
        session.room["acc_hook_time"] = 0
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertNotIn(26016, session.commands())

    def test_rejected_or_unknown_coin_collection_never_counts_or_visits(self):
        for reply in (None, {}, {"code": 0}, {"code": True}, {"code": 256}):
            session = HomeSession(opened=True)
            session.overrides[26016] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session, {"visit": True})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertNotIn(26003, session.commands())

    def test_preview_does_not_claim_or_enter_other_players_home(self):
        session = HomeSession(opened=True, suits=[suit()])
        result = self.run_task(session, {"dry_run": True, "visit": True})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        for command in (26014, 26016, 26003):
            self.assertNotIn(command, session.commands())

    def test_cancellation_prevents_every_later_read_or_write(self):
        for after in (None, 26004, 26013, 26019, 26020, 26014, 26001, 26016, 26009, 26003):
            session = HomeSession(opened=True, suits=[suit()])
            session.stop = after is None
            session.cancel_after = after
            with self.subTest(after=after):
                result = self.run_task(session, {"visit": True})
                self.assertFalse(result.ok)
                if after is None:
                    self.assertEqual(session.calls, [])
                else:
                    self.assertEqual(session.commands()[-1], after)

    def test_unselected_initial_figure_is_not_selected_automatically(self):
        session = HomeSession(opened=True)
        session.figure["use_id"] = 0
        result = self.run_task(session)
        self.assertTrue(result.skipped or not result.ok)
        for command in (26001, 26005, 26006, 26007, 26016):
            self.assertNotIn(command, session.commands())

    def test_visit_requires_typed_success_and_matching_role_identity(self):
        for reply in (None, {"code": 0}, {"code": True},
                      {"code": 1, "rid": 99, "srv_id": "fixture", "floor": 0}):
            session = HomeSession(opened=True)
            session.overrides[26003] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session, {"claim_coin": False, "visit": True})
                self.assertFalse(result.ok)
                self.assertEqual(session.commands().count(26003), 1)

    def test_successful_read_only_visit_is_not_counted_as_a_reward(self):
        session = HomeSession(opened=True)
        result = self.run_task(session, {"claim_coin": False, "visit": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(26003), 1)

    def test_disabled_claim_settings_never_consume_or_claim(self):
        session = HomeSession(opened=True, suits=[suit()])
        result = self.run_task(session, {"claim": False, "claim_coin": False})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(26014, session.commands())
        self.assertNotIn(26016, session.commands())

    def test_malformed_switch_does_not_enable_claims(self):
        for key in ("claim", "claim_coin", "visit", "dry_run"):
            session = HomeSession(opened=True, suits=[suit()])
            with self.subTest(key=key):
                result = self.run_task(session, {key: "false"})
                self.assertFalse(result.ok)
                self.assertEqual(session.calls, [])

    def test_unknown_balance_prevents_coin_claim(self):
        for balance in ({}, {"home_coin": True}, {"home_coin": -1},
                        {"home_coin": 10, "_dec_err": "bad"}):
            session = HomeSession(opened=True)
            session.assets = Mock(return_value=balance)
            with self.subTest(balance=balance):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertNotIn(26016, session.commands())

    def test_cancellation_during_balance_read_prevents_coin_claim(self):
        session = HomeSession(opened=True)

        def assets(**options):
            session.stop = True
            return {"home_coin": 10}

        session.assets = assets
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertNotIn(26016, session.commands())

    def test_default_floor_request_can_resolve_to_the_targets_actual_floor(self):
        session = HomeSession(opened=True)
        session.overrides[26003] = {
            "code": 1, "rid": 42, "srv_id": "fixture", "floor": 2}
        result = self.run_task(session, {"claim_coin": False, "visit": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)

    def test_actual_codec_socket_rechecks_rewards_and_pushed_coin_balance(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        session = HomeSession(opened=True, suits=[suit()])
        original_send = client.send

        def packet(command, values):
            payload = codec.enc_fields(codec.recv[str(command)], values)
            return struct.pack(">IH", len(payload) + 2, command) + payload

        def send(command, values=None, **options):
            original_send(command, values, **options)
            reply = session.send(command, values, **options)
            frames = packet(command, reply)
            if command in (26004, 26016):
                frames += packet(10302, {"home_coin": session.balance})
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            result = TF.mk_homeworld().run(
                SimpleNamespace(cli=client),
                {"params": {"homeworld": {"dry_run": False, "visit": True}},
                 "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertTrue(result.replies[0]["visited"])
        self.assertEqual(result.replies[0]["coinIncrease"], 16)
        self.assertEqual(session.commands(), [
            26004, 26013, 26019, 26020, 26014, 26013,
            26001, 26016, 26001, 26009, 26003])


class HomeworldContractTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("homeworld_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_wire_guard_refuses_changes_purchases_and_repeated_claims(self):
        audit = self.audit()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        original, counts, blocked = Mock(), Counter(), []
        sender = audit.homeworld_check_sender(original, counts, blocked)
        client = SimpleNamespace(codec=codec)
        for command in (26002, 26005, 26006, 26007, 26011, 10406, 20301, 23901, 20008):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                sender(client, command, b"")
        for values in ({"id": 999}, {"id": 101}):
            body = codec.body(26014, values)
            if values["id"] == 101:
                sender(client, 26014, body)
            with self.subTest(values=values), self.assertRaises(PermissionError):
                sender(client, 26014, body)
        sender(client, 26016, b"")
        with self.assertRaises(PermissionError):
            sender(client, 26016, b"")
        for body in (b"", codec.body(26014, {"id": 102}) + b"\x00"):
            with self.subTest(body=body), self.assertRaises(PermissionError):
                sender(client, 26014, body)
        with self.assertRaises(PermissionError):
            sender(client, 26001, codec.body(26001, {"floor": 1}))
        self.assertEqual(original.call_count, 2)

    def test_invalid_audit_scope_stops_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(homeworld_check=True, tasks="homeworld", inspect="",
                               execute=False)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "家園"):
                audit.run(args)
            saved.assert_not_called()

    def test_reward_thresholds_match_the_actual_client_config(self):
        text = (Path(__file__).resolve().parents[1] / "src_lua/config/home_data.lua").read_text(
            encoding="utf-8")
        body = text.split("Config.HomeData.data_suit_award = {", 1)[1].split(
            "-- -------------------suit_award_end", 1)[0]
        actual = {int(rid): (int(sid), int(count)) for rid, sid, count in re.findall(
            r"\{id=(\d+), set_id=(\d+), num=(\d+),", body)}
        configured = {tier["id"]: (sid, tier["num"])
                      for sid, tiers in TF.SUIT_AWARD_CFG.items() for tier in tiers}
        self.assertEqual(configured, actual)
        self.assertEqual(len(actual), 20)

    def test_both_packaging_manifests_include_homeworld_runtime(self):
        import build_exe
        import build_release
        self.assertIn("homeworld_runtime", build_exe.HIDDEN)
        self.assertIn("homeworld_runtime.py", build_release.RUNTIME)

    def test_single_typed_reply_does_not_wait_for_an_extra_quiet_period(self):
        class Client:
            def send(self, command, values):
                self.command = command

            def pump(self, **options):
                self.options = options
                return [(12741, {"msg": "notice"}), (self.command, {"fixture": 1})]

        for command in (26001, 26003, 26004, 26009, 26013, 26014, 26016, 26019, 26020):
            client = Client()
            with self.subTest(command=command):
                self.assertEqual(TF._ask(client, command), {"fixture": 1})
                self.assertTrue(client.options["until"](command))
                self.assertFalse(client.options["until"](12741))


if __name__ == "__main__":
    unittest.main()
