"""Actual main-window daily/login controls and QThreads, with local fixtures."""

import copy
import os
import tempfile
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets

import account_dialog as AD
import daily_runtime as DR
import gui_bridge as GB
import license_guard as LG
import license_remote as LR
import nvshen_gui as GUI
import offline_login3 as OL
import task_config as TC
import task_runner as TR
import task_feature as TF
import run_history as RH
from pathlib import Path
from task_registry import TaskResult


ROLE = {"rid": 42, "srv_id": "fixture", "name": "FixtureMain", "lev": 100}
BINDING = {key: ROLE[key] for key in ("rid", "srv_id", "name")}
ACCOUNT = {"account": "fixture", "password": "fixture-only", "channel": "h365",
           "primary_role": BINDING, "enabled": True}


class MainDailyTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.patches = [
            patch.object(RH, "HISTORY_DIR", Path(self.folder.name) / "history"),
            patch.object(GUI.AI, "LOG_DIR", self.folder.name),
            patch.object(GUI, "load_config", return_value={}),
            patch.object(GUI, "load_saved_choices", return_value={
                "account": "fixture", "checked": ["mail", "guildrace", "interstellar"]}),
            patch.object(GUI.MainWindow, "_init_scheduler"),
            patch.object(GUI.MainWindow, "_check_config_update"),
            patch.object(AD, "load_accounts", return_value=[copy.deepcopy(ACCOUNT)]),
            patch.object(LR, "urls", return_value=[]),
            patch.object(LG, "install", return_value=True),
            patch.object(LG, "summary", return_value="Fixture local authorization"),
            patch.object(LG, "check", return_value=(True, "pass", "Fixture")),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
            patch.object(TC, "load_params", return_value={"dispatch": {"stop_on_coin": True}}),
            patch.object(GUI, "save_choices"),
        ]
        for item in self.patches:
            item.start()
        self.window = GUI.MainWindow()
        self.window._apply_saved_account(ACCOUNT)
        self.bot = SimpleNamespace(role=dict(ROLE), cli=object(), close=Mock())
        self.events = []
        self.addCleanup(self.cleanup_window)

    def cleanup_window(self):
        for event in self.events:
            event.set()
        self.window.on_stop()
        for worker in [self.window.worker] + self.window._login_workers:
            if worker is not None:
                worker.wait(5500)
        self.app.processEvents()
        self.window._desktop.exit_requested = True
        self.window.close()
        self.window.deleteLater()
        self.app.processEvents()
        for item in reversed(self.patches):
            item.stop()
        self.folder.cleanup()

    def event(self):
        event = threading.Event()
        self.events.append(event)
        return event

    def spin(self, predicate):
        end = time.monotonic() + 5
        while not predicate() and time.monotonic() < end:
            self.app.processEvents()
            QtTest.QTest.qWait(1)
        self.assertTrue(predicate(), "Qt condition did not complete")
        self.app.processEvents()

    def test_manual_add_button_saves_only_when_clicked(self):
        rows = [copy.deepcopy(ACCOUNT)]
        with patch.object(AD, "load_accounts", side_effect=lambda: copy.deepcopy(rows)), \
                patch.object(AD, "_saved_revision", return_value=None), \
                patch.object(AD, "save_accounts", side_effect=lambda value: rows.__setitem__(slice(None), copy.deepcopy(value)) or True):
            self.window.ed_account.setText("temporary")
            self.window.ed_password.setText("fixture-secret")
            self.window.cb_channel.setCurrentIndex(self.window.cb_channel.findData("gjx"))
            self.assertEqual(len(rows), 1)
            self.window.btn_add_account.click()
            self.assertEqual(len(rows), 2)
            self.assertEqual(rows[1]["account"], "temporary")
            self.assertEqual(rows[1]["channel"], "gjx")
            self.assertEqual(self.window.cb_known.currentData(), "temporary")

    def connect_fixture(self):
        self.window.bot = self.bot
        self.window._connected_account = ("fixture", "h365")

    def outcome(self, ok=True, failed=False):
        return TaskResult(ok, 1, "Fixture daily result", [
            {"key": "mail", "name": "郵件", "ok": not failed, "done": 1, "detail": "Fixture mail"},
            {"finalization": {"chests": [25, 50, 75, 100], "errors": [],
                              "pending": [{"name": "快速作戰"}]}}])

    def wait_daily(self):
        worker = self.window.worker
        self.assertTrue(worker.wait(5000))
        self.spin(lambda: self.window._worker_mode is None)

    def test_home_daily_is_visible_uses_short_profile_and_keeps_manual_choices(self):
        self.connect_fixture()
        self.window.show()
        self.window.main_tabs.setCurrentIndex(0)
        self.app.processEvents()
        self.assertTrue(self.window.btn_daily.isVisibleTo(self.window))
        before = self.window.checked_keys()
        original_params = copy.deepcopy(self.window.params)
        result = self.outcome()
        with patch.object(DR, "run_daily_flow", return_value=result) as run:
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.kwargs["keys"], list(DR.SIMPLE_DAILY_FLOW))
        self.assertTrue(run.call_args.kwargs["params"]["endless2"]["daily_only"])
        self.assertEqual(run.call_args.kwargs["params"]["arena"]["max_buy"], 0)
        self.assertEqual(run.call_args.kwargs["params"]["fastcombat"]["max_buy_gold"], 0)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertEqual(self.window.params, original_params)
        GUI.save_choices.assert_not_called()
        self.assertIs(self.window._last_daily_result, result)
        self.assertIn("4/4", self.window.lb_daily.text())

    def test_public_profile_main_menu_opens_modal_only_for_connected_account(self):
        self.connect_fixture()
        dialog = Mock()
        with patch("public_profile_ui.PublicProfileDialog", return_value=dialog) as factory:
            self.window.on_public_profile()
        factory.assert_called_once_with(self.window)
        dialog.exec_.assert_called_once()
        dialog.deleteLater.assert_called_once()
        self.window._connected_account = ("another", "h365")
        with patch("public_profile_ui.PublicProfileDialog") as factory, \
                patch.object(QtWidgets.QMessageBox, "information"):
            self.window.on_public_profile()
        factory.assert_not_called()

    def test_equipment_main_entry_requires_fresh_cloud_authorization_each_time(self):
        self.connect_fixture()
        self.window._enable_advanced_mode()
        with patch("stargod_access_ui.authorize", return_value=False) as authorize, \
                patch("stargod_equipment_ui.StarGodEquipmentDialog") as factory:
            self.window.on_stargod_equipment()
        authorize.assert_called_once_with(self.window)
        factory.assert_not_called()
        with patch("stargod_access_ui.authorize", return_value=True) as authorize, \
                patch("stargod_equipment_ui.StarGodEquipmentDialog") as factory:
            self.window.on_stargod_equipment()
            self.window.on_stargod_equipment()
        self.assertEqual(authorize.call_count, 2)
        self.assertEqual(factory.call_count, 2)

    def test_worker_progress_updates_real_main_controls_and_frontend_statistics(self):
        self.connect_fixture()
        def run(bot, **options):
            for key in options["keys"]:
                options["on_progress"]({"key": key, "state": "running", "detail": key})
                options["on_progress"]({"key": key, "state": "skip" if key == "date" else "ok",
                                        "detail": "Fixture confirmed"})
            return self.outcome()
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertEqual(self.window.daily_progress.maximum(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        self.assertEqual(self.window.daily_progress.value(), len(DR.SIMPLE_DAILY_FLOW) + 1)
        names = [self.window.tb_stats.item(row, 0).text()
                 for row in range(self.window.tb_stats.rowCount())]
        self.assertIn("酒店約會", names)
        self.assertNotIn("date", names)
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertFalse(self.window.btn_daily_stop.isEnabled())

    def test_finished_flow_with_pending_objective_is_not_a_green_all_complete_claim(self):
        self.connect_fixture()
        result = self.outcome()
        result.replies[-1]["finalization"]["pending"] = [
            {"id": 90007, "name": "快速作戰", "finish": 0,
             "progress": [{"value": 1, "target": 5}]}]
        def run(bot, **options):
            options["on_progress"]({"key": "fastcombat", "state": "ok", "detail": "次数已用完"})
            return result
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertEqual(self.window.daily_progress.property("outcome"), "pending")
        self.assertEqual(self.window.daily_progress.format(), "流程 %v / %m")
        self.assertIn("流程结束", self.window.lb_daily.text())
        self.assertIn("待办 1", self.window.lb_daily.text())
        self.assertIn("快速作戰", self.window.lb_daily.toolTip())
        row = next(i for i in range(self.window.tb_stats.rowCount())
                   if self.window.tb_stats.item(i, 0).text() == "快速作戰")
        self.assertEqual(self.window.tb_stats.item(row, 1).text(), "待办 1/5")
        self.assertIn("次数已用完", self.window.tb_stats.item(row, 1).toolTip())
        self.assertIs(self.window._last_daily_result, result)
        self.assertTrue(result.ok)

    def test_complete_outcome_requires_no_pending_and_all_four_confirmed_chests(self):
        self.connect_fixture()
        for chests, expected in (([25, 50], "pending"), ([25, 50, 75, 100], "complete")):
            result = self.outcome()
            result.replies[-1]["finalization"].update(pending=[], chests=chests)
            with patch.object(DR, "run_daily_flow", return_value=result):
                self.window.btn_daily.click()
                self.wait_daily()
            self.assertEqual(self.window.daily_progress.property("outcome"), expected)

    def test_failed_or_unconfirmed_tail_is_error_even_with_four_chests_and_no_failed_rows(self):
        self.connect_fixture()
        result = self.outcome(ok=False)
        result.replies[-1]["finalization"]["pending"] = []
        with patch.object(DR, "run_daily_flow", return_value=result):
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertEqual(self.window.daily_progress.property("outcome"), "error")
        self.assertIn("部分流程未确认", self.window.lb_daily.text())

    def test_stopped_outcome_retains_true_progress_and_start_failure_is_not_running(self):
        self.connect_fixture()
        with patch.object(self.window, "_start_worker", return_value=False):
            self.window.btn_daily.click()
        self.assertEqual(self.window.daily_progress.property("outcome"), "error")
        self.assertIn("未启动", self.window.lb_daily.text())
        entered, release = self.event(), self.event()
        def run(bot, **options):
            entered.set()
            release.wait(3)
            return self.outcome()
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.window.btn_daily.click()
            self.spin(entered.is_set)
            self.assertEqual(self.window.daily_progress.property("outcome"), "running")
            self.window.btn_daily_stop.click()
            release.set()
            self.wait_daily()
        self.assertEqual(self.window.daily_progress.property("outcome"), "stopped")
        self.assertIn("已停止", self.window.lb_daily.text())
        self.assertLess(self.window.daily_progress.value(), self.window.daily_progress.maximum())

    def test_diamond_checkbox_is_explicit_and_profile_is_not_saved(self):
        self.connect_fixture()
        self.window.chk_dispatch_diamonds.setChecked(True)
        with patch.object(DR, "run_daily_flow", return_value=self.outcome()) as run:
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertFalse(run.call_args.kwargs["params"]["dispatch"]["stop_on_coin"])
        self.assertEqual(run.call_args.kwargs["params"]["dispatch"]["refresh_max"], 1000)
        self.assertTrue(self.window.params["dispatch"]["stop_on_coin"])
        GUI.save_choices.assert_not_called()

    def test_done_signal_cannot_unlock_controls_until_thread_actually_finishes(self):
        self.connect_fixture()
        release = self.event()
        emitted = self.event()
        result = self.outcome()
        def run(worker):
            worker.done.emit({"actchain": result})
            emitted.set()
            release.wait(5)
        with patch.object(GB.GuiDailyWorker, "run", run):
            self.window.btn_daily.click()
            self.spin(emitted.is_set)
            self.spin(lambda: self.window._pending_worker_results is not None)
            self.assertTrue(self.window.worker.isRunning())
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(self.window.btn_connect.isEnabled())
            self.assertTrue(self.window.btn_daily_stop.isEnabled())
            self.assertIsNone(self.window._last_daily_result)
            release.set()
            self.wait_daily()
        self.assertIs(self.window._last_daily_result, result)

    def test_busy_blocks_other_actions_and_scheduled_selection_changes(self):
        self.connect_fixture()
        release, entered = self.event(), self.event()
        before = self.window.checked_keys()
        def run(bot, **options):
            entered.set()
            release.wait(5)
            return self.outcome()
        with patch.object(DR, "run_daily_flow", side_effect=run) as flow, \
                patch.object(GUI, "LoginWorker") as login:
            self.window.btn_daily.click()
            self.spin(entered.is_set)
            for action in (self.window.on_simple_daily, self.window.on_start, self.window.on_login,
                           self.window.on_connect, self.window.on_refresh, self.window.on_multi_start,
                           self.window.on_game_panels, self.window.on_content, self.window.on_accounts,
                           self.window.on_task_config, self.window.on_read_device):
                action()
            self.window._dash_formation("save")
            self.window._on_schedule_due({"tasks": ["sign"]})
            self.assertEqual(self.window.checked_keys(), before)
            self.assertEqual(flow.call_count, 1)
            login.assert_not_called()
            self.assertFalse(self.window.ed_account.isEnabled())
            self.assertFalse(self.window.cb_known.isEnabled())
            self.assertFalse(self.window.cb_channel.isEnabled())
            release.set()
            self.wait_daily()

    def test_home_stop_reaches_daily_and_does_not_show_complete_progress(self):
        self.connect_fixture()
        release, entered = self.event(), self.event()
        def run(bot, **options):
            entered.set()
            release.wait(5)
            self.assertTrue(options["stop"]())
            return TaskResult(False, 0, "Stopped")
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.window.btn_daily.click()
            self.spin(entered.is_set)
            self.window.btn_daily_stop.click()
            self.assertFalse(self.window.btn_daily.isEnabled())
            release.set()
            self.wait_daily()
        self.assertFalse(self.window._last_daily_result.ok)
        self.assertIn("停止", self.window.lb_daily.text())
        self.assertLess(self.window.daily_progress.value(), self.window.daily_progress.maximum())
        self.assertTrue(all(event["state"] == "pending" for event in self.window.worker.task_states.values()))

    def test_exception_is_a_failed_result_and_controls_are_restored(self):
        self.connect_fixture()
        with patch.object(DR, "run_daily_flow", side_effect=RuntimeError("Fixture error")):
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertFalse(self.window._last_daily_result.ok)
        self.assertIn("未完成", self.window.lb_daily.text())
        self.assertTrue(self.window.btn_daily.isEnabled())

    def test_four_chests_do_not_hide_failed_task_warning(self):
        self.connect_fixture()
        with patch.object(DR, "run_daily_flow", return_value=self.outcome(ok=False, failed=True)):
            self.window.btn_daily.click()
            self.wait_daily()
        self.assertIn("4/4", self.window.lb_daily.text())
        self.assertIn("待检查 1", self.window.lb_daily.text())
        self.assertFalse(self.window._last_daily_result.ok)
        self.assertIn("待办 1", self.window.lb_daily.text())

    def test_post_daily_resource_refresh_uses_latest_cache_without_new_asset_request(self):
        from nvshen_bot import Codec
        import json
        from pathlib import Path
        codec = Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        schema = codec.recv["10302"]
        latest = codec.decode(10302, codec.enc_fields(schema, {
            "lev": 100, "coin": 500, "gold": 70, "activity": 120}))
        client = SimpleNamespace(
            frames=[(10302, latest)], codec=codec, sock=object(), send=Mock())
        self.bot.cli = client
        self.connect_fixture()
        with patch.object(DR, "run_daily_flow", return_value=self.outcome()):
            self.window.btn_daily.click()
            self.wait_daily()
        client.send.assert_not_called()
        amounts = {self.window.tbl_res.item(row, 0).text(): self.window.tbl_res.item(row, 1).text()
                   for row in range(self.window.tbl_res.rowCount())}
        self.assertEqual(amounts["金幣"], "500")
        self.assertIn("FixtureMain", self.window.lb_role.text())

    def test_batch_failure_clears_old_roles_and_finished_batch_does_not_auto_run_again(self):
        self.connect_fixture()
        old = SimpleNamespace(_pending_cli=SimpleNamespace(close=Mock()))
        self.window.login_obj = old
        self.window.roles = [dict(ROLE)]
        self.window._batch_queue = [dict(ACCOUNT, account="next")]
        self.window._batch_done = []
        with patch.object(self.window, "_launch_login_worker") as launch:
            self.window._next_batch()
        launch.assert_called_once()
        self.assertIsNone(self.window.bot)
        self.assertIsNone(self.window.login_obj)
        self.assertEqual(self.window.roles, [])
        self.assertIsNone(self.window._connected_account)
        self.assertFalse(self.window.btn_connect.isEnabled())
        old._pending_cli.close.assert_called_once()
        self.window._batch_keys = ["mail"]
        self.window._pending_batch_run = True
        self.window._next_batch()
        self.assertIsNone(self.window._batch_queue)
        self.assertIsNone(self.window._batch_keys)
        self.assertFalse(self.window._pending_batch_run)

    def test_selected_account_cannot_silently_run_the_old_connected_account(self):
        self.connect_fixture()
        self.window.ed_account.setText("different")
        with patch.object(DR, "run_daily_flow") as run:
            self.window.btn_daily.click()
        run.assert_not_called()
        self.assertIsNone(self.window.worker)
        self.assertIn("登录账号", self.window.lb_daily.text())

    def test_regular_selected_worker_still_uses_original_keys_and_waits_for_finish(self):
        import task_runner as TR
        self.connect_fixture()
        self.window._check_only(["mail"])
        expected = TaskResult(True, 1, "Fixture selected task")
        with patch.object(self.window, "_confirm_spend", return_value=True), \
                patch.object(TR.Runner, "run_task", return_value=expected) as run:
            self.window.btn_start.click()
            self.wait_daily()
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0].key, "mail")
        self.assertIsNone(self.window._last_daily_result)
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertEqual(self.window.checked_keys(), ["mail"])
        self.assertEqual(self.window.tb_stats.item(0, 0).text(), "郵件")
        GUI.save_choices.assert_called()

    def test_cancel_between_roles_signal_and_worker_exit_discards_stale_session(self):
        release, emitted = self.event(), self.event()
        pending = SimpleNamespace(close=Mock())
        login_obj = SimpleNamespace(_pending_cli=pending)
        def run(worker):
            worker.roles_ready.emit([dict(ROLE)], {"username": "fixture", "user_id": "fixture"}, login_obj)
            emitted.set()
            release.wait(5)
        stages = QtTest.QSignalSpy(self.window.login_stage_finished)
        with patch.object(GUI.LoginWorker, "run", run):
            self.window.btn_login.click()
            self.spin(emitted.is_set)
            self.spin(lambda: self.window.login_obj is login_obj)
            self.window.btn_daily_stop.click()
            release.set()
            self.spin(lambda: len(stages) == 1)
        self.assertEqual(list(stages[0]), ["login", False])
        self.assertIsNone(self.window.login_obj)
        self.assertEqual(self.window.roles, [])
        self.assertFalse(self.window.btn_connect.isEnabled())
        pending.close.assert_called()

    def test_busy_child_panel_blocks_daily_and_idle_child_is_disabled_then_restored(self):
        self.connect_fixture()
        child = QtWidgets.QWidget()
        child._daily_busy = True
        self.window._panel_win = QtWidgets.QWidget()
        self.window._panel_win.panels = [("Daily", child)]
        self.addCleanup(child.deleteLater)
        self.addCleanup(self.window._panel_win.deleteLater)
        with patch.object(DR, "run_daily_flow") as run:
            self.window.btn_daily.click()
            run.assert_not_called()
        child._daily_busy = False
        release, entered = self.event(), self.event()
        def execute(bot, **options):
            entered.set()
            release.wait(5)
            return self.outcome()
        with patch.object(DR, "run_daily_flow", side_effect=execute):
            self.window.btn_daily.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window._panel_win.isEnabled())
            release.set()
            self.wait_daily()
        self.assertTrue(self.window._panel_win.isEnabled())

    def test_close_waits_for_daily_without_termination_or_new_finalization(self):
        self.connect_fixture()
        release, entered = self.event(), self.event()
        self.window.show()
        def run(bot, **options):
            entered.set()
            release.wait(5)
            return TaskResult(False, 0, "Stopped")
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.window.btn_daily.click()
            self.spin(entered.is_set)
            with patch.object(self.window.worker, "terminate") as terminate:
                self.assertFalse(self.window.close())
                self.assertTrue(self.window.worker.isRunning())
                self.assertTrue(self.window.isVisible())
                release.set()
                self.wait_daily()
                self.spin(lambda: not self.window.isVisible())
                terminate.assert_not_called()
        self.bot.close.assert_called_once()

    def fixture_login(self, roles=None, block_fetch=None):
        roles = copy.deepcopy([ROLE] if roles is None else roles)
        fixture = self
        made = []
        def create(account, password, log, channel):
            pending = SimpleNamespace(close=Mock())
            def fetch(*servers):
                if block_fetch is not None:
                    block_fetch.wait(5)
                return roles
            obj = SimpleNamespace(
                ch=SimpleNamespace(name_cn="Fixture", id=channel, package="fixture"),
                _pending_cli=pending, servers={}, uid="fixture", code="fixture",
                salt="fixture", web="fixture", fetch_roles=Mock(side_effect=fetch),
                connect=Mock(return_value=fixture.bot))
            made.append(obj)
            return obj
        return patch.object(OL, "OfflineLogin", side_effect=create), made

    def test_actual_main_login_and_connect_buttons_bind_main_and_release_after_finished(self):
        context, made = self.fixture_login()
        stages = QtTest.QSignalSpy(self.window.login_stage_finished)
        with context:
            self.window.btn_login.click()
            self.spin(lambda: len(stages) == 1)
            self.assertEqual(list(stages[0]), ["login", True])
            made[0].fetch_roles.assert_called_once_with("fixture")
            self.assertTrue(self.window.btn_connect.isEnabled())
            self.window.btn_connect.click()
            self.spin(lambda: len(stages) == 2)
        self.assertEqual(list(stages[1]), ["connect", True])
        self.assertIs(self.window.bot, self.bot)
        self.assertEqual(self.window._connected_account, ("fixture", "h365"))
        self.assertFalse(self.window._operation_active())

    def test_cancelled_or_missing_main_never_connects_or_keeps_old_bot(self):
        gate = self.event()
        context, made = self.fixture_login(block_fetch=gate)
        stages = QtTest.QSignalSpy(self.window.login_stage_finished)
        with context:
            self.window.btn_login.click()
            self.spin(lambda: bool(made))
            self.assertFalse(self.window.ed_account.isEnabled())
            self.window.btn_daily_stop.click()
            gate.set()
            self.spin(lambda: len(stages) == 1)
        self.assertEqual(list(stages[0]), ["login", False])
        made[0].connect.assert_not_called()
        made[0]._pending_cli.close.assert_called()
        self.assertIsNone(self.window.bot)
        context, made = self.fixture_login(roles=[dict(ROLE, rid=99)])
        with context:
            self.window.btn_login.click()
            self.spin(lambda: len(stages) == 2)
        self.assertEqual(list(stages[1]), ["login", False])
        made[0].connect.assert_not_called()
        self.assertIsNone(self.window.bot)


if __name__ == "__main__":
    unittest.main()
