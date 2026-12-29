"""Role push semantics and real Qt refresh lifecycle, without live traffic."""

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
import nvshen_bot as NB
import panel_bag as BAG
import panel_role as R
import panel_window as PW


def fixture():
    codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
    base = {"rid": 7, "srv_id": "fixture", "name": "FixtureMain", "lev": 100,
            "vip_lev": 3, "power": 12, "max_power": 20}
    assets = {"lev": 101, "coin": 300, "gold": 20, "activity": 100}
    power = {"power": 15, "max_power": 25}
    frames = [(command, codec.enc_fields(codec.recv[str(command)], value))
              for command, value in ((10301, base), (10302, assets), (10306, power))]
    client = SimpleNamespace(codec=codec, frames=frames, sock=object(), close=Mock())
    bot = SimpleNamespace(cli=client, role=base, assets=assets, close=Mock())
    reader = SimpleNamespace(cli=client, bot=bot, send=Mock(), assets=Mock(return_value=assets))
    return reader, bot, base, assets, power


class RolePushTests(unittest.TestCase):
    def setUp(self):
        self.reader, self.bot, self.base, self.assets, self.power = fixture()

    def test_actual_codec_pushes_merge_identity_assets_and_newest_power_without_send(self):
        result = R.fetch_role_info(self.reader)
        self.assertTrue(result["ok"])
        self.assertEqual(result["name"], "FixtureMain")
        self.assertEqual(result["lev"], 101)
        self.assertEqual(result["lev_base"], 100)
        self.assertEqual(result["power"], 15)
        self.assertEqual(result["max_power"], 25)
        self.assertEqual(result["missing"], [])
        self.assertEqual(len(result["assets"]), 44)
        self.reader.send.assert_not_called()

    def test_missing_power_push_uses_base_power_without_fictitious_request(self):
        self.reader.cli.frames.pop()
        result = R.fetch_role_info(self.reader)
        self.assertTrue(result["ok"])
        self.assertEqual(result["power"], 12)
        self.reader.send.assert_not_called()

    def test_newest_bad_role_push_does_not_resurrect_previous_identity(self):
        for value in (b"\0", dict(self.base, _trailing=1),
                      dict(self.base, rid=True), dict(self.base, vip_lev=True)):
            with self.subTest(value=value):
                self.reader, self.bot, self.base, _, _ = fixture()
                self.reader.cli.frames.append((10301, value))
                result = R.fetch_role_info(self.reader)
                self.assertFalse(result["ok"])
                self.assertNotIn("name", result)
                self.assertIn(10301, result["missing"])
                self.reader.send.assert_not_called()

    def test_other_role_latest_push_is_not_displayed_as_current_main(self):
        for key, value in (("rid", 8), ("srv_id", "other"), ("name", "Other")):
            with self.subTest(key=key):
                self.reader, self.bot, self.base, _, _ = fixture()
                self.reader.cli.frames.append((10301, dict(self.base, **{key: value})))
                result = R.fetch_role_info(self.reader)
                self.assertFalse(result["ok"])
                self.assertNotIn("name", result)
                self.reader.send.assert_not_called()

    def test_newest_bad_assets_never_fall_back_to_valid_old_balance_or_cache(self):
        for value in (b"\0", dict(self.assets, coin=True), dict(self.assets, _dec_err="bad")):
            with self.subTest(value=value):
                self.reader, self.bot, _, _, _ = fixture()
                self.reader.cli.frames.append((10302, value))
                self.assertFalse(R.fetch_role_info(self.reader)["ok"])
                self.assertEqual(R.fetch_assets(self.reader), {})
                self.assertEqual(BAG.fetch_assets(self.reader), {})
                self.reader.send.assert_not_called()
                self.reader.assets.assert_not_called()

    def test_missing_assets_uses_shared_asset_reader_not_push_command(self):
        self.reader.cli.frames = [frame for frame in self.reader.cli.frames if frame[0] != 10302]
        result = R.fetch_role_info(self.reader)
        self.assertTrue(result["ok"])
        self.assertEqual(result["assets"], self.assets)
        self.reader.assets.assert_called_once()
        self.reader.send.assert_not_called()

    def test_bad_power_push_is_unknown_not_an_old_base_power_success(self):
        self.reader.cli.frames.append((10306, {"power": True, "max_power": 25}))
        result = R.fetch_role_info(self.reader)
        self.assertFalse(result["ok"])
        self.assertIn(10306, result["missing"])
        self.assertNotIn("power", result)

    def test_pre_cancel_does_not_query_or_use_cached_results(self):
        result = R.fetch_role_info(self.reader, stop=lambda: True)
        self.assertFalse(result["ok"])
        self.assertTrue(result["cancelled"])
        self.reader.send.assert_not_called()
        self.reader.assets.assert_not_called()

    def test_stop_during_shared_asset_read_does_not_return_success(self):
        self.reader.cli.frames = [frame for frame in self.reader.cli.frames if frame[0] != 10302]
        stopped = [False]
        def read(**kwargs):
            stopped[0] = True
            return self.assets
        self.reader.assets.side_effect = read
        result = R.fetch_role_info(self.reader, stop=lambda: stopped[0])
        self.assertFalse(result["ok"])
        self.assertTrue(result["cancelled"])

    def test_connection_replacement_during_read_does_not_merge_accounts(self):
        self.reader.cli.frames = [frame for frame in self.reader.cli.frames if frame[0] != 10302]
        def read(**kwargs):
            self.reader.cli = object()
            return self.assets
        self.reader.assets.side_effect = read
        result = R.fetch_role_info(self.reader)
        self.assertFalse(result["ok"])
        self.assertIn("连接", result["error"])
        self.assertEqual(result["assets"], {})

    def test_push_only_helper_calls_never_send_push_commands(self):
        self.assertEqual(R.fetch_power(self.reader), self.power)
        self.assertEqual(R.fetch_level_change(self.reader), {})
        self.assertEqual(R.fetch_assets(self.reader)["coin"], 300)
        self.assertEqual(BAG.fetch_assets(self.reader)["coin"], 300)
        self.reader.send.assert_not_called()

    def test_resource_names_follow_existing_client_config_not_backend_keys(self):
        rows = R.asset_rows({"recruit_hero": 1, "secret_coin": 2, "coin": 3})
        self.assertEqual([name for name, _, _ in rows], ["招募積分", "秘境幣", "金幣"])


class RolePanelQtTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.reader, self.bot, _, _, _ = fixture()
        self.windows, self.events = [], []
        self.patches = [
            patch.object(PW, "load_account_pool", return_value=[]),
            patch.object(PW, "make_reader", return_value=self.reader),
            patch.object(R, "load_partner_pokedex", return_value=[]),
            patch.object(QtCore.QThread, "terminate", side_effect=AssertionError("No terminate"))]
        for item in self.patches:
            item.start()
        self.addCleanup(self.cleanup)

    def cleanup(self):
        for event in self.events:
            event.set()
        for window in self.windows:
            for worker in window.findChildren(QtCore.QThread):
                worker.requestInterruption()
                worker.wait(5000)
        self.app.processEvents()
        for window in reversed(self.windows):
            window.close()
            window.deleteLater()
        self.app.processEvents()
        for item in reversed(self.patches):
            item.stop()

    def spin(self, condition):
        end = time.monotonic() + 5
        while not condition() and time.monotonic() < end:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.assertTrue(condition())
        self.app.processEvents()

    def root(self):
        with patch.object(PW, "PANEL_SPECS", [("Role", "panel_role", "RolePanel")]):
            window = PW.GamePanels()
        self.windows.append(window)
        window.attach_bot(self.bot)
        return window, window.panels[0][1]

    def held_read(self):
        entered, release = threading.Event(), threading.Event()
        self.events.append(release)
        original = R.fetch_role_info
        threads = []
        def query(reader, **kwargs):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(reader, **kwargs)
        return entered, release, threads, patch.object(R, "fetch_role_info", side_effect=query)

    def test_actual_refresh_button_is_background_and_reserves_until_true_finish(self):
        root, panel = self.root()
        entered, release, threads, query = self.held_read()
        ticks = []
        timer = QtCore.QTimer(root)
        timer.timeout.connect(lambda: ticks.append(1))
        timer.start(1)
        caller = threading.get_ident()
        with query:
            panel.btn_refresh.click()
            self.spin(entered.is_set)
            self.spin(lambda: len(ticks) > 2)
            self.assertNotEqual(threads[0], caller)
            self.assertTrue(panel.has_active_work())
            self.assertIs(root._panel_operation, panel)
            self.assertFalse(root.btn_logout.isEnabled())
            self.assertFalse(panel.refresh())
            release.set()
            self.spin(lambda: not panel.has_active_work())
        timer.stop()
        self.assertIsNone(root._panel_operation)
        self.assertEqual(panel.lb_name.text(), "FixtureMain")
        self.assertEqual(panel.tbl_asset.rowCount(), 44)
        self.assertTrue(panel.btn_refresh.isEnabled())

    def test_root_serial_refresh_can_start_disabled_child_and_waits_for_it(self):
        root, panel = self.root()
        entered, release, _, query = self.held_read()
        finished = QtTest.QSignalSpy(root.refresh_finished)
        with query:
            root.refresh_current()
            self.spin(entered.is_set)
            self.assertTrue(root.has_active_work())
            self.assertEqual(len(finished), 0)
            release.set()
            self.spin(lambda: len(finished) == 1)
        self.assertFalse(root.has_active_work())
        self.assertTrue(panel.btn_refresh.isEnabled())
        self.assertEqual(panel.info["name"], "FixtureMain")

    def test_root_close_during_query_is_cooperative_and_preserves_borrowed_socket(self):
        root, panel = self.root()
        root.show()
        entered, release, _, query = self.held_read()
        with query:
            panel.btn_refresh.click()
            self.spin(entered.is_set)
            started = time.monotonic()
            self.assertFalse(root.close())
            self.assertLess(time.monotonic() - started, .2)
            self.assertFalse(root._closed)
            release.set()
            self.spin(lambda: root._closed)
        self.bot.close.assert_not_called()
        self.bot.cli.close.assert_not_called()
        self.assertNotEqual(panel.lb_name.text(), "FixtureMain")

    def test_standalone_close_waits_without_blocking_or_killing_thread(self):
        panel = R.RolePanel(info={"name": "Before"})
        self.windows.append(panel)
        panel.r = self.reader
        panel.show()
        entered, release, _, query = self.held_read()
        with query:
            panel.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(panel.close())
            release.set()
            self.spin(lambda: not panel.isVisible())
        self.assertEqual(panel.lb_name.text(), "Before")
        self.bot.close.assert_not_called()

    def test_late_result_from_replaced_reader_cannot_overwrite_display(self):
        root, panel = self.root()
        entered, release, _, query = self.held_read()
        with query:
            panel.btn_refresh.click()
            self.spin(entered.is_set)
            panel.r = object()
            release.set()
            self.spin(lambda: not panel.has_active_work())
        self.assertNotEqual(panel.lb_name.text(), "FixtureMain")
        self.assertIsNone(root._panel_operation)

    def test_published_result_cannot_unlock_before_native_thread_finish(self):
        root, panel = self.root()
        published, release = threading.Event(), threading.Event()
        self.events.append(release)
        def run(worker):
            worker.result = R.fetch_role_info(worker.reader)
            published.set()
            release.wait(4)
        with patch.object(R._RoleFetchWorker, "run", run):
            panel.btn_refresh.click()
            self.spin(published.is_set)
            self.assertTrue(panel.has_active_work())
            self.assertIs(root._panel_operation, panel)
            self.assertNotEqual(panel.lb_name.text(), "FixtureMain")
            release.set()
            self.spin(lambda: not panel.has_active_work())
        self.assertEqual(panel.lb_name.text(), "FixtureMain")

    def test_constructor_and_thread_start_failure_restore_root_and_button(self):
        for method in ("__init__", "start"):
            with self.subTest(method=method):
                root, panel = self.root()
                with patch.object(R._RoleFetchWorker, method, side_effect=RuntimeError("fixture")):
                    self.assertFalse(panel.refresh())
                self.assertFalse(panel.has_active_work())
                self.assertIsNone(root._panel_operation)
                self.assertTrue(root.btn_login.isEnabled())
                self.assertTrue(panel.btn_refresh.isEnabled())

    def test_offline_constructor_keeps_preloaded_info_and_does_not_query(self):
        with patch.object(R, "fetch_role_info") as query:
            panel = R.RolePanel(info={"name": "Offline"})
            self.windows.append(panel)
            self.app.processEvents()
            query.assert_not_called()
        self.assertEqual(panel.lb_name.text(), "Offline")


if __name__ == "__main__":
    unittest.main()
