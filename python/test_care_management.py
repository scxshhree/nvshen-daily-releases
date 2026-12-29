"""Per-role plans, timestamped observations, read-only reconciliation and archives."""

from copy import deepcopy
from datetime import datetime, timedelta
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

import care_settings as CS
import care_observation as O
import care_reconcile as R
import daily_fixes as DF
import nvshen_bot as NB
import run_history as H
import unattended_runtime as U
from test_main_daily_entry import ACCOUNT
from test_dispatch_runtime import order


class ProfileTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.state = U.CareState(Path(self.temp.name) / "state.json")
        self.state.enable(True)
        self.addCleanup(self.state.close)
        self.now = datetime(2026, 10, 30, 12, tzinfo=U.TZ)
        self.settings = CS.defaults()
        self.other = deepcopy(ACCOUNT)
        self.other["account"] = "second"
        self.other["primary_role"]["rid"] += 1

    def profile(self, account, **sections):
        profile = {key: deepcopy(value) for key, value in self.settings.items() if key != "roles"}
        for key, values in sections.items():
            profile[key].update(values)
        self.settings["roles"][U.account_key(account)] = profile

    def test_role_specific_disabled_daily_leaves_other_role_enabled(self):
        self.profile(ACCOUNT, daily={"enabled": False}, gem={"enabled": False},
                     dispatch={"enabled": False}, exploration={"enabled": False})
        plan = self.state.plan([ACCOUNT, self.other], self.now, self.settings)
        self.assertEqual(plan["accounts"], [self.other])
        self.assertEqual(plan["kind"], "daily")

    def test_profiles_do_not_modify_global_and_preserve_special_rules(self):
        self.profile(ACCOUNT, gem={"target_name": "Target", "assassinate": True},
                     dispatch={"day_gold": 30})
        before = deepcopy(self.settings)
        selected = CS.for_account(self.settings, ACCOUNT)
        self.assertTrue(selected["gem"]["assassinate"])
        self.assertEqual(selected["dispatch"]["day_gold"], 30)
        self.assertEqual(self.settings, before)
        self.assertEqual(CS.for_account(self.settings, self.other)["dispatch"]["day_gold"], 600)

    def test_different_role_identity_does_not_inherit_profile_by_name(self):
        self.profile(ACCOUNT, daily={"enabled": False})
        self.assertTrue(CS.for_account(self.settings, self.other)["daily"]["enabled"])

    def test_duplicate_accounts_and_recursive_profiles_are_rejected(self):
        self.profile(ACCOUNT)
        with self.assertRaises(ValueError):
            self.state.plan([ACCOUNT, ACCOUNT], self.now, self.settings)
        self.settings["roles"][U.account_key(ACCOUNT)]["roles"] = {}
        with self.assertRaises(ValueError):
            CS.validate(self.settings)

    def test_empty_new_fields_upgrade_in_memory_only(self):
        old = CS.defaults()
        del old["roles"]
        del old["monitor"]
        before = deepcopy(old)
        self.assertEqual(CS.validate(old)["roles"], {})
        self.assertEqual(old, before)

    def test_per_role_diamond_budget_is_not_global_minimum(self):
        self.settings["daily"]["enabled"] = False
        self.settings["gem"]["enabled"] = False
        self.settings["exploration"]["enabled"] = False
        self.profile(ACCOUNT, dispatch={"cycle_gold": 10, "unlimited": False})
        plan = self.state.plan([ACCOUNT, self.other], self.now, self.settings)
        self.assertEqual(plan["accounts"], [ACCOUNT])
        self.assertEqual(plan["gold_budget"], 10)


class ObservationTests(unittest.TestCase):
    def test_near_capacity_is_checked_early(self):
        self.assertEqual(O.maintenance_delay({"energy": 26000, "capacity": 27000}, 1800), 60)

    def test_order_completion_caps_idle_interval(self):
        self.assertEqual(O.maintenance_delay({"server_now": 100, "next_order_at": 250}, 1800), 150)

    def test_checks_never_exceed_maximum_or_spin_per_second(self):
        self.assertEqual(O.maintenance_delay({"server_now": 100, "next_order_at": 101}, 1800), 60)
        self.assertEqual(O.maintenance_delay({"server_now": 100, "next_order_at": 9999}, 1800), 1800)

    def test_disabled_running_pending_and_old_day_are_distinct(self):
        now = datetime(2026, 10, 30, 12, tzinfo=U.TZ)
        settings = CS.defaults()
        row = {"interstellar_state": "done", "interstellar_day": "2026-10-29"}
        self.assertEqual(O.status(row, "interstellar", settings, now=now), "等待检查")
        self.assertEqual(O.status(row, "interstellar", settings, active=True, now=now), "执行中")
        self.assertEqual(O.status(row, "interstellar", settings, caretaker_enabled=False, now=now), "已关闭")
        row["interstellar_state"] = "reserved"
        self.assertEqual(O.status(row, "interstellar", settings, now=now), "中断待核实")


class ReconcileTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.now = int(datetime(2026, 10, 30, 12, tzinfo=U.TZ).timestamp())
        self.cli = SimpleNamespace(codec=self.codec, sock=object(), now=lambda: self.now, _transport_err=None)
        self.bot = SimpleNamespace(cli=self.cli, role=deepcopy(ACCOUNT["primary_role"]))
        self.calls = []
        self.gift = 1
        self.orders = [order(1)]
        def send(command, values=None, **kwargs):
            self.calls.append(command)
            value = ({21008: {"status": self.gift}, 14100: {"day": 2, "status": 1},
                      23800: {"order_list": self.orders, "free_times": 0, "coin_times": 0}}[command])
            return self.codec.decode(command, self.codec.enc_fields(self.codec.recv[str(command)], value))
        self.reader = SimpleNamespace(cli=self.cli, bot=self.bot, send=send)
        self.row = {"daily_day": "2026-10-30", "daily_blocked": {
            "dailygift": "unknown", "battlepass": "protected historical fence"}}

    def test_current_same_day_claim_is_resolved_without_any_claim_command(self):
        result = R.investigate(self.reader, ACCOUNT, "daily", self.row)
        self.assertEqual(result["resolved"], ["dailygift"])
        self.assertEqual(self.calls, [21008])

    def test_previous_day_and_unclaimed_are_not_released(self):
        self.row["daily_day"] = "2026-10-29"
        self.assertEqual(R.investigate(self.reader, ACCOUNT, "daily", self.row)["resolved"], [])
        self.row["daily_day"] = "2026-10-30"
        self.gift = 0
        self.assertEqual(R.investigate(self.reader, ACCOUNT, "daily", self.row)["resolved"], [])

    def test_stopped_wrong_role_or_changed_day_cannot_prove_success(self):
        with self.assertRaises(RuntimeError):
            R.investigate(self.reader, ACCOUNT, "daily", self.row, stop=lambda: True)
        self.bot.role["rid"] += 1
        with self.assertRaises(RuntimeError):
            R.investigate(self.reader, ACCOUNT, "daily", self.row)

    def test_apply_preserves_first_evidence_and_historical_pass_fence(self):
        state = U.CareState(Path(self.temp.name) / "ledger.json")
        self.addCleanup(state.close)
        state.enable(True)
        key = U.account_key(ACCOUNT)
        state.commit(dict(state.value, roles={key: deepcopy(self.row)}))
        result = R.investigate(self.reader, ACCOUNT, "daily", self.row)
        R.apply_result(state, ACCOUNT, result)
        self.assertEqual(state.value["roles"][key]["daily_blocked"], {"battlepass": "protected historical fence"})
        saved = json.loads(next((Path(self.temp.name) / "care_reconciliation").glob("*.json")).read_text(encoding="utf-8"))
        self.assertEqual(saved["before"], self.row)

    def test_late_result_does_not_overwrite_newer_row(self):
        state = U.CareState(Path(self.temp.name) / "ledger.json")
        self.addCleanup(state.close)
        state.enable(True)
        key = U.account_key(ACCOUNT)
        state.commit(dict(state.value, roles={key: deepcopy(self.row)}))
        result = R.investigate(self.reader, ACCOUNT, "daily", self.row)
        state.commit(dict(state.value, roles={key: dict(self.row, daily_state="blocked")}))
        with self.assertRaises(RuntimeError):
            R.apply_result(state, ACCOUNT, result)

    def test_old_maintenance_failure_without_identity_is_never_unlocked(self):
        result = R.investigate(self.reader, ACCOUNT, "maintenance", {"maintenance_state": "blocked"})
        self.assertFalse(result["release"])
        self.assertEqual(self.calls, [23800])

    def test_exact_order_and_partners_can_release_new_scheduler_fence(self):
        self.orders[0].update(status=2, assign_ids=[{"partner_id": 7}], end_time=self.now + 1000)
        row = {"maintenance_state": "blocked", "maintenance_evidence": {"phases": [
            {"pendingDispatch": {"target": deepcopy(self.orders[0]), "partners": [7], "at": self.now}}]}}
        with patch.object(DF, "IDLE_RECEIPT_DIR", Path(self.temp.name) / "idle"):
            result = R.investigate(self.reader, ACCOUNT, "maintenance", row)
        self.assertTrue(result["release"])
        self.assertEqual(self.calls, [23800, 23800])
        row["maintenance_evidence"]["phases"][0]["pendingDispatch"]["partners"] = [8]
        with patch.object(DF, "IDLE_RECEIPT_DIR", Path(self.temp.name) / "idle"):
            self.assertFalse(R.investigate(self.reader, ACCOUNT, "maintenance", row)["release"])


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        p = patch.object(H, "HISTORY_DIR", Path(self.temp.name))
        p.start()
        self.addCleanup(p.stop)

    def test_filter_and_pagination_do_not_hide_older_failures(self):
        for index in range(5):
            H.save_result("Account" + str(index % 2), "daily", {"state": "❌ failed", "detail": str(index)})
        rows = H.recent(limit=1, offset=1, label="Account0", issues_only=True)
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0][1]["result"]["detail"], "2")

    def test_compression_retains_exact_failed_record_and_is_still_readable(self):
        path = H.save_result("Account", "daily", {"state": "❌ failed", "detail": "unknown-write"}, ["original log"])
        raw = path.read_bytes()
        archived = H.archive_old(now=datetime.now().astimezone() + timedelta(days=40))
        self.assertEqual(archived, 1)
        import gzip
        archive = next((Path(self.temp.name) / "archive").glob("*.gz"))
        self.assertEqual(gzip.decompress(archive.read_bytes()), raw)
        self.assertEqual(H.recent()[0][1]["logs"], ["original log"])
        self.assertFalse(path.exists())

    def test_corrupt_files_current_files_and_receipts_are_not_removed(self):
        bad = Path(self.temp.name) / "bad.json"
        bad.write_text("bad")
        path = H.save_result("Account", "daily", {"state": "ok"})
        self.assertEqual(H.archive_old(), 0)
        self.assertTrue(path.exists())
        self.assertEqual(bad.read_text(), "bad")

    def test_archive_path_traversal_and_oversized_decode_are_rejected(self):
        with self.assertRaises(ValueError):
            H.read_record(Path(self.temp.name).parent / "other.json.gz")
        import gzip
        path = Path(self.temp.name) / "big.json.gz"
        path.write_bytes(gzip.compress(b" " * 8_000_001))
        with self.assertRaises(ValueError):
            H.read_record(path)


class GuiManagementTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        from test_main_daily_entry import MainDailyTests
        MainDailyTests.setUpClass()

    def setUp(self):
        from test_main_daily_entry import MainDailyTests
        self.fixture = MainDailyTests("test_home_daily_is_visible_uses_short_profile_and_keeps_manual_choices")
        self.fixture.setUp()
        self.addCleanup(self.fixture.cleanup_window)
        self.window = self.fixture.window
        self.state = U.CareState(Path(self.fixture.folder.name) / "state.json")
        self.state.enable(True)
        self.addCleanup(self.state.close)
        self.window._care_state = self.state

    def test_profile_edit_and_inherit_only_change_draft(self):
        from PyQt5 import QtWidgets
        from care_dialog import CareSettingsDialog
        settings = CS.defaults()
        dialog = CareSettingsDialog(settings, self.window, accounts=[ACCOUNT])
        self.addCleanup(dialog.deleteLater)
        def accepted(child):
            child.widgets["dispatch.day_gold"].setValue(90)
            return QtWidgets.QDialog.Accepted
        with patch.object(CareSettingsDialog, "exec_", accepted):
            dialog.edit_profile()
        self.assertEqual(dialog.result_settings()["roles"][U.account_key(ACCOUNT)]["dispatch"]["day_gold"], 90)
        self.assertEqual(settings["roles"], {})
        dialog.inherit_profile()
        self.assertEqual(dialog.result_settings()["roles"], {})

    def test_reconcile_waits_native_thread_and_stop_discards_late_result(self):
        import threading
        import offline_login3 as OL
        started, release = threading.Event(), threading.Event()
        bot = SimpleNamespace(role=deepcopy(ACCOUNT["primary_role"]), cli=object(), close=Mock())
        login = Mock()
        login.fetch_roles.return_value = [dict(ACCOUNT["primary_role"], lev=100)]
        login.connect.return_value = bot
        self.state.commit(dict(self.state.value, roles={U.account_key(ACCOUNT): {
            "daily_day": "2026-10-30", "daily_blocked": {"dailygift": "unknown"}}}))
        before = deepcopy(self.state.value)
        def investigate(*args, **kwargs):
            started.set()
            release.wait(5)
            return {"detail": "late"}
        try:
            with patch.object(OL, "OfflineLogin", return_value=login), \
                    patch.object(R, "investigate", side_effect=investigate), \
                    patch.object(R, "apply_result") as apply:
                self.window._reconcile_care(ACCOUNT, "daily")
                worker = self.window._care_reconciler
                self.fixture.spin(started.is_set)
                self.assertTrue(self.window._operation_active())
                self.window.on_stop()
                self.assertIs(self.window._care_reconciler, worker)
                release.set()
                self.assertTrue(worker.wait(5000))
                self.fixture.spin(lambda: self.window._care_reconciler is None)
                apply.assert_not_called()
            self.assertEqual(before, self.state.value)
            bot.close.assert_called_once()
        finally:
            release.set()
            worker = getattr(self.window, "_care_reconciler", None)
            if worker is not None:
                worker.wait(5000)
                self.fixture.app.processEvents()

    def test_history_background_read_and_close_do_not_destroy_active_thread(self):
        from care_status_ui import CareStatusDialog
        import threading
        started, release = threading.Event(), threading.Event()
        def read(**kwargs):
            started.set()
            release.wait(5)
            return []
        with patch.object(H, "recent", side_effect=read):
            dialog = CareStatusDialog(self.window)
            self.fixture.spin(started.is_set)
            worker = dialog.history_worker
            self.assertTrue(self.window._other_window_active() is False)
            dialog.close()
            self.assertIs(dialog.history_worker, worker)
            release.set()
            self.assertTrue(worker.wait(5000))
            self.fixture.spin(lambda: dialog.history_worker is None)

    def test_health_sampling_is_passive_and_contains_no_account_fields(self):
        import care_health
        health = care_health.HealthLog(self.fixture.folder.name)
        with patch.object(care_health, "memory_bytes", return_value=1234):
            row = health.sample(self.window)
        self.assertEqual(row["memory_bytes"], 1234)
        self.assertNotIn("account", row)
        self.assertNotIn("password", health.path.read_text())


if __name__ == "__main__":
    unittest.main()
