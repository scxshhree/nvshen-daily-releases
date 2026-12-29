"""Daily finalization before bounded free festival claims, through real engines."""

from copy import deepcopy
import importlib.util
from pathlib import Path
import sys
import threading
import unittest
from unittest.mock import patch

from PyQt5 import QtWidgets
import daily_runtime as DR
import festival_runtime as F
import gui_bridge as GB
import task_feature as TF
import task_runner as TR
import task_config as TC
from task_registry import TaskResult
import test_detail_runtime as D
from test_festival_runtime import FestivalSession


def idle_tail_result(key):
    records = ([{"kind": "new-order-rewards", "remaining": 0}] if key == "orderact"
               else [{"kind": "battlepass", "remainingClaims": 0}] if key == "battlepass" else [])
    return TaskResult(True, 0, "Fixture already done", records, idle=True)


class TailSession(FestivalSession):
    def __init__(self):
        super().__init__()
        self.client.frames.append((10301, dict(self.bot.role, lev=100, vip_lev=0,
                                              power=10000000, max_power=10000000)))
        self.daily = [{"id": qid, "finish": 2, "progress": []} for qid in TF.QUEST_ACT]
        self.daily[0]["finish"] = 1
        self.boxes = list(DR.TIERS)
        self.finalized = False
        self.final_bad = False
        self.gift_status = 0
        self.login_rewards = {"type": 0, "status_list": [{"day": 1, "status": 2}]}
        self.month_cards = {f"card{card}_{field}": value for card in (1, 2)
                            for field, value in (("is_reward", 1), ("end_time", 2000000000),
                                                 ("days", 3), ("acc", 100))}
        self.achievements = [{"id": 10010, "finish": 1, "end_time": 0,
                              "finish_time": 0, "progress": []}]

    def route(self, command, values):
        if command == 13030:
            self.after_send(command)
            return {"list": [{"type": kind, "day_num": 2} for kind in range(1, 7)],
                    "pass_list": []}
        if command == 23800:
            self.after_send(command)
            return {"order_list": [], "free_times": 0, "coin_times": 0}
        if command == 16400:
            self.after_send(command)
            return {"feat_list": deepcopy(self.achievements)}
        if command == 16402:
            self.after_send(command)
            self.achievements = [row for row in self.achievements if row["id"] != values["id"]]
            return {"code": 1, "msg": "", "id": values["id"]}
        if command == 21100:
            self.after_send(command)
            return deepcopy(self.login_rewards)
        if command == 21101:
            self.after_send(command)
            self.login_rewards["status_list"][0]["status"] = 3
            return {"code": 1, "msg": "", "day": values["day"]}
        if command == 16705:
            self.after_send(command)
            return deepcopy(self.month_cards)
        if command == 16706:
            self.after_send(command)
            prefix = f"card{values['card_type']}_"
            self.month_cards[prefix + "is_reward"] = 2
            self.month_cards[prefix + "days"] += 1
            return {"code": 1, "msg": "", "card_type": values["card_type"]}
        if command == 21008:
            self.after_send(command)
            return {"status": self.gift_status}
        if command == 21009:
            self.after_send(command)
            self.gift_status = 1
            return {"code": 1, "msg": ""}
        if command == 10400:
            self.after_send(command)
            if self.final_bad and self.finalized:
                return None
            return {"quest_list": deepcopy(self.daily)}
        if command == 10406:
            self.after_send(command)
            for row in self.daily:
                if row["id"] == values["id"]:
                    row["finish"] = 2
            self.finalized = True
            return {"flag": 1, "id": values["id"]}
        if command == 20300:
            self.after_send(command)
            return {"activity_box": [{"activity": tier} for tier in self.boxes]}
        return super().route(command, values)


class DailyRewardTailTests(unittest.TestCase):
    def setUp(self):
        self.game = TailSession()
        self.stopped = False
        self.events = []
        original = TF._ask
        def immediate(client, command, values=None, **options):
            options["quiet"] = 0
            return original(client, command, values, **options)
        self.patches = [
            patch.object(TF, "make_r", return_value=self.game.reader),
            patch.object(TF, "_ask", side_effect=immediate),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
            patch.object(TC, "load_params", return_value={}),
        ]
        for item in self.patches:
            item.start()
            self.addCleanup(item.stop)

    def run_daily(self, params=None, keys=None):
        return DR.run_daily_flow(
            self.game.bot, params=params, keys=["festival"] if keys is None else keys,
            stop=lambda: self.stopped, on_progress=self.events.append)

    def codes(self):
        return [command for command, _ in self.game.client.sent]

    def test_profile_has_one_bounded_tail_without_broad_activity_sweep(self):
        saved = {"festival": {"max_claim": 60}, "actchain": {},
                 "tower": {"max_buy": 0}, "dispatch": {"refresh_max": 0, "stop_on_coin": True}}
        before = deepcopy(saved)
        keys, params = DR.simple_daily_profile(saved)
        self.assertEqual(len(keys), 29)
        self.assertEqual(keys.count("valentine"), 1)
        self.assertEqual(keys[-2:], ["festival", "actclaim"])
        self.assertEqual(params["festival"]["max_claim"], 60)
        self.assertTrue(params["festival"]["allow_closed"])
        self.assertFalse({"festivalclaim", "ts"} & set(keys))
        self.assertTrue(params["actclaim"]["pyramid_only"])
        self.assertEqual(params["actclaim"]["bids"], [993105])
        self.assertEqual(params["tower"]["max_buy"], 0)
        self.assertEqual(params["dispatch"]["refresh_max"], 0)
        self.assertEqual(saved, before)

    def test_profile_toggle_dry_and_explicit_zero_budget_are_preserved(self):
        keys, params = DR.simple_daily_profile({
            "actchain": {"claim_festival": False}, "festival": {"max_claim": 0, "dry_run": True}})
        self.assertNotIn("festival", keys)
        self.assertEqual(params["festival"]["max_claim"], 0)
        self.assertTrue(params["festival"]["dry_run"])
        for value in (True, -1, "10", 201):
            with self.assertRaises(ValueError):
                DR.simple_daily_profile({"festival": {"max_claim": value}})
        with self.assertRaises(ValueError):
            DR.simple_daily_profile({"actchain": {"claim_festival": 1}})

    def test_real_daily_submission_finishes_before_registered_free_reward_engine(self):
        result = self.run_daily()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)  # One submitted daily plus one verified free reward.
        codes = self.codes()
        self.assertLess(codes.index(10406), codes.index(24810))
        self.assertLess(codes.index(20300), codes.index(24812))
        tail = result.replies[-1]
        self.assertEqual(tail["key"], "festival")
        self.assertEqual(tail["phase"], "daily_rewards")
        self.assertEqual(tail["done"], 1)
        self.assertTrue(tail["verification"][-1]["confirmed"])
        self.assertIn("finalization", result.replies[-2])
        self.assertEqual([(row["key"], row["state"]) for row in self.events],
                         [("festival", "running"), ("festival", "ok")])
        self.game.client.close.assert_not_called()
        self.game.bot.ol.connect.assert_not_called()

    def test_ready_100_activity_reward_is_only_seen_after_daily_submission(self):
        self.game.rows[0]["finish"] = 0
        original = self.game.route
        def route(command, values):
            data = original(command, values)
            if command == 10406:
                self.game.rows[0]["finish"] = 1
            return data
        self.game.client.handler = route
        result = self.run_daily()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.game.rows[0]["finish"], 2)
        self.assertEqual(self.codes().count(24812), 1)

    def test_readonly_pass_config_failure_does_not_skip_ready_festival(self):
        import nvshen_bot as NB
        native = NB.GameClient(None, "fixture", 0)
        native.sock = unittest.mock.Mock()
        tasks = TR.build_tasks()

        def pass_failure(*_):
            native._send_raw(29331, b"")
            return TaskResult(False, 0, "招募戰令当前分组配置缺失")

        tasks["battlepass"].run = pass_failure
        from daily_recovery import checkpoint, unchanged
        with patch.object(TR, "build_tasks", return_value=tasks), \
                patch("daily_recovery.checkpoint", side_effect=lambda _: checkpoint(native)), \
                patch("daily_recovery.unchanged",
                      side_effect=lambda token, _: unchanged(token, type("Bot", (), {"cli": native})())):
            result = self.run_daily(keys=["battlepass", "festival"])
        self.assertFalse(result.ok)
        tails = {row["key"]: row for row in result.replies if row.get("phase") == "daily_rewards"}
        self.assertTrue(tails["battlepass"]["readOnlyFailure"])
        self.assertTrue(tails["festival"]["ok"])
        self.assertEqual(self.codes().count(24812), 1)

    def test_preview_no_gameplay_and_explicit_disable_never_query_rewards(self):
        for params in ({"actchain": {"dry_run": True}}, {"actchain": {"do_gameplay": False}},
                       {"actchain": {"claim_festival": False}}):
            self.game.client.sent.clear()
            result = self.run_daily(params)
            self.assertTrue(result.ok, result.detail)
            self.assertNotIn(16601, self.codes())
            self.assertNotIn(24812, self.codes())

    def test_zero_budget_and_saved_reward_dry_run_do_not_mutate(self):
        for options in ({"max_claim": 0}, {"dry_run": True}):
            self.game.client.sent.clear()
            result = self.run_daily({"festival": options})
            self.assertTrue(result.ok, result.detail)
            self.assertNotIn(24812, self.codes())
            self.assertEqual(result.replies[-1]["done"], 0)

    def test_closed_catalog_is_idle_only_for_optional_daily_tail(self):
        self.game.event["bid"] = 93019
        result = self.run_daily({"festival": {"allow_closed": True}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[-1]["done"], 0)
        self.assertNotIn(24810, self.codes())
        self.assertNotIn(24812, self.codes())
        result = self.run_daily()
        self.assertFalse(result.ok)

    def test_failed_finalization_never_starts_tail_and_preserves_confirmed_daily_state(self):
        final = {"result": TaskResult(False, 1, "Fixture uncertain daily"),
                 "after": {qid: {"name": info[0], "finish": 2, "progress": []}
                           for qid, info in TF.QUEST_ACT.items()}, "pending": [], "errors": ["Fixture"]}
        with patch.object(DR, "finish_daily", return_value=final):
            result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertNotIn(16601, self.codes())
        self.assertEqual(self.events[-1]["state"], "pending")
        self.assertIn("finalization", result.replies[0])

    def test_missing_daily_rows_does_not_authorize_tail_from_partial_daily_success(self):
        final = {"result": TaskResult(True, 0, "Fixture partial"),
                 "after": {90000: {"finish": 2}}, "pending": [], "errors": []}
        with patch.object(DR, "finish_daily", return_value=final):
            result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertNotIn(16601, self.codes())

    def test_unknown_reward_ack_never_replays_and_does_not_erase_daily_finalization(self):
        self.game.ack = None
        result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes().count(24812), 1)
        self.assertIn("finalization", result.replies[-2])
        self.assertEqual(result.replies[-1]["done"], 0)
        self.assertEqual(self.events[-1]["state"], "err")

    def test_partial_reward_failure_preserves_both_daily_and_claimed_counts(self):
        self.game.rows[1]["finish"] = 1
        original = self.game.route
        def route(command, values):
            if command == 24812 and values["id"] == 13791:
                return None
            return original(command, values)
        self.game.client.handler = route
        result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual(result.replies[-1]["done"], 1)
        self.assertEqual(self.codes().count(24812), 2)

    def test_stop_after_finalization_never_claims(self):
        original = DR.finish_daily
        def finish(*args, **kwargs):
            value = original(*args, **kwargs)
            self.stopped = True
            return value
        with patch.object(DR, "finish_daily", side_effect=finish):
            result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertNotIn(16601, self.codes())
        self.assertEqual(self.events[-1]["state"], "pending")

    def test_source_role_or_socket_change_after_finalization_never_reconnects(self):
        original = DR.finish_daily
        for change in ("role", "socket"):
            def finish(*args, **kwargs):
                value = original(*args, **kwargs)
                if change == "role":
                    self.game.bot.role["rid"] += 1
                else:
                    self.game.client.sock = object()
                return value
            self.game.client.sent.clear()
            with patch.object(DR, "finish_daily", side_effect=finish):
                result = self.run_daily()
            self.assertFalse(result.ok)
            self.assertNotIn(16601, self.codes())
            self.game.bot.ol.connect.assert_not_called()
            self.game.client.close.assert_not_called()

    def test_late_source_change_preserves_already_confirmed_reward_count_but_not_success(self):
        def claim(*args, **kwargs):
            self.game.bot.role["rid"] += 1
            return TaskResult(True, 2, "Fixture confirmed before source changed",
                              [{"cmd": 24812, "id": ident, "confirmed": True}
                               for ident in (13790, 13791)])
        with patch.object(F, "run_festival", side_effect=claim):
            result = self.run_daily()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 3)
        self.assertEqual(result.replies[-1]["done"], 2)
        self.assertFalse(result.replies[-1]["ok"])
        self.assertTrue(result.replies[-1]["verification"][0]["confirmed"])

    def test_malformed_tail_switch_fails_before_daily_io(self):
        for value in (None, 1, "yes"):
            with self.assertRaises(ValueError):
                self.run_daily({"actchain": {"claim_festival": value}})
        self.assertEqual(self.codes(), [])


class DailyRewardTailGuiTests(unittest.TestCase):
    setUpClass = classmethod(D.DetailMainTests.setUpClass.__func__)
    cleanup_window = D.DetailMainTests.cleanup_window
    connect_fixture = D.DetailMainTests.connect_fixture
    spin = D.DetailMainTests.spin
    event = D.DetailMainTests.event
    cleanup_details = D.DetailMainTests.cleanup_details

    def setUp(self):
        D.DetailMainTests.setUp(self)
        self.game = TailSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.extra.append(patch.object(TF, "make_r", return_value=self.game.reader))
        self.extra[-1].start()

    def test_actual_main_button_runs_registered_tail_after_finalization_and_shows_status(self):
        # Keep the actual profile and registry, isolate the other daily tasks.
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key != "festival":
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        before = self.window.checked_keys()
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertTrue(result.ok, result.detail)
        resource = next(row for row in result.replies if row.get("key") == "stonedun")
        self.assertTrue(resource["ok"])
        self.assertEqual(resource["phase"], "daily_resources")
        self.assertEqual(resource["done"], 0)
        self.assertEqual(resource["verification"][1]["cmd"], 13030)
        festival = next(row for row in result.replies if row.get("key") == "festival")
        self.assertEqual(festival["done"], 1)
        self.assertEqual(result.replies[-1]["key"], "actclaim")
        self.assertEqual(result.replies[-1]["done"], 0)
        self.assertEqual(self.window.worker.task_states["festival"]["state"], "ok")
        self.assertEqual(self.window.daily_progress.value(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        self.assertEqual(self.window.daily_progress.maximum(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        names = [self.window.tb_stats.item(i, 0).text() for i in range(self.window.tb_stats.rowCount())]
        self.assertIn("盛典活躍挑戰", names)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.game.client.close.assert_not_called()

    def test_actual_main_daily_runs_real_free_gift_and_retains_evidence(self):
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key not in ("dailygift", "festival"):
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        before = self.window.checked_keys()
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertTrue(result.ok, result.detail)
        gift = next(row for row in result.replies if row.get("key") == "dailygift")
        self.assertEqual(gift["done"], 1)
        self.assertEqual([row["cmd"] for row in gift["verification"]], [21008, 21009, 21008])
        self.assertTrue(gift["verification"][1]["confirmed"])
        self.assertEqual(self.game.gift_status, 1)
        self.assertEqual(self.window.worker.task_states["dailygift"]["state"], "ok")
        self.assertEqual(self.window.checked_keys(), before)
        self.game.client.close.assert_not_called()

    def test_actual_main_daily_runs_login_and_month_engines_without_changing_selection(self):
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key not in ("7day", "yueka"):
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        before = self.window.checked_keys()
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertTrue(result.ok, result.detail)
        for key, done in (("7day", 1), ("yueka", 2)):
            row = next(row for row in result.replies if row.get("key") == key)
            self.assertTrue(row["ok"])
            self.assertEqual(row["done"], done)
            self.assertEqual(sum(row["confirmed"] for row in row["verification"]), done)
            self.assertEqual(self.window.worker.task_states[key]["state"], "ok")
        self.assertEqual(self.window.checked_keys(), before)
        self.game.client.close.assert_not_called()

    def test_actual_main_daily_claims_achievement_and_confirms_active_list_removal(self):
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key != "feat":
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        before = self.window.checked_keys()
        with patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            self.spin(lambda: not self.window._operation_active())
        result = self.window._last_daily_result
        self.assertTrue(result.ok, result.detail)
        phase = next(row for row in result.replies if row.get("key") == "feat")
        self.assertTrue(phase["ok"])
        self.assertEqual(phase["done"], 1)
        claim = next(row for row in phase["verification"] if row.get("cmd") == 16402)
        self.assertTrue(claim["confirmed"])
        self.assertEqual(claim["confirmation"], "removedFromActiveList")
        self.assertEqual(self.window.worker.task_states["feat"]["state"], "ok")
        self.assertEqual(self.window.checked_keys(), before)
        self.assertEqual(self.window.daily_progress.maximum(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        self.game.client.close.assert_not_called()

    def test_stop_during_real_tail_keeps_controls_until_finish_and_never_fills_progress(self):
        entered, release = self.event(), self.event()
        original = F.snapshot
        catalog = TR.build_tasks()
        for key in DR.SIMPLE_DAILY_FLOW:
            if key != "festival":
                catalog[key].run = lambda *args, key=key: idle_tail_result(key)
        def read(reader, **kwargs):
            entered.set()
            release.wait(4)
            return original(reader, **kwargs)
        with patch.object(F, "snapshot", side_effect=read), \
                patch.object(TR, "build_tasks", return_value=catalog):
            self.window.btn_daily.click()
            worker = self.window.worker
            self.spin(entered.is_set)
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(self.window.cb_known.isEnabled())
            self.window.btn_daily_stop.click()
            self.assertTrue(self.window._operation_active())
            release.set()
            self.spin(lambda: not self.window._operation_active())
        self.assertFalse(worker.daily_result.ok)
        self.assertEqual(worker.task_states["festival"]["state"], "err")
        self.assertLess(self.window.daily_progress.value(), self.window.daily_progress.maximum())
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertTrue(self.window.cb_known.isEnabled())
        self.assertNotIn(24812, [cmd for cmd, _ in self.game.client.sent])

    def test_daily_panel_has_named_reward_card_and_does_not_hide_failed_tail_behind_chests(self):
        import panel_daily_dungeon as PD
        with patch.object(PD.DailyDungeonPanel, "_load_accounts"):
            panel = PD.DailyDungeonPanel(bot_getter=lambda: self.bot)
        self.addCleanup(panel.deleteLater)
        self.assertIn("festival", panel._cards)
        panel._stop = False
        panel._last_daily_result = TaskResult(False, 0, "Fixture failed reward", [
            {"finalization": {"chests": list(DR.TIERS)}}])
        panel._on_short_daily_done(False, 0)
        self.assertIn("部分项目未完成", panel.lb_state.text())


class DailyFestivalGuardTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tools = Path(__file__).resolve().parents[1] / "tools"
        with patch.object(sys, "path", [str(tools)] + sys.path):
            spec = importlib.util.spec_from_file_location("daily_tail_driver_fixture",
                                                         tools / "run_main_daily_session.py")
            cls.driver = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(cls.driver)

    def setUp(self):
        self.game = TailSession()
        self.client = self.game.client
        self.guard = self.driver.DailyFestivalGuard()
        self.counts = {10400: 2, 20300: 2}
        self.client.frames += [(cmd, self.game.route(cmd, {})) for cmd in (16601, 24810)]

    def body(self, ident=13790):
        return self.client.codec.enc_fields(self.client.codec.send["24812"], {"id": ident})

    def test_guard_requires_daily_state_and_chest_finalization_before_mutation(self):
        for counts in ({}, {10400: 2, 20300: 1}, {10400: 1, 20300: 2}):
            with self.assertRaises(PermissionError):
                self.guard.check(self.client, self.body(), counts)
        self.assertIsNone(self.guard.initial)
        self.assertEqual(self.guard.guard.sent, set())

    def test_guard_allows_only_ready_original_camp_task_and_rejects_replay(self):
        self.guard.check(self.client, self.body(), self.counts)
        self.assertEqual(self.guard.guard.sent, {13790})
        for ident in (13790, 13791, 1):
            with self.assertRaises(PermissionError):
                self.guard.check(self.client, self.body(ident), self.counts)

    def test_latest_corrupt_or_other_camp_snapshot_never_uses_old_good_frames(self):
        for data in (None, {"camp_id": 80633, "quest_list": self.game.rows}):
            self.client.frames.append((24810, data))
            with self.assertRaises(ValueError):
                self.driver.DailyFestivalGuard().check(self.client, self.body(), self.counts)

    def test_guard_has_ten_task_ceiling_and_original_socket_pin(self):
        self.game.rows = [dict(self.game.rows[0], id=i) for i in range(1, 13)]
        self.client.frames.append((24810, self.game.route(24810, {})))
        for ident in range(1, 11):
            self.guard.check(self.client, self.body(ident), self.counts)
        self.assertEqual(len(self.guard.guard.sent), 10)
        for ident in (10, 11, 12):
            with self.assertRaises(PermissionError):
                self.guard.check(self.client, self.body(ident), self.counts)
        self.client.sock = object()
        with self.assertRaises(PermissionError):
            self.guard.check(self.client, self.body(12), self.counts)

    def test_guard_checks_real_codec_snapshots_and_refuses_unrelated_task_id(self):
        codec = self.client.codec
        self.client.frames = [(cmd, codec.enc_fields(codec.recv[str(cmd)], self.game.route(cmd, {})))
                              for cmd in (16601, 24810)]
        with self.assertRaises(PermissionError):
            self.guard.check(self.client, self.body(1), self.counts)
        self.guard.check(self.client, self.body(), self.counts)
        self.assertEqual(self.guard.guard.sent, {13790})


if __name__ == "__main__":
    unittest.main()
