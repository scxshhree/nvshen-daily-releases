"""A confirmation dialog owns the Main lifecycle and cannot authorize stale work."""

from copy import deepcopy
import os
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtWidgets
import nvshen_gui as GUI
import account_dialog as AD
import multi_instance as MI
import spend_guard as SG
import test_main_daily_entry as Main


class SpendConfirmationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        Main.MainDailyTests.setUpClass()
        cls.app = Main.MainDailyTests.app

    def setUp(self):
        self.fixture = Main.MainDailyTests()
        self.fixture.setUp()
        self.addCleanup(self.fixture.doCleanups)
        self.window = self.fixture.window
        self.audit = patch.object(SG, "audit", return_value=[("helper", 20, "fixture")])
        self.audit.start()
        self.addCleanup(self.audit.stop)

    def test_confirmation_is_busy_and_restores_previously_disabled_controls(self):
        self.window.btn_cfg.setEnabled(False)
        observed = []
        def question(*_):
            observed.append((self.window._operation_active(), self.window.btn_accounts.isEnabled()))
            return QtWidgets.QMessageBox.No
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
            self.assertFalse(self.window._confirm_spend(["helper"]))
        self.assertEqual(observed, [(True, False)])
        self.assertFalse(self.window._operation_active())
        self.assertTrue(self.window.btn_accounts.isEnabled())
        self.assertFalse(self.window.btn_cfg.isEnabled())

    def test_programmatic_login_cannot_replace_the_session_while_confirming(self):
        self.fixture.connect_fixture()
        with patch.object(self.window, "_launch_login_worker") as start:
            def question(*_):
                self.window.on_login()
                return QtWidgets.QMessageBox.No
            with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
                self.assertFalse(self.window._confirm_spend(["helper"]))
        start.assert_not_called()
        self.assertIs(self.window.bot, self.fixture.bot)
        self.fixture.bot.close.assert_not_called()

    def test_due_schedule_is_not_dispatched_through_the_confirmation_event_loop(self):
        self.fixture.connect_fixture()
        self.fixture.bot.cli = SimpleNamespace(sock=SimpleNamespace(fileno=lambda: 7))
        observed = []
        with patch.object(SG, "audit", side_effect=lambda keys, params:
                          [("helper", 20, "fixture")] if keys == ["helper"] else []), \
                patch.object(self.window, "_start_worker", return_value=True) as start:
            def question(*_):
                observed.append(self.window._on_schedule_due(
                    {"tasks": ["mail"], "accounts": [], "name": "Fixture"}, "fixture"))
                return QtWidgets.QMessageBox.No
            with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
                self.assertFalse(self.window._confirm_spend(["helper"]))
        self.assertEqual(observed, [False])
        start.assert_not_called()

    def test_nested_spend_request_is_denied_without_a_second_prompt(self):
        nested = []
        def question(*_):
            if not nested:
                nested.append("entering")
                nested.append(self.window._confirm_spend(["helper"]))
            return QtWidgets.QMessageBox.No
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question) as prompt:
            self.assertFalse(self.window._confirm_spend(["helper"]))
        self.assertEqual(nested, ["entering", False])
        self.assertEqual(prompt.call_count, 1)

    def test_stop_during_confirmation_cannot_be_overridden_by_a_later_yes(self):
        def question(*_):
            self.window.on_stop()
            return QtWidgets.QMessageBox.Yes
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
            self.assertFalse(self.window._confirm_spend(["helper"]))
        self.assertFalse(self.window._operation_active())

    def test_account_channel_or_settings_change_invalidates_the_old_estimate(self):
        for kind in ("account", "channel", "settings", "formation", "selection"):
            with self.subTest(kind=kind):
                before = (self.window.ed_account.text(), self.window.cb_channel.currentIndex(),
                          deepcopy(self.window.params), self.window.formation_no,
                          self.window.checked_keys())
                def question(*_):
                    if kind == "account":
                        self.window.ed_account.setText("fixture-other")
                    elif kind == "channel":
                        self.window.cb_channel.setCurrentIndex(
                            (before[1] + 1) % self.window.cb_channel.count())
                    elif kind == "settings":
                        self.window.params["fixture"] = {"cost": 999}
                    elif kind == "formation":
                        self.window.formation_no += 1
                    else:
                        self.window._check_only(["resources"])
                    return QtWidgets.QMessageBox.Yes
                with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
                    allowed = self.window._confirm_spend(["helper"])
                self.window.ed_account.setText(before[0])
                self.window.cb_channel.setCurrentIndex(before[1])
                self.window.params, self.window.formation_no = before[2:4]
                self.window._check_only(before[4])
                self.assertFalse(allowed)

    def test_prompt_exception_denies_and_releases_controls(self):
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=RuntimeError("fixture")):
            try:
                allowed = self.window._confirm_spend(["helper"])
            except RuntimeError:
                self.fail("A prompt exception escaped instead of denying execution")
            self.assertFalse(allowed)
        self.assertFalse(self.window._operation_active())
        self.assertTrue(self.window.btn_accounts.isEnabled())

    def test_unchanged_yes_authorizes_once_and_readonly_has_no_dialog(self):
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes) as prompt:
            self.assertTrue(self.window._confirm_spend(["helper"]))
        self.assertEqual(prompt.call_count, 1)
        self.assertFalse(self.window._operation_active())
        with patch.object(SG, "audit", return_value=[]), \
                patch.object(QtWidgets.QMessageBox, "question") as prompt:
            self.assertTrue(self.window._confirm_spend(["resources"]))
        prompt.assert_not_called()

    def test_changed_role_or_transport_cannot_reuse_the_previous_confirmation(self):
        self.fixture.connect_fixture()
        for kind in ("role", "transport"):
            with self.subTest(kind=kind):
                role, client = deepcopy(self.window.bot.role), self.window.bot.cli
                def question(*_):
                    if kind == "role":
                        self.window.bot.role["name"] = "Other"
                    else:
                        self.window.bot.cli = object()
                    return QtWidgets.QMessageBox.Yes
                with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
                    allowed = self.window._confirm_spend(["helper"])
                self.window.bot.role, self.window.bot.cli = role, client
                self.assertFalse(allowed)

    def test_changed_requested_keys_cannot_add_an_unconfirmed_task(self):
        keys = ["helper"]
        def question(*_):
            keys.append("recruit")
            return QtWidgets.QMessageBox.Yes
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question):
            self.assertFalse(self.window._confirm_spend(keys))

    def test_regular_start_does_not_save_choices_or_start_after_confirmation_stop(self):
        def question(*_):
            self.window.on_stop()
            return QtWidgets.QMessageBox.Yes
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question), \
                patch.object(self.window, "_start_worker") as start:
            self.window.on_start()
        GUI.save_choices.assert_not_called()
        start.assert_not_called()

    def test_cancelled_multi_start_keeps_existing_session_and_never_constructs_worker(self):
        self.fixture.connect_fixture()
        observed = []
        def question(*_):
            observed.append(self.window._operation_active())
            return QtWidgets.QMessageBox.No
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=question), \
                patch.object(MI, "MultiWorker") as worker:
            self.window.on_multi_start()
        worker.assert_not_called()
        self.fixture.bot.close.assert_not_called()
        self.assertIs(self.window.bot, self.fixture.bot)
        self.assertEqual(observed, [True])

    def test_serial_start_does_not_queue_after_confirmation_stop(self):
        self.fixture.connect_fixture()
        dialog = SimpleNamespace(picked={"batch": [deepcopy(Main.ACCOUNT)]}, exec_=lambda: 1)
        def question(*_):
            self.window.on_stop()
            return QtWidgets.QMessageBox.Yes
        with patch.object(AD, "AccountDialog", return_value=dialog), \
                patch.object(QtWidgets.QMessageBox, "question", side_effect=question), \
                patch.object(self.window, "_next_batch") as next_batch:
            self.window.on_accounts()
        next_batch.assert_not_called()
        self.assertIsNone(getattr(self.window, "_batch_queue", None))
        self.fixture.bot.close.assert_not_called()

    @unittest.skipUnless(os.environ.get("QT_QPA_PLATFORM") == "windows",
                         "Native Windows message boxes require the Windows platform")
    def test_actual_modal_yes_and_no_release_the_lifecycle(self):
        observed = []
        for answer in (QtWidgets.QMessageBox.Yes, QtWidgets.QMessageBox.No):
            def respond():
                boxes = self.window.findChildren(QtWidgets.QMessageBox)
                self.assertEqual(len(boxes), 1)
                observed.append((self.window._operation_active(),
                                 self.window.btn_accounts.isEnabled()))
                boxes[0].button(answer).click()
            QtCore.QTimer.singleShot(0, respond)
            self.assertEqual(self.window._confirm_spend(["helper"]),
                             answer == QtWidgets.QMessageBox.Yes)
            self.app.processEvents()
        self.assertEqual(observed, [(True, False), (True, False)])
        self.assertFalse(self.window._operation_active())

    @unittest.skipUnless(os.environ.get("QT_QPA_PLATFORM") == "windows",
                         "Native Windows message boxes require the Windows platform")
    def test_main_close_cancels_the_actual_modal_without_waiting_for_user_input(self):
        self.window.show()
        observed = []
        fallback = QtCore.QTimer(self.window)
        fallback.setSingleShot(True)
        fallback.timeout.connect(lambda: [
            box.button(QtWidgets.QMessageBox.Yes).click()
            for box in self.window.findChildren(QtWidgets.QMessageBox)])
        def close():
            observed.append(self.window.close())
            # The old implementation needs this fallback to leave its nested loop.
            fallback.start(50)
        QtCore.QTimer.singleShot(0, close)
        self.assertFalse(self.window._confirm_spend(["helper"]))
        self.fixture.spin(lambda: not self.window.isVisible())
        self.assertEqual(observed, [False])
        self.assertFalse(self.window._operation_active())


if __name__ == "__main__":
    unittest.main()
