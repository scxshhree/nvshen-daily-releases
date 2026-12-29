"""Point-gold and online rewards: real protocol-shaped, account-free fixtures."""

from collections import Counter
from copy import deepcopy
import importlib.util
import json
from pathlib import Path
import socket
import struct
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import nvshen_bot as NB
import task_feature as TF
import task_runner as TR


class RewardSession:
    def __init__(self):
        self.cli = self
        self.calls = []
        self.online = {"time": 360, "list": [{"time": 120}]}
        self.points = {"ref_time": 2000000000, "camp_type": 0, "list": [
            {"id": 1, "price": 0, "gain": 10000, "num": 0, "max": 3},
            {"id": 2, "price": 20, "gain": 20000, "num": 0, "max": 3},
            {"id": 3, "price": 50, "gain": 50000, "num": 0, "max": 3}]}
        self.update = True
        self.ack = None
        self.on_send = lambda command: None

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, values))
        self.on_send(command)
        if command == 10926:
            return deepcopy(self.online)
        if command == 23606:
            return deepcopy(self.points)
        if command == 10927:
            seconds = dict(NB.ONLINE_TIERS)[values["time"]]
            if self.update:
                self.online["list"].append({"time": seconds})
            return deepcopy(self.ack) if self.ack is not None else {"code": 1, "time": seconds}
        if command == 23607:
            if self.update:
                self.points["list"][0]["num"] += 1
            return deepcopy(self.ack) if self.ack is not None else {"code": 1, "id": values["id"]}
        raise AssertionError(f"unexpected request: {command}")


class DailyRewardsTests(unittest.TestCase):
    def run_reward(self, session, key, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TR, "ask", side_effect=lambda cli, cmd, vals=None, **kw:
                             session.send(cmd, vals, **kw)), \
                patch.object(TF.time, "sleep"):
            return TR.build_tasks()[key].run(SimpleNamespace(cli=session), {
                "params": {key: options or {}}, "stop": stop, "log": lambda _: None})

    def test_online_only_requests_unclaimed_eligible_indexes_and_verifies_seconds(self):
        session = RewardSession()
        result = self.run_reward(session, "online")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(session.calls, [
            (10926, {}), (10927, {"time": 2}), (10926, {}),
            (10927, {"time": 3}), (10926, {})])

    def test_online_already_claimed_and_not_yet_ready_send_one_read_only(self):
        for state in ({"time": 119, "list": []},
                      {"time": 360, "list": [{"time": 120}, {"time": 240}, {"time": 360}]}):
            session = RewardSession()
            session.online = state
            result = self.run_reward(session, "online")
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(session.calls, [(10926, {})])

    def test_online_missing_corrupt_unknown_or_duplicate_claimed_time_never_claims(self):
        for state in ({}, {"time": True, "list": []},
                      {"time": 360, "list": [{"time": 2}]},
                      {"time": 360, "list": [{"time": 120}, {"time": 120}]},
                      {"time": 360, "list": [], "_trailing": 1}):
            session = RewardSession()
            session.online = state
            result = self.run_reward(session, "online")
            self.assertFalse(result.ok)
            self.assertEqual(session.calls, [(10926, {})])

    def test_online_refused_wrong_seconds_boolean_and_corrupt_ack_stop(self):
        for ack in ({"code": 0, "time": 240}, {"code": True, "time": 240},
                    {"code": 1, "time": 2}, {"code": 1, "time": 240, "_trailing": 1}):
            session = RewardSession()
            session.ack, session.update = ack, False
            result = self.run_reward(session, "online")
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(session.calls, [(10926, {}), (10927, {"time": 2})])

    def test_online_acceptance_without_new_claimed_state_is_failure_no_next_tier(self):
        session = RewardSession()
        session.update = False
        result = self.run_reward(session, "online")
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.calls, [(10926, {}), (10927, {"time": 2}), (10926, {})])

    def test_online_partial_confirmed_count_survives_next_refusal(self):
        session = RewardSession()
        def sent(command):
            if command == 10927 and len(session.online["list"]) == 2:
                session.ack, session.update = {"code": 0}, False
        session.on_send = sent
        result = self.run_reward(session, "online")
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(sum(cmd == 10927 for cmd, _ in session.calls), 2)

    def test_point_gold_uses_free_id_only_and_verifies_each_of_three_uses(self):
        session = RewardSession()
        result = self.run_reward(session, "goldtouch")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(session.calls, [(23606, {})] + [
            item for _ in range(3) for item in ((23607, {"id": 1}), (23606, {}))])
        self.assertEqual(result.replies[0]["expectedCoin"], 30000)
        self.assertNotIn(16638, [cmd for cmd, _ in session.calls])

    def test_point_gold_exhausted_free_never_uses_available_paid_tiers(self):
        session = RewardSession()
        session.points["list"][0]["num"] = 3
        result = self.run_reward(session, "goldtouch")
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(session.calls, [(23606, {})])

    def test_point_gold_unknown_free_price_corruption_or_bad_limit_never_claims(self):
        for change in ({"price": 1}, {"price": False}, {"max": 4}, {"num": 4}, {"gain": -1}):
            session = RewardSession()
            session.points["list"][0].update(change)
            result = self.run_reward(session, "goldtouch")
            self.assertFalse(result.ok)
            self.assertEqual(session.calls, [(23606, {})])

    def test_point_gold_missing_duplicate_or_wrong_camp_state_is_not_idle_success(self):
        for changed in ({}, {"camp_type": True},
                        {"list": []}, {"_dec_err": "fixture"}):
            session = RewardSession()
            if changed:
                session.points.update(changed)
            else:
                session.points = {}
            result = self.run_reward(session, "goldtouch")
            self.assertFalse(result.ok)
            self.assertEqual(session.calls, [(23606, {})])

    def test_point_gold_wrong_identity_bad_code_or_corrupt_ack_never_retries(self):
        for ack in ({"code": 1, "id": 2}, {"code": True, "id": 1},
                    {"code": 0, "id": 1}, {"code": 1, "id": 1, "_trailing": 1}):
            session = RewardSession()
            session.ack, session.update = ack, False
            result = self.run_reward(session, "goldtouch")
            self.assertFalse(result.ok)
            self.assertEqual(session.calls, [(23606, {}), (23607, {"id": 1})])

    def test_point_gold_accepted_without_new_counter_is_not_credit(self):
        session = RewardSession()
        session.update = False
        result = self.run_reward(session, "goldtouch")
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.calls, [(23606, {}), (23607, {"id": 1}), (23606, {})])

    def test_point_gold_counter_jump_refresh_and_paid_mutation_stop(self):
        for field in ("jump", "refresh", "paid"):
            session = RewardSession()
            def sent(command):
                if command == 23607:
                    if field == "jump":
                        session.points["list"][0]["num"] += 1
                    elif field == "refresh":
                        session.points["ref_time"] += 1
                    else:
                        session.points["list"][1]["num"] += 1
            session.on_send = sent
            result = self.run_reward(session, "goldtouch")
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(sum(cmd == 23607 for cmd, _ in session.calls), 1)

    def test_point_gold_partial_confirmation_survives_next_transport_error(self):
        session = RewardSession()
        def sent(command):
            if command == 23607 and session.points["list"][0]["num"] == 1:
                raise OSError("fixture disconnect")
        session.on_send = sent
        result = self.run_reward(session, "goldtouch")
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_preview_disabled_stop_and_malformed_flags_do_not_mutate(self):
        for key in ("online", "goldtouch"):
            for options, stop in (({"dry_run": True}, None), ({}, lambda: True),
                                  ({"dry_run": "false"}, None)):
                session = RewardSession()
                result = self.run_reward(session, key, options, stop)
                self.assertEqual(result.done, 0)
                self.assertFalse({10927, 23607, 16638} & {cmd for cmd, _ in session.calls})
        session = RewardSession()
        result = self.run_reward(session, "goldtouch", {"do_base": False, "do_adv": True})
        self.assertEqual(result.done, 0)
        self.assertNotIn(23607, [cmd for cmd, _ in session.calls])

    def test_cancel_and_connection_switch_stop_nested_queries(self):
        for key, mutation in (("online", 10927), ("goldtouch", 23607)):
            for replace in (False, True):
                session = RewardSession()
                stopped = {"value": False}
                def sent(command):
                    if command == mutation:
                        if replace:
                            session.cli = object()
                        else:
                            stopped["value"] = True
                session.on_send = sent
                result = self.run_reward(session, key, stop=lambda: stopped["value"])
                self.assertFalse(result.ok)
                self.assertEqual(len(session.calls), 2)

    def test_old_online_planner_also_excludes_claimed_seconds(self):
        self.assertEqual([values["time"] for cmd, values, _ in NB.plan_online(
            {"time": 360, "list": [{"time": 120}]})], [2, 3])

    def test_point_gold_legacy_helper_delegates_without_lottery(self):
        from gold_touch import do_gold_touch
        session = RewardSession()
        result = do_gold_touch(session, log=lambda _: None)
        self.assertTrue(result["ok"])
        self.assertEqual(result["done"], 3)
        self.assertFalse(any(cmd == 16638 for cmd, _ in session.calls))

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/export_activity_reward_data.py").is_file(), "需要原始开发工作区：tools/export_activity_reward_data.py")
    def test_frontend_source_identifies_online_seconds_and_free_point_id(self):
        tools = Path(__file__).resolve().parents[1] / "tools"
        with patch.object(sys, "path", [str(tools)] + sys.path):
            from export_activity_reward_data import table
            cfg = tools.parent / "src_lua/config"
            online = table(cfg / "misc_data.lua", "Config.MiscData.data_get_time_items")
            points = table(cfg / "convert_data.lua", "Config.ConvertData.data_exchange")
        self.assertEqual(NB.ONLINE_TIERS, [(row["index"], row["time"]) for row in online.values()])
        for camp in points.values():
            free = [row for row in camp.values() if row["price"] == 0]
            self.assertEqual([(row["id"], row["num"]) for row in free], [(1, 3)])

    def test_online_post_state_regression_or_removed_claim_stops_before_next_tier(self):
        for regress in (True, False):
            session = RewardSession()
            def sent(command):
                if command == 10927:
                    if regress:
                        session.online["time"] = 239
                    else:
                        session.online["list"].clear()
            session.on_send = sent
            result = self.run_reward(session, "online")
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(sum(cmd == 10927 for cmd, _ in session.calls), 1)

    def test_post_query_corruption_does_not_confirm_rewards(self):
        for key, mutation, field in (("online", 10927, "online"), ("goldtouch", 23607, "points")):
            session = RewardSession()
            session.on_send = lambda cmd: getattr(session, field).update(_trailing=1) if cmd == mutation else None
            result = self.run_reward(session, key)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(sum(cmd == mutation for cmd, _ in session.calls), 1)

    def test_real_codec_socketpair_registered_rewards_ignore_old_acknowledgements(self):
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames = [(10927, {"code": 1, "time": 240}), (23607, {"code": 1, "id": 1})]
        session, original = RewardSession(), client.send
        def send(command, values=None, **options):
            original(command, values, **options)
            reply = session.send(command, values)
            body = codec.enc_fields(codec.recv[str(command)], reply)
            remote.sendall(struct.pack(">IH", len(body) + 2, command) + body)
        bot = SimpleNamespace(cli=client)
        with patch.object(client, "send", side_effect=send), patch.object(TF.RShim, "MIN_GAP", 0):
            tasks = TR.build_tasks()
            for key, expected in (("online", 2), ("goldtouch", 3)):
                result = tasks[key].run(bot, {"log": lambda _: None})
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, expected)
        self.assertEqual(sum(cmd == 23607 for cmd, _ in session.calls), 3)
        self.assertEqual(sum(cmd == 10927 for cmd, _ in session.calls), 2)

    def module(self, filename):
        path = Path(__file__).resolve().parents[1] / "tools" / filename
        spec = importlib.util.spec_from_file_location("reward_tool_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py").is_file(), "需要原始开发工作区：tools/python_daily_audit.py")
    def test_wire_guard_blocks_lottery_paid_points_and_fourth_free_use(self):
        audit = self.module("python_daily_audit.py")
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        counts, blocked, original = Counter(), [], Mock()
        send = audit.simple_daily_sender(original, counts, blocked)
        client = SimpleNamespace(codec=codec)
        for _ in range(3):
            send(client, 23607, codec.body(23607, {"id": 1}))
        for cmd, values in ((23607, {"id": 1}), (23607, {"id": 2}),
                            (23607, {"id": 3}), (16638, {"type": 1, "type2": 1}),
                            (10927, {"time": 120})):
            with self.subTest(cmd=cmd, values=values), self.assertRaises(PermissionError):
                send(client, cmd, codec.body(cmd, values))
        send(client, 10927, codec.body(10927, {"time": 2}))
        with self.assertRaises(PermissionError):
            send(client, 10927, codec.body(10927, {"time": 2}))
        self.assertEqual(original.call_count, 4)

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/python_feature_coverage.py").is_file(), "需要原始开发工作区：tools/python_feature_coverage.py")
    def test_old_lottery_coins_are_not_point_gold_action_evidence(self):
        coverage = self.module("python_feature_coverage.py")
        self.assertFalse(coverage.has_action_evidence("goldtouch", {
            "done": 4, "commands": [{"direction": "TX", "command": 16638, "count": 4}]}))
        self.assertTrue(coverage.has_action_evidence("goldtouch", {
            "freeRewardVerification": [{"cmd": 23607, "id": 1, "confirmed": True}]}))

    def test_runtime_is_in_both_package_manifests_and_free_point_gui_probe(self):
        import build_exe
        import build_release
        self.assertIn("daily_rewards_runtime", build_exe.HIDDEN)
        self.assertIn("daily_rewards_runtime.py", build_release.RUNTIME)
        task = TR.build_tasks()["goldtouch"]
        self.assertEqual(task.probe, 23606)
        self.assertNotIn("16638", task.desc)

    def test_old_daily_entry_also_uses_registered_online_verification(self):
        session = RewardSession()
        with patch.object(TF, "make_r", return_value=session):
            result = NB.run_daily(SimpleNamespace(frames=[]), None, SimpleNamespace(
                only="online", task_params={}), lambda _: None)["online"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual([data["time"] for cmd, data in session.calls if cmd == 10927], [2, 3])


if __name__ == "__main__":
    unittest.main()
