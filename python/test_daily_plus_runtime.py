"""Validated Plus planning, truthful registered results and actual Qt button."""

import copy
import json
import os
from pathlib import Path
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets
import auto_play as AP
import daily_plus as DP
import license_guard as LG
import nvshen_bot as NB
import panel_daily_dungeon as D
import task_config as TC
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult


def replies(done=False):
    return {
        28602: {"update_time": 0, "look_id": 0, "list": [{"id": 1}] if done else [],
                "is_holiday": 1},
        28603: {"floor": 3 if done else 0, "line": 9 if done else 0, "index": 3 if done else 0,
                "map_id": 2003 if done else 0, "tile_list": [
                    {"line": 9, "index": 3, "evt_id": 0, "is_hide": 0, "is_walk": 1,
                     "combat_power": 0}] if done else [],
                "is_can_reward": 0, "is_reward": 1 if done else 0},
        28613: {"partners": [{"flag": 0, "partner_id": 1, "bid": 101, "lev": 100,
                             "star": 10, "power": 1000, "hp_per": 100, "ext_data": []}]},
        20600: {"pass_id": 80, "pass_num": 1 if done else 0, "id": 1, "room": 0,
                "is_kill_boss": 0, "map_id": 0, "is_all_finish": int(done),
                "start_time": 0, "end_time": 0, "current_id": 1},
        20604: {"id": 1, "partners": [{"partner_id": 1}]}}


class PlusRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.data = replies()
        self.commands, self.ran, self.contexts = [], [], []
        self.stopped = False
        self.results = {key: TaskResult(True, 1, "Confirmed") for key in DP.PLUS_KEYS}

        def send(command, body, **_):
            self.commands.append(command)
            value = self.data[command]
            if isinstance(value, Exception):
                raise value
            return copy.deepcopy(value)

        self.reader = SimpleNamespace(send=send)
        self.tasks = {}
        for key in DP.PLUS_KEYS:
            def run(bot, ctx, key=key):
                self.ran.append(key)
                self.contexts.append(ctx)
                return self.results[key]
            self.tasks[key] = Task(key, key, "fixture", run)
        self.saved = {"interstellar": {"dry_run": True, "floors": 0},
                      "labyrinth": {"dry_run": True, "shop_budget": 0}}
        self.patches = [
            patch.object(TF, "make_r", return_value=self.reader),
            patch.object(TR, "build_tasks", side_effect=lambda: self.tasks),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
            patch.object(TC, "load_params", return_value=self.saved),
            patch.object(LG, "check", return_value=(True, "pass", "Fixture"))]
        for item in self.patches:
            item.start()
            self.addCleanup(item.stop)

    def run_plus(self, **kwargs):
        return DP.run_plus(object(), ctx={"stop": lambda: self.stopped}, **kwargs)

    def test_real_codec_roundtrip_status_three_queries_once(self):
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.data = {command: codec.decode(command, codec.enc_fields(codec.recv[str(command)], value))
                     if command != 20604 else value for command, value in self.data.items()}
        result = self.run_plus()
        self.assertTrue(result["ok"])
        self.assertEqual(self.commands, [28602, 28603, 20600])
        self.assertEqual(self.ran, DP.PLUS_KEYS)

    def test_only_all_finish_skips_partial_cycle_still_runs(self):
        self.data = replies(True)
        result = self.run_plus()
        self.assertTrue(result["ok"])
        self.assertEqual(self.ran, ["labyrinth"])
        self.assertEqual(len(result["skipped"]), 1)
        self.assertTrue(result["results"]["interstellar"].idle)
        self.data[20600]["pass_num"] = 0
        self.assertTrue(DP.la_status(self.reader)["should"])
        self.data[20600]["is_all_finish"] = 0
        self.data[20600]["pass_num"] = 8
        self.assertTrue(DP.la_status(self.reader)["should"])

    def test_missing_map_never_defaults_to_floor_zero_and_launches(self):
        self.data[28603] = {}
        result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertNotIn("interstellar", self.ran)
        self.assertFalse(result["results"]["interstellar"].ok)
        self.assertEqual(self.ran, ["labyrinth"])

    def test_appearance_list_and_partial_floor_never_mean_exploration_finished(self):
        self.data[28602]["list"] = [{"id": 99}]
        self.assertTrue(DP.pa_status(self.reader)["should"])
        self.data[28603] = replies(True)[28603]
        self.data[28603]["floor"] = 1
        self.assertTrue(DP.pa_status(self.reader)["should"])
        self.data[28603]["floor"] = 3
        self.assertFalse(DP.pa_status(self.reader)["should"])

    def test_malformed_boolean_and_trailing_states_refuse(self):
        cases = [(28602, "list", None), (28602, "update_time", True),
                 (28602, "is_holiday", 2), (28603, "floor", True),
                 (28603, "_trailing", 1), (28603, "_dec_err", "bad"),
                 (20600, "pass_num", None), (20600, "pass_num", True),
                 (20600, "pass_id", 256), (20600, "end_time", -1)]
        for command, key, value in cases:
            with self.subTest(command=command, key=key):
                self.data = replies()
                self.data[command][key] = value
                result = self.run_plus(force=True)
                target = "labyrinth" if command == 20600 else "interstellar"
                self.assertFalse(result["results"][target].ok)

    def test_duplicate_progress_and_tile_identity_refuse(self):
        self.data[28602]["list"] = [{"id": 1}, {"id": 1}]
        self.assertFalse(DP.pa_status(self.reader)["verified"])
        self.data = replies()
        tile = {"line": 1, "index": 1, "evt_id": 1, "combat_power": 0,
                "is_hide": 0, "is_walk": 0}
        self.data[28603]["tile_list"] = [tile, tile]
        self.assertFalse(DP.pa_status(self.reader)["verified"])

    def test_query_exception_not_counted_as_already_done(self):
        self.data[20600] = OSError("Fixture")
        result = self.run_plus()
        self.assertFalse(result["results"]["labyrinth"].ok)
        self.assertNotIn("labyrinth", [key for key, _ in result["skipped"]])

    def test_known_closed_cycle_is_idle_without_task(self):
        for start, end in ((200, 300), (1, 99)):
            with self.subTest(start=start):
                self.data[20600].update(start_time=start, end_time=end)
                with patch.object(DP.time, "time", return_value=100):
                    result = self.run_plus()
                self.assertTrue(result["results"]["labyrinth"].ok)
                self.assertTrue(result["results"]["labyrinth"].idle)
                self.assertFalse(result["states"]["labyrinth"]["open"])

    def test_missing_end_does_not_invent_two_day_expiry(self):
        self.data[20600]["start_time"] = 1
        state = DP.la_status(self.reader)
        self.assertTrue(state["verified"])
        self.assertEqual(state["left_h"], -1.0)
        self.assertEqual(state["end"], 0)

    def test_floor_complete_flag_keeps_higher_floor_pending(self):
        self.data[20600]["is_all_finish"] = 1
        state = DP.la_status(self.reader)
        self.assertTrue(state["verified"])
        self.assertTrue(state["should"])

    def test_failed_result_without_err_string_remains_failed(self):
        self.results["interstellar"] = TaskResult(False, 0, "普通失败", idle=True)
        result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertFalse(result["results"]["interstellar"].ok)
        self.assertEqual(len(result["ran"]), 2)

    def test_unknown_task_and_invalid_return_are_failure(self):
        self.tasks.pop("interstellar")
        self.results["labyrinth"] = None
        result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertTrue(all(not row.ok for row in result["results"].values()))

    def test_authorization_early_return_is_preserved(self):
        with patch.object(TR.Runner, "run_task", return_value=TaskResult(False, 0, "Authorization refused")):
            result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertEqual(self.ran, [])

    def test_pre_stopped_has_no_queries_or_tasks(self):
        self.stopped = True
        result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertEqual(self.commands, [])
        self.assertEqual(self.ran, [])
        self.assertEqual(len(result["results"]), 2)

    def test_stop_in_status_prevents_later_queries_or_tasks(self):
        original = self.reader.send

        def send(*args, **kwargs):
            value = original(*args, **kwargs)
            self.stopped = True
            return value

        self.reader.send = send
        result = self.run_plus()
        self.assertEqual(self.commands, [28602])
        self.assertEqual(self.ran, [])
        self.assertFalse(result["ok"])

    def test_stop_inside_task_reaches_ctx_and_prevents_next_task(self):
        def first(bot, ctx):
            self.assertFalse(ctx["stop"]())
            self.stopped = True
            return TaskResult(False, 0, "Stopped")
        self.tasks["interstellar"].run = first
        result = self.run_plus()
        self.assertFalse(result["ok"])
        self.assertEqual(self.ran, [])
        self.assertTrue(result["results"]["labyrinth"].skipped)

    def test_saved_preview_zero_budget_and_parameters_are_immutable(self):
        original = copy.deepcopy(self.saved)
        self.run_plus()
        self.assertEqual(self.saved, original)
        for ctx in self.contexts:
            self.assertTrue(ctx["params"]["interstellar"]["dry_run"])
            self.assertEqual(ctx["params"]["interstellar"]["floors"], 0)
            self.assertEqual(ctx["params"]["labyrinth"]["shop_budget"], 0)
        self.contexts[0]["params"]["interstellar"]["floors"] = 7
        self.assertEqual(self.saved, original)

    def test_only_and_empty_selection_do_not_query_unrequested_modes(self):
        result = self.run_plus(only=["labyrinth"])
        self.assertTrue(result["ok"])
        self.assertEqual(self.commands, [20600])
        self.commands.clear()
        self.assertTrue(self.run_plus(only=[])["ok"])
        self.assertEqual(self.commands, [])
        for keys in (["unknown"], ["labyrinth", "labyrinth"]):
            with self.assertRaises(ValueError):
                self.run_plus(only=keys)

    def test_festival_checked_after_exploration_and_on_completed_cycle(self):
        import festival_runtime as F
        self.saved.clear()
        self.saved.update({"interstellar": {"dry_run": False}})
        for completed in (False, True):
            self.data = replies(completed)
            seen = []
            with patch.object(F, "run_festival", side_effect=lambda *args: (
                    seen.append(list(self.ran)) or TaskResult(True, 3, "Claimed"))) as claim:
                result = self.run_plus(only=["interstellar"])
            self.assertTrue(result["ok"])
            self.assertEqual(result["rewardResults"]["festival"].done, 3)
            self.assertEqual(claim.call_count, 1)
            if not completed:
                self.assertIn("interstellar", seen[0])

    def test_festival_tail_respects_preview_disable_and_claim_failure(self):
        import festival_runtime as F
        for params in ({"interstellar": {"dry_run": True}},
                       {"actchain": {"claim_festival": False}}):
            self.saved.clear()
            self.saved.update(params)
            with patch.object(F, "run_festival") as claim:
                self.run_plus(only=["interstellar"])
            claim.assert_not_called()
        self.saved.clear()
        with patch.object(F, "run_festival", return_value=TaskResult(False, 0, "Unknown")):
            result = self.run_plus(only=["interstellar"])
        self.assertFalse(result["ok"])
        self.assertFalse(result["rewardResults"]["festival"].ok)

    def test_registered_wrappers_preserve_engine_failure(self):
        for factory, engine, count in ((AP._mk_interstellar3, "pa_run", "fights"),
                                        (AP._mk_labyrinth3, "la_run", "rooms")):
            with self.subTest(engine=engine):
                value = {"ok": False, count: 2, "msg": "Unconfirmed"}
                with patch.object(AP, engine, return_value=value):
                    result = factory().run(object(), {"params": {}})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 2)
                self.assertFalse(result.idle)
                self.assertEqual(result.replies[0]["modeResult"], value)

    def test_registered_wrappers_refuse_pre_cancel_and_post_cancel_success(self):
        for factory, engine, count in ((AP._mk_interstellar3, "pa_run", "fights"),
                                        (AP._mk_labyrinth3, "la_run", "rooms")):
            with self.subTest(engine=engine):
                with patch.object(AP, engine) as run:
                    result = factory().run(object(), {"stop": lambda: True})
                    self.assertFalse(result.ok)
                    run.assert_not_called()
                stopped = [False]
                def run(*args, **kwargs):
                    stopped[0] = True
                    return {"ok": True, count: 1, "msg": "Partial"}
                with patch.object(AP, engine, side_effect=run):
                    result = factory().run(object(), {"stop": lambda: stopped[0]})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 1)

    def test_registered_wrappers_preserve_zero_limits_without_engine_calls(self):
        for factory, engine, key, field in (
                (AP._mk_interstellar3, "pa_run", "interstellar", "floors"),
                (AP._mk_labyrinth3, "la_run", "labyrinth", "max_rooms")):
            with self.subTest(engine=engine), patch.object(AP, engine) as run:
                result = factory().run(object(), {"params": {key: {field: 0}}})
                self.assertFalse(result.ok)
                self.assertTrue(result.skipped)
                run.assert_not_called()

    def test_registered_wrappers_pass_explicit_limits_without_defaulting(self):
        for factory, engine, key, field, arg, count in (
                (AP._mk_interstellar3, "pa_run", "interstellar", "floors", "max_floors", "fights"),
                (AP._mk_labyrinth3, "la_run", "labyrinth", "max_rooms", "max_rooms", "rooms")):
            with self.subTest(engine=engine), patch.object(
                    AP, engine, return_value={"ok": True, count: 1, "msg": "Confirmed"}) as run:
                result = factory().run(object(), {"params": {key: {field: 1}}})
                self.assertTrue(result.ok)
                self.assertEqual(run.call_args.kwargs[arg], 1)

    def test_actual_engine_previews_are_readonly_without_formation_or_claims(self):
        for factory, key, expected in (
                (AP._mk_interstellar3, "interstellar", [28602, 28603]),
                (AP._mk_labyrinth3, "labyrinth", [20600])):
            with self.subTest(key=key):
                self.commands.clear()
                if key == "interstellar":
                    from test_planes_runtime import PlanesFixture
                    fixture = PlanesFixture()
                    with patch.object(TF, "make_r", return_value=fixture):
                        result = factory().run(object(), {"params": {key: {"dry_run": True}}})
                    self.commands.extend(cmd for cmd, _ in fixture.calls)
                else:
                    result = factory().run(object(), {"params": {key: {"dry_run": True}}})
                self.assertTrue(result.ok)
                self.assertTrue(result.skipped)
                self.assertEqual(result.done, 0)
                self.assertEqual(self.commands, expected)
                self.assertTrue(result.replies[0]["modeResult"]["preview"])

    def test_bad_preview_switch_cannot_start_engine(self):
        for factory, engine, key in (
                (AP._mk_interstellar3, "pa_run", "interstellar"),
                (AP._mk_labyrinth3, "la_run", "labyrinth")):
            for dry in (0, 1, None, "", "false"):
                with self.subTest(key=key, dry=dry), patch.object(AP, engine) as run:
                    result = factory().run(object(), {"params": {key: {"dry_run": dry}}})
                    self.assertFalse(result.ok)
                    run.assert_not_called()


class PlusButtonTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.gate = threading.Event()
        self.gate.set()
        self.entered = threading.Event()
        self.identities = []
        self.data = replies(True)
        self.reader = SimpleNamespace(send=lambda cmd, body, **kw: copy.deepcopy(self.data[cmd]))
        self.patches = [
            patch.object(D.DailyDungeonPanel, "_load_accounts"),
            patch.object(TF, "make_r", return_value=self.reader),
            patch.object(TC, "load_params", return_value={}),
            patch.object(TR, "build_tasks", return_value={
                "labyrinth": Task("labyrinth", "隕落迷宮", "fixture", lambda *_: None)}),
            patch.object(TR.Runner, "run_task", return_value=TaskResult(True, 0, "No eligible chests", idle=True))]
        for item in self.patches:
            item.start()
        self.panel = D.DailyDungeonPanel(bot_getter=lambda: object())
        self.addCleanup(self.cleanup)

    def cleanup(self):
        self.gate.set()
        self.panel.stop()
        if self.panel._worker is not None:
            self.panel._worker.wait(5000)
        self.app.processEvents()
        self.panel.close()
        self.panel.deleteLater()
        self.app.processEvents()
        for item in reversed(self.patches):
            item.stop()

    def spin(self, predicate):
        deadline = time.monotonic() + 5
        while not predicate() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.assertTrue(predicate())
        self.app.processEvents()

    def test_actual_plus_button_uses_one_status_pass_and_true_finish(self):
        self.panel.btn_plus.click()
        self.spin(lambda: not self.panel.has_active_work())
        self.assertEqual(len(self.panel._last_manual_results), 2)
        self.assertTrue(all(row.ok and row.idle for _, row in self.panel._last_manual_results))
        self.assertIn("2/2", self.panel.lb_state.text())
        self.assertTrue(self.panel.btn_plus.isEnabled())

    def test_query_failure_shows_pending_not_all_skipped_or_zero_of_zero(self):
        self.data[28603] = None
        self.panel.btn_plus.click()
        self.spin(lambda: not self.panel.has_active_work())
        self.assertEqual(self.panel._daily_card_states["interstellar"][0], "err")
        self.assertIn("1/2", self.panel.lb_state.text())

    def test_button_queries_off_gui_and_keeps_stop_and_busy_controls(self):
        caller = threading.get_ident()
        self.gate.clear()
        original = self.reader.send
        def send(*args, **kwargs):
            self.identities.append(threading.get_ident())
            self.entered.set()
            self.gate.wait(4)
            return original(*args, **kwargs)
        self.reader.send = send
        self.panel.btn_plus.click()
        self.spin(self.entered.is_set)
        self.assertNotEqual(self.identities[0], caller)
        self.assertFalse(self.panel.btn_login.isEnabled())
        self.assertFalse(self.panel.btn_plus.isEnabled())
        self.assertTrue(self.panel.btn_stop.isEnabled())
        self.panel.btn_stop.click()
        self.gate.set()
        self.spin(lambda: not self.panel.has_active_work())
        self.assertTrue(all(not row.ok for _, row in self.panel._last_manual_results))
        self.assertEqual(len(self.identities), 1)


if __name__ == "__main__":
    unittest.main()
