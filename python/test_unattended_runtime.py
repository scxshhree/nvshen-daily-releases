"""Caretaker ownership, restart fences, budgets and actual Main lifecycle."""

from copy import deepcopy
from datetime import datetime, timedelta
import json
from pathlib import Path
import tempfile
from unittest.mock import Mock, patch
import unittest

import daily_fixes as DF
import daily_runtime as DR
import dispatch_runtime as D
import guildboss_runtime as G
import multi_instance as MI
import unattended_runtime as U
import test_main_daily_entry as MAIN
from test_dispatch_runtime import DispatchSession, order
from test_guildboss_runtime import GuildSession


class CareLedgerTests(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.path = Path(self.folder.name) / "unattended.json"
        self.state = U.CareState(self.path)
        self.addCleanup(self.state.close)
        self.state.enable(True)
        self.accounts = [deepcopy(MAIN.ACCOUNT)]
        self.now = datetime(2026, 10, 30, 12, 0, tzinfo=U.TZ)

    def plan(self, **options):
        return self.state.plan(self.accounts, options.get("now", self.now), getattr(self, "settings", None))

    def daily_result(self, dispatch_ok=True):
        return {"fixture": {"daily": {"finalized": True, "tasks": [
            {"key": "hangji", "ok": True}, {"key": "dispatch", "ok": dispatch_ok},
            {"key": "battlepass", "ok": False}]}}}

    def finish_daily(self):
        plan = self.plan()
        self.state.begin(plan)
        self.state.finish(plan, self.daily_result(), self.now)

    def test_initial_login_not_required_and_daily_then_immediate_maintenance(self):
        plan = self.plan()
        self.assertEqual(plan["kind"], "daily")
        self.finish_daily()
        self.assertEqual(self.plan()["kind"], "maintenance")

    def test_restart_does_not_replay_reserved_daily_even_next_day(self):
        self.state.begin(self.plan())
        self.state.close()
        restarted = U.CareState(self.path)
        self.assertIsNone(restarted.plan(self.accounts, self.now + timedelta(days=1)))

    def test_historical_pass_failure_does_not_block_verified_dispatch(self):
        self.finish_daily()
        row = self.state.value["roles"][U.account_key(MAIN.ACCOUNT)]
        self.assertEqual(row["daily_state"], "done")
        self.assertEqual(row["maintenance_state"], "done")

    def test_unconfirmed_dispatch_is_durable_block_not_timer_retry(self):
        plan = self.plan()
        self.state.begin(plan)
        self.state.finish(plan, self.daily_result(False), self.now)
        isolated = self.plan(now=self.now + timedelta(days=1))
        self.assertEqual(isolated["kind"], "daily")
        self.assertTrue({"dispatch", "hangji"} <= set(isolated["daily_excluded"]["fixture"]))
        self.state.close()
        restarted = U.CareState(self.path)
        isolated = restarted.plan(self.accounts, self.now + timedelta(days=2))
        self.assertTrue({"dispatch", "hangji"} <= set(isolated["daily_excluded"]["fixture"]))

    def test_maintenance_interval_and_daily_spend_cap_persist_across_restart(self):
        import care_settings as CS
        self.settings = CS.defaults()
        self.settings["gem"]["enabled"] = False
        self.settings["exploration"]["enabled"] = False
        self.settings["dispatch"].update(unlimited=False, idle_enabled=True)
        self.finish_daily()
        for _ in range(5):
            plan = self.plan()
            self.assertEqual(plan["gold_budget"], 120)
            self.state.begin(plan)
            self.state.finish(plan, {"fixture": {"maintenance": {"ok": True, "gold": 120}}}, self.now)
            self.assertIsNone(self.plan())
            self.now += timedelta(minutes=15)
        self.assertEqual(self.plan()["gold_budget"], 0)
        self.state.close()
        restarted = U.CareState(self.path)
        self.assertEqual(restarted.plan(self.accounts, self.now, self.settings)["gold_budget"], 0)

    def test_default_unlimited_budget_remains_unlimited_after_spending_and_restart(self):
        self.finish_daily()
        for _ in range(6):
            plan = self.plan()
            self.assertIsNone(plan["gold_budget"])
            self.state.begin(plan)
            self.state.finish(plan, {"fixture": {"maintenance": {"ok": True, "gold": 120}}}, self.now)
            self.now += timedelta(minutes=15)
        self.state.close()
        restarted = U.CareState(self.path)
        self.addCleanup(restarted.close)
        self.assertIsNone(restarted.plan(self.accounts, self.now)["gold_budget"])

    def test_new_day_renews_daily_but_never_clears_unknown(self):
        self.finish_daily()
        self.assertEqual(self.plan(now=self.now + timedelta(days=1))["kind"], "daily")

    def test_known_login_failure_retries_after_delay_not_on_every_tick(self):
        plan = self.plan()
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"state": "❌ 进服失败", "taskResults": {}, "daily": None}}, self.now)
        self.assertIsNone(self.plan())
        self.assertEqual(self.plan(now=self.now + timedelta(minutes=15))["kind"], "daily")

    def test_confirmed_operations_then_failed_read_can_reconnect_but_unknown_send_stays_blocked(self):
        self.finish_daily()
        plan = self.plan()
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"maintenance": {
            "ok": False, "retryable": True, "gold": 30}}}, self.now)
        self.now += timedelta(minutes=15)
        plan = self.plan()
        self.assertIsNotNone(plan)
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"maintenance": {
            "ok": False, "retryable": False, "gold": 0}}}, self.now)
        isolated = self.plan(now=self.now + timedelta(days=1))
        self.assertEqual(isolated["kind"], "daily")
        self.assertTrue({"dispatch", "hangji"} <= set(isolated["daily_excluded"]["fixture"]))

    def test_daily_after_midnight_waits_until_ten_minutes(self):
        self.now = self.now.replace(hour=0, minute=5)
        self.assertEqual(self.plan()["kind"], "maintenance")
        self.assertEqual(self.plan(now=self.now.replace(minute=10))["kind"], "daily")

    def test_disabled_empty_roster_and_duplicate_roster_never_start(self):
        self.assertIsNone(self.state.plan([], self.now))
        with self.assertRaises(ValueError):
            self.state.plan(self.accounts * 2, self.now)
        self.state.enable(False)
        self.assertIsNone(self.plan())

    def test_wrong_bound_identity_is_not_auto_selected(self):
        for role in (None, {}, dict(MAIN.BINDING, rid=True)):
            with self.subTest(role=role), self.assertRaises(ValueError):
                U.account_key(dict(MAIN.ACCOUNT, primary_role=role))

    def test_another_window_cannot_take_ownership(self):
        second = U.CareState(self.path)
        with self.assertRaises(RuntimeError):
            second.acquire()
        self.assertIsNone(second.handle)

    def test_atomic_replace_failure_preserves_prior_file_and_state(self):
        before = self.path.read_bytes()
        with patch.object(U.os, "replace", side_effect=OSError("fixture")):
            with self.assertRaises(OSError):
                self.state.begin(self.plan())
        self.assertEqual(self.path.read_bytes(), before)
        self.assertEqual(self.state.value["roles"], {})

    def test_corrupt_ledger_is_not_replaced_with_defaults(self):
        self.state.close()
        self.path.write_text('{"schema":1,"enabled":true,"roles":{"bad":{}}}', encoding="utf-8")
        before = self.path.read_bytes()
        with self.assertRaises(ValueError):
            U.CareState(self.path)
        self.assertEqual(before, self.path.read_bytes())


class PaidBossTests(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.patch = patch.object(G, "PAID_RECEIPTS", Path(self.folder.name))
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.session = GuildSession()
        self.session.value, self.session.base["count"] = 2, 0
        self.session.cli.now = lambda: 1793332800
        self.gold = 1000
        self.red = 0
        self.session.assets = lambda **_: self.session.typed(
            10302, {"gold": self.gold, "red_gold": self.red})
        self.native_send = self.session.send
        self.spend = 20
        def send(command, *args, **kwargs):
            result = self.native_send(command, *args, **kwargs)
            if command == 21317:
                self.gold -= self.spend
                self.session.cli.frames.append((10302, self.session.assets()))
            return result
        self.session.send = send

    def run_task(self, **options):
        return G.run_guildboss(self.session, buy_limit=1, **options)

    def test_first_twenty_diamond_sweep_advances_daily_and_is_never_repeated(self):
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["bought"], result["gold"], result["swept"]), (1, 20, 1))
        self.assertEqual(self.session.value, 3)
        self.assertTrue(self.run_task()["ok"])
        self.assertEqual(self.session.commands().count(21317), 1)
        self.assertIsNone(json.loads(next(Path(self.folder.name).glob("*.json")).read_text())["pending"])

    def test_later_price_tiers_are_never_bought(self):
        self.session.base["buy_count"] = 1
        result = self.run_task()
        self.assertTrue(result["idle"], result["msg"])
        self.assertNotIn(21317, self.session.commands())

    def test_normal_refresh_countdown_can_decrease_without_changing_purchase_identity(self):
        native = self.session.send
        def send(command, *args, **kwargs):
            if command == 21300:
                self.session.base["ref_time"] -= 1
            return native(command, *args, **kwargs)
        self.session.base["ref_time"] = 100
        self.session.send = send
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        before = dict(self.session.base, ref_time=100)
        self.assertFalse(G.same_paid_state(before, dict(before, ref_time=101), 1))
        self.assertFalse(G.same_paid_state(before, dict(before, ref_time=80), 1))
        self.assertFalse(G.same_paid_state(before, dict(before, buy_count=2, ref_time=99), 1))

    def test_insufficient_gold_or_red_diamonds_never_sends(self):
        for gold, red in ((19, 0), (1000, 10)):
            self.gold, self.red = gold, red
            result = self.run_task()
            self.assertFalse(result["ok"])
            self.assertNotIn(21317, self.session.commands())

    def test_other_guild_members_can_lower_boss_hp_without_changing_personal_quota(self):
        native = self.session.send
        def send(command, *args, **kwargs):
            if command == 21300:
                self.session.base["info"][0]["hp"] -= 1
            return native(command, *args, **kwargs)
        self.session.send = send
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        before = deepcopy(self.session.base)
        after = deepcopy(before)
        after["info"][0]["hp"] += 1
        self.assertFalse(G.same_paid_state(before, after, 1))
        after = deepcopy(before)
        after["info"][0]["boss_id"] += 1
        self.assertFalse(G.same_paid_state(before, after, 1))

    def test_unknown_ack_is_durable_across_new_session(self):
        self.session.overrides[21317] = None
        self.assertFalse(self.run_task()["ok"])
        del self.session.overrides[21317]
        self.assertFalse(self.run_task()["ok"])
        self.assertEqual(self.session.commands().count(21317), 1)

    def test_unexpected_debit_retains_pending_and_stops(self):
        self.spend = 30
        self.assertFalse(self.run_task()["ok"])
        path = next(Path(self.folder.name).glob("*.json"))
        self.assertIsNotNone(json.loads(path.read_text())["pending"])

    def test_no_paid_sweep_when_daily_already_complete(self):
        self.session.value = 3
        self.assertTrue(self.run_task()["idle"])
        self.assertEqual(self.session.commands(), [10400])

    def test_profile_default_and_explicit_zero_without_saved_config_writes(self):
        self.assertEqual(DR.simple_daily_profile({})[1]["guildboss"]["buy_limit"], 1)
        self.assertEqual(DR.simple_daily_profile({"guildboss": {"buy_limit": 0}})[1]["guildboss"]["buy_limit"], 0)
        for value in (True, -1, "1"):
            with self.assertRaises(ValueError):
                DR.simple_daily_profile({"guildboss": {"buy_limit": value}})


class MaintenanceTests(unittest.TestCase):
    def setUp(self):
        self.game = DispatchSession()
        native = self.game.assets
        self.game.assets = lambda **kwargs: dict(native(**kwargs), energy_max=27000)
        original = self.game.send
        def send(command, *args, **kwargs):
            if command == 13017:
                return {"hook_time": 100, "list": [{"bid": 7, "num": 10000}]}
            return original(command, *args, **kwargs)
        self.game.send = send
        self.drain = Mock(return_value={"ok": True, "sent": 0, "gold": 0, "claimed": 0})

    def test_drain_before_idle_claim_and_cumulative_cycle_budget(self):
        import care_settings
        options = care_settings.defaults()["dispatch"]
        options.update(unlimited=False, idle_enabled=True)
        def drain(*args, **kwargs):
            self.game.energy = 1000
            return {"ok": True, "sent": 4, "gold": 60, "claimed": 2}
        with patch.object(D, "run_dispatch", side_effect=drain) as run, \
                patch.object(DF, "claim_idle", return_value={"ok": True}) as idle:
            result = U.run_maintenance(self.game, options=options)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual([call.kwargs["gold_budget"] for call in run.call_args_list], [120, 60])
        idle.assert_called_once()

    def test_unlimited_maintenance_does_not_forward_old_cycle_budget(self):
        with patch.object(D, "run_dispatch", self.drain) as run:
            result = U.run_maintenance(self.game, gold_budget=0)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(run.call_args.kwargs["unlimited"])
        self.assertIsNone(run.call_args.kwargs["gold_budget"])

    def test_insufficient_headroom_defers_idle_pool_without_discarding_rewards(self):
        with patch.object(D, "run_dispatch", self.drain), patch.object(DF, "claim_idle") as idle:
            result = U.run_maintenance(self.game)
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idleDeferred"])
        idle.assert_not_called()
        self.drain.assert_called_once()

    def test_idle_only_never_dispatches(self):
        import care_settings
        options = care_settings.defaults()["dispatch"]
        options.update(enabled=False, idle_enabled=True)
        self.game.energy = 1000
        with patch.object(D, "run_dispatch") as dispatch, \
                patch.object(DF, "claim_idle", return_value={"ok": True}) as idle:
            result = U.run_maintenance(self.game, options=options)
        self.assertTrue(result["ok"], result["msg"])
        dispatch.assert_not_called()
        idle.assert_called_once()

    def test_dispatch_only_never_claims_idle(self):
        import care_settings
        options = care_settings.defaults()["dispatch"]
        options.update(enabled=True, idle_enabled=False)
        with patch.object(D, "run_dispatch", self.drain), \
                patch.object(DF, "claim_idle") as idle:
            result = U.run_maintenance(self.game, options=options)
        self.assertTrue(result["ok"], result["msg"])
        self.drain.assert_called_once()
        idle.assert_not_called()

    def test_failed_drain_never_claims_idle_or_attempts_another_drain(self):
        self.drain.return_value.update(ok=False, msg="unknown")
        with patch.object(D, "run_dispatch", self.drain), patch.object(DF, "claim_idle") as idle:
            self.assertFalse(U.run_maintenance(self.game)["ok"])
        self.drain.assert_called_once()
        idle.assert_not_called()

    def test_partial_partner_read_after_confirmed_refresh_is_retryable_not_success(self):
        self.drain.return_value.update(ok=False, msg="partial roster", unknown_write=False)
        with patch.object(D, "run_dispatch", self.drain):
            result = U.run_maintenance(self.game)
        self.assertFalse(result["ok"])
        self.assertTrue(result["retryable"])
        self.drain.return_value["unknown_write"] = True
        with patch.object(D, "run_dispatch", self.drain):
            self.assertFalse(U.run_maintenance(self.game)["retryable"])

    def test_unknown_dispatch_send_marks_ledger_fence_and_confirmed_send_clears_it(self):
        game = DispatchSession()
        game.confirm_send = False
        result = D.run_dispatch(game, claim_first=False)
        self.assertFalse(result["ok"])
        self.assertTrue(result["unknown_write"])
        game = DispatchSession()
        result = D.run_dispatch(game, claim_first=False, max_orders=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertFalse(result["unknown_write"])

    def test_stopped_or_changed_role_cannot_start_drain(self):
        with patch.object(D, "run_dispatch", self.drain):
            self.assertFalse(U.run_maintenance(self.game, stop=lambda: True)["ok"])
        self.drain.assert_not_called()

    def test_refresh_budget_zero_still_allows_free_or_ticket_but_never_gold(self):
        game = DispatchSession()
        game.orders = [order(bid=10001)]
        game.free = 2
        result = D.run_dispatch(game, max_orders=1, max_rounds=4,
                                claim_first=False, stop_on_coin=False, gold_budget=0)
        self.assertTrue(result["ok"], result["msg"])
        self.assertNotIn(23804, game.commands())
        game.tickets = 1
        result = D.run_dispatch(game, max_orders=1, max_rounds=4,
                                claim_first=False, stop_on_coin=False, gold_budget=0)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["refreshed"], 1)
        self.assertEqual(result["gold"], 0)

    def test_paid_refresh_never_exceeds_explicit_cycle_budget(self):
        game = DispatchSession()
        game.orders, game.refresh_bid, game.free = [order(bid=10001)], 10001, 2
        result = D.run_dispatch(game, max_orders=10, max_rounds=20,
                                claim_first=False, stop_on_coin=False, gold_budget=60)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["gold"], game.commands().count(23804)), (60, 2))

    def test_unlimited_dispatch_bypasses_old_cycle_budget(self):
        game = DispatchSession()
        game.orders, game.refresh_bid, game.free = [order(bid=10001)], 10001, 2
        result = D.run_dispatch(game, max_orders=10, max_rounds=4, claim_first=False,
                                stop_on_coin=False, gold_budget=0, unlimited=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["gold"], game.commands().count(23804)), (120, 4))


class CareGuiTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        self.path = Path(self.folder.name) / "care.json"
        with patch.object(U, "STATE_PATH", self.path):
            self.window._init_care()

    def enable_without_tick(self):
        with patch.object(self.window, "_care_tick"):
            self.window.chk_care.setChecked(True)
            self.app.processEvents()

    def test_checkbox_visible_and_enabled_state_is_separate_from_account_settings(self):
        self.window.show()
        self.enable_without_tick()
        self.assertTrue(self.window.chk_care.isVisibleTo(self.window))
        self.assertTrue(U.CareState(self.path).value["enabled"])
        MAIN.GUI.save_choices.assert_not_called()

    def test_tick_can_login_batch_without_existing_session_and_reserves_before_start(self):
        self.enable_without_tick()
        observed = []
        def start(**kwargs):
            observed.append(U.CareState(self.path).value)
            self.assertTrue(kwargs["daily_mode"])
            return True
        with patch.object(self.window, "_start_multi", side_effect=start) as run:
            self.window._care_tick()
        run.assert_called_once()
        self.assertEqual(next(iter(observed[0]["roles"].values()))["daily_state"], "reserved")

    def test_busy_modal_or_child_window_defers_without_reserving(self):
        self.enable_without_tick()
        for method in ("_operation_active", "_other_window_active"):
            with patch.object(self.window, method, return_value=True), \
                    patch.object(self.window, "_start_multi") as run:
                self.window._care_tick()
                run.assert_not_called()
        self.assertEqual(self.window._care_state.value["roles"], {})

    def test_known_not_started_rolls_back_reservation(self):
        self.enable_without_tick()
        with patch.object(self.window, "_start_multi", return_value=False):
            self.window._care_tick()
        self.assertEqual(self.window._care_state.value["roles"], {})

    def test_unknown_start_exception_keeps_reservation_and_stops_timer(self):
        self.enable_without_tick()
        with patch.object(self.window, "_start_multi", side_effect=RuntimeError("after start")):
            self.window._care_tick()
        self.assertFalse(self.window._care_timer.isActive())
        self.assertEqual(next(iter(self.window._care_state.value["roles"].values()))["daily_state"], "reserved")

    def test_stop_disables_future_ticks_and_persists_disabled(self):
        self.enable_without_tick()
        self.window.on_stop()
        self.assertFalse(self.window.chk_care.isChecked())
        self.assertFalse(self.window._care_timer.isActive())
        self.assertFalse(U.CareState(self.path).value["enabled"])

    def test_maintenance_start_does_not_prompt_or_modify_saved_task_selection(self):
        state = self.window._care_state
        state.enable(True)
        plan = state.plan([MAIN.ACCOUNT])
        state.begin(plan)
        state.finish(plan, {"fixture": {"daily": {"finalized": True, "tasks": [
            {"key": "hangji", "ok": True}, {"key": "dispatch", "ok": True}]}}})
        plan = state.plan([MAIN.ACCOUNT])
        original = deepcopy(self.window.params)
        with patch.object(MI.MultiWorker, "start"), patch.object(self.window, "_confirm_spend") as prompt:
            self.assertTrue(self.window._start_multi(care_plan=plan))
            self.assertTrue(self.window.multi_worker.mr.params["dispatch"]["maintenance"])
            prompt.assert_not_called()
        self.window._multi_active = False
        self.window.multi_worker = None
        self.assertEqual(original, self.window.params)
        MAIN.GUI.save_choices.assert_not_called()


if __name__ == "__main__":
    unittest.main()
