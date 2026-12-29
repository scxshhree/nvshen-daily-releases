"""Native level IDs, sparse earned flags and independently pinned pass claims."""

from copy import deepcopy
from datetime import datetime
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import daily_rewards_runtime as R
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class OrderGame(GiftSession):
    def __init__(self, advanced=False):
        super().__init__()
        self.cli.codec = self.codec
        self.base = shop_fixture(self.codec.recv["28700"])
        self.base.update(period=3, cur_day=5, end_time=2000000000, lev=5, exp=1600,
                         period_lev=180, day_lev=180, week_lev=180, rmb_status=int(advanced),
                         list=[{"id": 50421, "type": 7, "finish": 0,
                                "target_val": 1, "value": 0, "end_time": 2000000000}])
        self.levels = {"lev": 5, "reward_list": [
            {"id": ident, "status": 1, "rmb_status": 0} for ident in (1, 2)]}
        self.cards = {"rmb_status": int(advanced),
                      "list": [{"id": 503, "status": 1}] if advanced else []}
        self.override = lambda command, values, reply: reply
        self.seed_frames()

    def state(self):
        return {"base": deepcopy(self.base), "rewards": deepcopy(self.levels), "cards": deepcopy(self.cards)}

    def seed_frames(self):
        self.cli.frames = [(command, deepcopy(value)) for command, value in (
            (28700, self.base), (28703, self.levels), (28706, self.cards))]

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body), "Native order request mismatch"
        self.on_send(command)
        if command == 28700:
            reply = self.base
        elif command == 28703:
            reply = self.levels
        elif command == 28706:
            reply = self.cards
        elif command == 28704:
            if self.update:
                ident = values["id"]
                target = next((row for row in self.levels["reward_list"] if row["id"] == ident), None)
                if target is None:
                    target = {"id": ident, "status": 0, "rmb_status": 0}
                    self.levels["reward_list"].append(target)
                target["status"] = 1
                if any(row["id"] == 503 and row["status"] == 1 for row in self.cards["list"]):
                    target["rmb_status"] = 1
            reply = {"flag": 1, "msg": ""}
        else:
            raise AssertionError("No task submissions, activations, purchases or red-point resets")
        return deepcopy(self.override(command, values, reply))


class OrderTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["orderact"].run(game.bot, {
                "params": {"orderact": options}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [values for cmd, values in game.calls if cmd == 28704]

    def test_claims_actual_level_ids_beyond_three_even_with_no_finished_task(self):
        game = OrderGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(self.writes(game), [{"id": 3}, {"id": 4}, {"id": 5}])
        self.assertEqual(game.base["list"][0]["finish"], 0)
        self.assertEqual(game.base["exp"], 1600)
        self.assertEqual(game.calls[:3], [(28700, {}), (28703, {}), (28706, {})])
        for record in result.replies[1:]:
            body = game.codec.enc_fields(game.codec.recv[str(record["cmd"])], record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])
        game.calls.clear()
        again = self.run_task(game)
        self.assertTrue(again.idle)
        self.assertEqual(game.calls, [(28700, {}), (28703, {}), (28706, {})])

    def test_native_missing_flags_mean_unclaimed_but_above_level_never_claims(self):
        game = OrderGame()
        game.levels["reward_list"] = []
        game.base["lev"] = game.levels["lev"] = 2
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [{"id": 1}, {"id": 2}])

    def test_unlocked_advanced_uses_matching_native_card_not_a_purchase(self):
        game = OrderGame(True)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 5)
        self.assertEqual(self.writes(game), [{"id": ident} for ident in range(1, 6)])

    def test_unrelated_old_period_card_does_not_unlock_current_advanced_track(self):
        game = OrderGame(True)
        game.cards["list"][0]["id"] = 501
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [{"id": 3}, {"id": 4}, {"id": 5}])
        self.assertTrue(all(not row["rmb_status"] for row in game.levels["reward_list"]))

    def test_already_claimed_free_track_without_matching_card_stays_idle(self):
        game = OrderGame()
        game.levels["reward_list"] = [
            {"id": ident, "status": 1, "rmb_status": 0} for ident in range(1, 6)]
        result = self.run_task(game)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(self.writes(game), [])

    def test_ready_counts_budget_and_preview_do_not_hide_remaining_tiers(self):
        for options in ({"dry_run": True}, {"claim": False}, {"max_claim": 0}):
            game = OrderGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(result.replies[0]["remaining"], 3)
            self.assertEqual(self.writes(game), [])
        game = OrderGame()
        result = self.run_task(game, {"max_claim": 1})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["remaining"], 2)

    def test_bad_options_do_not_touch_network(self):
        for options in (False, [], {"dry_run": 1}, {"claim": "false"},
                        {"max_claim": True}, {"max_claim": -1}, {"max_claim": 51}):
            game = OrderGame()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_missing_and_corrupt_full_native_query_fail_not_idle(self):
        for command in (28700, 28703, 28706):
            for bad in (None, {}, {"_dec_err": "fixture"}):
                game = OrderGame()
                game.override = lambda cmd, vals, value: bad if cmd == command else value
                result = self.run_task(game)
                self.assertFalse(result.ok)
                self.assertEqual(self.writes(game), [])

    def test_mixed_query_levels_and_privilege_states_block_all_writes(self):
        for mode in ("level", "privilege"):
            game = OrderGame()
            if mode == "level":
                game.levels["lev"] += 1
            else:
                game.cards["rmb_status"] = 1
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_unknown_period_or_period_start_level_does_not_guess_reward_config(self):
        for change in ({"period": 99}, {"period_lev": 0}, {"period_lev": 301}):
            game = OrderGame()
            game.base.update(change)
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_unknown_duplicate_or_boolean_reward_flags_are_rejected(self):
        for rows in ([{"id": 99, "status": 0, "rmb_status": 0}],
                     [{"id": 1, "status": 0, "rmb_status": 0}] * 2,
                     [{"id": 1, "status": True, "rmb_status": 0}],
                     [{"id": 1, "status": 2, "rmb_status": 0}]):
            game = OrderGame()
            game.levels["reward_list"] = rows
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_unknown_charge_id_cannot_substitute_for_native_card_id(self):
        for cards in ([{"id": 911, "status": 1}],
                      [{"id": 503, "status": 1}] * 2,
                      [{"id": 503, "status": 2}]):
            game = OrderGame()
            game.cards["list"] = cards
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_expired_activity_never_tries_even_an_earned_tier(self):
        game = OrderGame()
        game.base["end_time"] = 1
        result = self.run_task(game)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(self.writes(game), [])

    def test_authoritative_all_zero_inactive_state_is_readonly(self):
        game = OrderGame()
        game.base = shop_fixture(game.codec.recv["28700"])
        game.levels = {"lev": 0, "reward_list": []}
        game.cards = {"rmb_status": 0, "list": []}
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(self.writes(game), [])

    def test_refused_missing_boolean_or_wrong_ack_never_falls_back_to_next_id(self):
        for bad in (None, {}, {"code": 1, "msg": ""}, {"flag": True, "msg": ""},
                    {"flag": 0, "msg": "refused"}):
            game = OrderGame()
            game.override = lambda cmd, vals, value: bad if cmd == 28704 else value
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [{"id": 3}])

    def test_ack_alone_or_unrequested_tier_does_not_confirm(self):
        game = OrderGame()
        game.update = False
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [{"id": 3}])
        game = OrderGame()
        def wrong(command):
            if command == 28704:
                game.levels["reward_list"].append({"id": 4, "status": 1, "rmb_status": 0})
        game.on_send = wrong
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [{"id": 3}])

    def test_locked_paid_track_must_remain_unchanged_after_free_claim(self):
        game = OrderGame()
        game.override = lambda cmd, vals, value: (
            dict(value, reward_list=[dict(row, rmb_status=1) for row in value["reward_list"]])
            if cmd == 28703 and self.writes(game) else value)
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(len(self.writes(game)), 1)

    def test_header_progress_task_or_cycle_change_is_not_accepted_as_claim_confirmation(self):
        for key in ("period", "cur_day", "end_time", "period_lev", "day_lev", "week_lev", "exp"):
            game = OrderGame()
            game.on_send = lambda cmd: game.base.update(
                {key: game.base[key] + 1}) if cmd == 28704 else None
            self.assertFalse(self.run_task(game).ok, key)
            self.assertEqual(len(self.writes(game)), 1)
        game = OrderGame()
        game.on_send = lambda cmd: game.base["list"][0].update(finish=1) if cmd == 28704 else None
        self.assertFalse(self.run_task(game).ok)

    def test_confirmed_partial_work_survives_later_rejection(self):
        game = OrderGame()
        game.override = lambda cmd, vals, value: (
            dict(value, flag=0) if cmd == 28704 and vals["id"] == 4 else value)
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game), [{"id": 3}, {"id": 4}])
        self.assertEqual(result.replies[0]["confirmedClaims"], 1)

    def test_stop_role_socket_client_and_transport_switches_do_not_continue(self):
        for mode in ("stop", "role", "socket", "client", "transport"):
            game = OrderGame()
            stopped = [False]
            def change(command):
                if command != 28704:
                    return
                if mode == "stop":
                    stopped[0] = True
                elif mode == "role":
                    game.bot.role["rid"] += 1
                elif mode == "socket":
                    game.cli.sock = object()
                elif mode == "client":
                    game.bot.cli = object()
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = change
            self.assertFalse(self.run_task(game, stop=lambda: stopped[0]).ok)
            self.assertEqual(self.writes(game), [{"id": 3}])

    def test_initial_stop_and_send_exception_never_retry(self):
        game = OrderGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game = OrderGame()
        game.on_send = lambda cmd: (_ for _ in ()).throw(OSError("fixture")) if cmd == 28704 else None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(self.writes(game), [{"id": 3}])
        self.assertIsNone(result.replies[-1]["reply"])

    def test_native_config_frontend_name_and_saved_key_match(self):
        rules = R.new_order_rules()
        self.assertEqual(set(rules), {1, 2, 3})
        self.assertEqual([len(group["levels"]) for group in rules.values()], [31, 31, 31])
        self.assertEqual([group["cardId"] for group in rules.values()], [501, 502, 503])
        self.assertEqual(TR.build_tasks()["orderact"].name, "英靈戰令")
        self.assertFalse(TR.build_tasks()["orderact"].default)
        self.assertEqual(TC.defaults("orderact"), {
            "claim": True, "submit_tasks": True, "max_claim": 50, "dry_run": False})
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_activity_reward_data import table
        path = Path(__file__).resolve().parents[1] / "hotfix_lua/config/function_data.lua"
        icon = table(path, "Config.FunctionData.data_info")[617]
        self.assertEqual(icon["icon_name"], TR.build_tasks()["orderact"].name)
        import panel_weekly
        self.assertTrue(any(row.get("key") == "orderact" and row["name"] == icon["icon_name"]
                            for value in vars(panel_weekly).values() if isinstance(value, (list, tuple))
                            for row in value if isinstance(row, dict)))

    def test_captured_real_main14_native_packets_replay_through_same_registered_engine(self):
        path = Path(__file__).resolve().parents[1] / "reports/python-order-main14-20261028.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        records = receipt["phases"][0]["verification"]
        game = OrderGame()
        game.base = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28700))
        game.levels = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28703))
        game.cards = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28706))
        result = self.run_task(game, {"submit_tasks": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 7)
        self.assertEqual(self.writes(game), [{"id": ident} for ident in range(2, 9)])
        self.assertEqual(result.replies[0]["lastState"], receipt["newOrderAfter"])
        for row in records:
            if row.get("cmd"):
                body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
                self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])


class OrderGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import NewOrderGuard
        self.game, self.guard_type = OrderGame(), NewOrderGuard
        self.guard = NewOrderGuard(True, 50)

    def check(self, ident=3, command=28704, body=None):
        body = self.game.codec.enc_fields(self.game.codec.send[str(command)], {"id": ident}) if body is None else body
        self.guard.check(self.game.cli, command, body)

    def test_only_native_earned_level_once_in_original_session(self):
        self.check()
        with self.assertRaises(PermissionError):
            self.check()
        self.check(4)
        self.assertEqual(self.guard.sent, {(28704, 3), (28704, 4)})

    def test_task_ids_locked_paid_already_claimed_and_overlevel_rejected(self):
        for ident in (50421, 1, 6, 31, 0):
            with self.assertRaises(PermissionError):
                self.check(ident)

    def test_disabled_or_zero_budget_and_extra_bytes_rejected(self):
        for guard in (self.guard_type(False, 50), self.guard_type(True, 0)):
            body = self.game.codec.enc_fields(self.game.codec.send["28704"], {"id": 3})
            with self.assertRaises(PermissionError):
                guard.check(self.game.cli, 28704, body)
        body = self.game.codec.enc_fields(self.game.codec.send["28704"], {"id": 3})
        with self.assertRaises(PermissionError):
            self.check(body=body + b"\0")

    def test_newest_bad_query_does_not_fall_back_to_older_ready_snapshot(self):
        self.game.cli.frames.append((28703, None))
        with self.assertRaises(ValueError):
            self.check()

    def test_cycle_or_socket_switch_and_task_submissions_purchases_refused(self):
        self.check()
        self.game.cli.sock = object()
        with self.assertRaises(PermissionError):
            self.check(4)
        self.setUp()
        self.check()
        self.game.base["cur_day"] += 1
        self.game.seed_frames()
        with self.assertRaises(PermissionError):
            self.check(4)
        for command in (28708, 10947):
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, command, b"")
        with self.assertRaises(PermissionError):
            self.check(50421, command=28702)


class OrderMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_normal_registered_worker_claims_and_second_run_is_readonly(self):
        game = OrderGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        selection = self.window.checked_keys()
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = deepcopy(self.window.params)
        options["orderact"] = {"claim": True, "max_claim": 50, "dry_run": False}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["orderact"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
            self.assertEqual(results[0]["orderact"].done, 3)
            self.assertTrue(self.window._start_worker(["orderact"], action="run", params=options))
            self.spin(lambda: len(results) == 2)
        self.assertTrue(results[1]["orderact"].idle)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())
        self.bot.close.assert_not_called()


class OrderTaskGame(OrderGame):
    def __init__(self, ident=50533):
        super().__init__()
        self.base.update(cur_day=17, lev=8, exp=3180)
        self.levels = {"lev": 8, "reward_list": [
            {"id": ident, "status": 1, "rmb_status": 0} for ident in range(1, 9)]}
        self.base["list"] = []
        self.add_task(ident)
        self.task_ack = {"code": 1, "msg": ""}
        self.after_submit = lambda: None
        self.seed_frames()

    def add_task(self, ident, finish=1):
        rule = R.new_order_rules()[3]["tasks"][str(ident)]
        self.base["list"].append({
            "id": ident, "type": rule["type"], "finish": finish,
            "target_val": rule["target"], "value": rule["target"] if finish else 0,
            "end_time": 2000000000})

    def send(self, command, values=None, **kwargs):
        if command != 28702:
            return super().send(command, values, **kwargs)
        values = dict(values or {})
        self.calls.append((command, values))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if self.update:
            row = next(row for row in self.base["list"] if row["id"] == values["id"])
            row["finish"] = 2
            self.base["exp"] += R.new_order_rules()[3]["tasks"][str(values["id"])]["award"][0][1]
            self.base["lev"] = self.levels["lev"] = min(31, 1 + self.base["exp"] // 400)
        self.after_submit()
        return deepcopy(self.task_ack)


class OrderTaskTests(unittest.TestCase):
    run_task = OrderTests.run_task

    def writes(self, game):
        return [(cmd, values["id"]) for cmd, values in game.calls if cmd in (28702, 28704)]

    def test_completed_task_then_newly_earned_level_and_idempotent_rerun(self):
        game = OrderTaskGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(self.writes(game), [(28702, 50533), (28704, 9)])
        self.assertEqual((game.base["exp"], game.base["lev"]), (3200, 9))
        self.assertEqual((result.replies[0]["submittedTasks"], result.replies[0]["levelClaims"]), (1, 1))
        self.assertEqual(result.replies[0]["remaining"], 0)
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(self.writes(game), [(28702, 50533), (28704, 9)])
        for row in result.replies[1:]:
            body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])

    def test_daily_and_weekly_use_distinct_native_goal_ids_and_award_values(self):
        game = OrderTaskGame(5131)
        game.add_task(50533)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(28702, 5131), (28702, 50533), (28704, 9)])
        self.assertEqual(game.base["exp"], 3400)

    def test_preview_master_claim_off_zero_and_submit_toggle_never_submit(self):
        for options in ({"dry_run": True}, {"claim": False}, {"max_claim": 0},
                        {"submit_tasks": False}):
            game = OrderTaskGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.writes(game), [])
            self.assertEqual(result.replies[0]["remainingTasks"], int(not options.get("submit_tasks") is False))
            self.assertEqual(game.base["exp"], 3180)

    def test_shared_budget_includes_submission_and_does_not_hide_unclaimed_level(self):
        game = OrderTaskGame()
        result = self.run_task(game, {"max_claim": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game), [(28702, 50533)])
        self.assertEqual((result.replies[0]["remainingTasks"], result.replies[0]["remainingLevels"]), (0, 1))

    def test_unknown_wrong_day_type_level_or_progress_blocks_submission(self):
        for change in ({"id": 123456}, {"type": 8}, {"target_val": 2}, {"value": 0}):
            game = OrderTaskGame()
            game.base["list"][0].update(change)
            self.assertFalse(self.run_task(game).ok, change)
            self.assertEqual(self.writes(game), [])
        for change in ({"cur_day": 16}, {"day_lev": 301}, {"exp": 1000}):
            game = OrderTaskGame()
            game.base.update(change)
            self.assertFalse(self.run_task(game).ok, change)
            self.assertEqual(self.writes(game), [])

    def test_expired_or_already_submitted_tasks_are_not_replayed(self):
        for change in ({"end_time": 1}, {"finish": 2}, {"finish": 0, "value": 0}):
            game = OrderTaskGame()
            game.base["list"][0].update(change)
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_missing_refused_boolean_or_malformed_ack_does_not_replay_or_claim_level(self):
        for ack in (None, {}, {"code": 0, "msg": "refused"}, {"code": True, "msg": ""},
                    {"flag": 1, "msg": ""}, {"code": 1}):
            game = OrderTaskGame()
            game.task_ack = ack
            result = self.run_task(game)
            self.assertFalse(result.ok, ack)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [(28702, 50533)])

    def test_ack_alone_cannot_confirm_task(self):
        game = OrderTaskGame()
        game.update = False
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.writes(game), [(28702, 50533)])

    def test_exp_level_other_task_cards_rewards_and_cycle_must_change_exactly(self):
        for fault in ("exp", "lev", "other-task", "card", "reward", "period", "target-value"):
            game = OrderTaskGame()
            game.add_task(50534, finish=0)
            def corrupt():
                if fault == "exp":
                    game.base["exp"] += 1
                elif fault == "lev":
                    game.base["lev"] = game.levels["lev"] = 8
                elif fault == "other-task":
                    game.base["list"][1]["finish"] = 2
                elif fault == "card":
                    game.cards["list"].append({"id": 503, "status": 1})
                elif fault == "reward":
                    game.levels["reward_list"].pop(0)
                elif fault == "period":
                    game.base["cur_day"] += 1
                else:
                    game.base["list"][0]["value"] += 1
            game.after_submit = corrupt
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [(28702, 50533)])

    def test_confirmed_task_preserved_if_second_task_is_unknown(self):
        game = OrderTaskGame()
        game.add_task(50534)
        def refuse(command):
            if command == 28702 and len(self.writes(game)) == 2:
                game.task_ack = None
        game.on_send = refuse
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["submittedTasks"], 1)
        self.assertEqual(self.writes(game), [(28702, 50533), (28702, 50534)])

    def test_stop_and_role_socket_transport_changes_after_submission_do_not_continue(self):
        for mode in ("stop", "role", "socket", "transport"):
            game = OrderTaskGame()
            stopped = [False]
            def change(command):
                if command != 28702:
                    return
                if mode == "stop":
                    stopped[0] = True
                elif mode == "role":
                    game.bot.role["rid"] += 1
                elif mode == "socket":
                    game.cli.sock = object()
                else:
                    game.cli._transport_err = "fixture"
            game.on_send = change
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, mode)
            self.assertEqual(game.calls[-1][0], 28702)
            self.assertEqual(self.writes(game), [(28702, 50533)])

    def test_unknown_submission_send_error_retains_attempt(self):
        game = OrderTaskGame()
        game.on_send = lambda cmd: (_ for _ in ()).throw(OSError("fixture")) if cmd == 28702 else None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(self.writes(game), [(28702, 50533)])
        self.assertIsNone(result.replies[-1]["reply"])

    def test_bad_submit_option_never_sends(self):
        for value in ("true", 1, None):
            game = OrderTaskGame()
            self.assertFalse(self.run_task(game, {"submit_tasks": value}).ok)
            self.assertEqual(game.calls, [])

    def test_native_export_contains_all_task_rows_and_cumulative_experience(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_battlepass_data import build_config
        generated = build_config()
        bundled = json.loads(Path(__file__).with_name("battlepass_cfg.json").read_text(encoding="utf-8"))
        self.assertEqual(generated, bundled)
        self.assertEqual([len(group["tasks"]) for group in R.new_order_rules().values()], [262] * 3)
        self.assertEqual(R.new_order_rules()[3]["tasks"]["50533"]["award"], [[80265, 20]])
        self.assertEqual(R.new_order_rules()[3]["levels"][8]["exp"], 3200)

    def test_captured_ready_main14_tasks_are_not_mistaken_for_level_ids(self):
        receipt = json.loads((Path(__file__).resolve().parents[1]
                             / "reports/python-order-main14-20261028.json").read_text(encoding="utf-8"))
        game = OrderTaskGame()
        game.base = deepcopy(receipt["newOrderAfter"]["base"])
        game.levels = deepcopy(receipt["newOrderAfter"]["rewards"])
        game.cards = deepcopy(receipt["newOrderAfter"]["cards"])
        with patch("time.time", return_value=datetime.fromisoformat(
                receipt["generatedAt"]).timestamp()):
            result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(28702, ident) for ident in (50533, 50534, 50535, 50539)])
        self.assertEqual(result.replies[0]["submittedTasks"], 4)
        self.assertGreater(game.base["exp"], receipt["newOrderAfter"]["base"]["exp"])

    def test_real_task_submission_packets_roundtrip_and_replay_exact_authoritative_state(self):
        receipt = json.loads((Path(__file__).resolve().parents[1]
                             / "reports/python-order-tasks-main14-20261028.json").read_text(encoding="utf-8"))
        records = receipt["phases"][0]["verification"]
        game = OrderTaskGame()
        game.base = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28700))
        game.levels = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28703))
        game.cards = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28706))
        with patch("time.time", return_value=datetime.fromisoformat(
                receipt["generatedAt"]).timestamp()):
            result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 4)
        self.assertEqual(result.replies[0]["lastState"], receipt["newOrderAfter"])
        self.assertEqual(receipt["newOrderAfter"]["base"]["exp"], 3140)
        for row in records:
            if row.get("cmd"):
                body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
                self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])

    def test_captured_expired_tasks_are_not_submitted_when_replayed_after_their_deadline(self):
        receipt = json.loads((Path(__file__).resolve().parents[1]
                             / "reports/python-order-tasks-main14-20261028.json").read_text(encoding="utf-8"))
        records = receipt["phases"][0]["verification"]
        game = OrderTaskGame()
        game.base = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28700))
        game.levels = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28703))
        game.cards = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 28706))
        deadline = max(row["end_time"] for row in game.base["list"] if row["finish"] == 1)
        with patch("time.time", return_value=deadline + 1):
            result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [])

    def test_new_submit_default_does_not_rewrite_saved_preview_or_explicit_opt_out(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            saved = {"orderact": {"dry_run": True, "submit_tasks": False, "max_claim": 4}}
            path.write_text(json.dumps(saved), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                values = TC.load_params()
            self.assertEqual(values["orderact"], dict(saved["orderact"], claim=True))
            self.assertEqual(path.read_bytes(), before)


class OrderTaskGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import NewOrderGuard
        self.game, self.guard = OrderTaskGame(), NewOrderGuard(True, 5)

    def check(self, ident=50533, body=None):
        if body is None:
            body = self.game.codec.enc_fields(self.game.codec.send["28702"], {"id": ident})
        self.guard.check(self.game.cli, 28702, body)

    def test_only_native_ready_task_once_with_shared_budget(self):
        self.check()
        self.assertEqual(self.guard.sent, {(28702, 50533)})
        with self.assertRaises(PermissionError):
            self.check()
        game = self.game
        game.add_task(50534)
        game.seed_frames()
        self.guard.maximum = 1
        with self.assertRaises(PermissionError):
            self.check(50534)

    def test_not_ready_or_level_id_and_wrong_request_bytes_are_rejected(self):
        for ident in (1, 9, 50534, 123456):
            with self.assertRaises(PermissionError):
                self.check(ident)
        body = self.game.codec.enc_fields(self.game.codec.send["28702"], {"id": 50533})
        with self.assertRaises(PermissionError):
            self.check(body=body + b"\0")

    def test_latest_bad_or_expired_task_cannot_reuse_older_ready_snapshot(self):
        self.game.base["list"][0]["end_time"] = 1
        self.game.seed_frames()
        with self.assertRaises(PermissionError):
            self.check()
        self.game.cli.frames.append((28700, None))
        with self.assertRaises(ValueError):
            self.check()


class OrderTaskMainTests(OrderMainTests):
    def test_normal_gui_submits_task_then_claims_new_level(self):
        game = OrderTaskGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        selection = self.window.checked_keys()
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = deepcopy(self.window.params)
        options["orderact"] = {"claim": True, "submit_tasks": True, "max_claim": 50, "dry_run": False}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["orderact"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["orderact"].ok)
        self.assertEqual(results[0]["orderact"].done, 2)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
