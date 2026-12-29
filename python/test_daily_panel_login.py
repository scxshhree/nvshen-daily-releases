"""Real Qt login-button lifecycle with local-only OfflineLogin fixtures."""

import copy
import os
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets

import daily_runtime as DR
import gui_bridge as GB
import offline_login3 as OL
import panel_daily_dungeon as PD
from task_registry import TaskResult


class DailyPanelLoginTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.main_thread = threading.get_ident()
        self.roles = [{"rid": 42, "name": "FixtureMain", "srv_id": "fixture", "lev": 100}]
        self.binding = {key: self.roles[0][key] for key in ("rid", "name", "srv_id")}
        self.account = {"account": "private-account", "password": "private-password",
                        "channel": "h365", "primary_role": self.binding}
        self.fetch_calls, self.connect_calls, self.login_objects = [], [], []
        self.fetch_gate = threading.Event()
        self.fetch_gate.set()
        self.connect_gate = threading.Event()
        self.connect_gate.set()
        self.fetch_entered, self.connect_entered = threading.Event(), threading.Event()
        self.fetch_error, self.connect_error = None, None
        self.bot = SimpleNamespace(
            role=self.roles[0], cli=SimpleNamespace(sock=SimpleNamespace(fileno=lambda: 42)),
            close=Mock())
        fixture = self

        class Login:
            def __init__(self, account, password, log, channel):
                self.account, self.password, self.log = account, password, log
                self.ch = SimpleNamespace(name_cn="FixtureChannel", id=channel, package="fixture")
                self._pending_cli = SimpleNamespace(close=Mock())
                self.uid, self.code, self.salt, self.web = "fixture", "fixture", "fixture", "fixture"
                self.servers = {"fixture": {"ip": "127.0.0.1", "port": 1, "name": "Fixture"}}
                fixture.login_objects.append(self)

            def fetch_roles(self, *args):
                fixture.fetch_calls.append((threading.get_ident(), args))
                fixture.fetch_entered.set()
                if not fixture.fetch_gate.wait(5):
                    raise RuntimeError("Fixture fetch timed out")
                if fixture.fetch_error is not None:
                    raise fixture.fetch_error
                self.log(self.account + " " + self.password)
                return copy.deepcopy(fixture.roles)

            def connect(self, role):
                fixture.connect_calls.append((threading.get_ident(), role))
                fixture.connect_entered.set()
                if not fixture.connect_gate.wait(5):
                    raise RuntimeError("Fixture connect timed out")
                if fixture.connect_error is not None:
                    raise fixture.connect_error
                if fixture.bot is not None:
                    fixture.bot.ol = self
                return fixture.bot

        self.login_patch = patch.object(OL, "OfflineLogin", Login)
        self.login_patch.start()
        with patch.object(PD.DailyDungeonPanel, "_load_accounts"):
            self.panel = PD.DailyDungeonPanel()
        self.panel.cb_acc.addItem("FixtureMain", self.account)
        self.addCleanup(self.cleanup_panel)

    def cleanup_panel(self):
        self.fetch_gate.set()
        self.connect_gate.set()
        self.panel.stop()
        for worker in self.panel._login_workers:
            worker.wait(5500)
        self.app.processEvents()
        self.panel.close()
        self.panel.deleteLater()
        self.app.processEvents()
        self.login_patch.stop()

    def spin(self, predicate):
        deadline = time.monotonic() + 5
        while not predicate() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(1)
        self.assertTrue(predicate(), "Qt condition did not complete")
        self.app.processEvents()

    def login(self):
        self.panel.btn_login.click()
        self.spin(lambda: not self.panel._login_busy)

    def test_saved_selection_fills_password_and_clears_it_for_an_empty_account(self):
        self.assertEqual(self.panel.ed_pwd.text(), "private-password")
        self.panel.cb_acc.addItem("Other", {"account": "another", "password": "", "channel": "gjx"})
        self.panel.cb_acc.setCurrentIndex(1)
        self.assertEqual(self.panel.ed_pwd.text(), "")
        self.panel.cb_acc.setCurrentIndex(0)
        self.assertEqual(self.panel.ed_pwd.text(), "private-password")

    def test_edited_account_does_not_reuse_saved_password_channel_or_binding(self):
        self.panel.cb_acc.setEditText("manual-account")
        self.panel._on_account_edited("manual-account")
        self.assertIsNone(self.panel._selected_account_data())
        self.assertEqual(self.panel.ed_pwd.text(), "")
        self.panel.ed_pwd.setText("manual-password")
        self.login()
        self.assertEqual(self.login_objects[0].account, "manual-account")
        self.assertEqual(self.login_objects[0].password, "manual-password")
        self.assertEqual(self.login_objects[0].ch.id, "gjx")
        self.assertEqual(self.fetch_calls[0][1], ())

    def test_login_button_uses_real_threads_bound_server_and_exact_role(self):
        ready = QtTest.QSignalSpy(self.panel.login_ready)
        self.login()
        self.assertEqual(self.fetch_calls[0][1], ("fixture",))
        self.assertEqual({key: self.connect_calls[0][1][key] for key in self.roles[0]}, self.roles[0])
        self.assertNotEqual(self.fetch_calls[0][0], self.main_thread)
        self.assertNotEqual(self.connect_calls[0][0], self.main_thread)
        self.assertEqual(self.login_objects[0].ch.id, "h365")
        self.assertEqual(len(ready), 1)
        self.assertIs(ready[0][0], self.bot)
        self.assertIs(self.panel._get_bot(), self.bot)
        self.assertFalse(any(worker.isRunning() for worker in self.panel._login_workers))
        self.assertTrue(self.panel.btn_daily.isEnabled())
        self.assertFalse(self.panel.btn_stop.isEnabled())
        self.assertIn("FixtureMain", self.panel.lb_state.text())
        self.assertNotIn("private-account", self.panel.txt.toPlainText())
        self.assertNotIn("private-password", self.panel.txt.toPlainText())

    def test_bound_main_missing_never_falls_back_to_an_alt(self):
        self.roles = [{"rid": 7, "name": "FixtureAlt", "srv_id": "other", "lev": 19}]
        failed = QtTest.QSignalSpy(self.panel.login_failed)
        self.login()
        self.assertEqual(self.connect_calls, [])
        self.assertEqual(len(failed), 1)
        self.assertIsNone(self.panel._get_bot())
        self.login_objects[0]._pending_cli.close.assert_called()
        self.assertTrue(self.panel.btn_login.isEnabled())

    def test_higher_role_than_binding_is_not_silently_selected(self):
        self.roles.append({"rid": 99, "name": "UnexpectedMain", "srv_id": "other", "lev": 200})
        self.login()
        self.assertEqual(self.connect_calls, [])
        self.assertIsNone(self.panel._get_bot())

    def test_fetch_failure_closes_pending_restores_controls_and_redacts_credentials(self):
        self.panel.ed_search.setEnabled(False)
        self.fetch_error = RuntimeError("private-account private-password")
        self.login()
        self.login_objects[0]._pending_cli.close.assert_called()
        self.assertTrue(self.panel.btn_login.isEnabled())
        self.assertFalse(self.panel.ed_search.isEnabled())
        self.assertEqual(self.connect_calls, [])
        self.assertNotIn("private-password", self.panel.lb_state.text())
        self.assertNotIn("private-password", self.panel.txt.toPlainText())

    def test_login_locks_actions_rejects_reentry_and_keeps_qt_event_loop_responsive(self):
        self.fetch_gate.clear()
        with patch.object(DR, "run_daily_flow") as run:
            self.panel.btn_login.click()
            self.spin(self.fetch_entered.is_set)
            ticked = []
            QtCore.QTimer.singleShot(0, lambda: ticked.append(True))
            self.spin(lambda: bool(ticked))
            self.assertFalse(self.panel.cb_acc.isEnabled())
            self.assertFalse(self.panel.btn_daily.isEnabled())
            self.assertTrue(all(not card.btn_run.isEnabled() for card in self.panel._cards.values()))
            self.assertIsNone(self.panel._get_bot())
            self.panel._on_login()
            self.panel._on_one_click_daily()
            self.panel._on_one_click_plus()
            self.panel._on_click_ladder()
            self.panel._on_gem_assassinate()
            self.panel._on_run_all()
            self.panel._on_run_selected()
            self.panel.run_one("sign")
            self.assertEqual(len(self.fetch_calls), 1)
            run.assert_not_called()
            self.fetch_gate.set()
            self.spin(lambda: not self.panel._login_busy)

    def test_stop_during_fetch_never_starts_connect(self):
        self.fetch_gate.clear()
        self.panel.btn_login.click()
        self.spin(self.fetch_entered.is_set)
        self.panel.btn_stop.click()
        self.assertTrue(self.panel._login_busy)
        self.fetch_gate.set()
        self.spin(lambda: not self.panel._login_busy)
        self.assertEqual(self.connect_calls, [])
        self.assertIsNone(self.panel._get_bot())
        self.login_objects[0]._pending_cli.close.assert_called()
        self.assertTrue(self.panel.btn_login.isEnabled())

    def test_stop_during_connect_closes_returned_bot_without_emitting_ready(self):
        self.connect_gate.clear()
        ready = QtTest.QSignalSpy(self.panel.login_ready)
        self.panel.btn_login.click()
        self.spin(self.connect_entered.is_set)
        self.panel.btn_stop.click()
        self.connect_gate.set()
        self.spin(lambda: not self.panel._login_busy)
        self.assertEqual(len(ready), 0)
        self.assertIsNone(self.panel._get_bot())
        self.bot.close.assert_called()

    def test_connect_failure_does_not_fall_back_to_the_parent_old_account(self):
        old = SimpleNamespace(close=Mock())
        self.panel.bot_getter = lambda: old
        self.connect_error = RuntimeError("Fixture connect failed")
        self.login()
        self.assertIsNone(self.panel._get_bot())
        old.close.assert_not_called()
        self.login_objects[0]._pending_cli.close.assert_called()
        self.assertTrue(self.panel.btn_daily.isEnabled())

    def test_connect_returning_none_closes_its_pending_session(self):
        self.bot = None
        self.login()
        self.assertIsNone(self.panel._get_bot())
        self.login_objects[0]._pending_cli.close.assert_called()
        self.assertTrue(self.panel.btn_login.isEnabled())

    def test_close_during_daily_waits_for_the_actual_worker_without_termination(self):
        release = threading.Event()
        entered = threading.Event()
        self.addCleanup(release.set)
        self.panel._bot = self.bot
        self.panel.show()
        def run(bot, **options):
            entered.set()
            if not release.wait(5):
                raise RuntimeError("Fixture daily timed out")
            return TaskResult(False, 0, "Stopped" if options["stop"]() else "Not stopped")
        with patch.object(DR, "run_daily_flow", side_effect=run):
            self.panel.btn_daily.click()
            self.spin(entered.is_set)
            worker = self.panel._worker
            with patch.object(worker, "terminate") as terminate:
                try:
                    self.assertFalse(self.panel.close())
                    self.assertTrue(self.panel.isVisible())
                    self.assertTrue(worker.isRunning())
                    release.set()
                    self.spin(lambda: not self.panel._daily_busy)
                    self.spin(lambda: not self.panel.isVisible())
                    self.assertTrue(worker.wait(1000))
                    terminate.assert_not_called()
                finally:
                    release.set()
                    worker.wait(5500)

    def test_same_account_relogin_reuses_owned_bot_and_close_only_releases_owned(self):
        borrowed = SimpleNamespace(close=Mock())
        self.panel._bot = borrowed
        self.login()
        borrowed.close.assert_not_called()
        first = self.bot
        self.login()
        first.close.assert_not_called()
        self.assertEqual(len(self.connect_calls), 1)
        self.assertIs(self.panel._get_bot(), first)
        self.panel.close()
        first.close.assert_called_once()

    def test_different_account_relogin_closes_previous_owned_bot(self):
        self.login()
        first = self.bot
        self.bot = SimpleNamespace(role=self.roles[0], cli=object(), close=Mock())
        other = dict(self.account, account="other-account",
                     primary_role=dict(self.binding, rid=77, name="OtherMain"))
        self.roles = [dict(other["primary_role"], lev=100)]
        self.bot.role = self.roles[0]
        self.panel.cb_acc.addItem("OtherMain", other)
        self.panel.cb_acc.setCurrentIndex(1)
        self.login()
        first.close.assert_called_once()
        self.assertEqual(len(self.connect_calls), 2)
        self.assertIs(self.panel._get_bot(), self.bot)

    def test_close_during_login_waits_cooperatively_instead_of_destroying_a_thread(self):
        self.fetch_gate.clear()
        self.panel.show()
        self.panel.btn_login.click()
        self.spin(self.fetch_entered.is_set)
        self.assertFalse(self.panel.close())
        self.assertTrue(self.panel.isVisible())
        self.assertTrue(self.panel._login_busy)
        self.fetch_gate.set()
        self.spin(lambda: not self.panel._login_busy)
        self.spin(lambda: not self.panel.isVisible())
        self.assertEqual(self.connect_calls, [])
        self.assertFalse(any(worker.isRunning() for worker in self.panel._login_workers))


if __name__ == "__main__":
    unittest.main()
