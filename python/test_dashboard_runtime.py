"""Homepage snapshot integrity, actual role clicks and Main worker lifetime."""

from copy import deepcopy
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtCore, QtGui, QtTest, QtWidgets
import dashboard as DB
import gui_bridge as GB
import query_runtime as Q
import panel_role as RP
import task_feature as TF
from task_registry import TaskResult
import test_main_daily_entry as MAIN
from test_role_panel_runtime import fixture


class DashboardThemeTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        import theme
        self.theme = theme
        self.old_theme = theme.THEME_NAME
        self.old_sheet = self.app.styleSheet()
        self.old_palette = self.app.palette()
        self.old_font = self.app.font()
        self.addCleanup(self.restore_theme)

    def restore_theme(self):
        self.theme.set_theme(self.old_theme)
        self.app.setStyleSheet(self.old_sheet)
        self.app.setPalette(self.old_palette)
        self.app.setFont(self.old_font)

    def configure(self, name):
        with patch("task_registry.load_saved_choices", return_value={"theme": name}), \
                patch("task_registry.save_choices") as save:
            MAIN.GUI.configure_application(self.app)
        save.assert_not_called()
        self.assertEqual(self.theme.THEME_NAME, name)
        self.assertEqual(self.app.styleSheet(), self.theme.build_qss())
        self.window.show()
        self.app.processEvents()

    @staticmethod
    def contrast(first, second):
        def luminance(color):
            values = [color.redF(), color.greenF(), color.blueF()]
            linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in values]
            return sum(a * b for a, b in zip(linear, (.2126, .7152, .0722)))
        values = sorted((luminance(first), luminance(second)))
        return (values[1] + .05) / (values[0] + .05)

    def test_both_saved_themes_apply_matching_palette_without_writing_settings(self):
        for name in ("github", "openzen"):
            with self.subTest(name=name):
                self.configure(name)
                colors = self.theme.palette()
                for role, key in ((QtGui.QPalette.Window, "bg"), (QtGui.QPalette.Base, "bg2"),
                                  (QtGui.QPalette.Text, "text"), (QtGui.QPalette.Button, "panel2")):
                    self.assertEqual(self.app.palette().color(role), QtGui.QColor(colors[key]))

    def test_dashboard_table_and_log_text_remain_legible_in_both_themes(self):
        for name in ("github", "openzen"):
            with self.subTest(name=name):
                self.configure(name)
                dash = self.window.dash
                dash.set_task_stats(self.window.tasks, self.window.checked_keys())
                dash.append_log("Runtime log 123")
                for widget in (dash.tb_task, dash.tb_act, dash.txt_log):
                    widget.ensurePolished()
                    colors = widget.palette()
                    self.assertGreaterEqual(self.contrast(colors.color(QtGui.QPalette.Text),
                                                         colors.color(QtGui.QPalette.Base)), 4.5)
                self.assertTrue(any(lb.text() == "任务选择" for lb in dash.findChildren(QtWidgets.QLabel)))
                self.assertFalse(any(lb.text() == "任务进度" for lb in dash.findChildren(QtWidgets.QLabel)))
                self.assertEqual(dash.tb_task.horizontalHeaderItem(2).text(), "已选")

    def test_rendered_table_cells_contain_light_foreground_not_only_dark_background(self):
        for name in ("github", "openzen"):
            self.configure(name)
            self.window.dash.set_task_stats(self.window.tasks, self.window.checked_keys())
            table = self.window.dash.tb_task
            self.assertGreater(table.rowCount(), 0)
            rect = table.visualItemRect(table.item(0, 0))
            image = table.viewport().grab(rect).toImage()
            pixels = [image.pixelColor(x, y)
                      for x in range(image.width()) for y in range(image.height())]
            self.assertGreater(sum(min(color.red(), color.green(), color.blue()) > 170
                                   for color in pixels), 10)
            self.assertGreater(sum(max(color.red(), color.green(), color.blue()) < 100
                                   for color in pixels), 50)

    def test_pending_error_complete_and_stopped_bars_render_distinct_bounded_states(self):
        self.configure("github")
        bar = self.window.daily_progress
        bar.setRange(0, 19)
        bar.setValue(19)
        samples = {}
        for outcome in ("pending", "error", "complete", "stopped"):
            self.window._set_daily_outcome(outcome)
            self.app.processEvents()
            image = bar.grab().toImage()
            samples[outcome] = image.pixelColor(image.width() // 8, image.height() // 2).name()
            self.assertEqual(bar.property("outcome"), outcome)
        self.assertEqual(len(set(samples.values())), 4)

    def test_disabled_accent_actions_cannot_look_like_enabled_save_buttons(self):
        from collections import Counter
        for name in ("github", "openzen"):
            self.configure(name)
            button = self.window.dash.btn_form_save
            self.assertFalse(button.isEnabled())
            image = button.grab().toImage()
            colors = Counter(image.pixelColor(x, y).name()
                             for x in range(image.width()) for y in range(image.height()))
            self.assertEqual(colors.most_common(1)[0][0], self.theme.palette()["bg2"])

    def test_actual_batch_bars_render_distinct_outcomes_like_single_daily(self):
        self.configure("github")
        self.window._multi_mode = "simple_daily"
        self.window._multi_fill([MAIN.ACCOUNT], daily_total=19)
        bar = self.window.tb_multi.cellWidget(0, 6)
        bar.setValue(19)
        samples = set()
        for outcome in ("pending", "error", "complete", "stopped"):
            self.window._set_daily_outcome(outcome, bar)
            self.app.processEvents()
            image = bar.grab().toImage()
            samples.add(image.pixelColor(image.width() // 8, image.height() // 2).name())
            self.assertEqual(bar.property("outcome"), outcome)
        self.assertEqual(len(samples), 4)


def activity(bid=1):
    return {"bid": bid, "camp_id": 1, "title": "Fixture activity",
            "panel_type": 1, "remain_sec": 100, "cli_type": 1}


def snapshot_fixture():
    reader, bot, _, _, _ = fixture()
    reader.assets.return_value = RP.fetch_role_info(reader)["assets"]
    reader.commands = []
    reader.responses = {
        16601: {"holiday_list": [activity()]},
        16602: {"holiday_list": [{"bid": 1, "can_get_num": 2}]}}
    reader.on_send = lambda command: None
    def send(command, values, **options):
        reader.commands.append((command, deepcopy(values)))
        reader.on_send(command)
        if command == 16605:
            return {"status": [{"bid": row["bid"], "code": 1, "end_time": 0}
                               for row in values["bid_list"]]}
        return deepcopy(reader.responses[command])
    reader.send = Mock(side_effect=send)
    return reader, bot


class DashboardSnapshotTests(unittest.TestCase):
    def setUp(self):
        self.reader, self.bot = snapshot_fixture()

    def test_valid_snapshot_reads_only_catalog_end_times_and_reward_counts(self):
        result = Q.dashboard_snapshot(self.reader)
        self.assertEqual(result["claimable"], {1: 2})
        self.assertEqual(sum(map(len, result["groups"].values())), 1)
        self.assertEqual([cmd for cmd, _ in self.reader.commands], [16601, 16605, 16602])
        self.reader.assets.assert_called_once_with(refresh=True, secs=0)

    def test_end_times_are_batched_twenty_and_each_requested_bid_is_confirmed(self):
        self.reader.responses[16601] = {"holiday_list": [activity(i) for i in range(1, 24)]}
        result = Q.dashboard_snapshot(self.reader)
        self.assertEqual(set(result["ends"]), set(range(1, 24)))
        self.assertEqual([len(data["bid_list"]) for cmd, data in self.reader.commands if cmd == 16605],
                         [20, 3])

    def test_valid_empty_is_distinct_from_unknown_and_never_queries_empty_end_batch(self):
        self.reader.responses = {16601: {"holiday_list": []}, 16602: {"holiday_list": []}}
        result = Q.dashboard_snapshot(self.reader)
        self.assertEqual(result["claimable"], {})
        self.assertEqual(sum(map(len, result["groups"].values())), 0)
        self.assertEqual([cmd for cmd, _ in self.reader.commands], [16601, 16602])

    def test_missing_malformed_or_duplicate_catalog_never_looks_empty(self):
        for value in (None, {}, {"holiday_list": None},
                      {"holiday_list": [activity(), activity()]},
                      {"holiday_list": [dict(activity(), bid=True)]},
                      {"holiday_list": [dict(activity(), title=None)]},
                      {"holiday_list": [dict(activity(), remain_sec=-1)]},
                      {"holiday_list": [], "_trailing": 1}):
            with self.subTest(value=value):
                reader, _ = snapshot_fixture()
                reader.responses[16601] = value
                with self.assertRaises(ValueError):
                    Q.dashboard_snapshot(reader)
                self.assertEqual([cmd for cmd, _ in reader.commands], [16601])

    def test_unconfirmed_assets_do_not_send_catalog_or_a_fictitious_push_query(self):
        for value in (None, {}, {"gold": True}):
            self.reader.assets.return_value = value
            with self.assertRaises(ValueError):
                Q.dashboard_snapshot(self.reader)
        self.assertEqual(self.reader.commands, [])

    def test_missing_extra_bad_or_duplicate_end_rows_never_guess_permanent(self):
        original = self.reader.send.side_effect
        for status in ([], [{"bid": 9, "code": 1, "end_time": 0}],
                       [{"bid": 1, "code": True, "end_time": 0}],
                       [{"bid": 1, "code": 1, "end_time": -1}],
                       [{"bid": 1, "code": 1, "end_time": 0}] * 2):
            self.reader.commands.clear()
            def send(command, values, **options):
                value = original(command, values, **options)
                return {"status": status} if command == 16605 else value
            self.reader.send.side_effect = send
            with self.subTest(status=status), self.assertRaises(ValueError):
                Q.dashboard_snapshot(self.reader)
            self.assertNotIn(16602, [cmd for cmd, _ in self.reader.commands])

    def test_bad_reward_rows_refuse_whole_snapshot_and_zero_is_not_claimable(self):
        for value in (None, {}, {"holiday_list": [{"bid": 1, "can_get_num": True}]},
                      {"holiday_list": [{"bid": 1, "can_get_num": 1}] * 2}):
            self.reader.responses[16602] = value
            with self.assertRaises(ValueError):
                Q.dashboard_snapshot(self.reader)
        self.reader.responses[16602] = {"holiday_list": [{"bid": 1, "can_get_num": 0}]}
        self.assertEqual(Q.dashboard_snapshot(self.reader)["claimable"], {})

    def test_cancel_or_client_socket_change_after_query_prevents_next_request(self):
        for kind in ("stop", "client", "socket"):
            reader, bot = snapshot_fixture()
            stopped = [False]
            def change(command):
                if kind == "stop":
                    stopped[0] = True
                elif kind == "client":
                    bot.cli = object()
                else:
                    bot.cli.sock = None
            reader.on_send = change
            with self.subTest(kind=kind), self.assertRaises(Q.QueryStopped):
                Q.dashboard_snapshot(reader, lambda: stopped[0])
            self.assertEqual([cmd for cmd, _ in reader.commands], [16601])

    def test_real_codec_catalog_and_end_schema_work_without_claim_mutations(self):
        original = self.reader.send.side_effect
        def send(command, values, **options):
            value = original(command, values, **options)
            codec = self.reader.cli.codec
            return codec.decode(command, codec.enc_fields(codec.recv[str(command)], value))
        self.reader.send.side_effect = send
        result = Q.dashboard_snapshot(self.reader)
        self.assertEqual(result["activities"][0]["title"], "Fixture activity")
        self.assertEqual(result["ends"][1]["end_time"], 0)


class DashboardMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def held_refresh(self):
        self.reader, self.bot = snapshot_fixture()
        self.connect_fixture()
        self.window.dash.set_role(self.bot.role, "h365")
        entered, release = self.event(), self.event()
        original = Q.dashboard_snapshot
        self.threads = []
        def query(reader, **kwargs):
            self.threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(reader, **kwargs)
        return entered, release, patch.object(TF, "make_r", return_value=self.reader), \
            patch.object(Q, "dashboard_snapshot", side_effect=query)

    def wait_refresh(self):
        self.spin(lambda: not self.window._operation_active())

    def test_refresh_runs_off_gui_blocks_reentry_and_restores_on_actual_finish(self):
        entered, release, transport, query = self.held_refresh()
        ticks = []
        timer = QtCore.QTimer(self.window)
        timer.timeout.connect(lambda: ticks.append(1))
        timer.start(1)
        with transport, query:
            self.assertTrue(self.window.refresh_dashboard())
            self.spin(entered.is_set)
            self.spin(lambda: len(ticks) > 2)
            self.assertNotEqual(self.threads[0], threading.get_ident())
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(self.window.dash.isEnabled())
            self.assertFalse(self.window.refresh_dashboard())
            worker = self.window.worker
            self.window.on_simple_daily()
            self.assertIs(self.window.worker, worker)
            release.set()
            self.wait_refresh()
        timer.stop()
        self.assertTrue(self.window._last_dashboard_result.ok)
        self.assertEqual(self.window.dash._claimable, {1: 2})
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertTrue(self.window.dash.isEnabled())
        self.assertFalse(self.window.worker.isRunning())

    def test_stop_never_applies_even_a_late_success_snapshot(self):
        entered, release, transport, query = self.held_refresh()
        with transport, query:
            self.window.refresh_dashboard()
            self.spin(entered.is_set)
            self.window.btn_stop.click()
            release.set()
            self.wait_refresh()
        self.assertFalse(self.window._last_dashboard_result.ok)
        self.assertEqual(self.window.dash._act_groups, {})
        self.assertEqual(self.reader.commands, [])
        self.bot.close.assert_not_called()

    def test_early_done_signal_cannot_apply_or_unlock_before_thread_finished(self):
        self.reader, self.bot = snapshot_fixture()
        self.connect_fixture()
        published, release = self.event(), self.event()
        def run(worker):
            worker.snapshot = Q.dashboard_snapshot(self.reader)
            worker.done.emit({"dashboard": TaskResult(True, 0, "Fixture", idle=True)})
            published.set()
            release.wait(4)
        with patch.object(GB.GuiDashboardWorker, "run", run):
            self.window.refresh_dashboard()
            self.spin(published.is_set)
            self.assertTrue(self.window._operation_active())
            self.assertEqual(self.window.dash._act_groups, {})
            self.assertFalse(self.window.btn_daily.isEnabled())
            release.set()
            self.wait_refresh()
        self.assertTrue(self.window._last_dashboard_result.ok)

    def test_late_identity_or_transport_change_discards_success(self):
        for kind in ("main", "client", "socket", "identity"):
            entered, release, transport, query = self.held_refresh()
            with transport, query:
                self.window.refresh_dashboard()
                self.spin(entered.is_set)
                if kind == "main":
                    self.window.bot = SimpleNamespace(close=Mock())
                elif kind == "client":
                    self.bot.cli = object()
                elif kind == "socket":
                    self.bot.cli.sock = object()
                else:
                    self.bot.role = dict(self.bot.role, rid=999)
                release.set()
                self.wait_refresh()
            self.assertFalse(self.window._last_dashboard_result.ok)
            self.assertEqual(self.window.dash._act_groups, {})

    def test_refresh_error_keeps_previous_data_with_explicit_failure(self):
        entered, release, transport, query = self.held_refresh()
        previous = {"other": [activity(9)]}
        self.window.dash.set_activities(previous, {})
        self.reader.responses[16601] = None
        with transport, query:
            self.window.refresh_dashboard()
            self.spin(entered.is_set)
            release.set()
            self.wait_refresh()
        self.assertFalse(self.window._last_dashboard_result.ok)
        self.assertEqual(self.window.dash._act_groups, previous)
        self.assertIn("未完成", self.window.dash.lb_key.text())

    def test_missing_reply_stage_reaches_real_main_worker_and_restores_controls(self):
        for command, stage in ((16601, "活动列表"), (16605, "活动结束时间"), (16602, "活动可领数量")):
            entered, release, transport, query = self.held_refresh()
            original = self.reader.send.side_effect

            def send(code, values, **options):
                return None if code == command else original(code, values, **options)

            self.reader.send.side_effect = send
            with self.subTest(command=command), transport, query:
                self.window.refresh_dashboard()
                self.spin(entered.is_set)
                release.set()
                self.wait_refresh()
            self.assertFalse(self.window._last_dashboard_result.ok)
            self.assertIn(stage + "回包缺失", self.window._last_dashboard_result.detail)
            self.assertTrue(self.window.btn_daily.isEnabled())
            self.assertTrue(self.window.dash.isEnabled())
            self.assertEqual(self.reader.send.call_args.args[0], command)

    def test_active_child_blocks_dashboard_without_query_or_worker(self):
        self.connect_fixture()
        self.window._panel_win = SimpleNamespace(has_active_work=lambda: True)
        try:
            with patch.object(GB, "GuiDashboardWorker") as factory:
                self.assertFalse(self.window.refresh_dashboard())
                factory.assert_not_called()
        finally:
            self.window._panel_win = None

    def test_constructor_or_start_failure_restores_main_controls(self):
        self.reader, self.bot = snapshot_fixture()
        self.connect_fixture()
        for method in ("__init__", "start"):
            with patch.object(GB.GuiDashboardWorker, method, side_effect=RuntimeError("Fixture")):
                self.assertFalse(self.window.refresh_dashboard())
            self.assertFalse(self.window._operation_active())
            self.assertTrue(self.window.btn_daily.isEnabled())
            self.assertTrue(self.window.dash.isEnabled())

    def test_denied_authorization_never_queries_or_uses_a_fake_success(self):
        self.reader, self.bot = snapshot_fixture()
        self.connect_fixture()
        with patch.object(MAIN.LG, "check", return_value=(False, "deny", "Fixture")), \
                patch.object(TF, "make_r") as factory:
            self.window.refresh_dashboard()
            self.wait_refresh()
        factory.assert_not_called()
        self.assertFalse(self.window._last_dashboard_result.ok)

    def test_close_is_nonblocking_and_waits_for_dashboard_worker(self):
        entered, release, transport, query = self.held_refresh()
        with transport, query, patch.object(QtCore.QThread, "terminate", side_effect=AssertionError):
            self.window.show()
            self.window.refresh_dashboard()
            self.spin(entered.is_set)
            self.assertFalse(self.window.close())
            self.assertTrue(self.window.isVisible())
            release.set()
            self.spin(lambda: not self.window.isVisible())
        self.assertFalse(self.window.worker.isRunning())
        self.bot.close.assert_called_once()

    def test_actual_role_card_click_contains_role_identity_channel_and_latest_level(self):
        self.connect_fixture()
        home = self.window.dash
        role = dict(self.bot.role)
        home.set_role(role, "h365", "fixture")
        role["name"] = "Mutated caller"
        home.set_resources({"lev": 101, "gold": 123, "energy": 456})
        home.role_card.clicked.emit()
        detail = home._detail
        self.addCleanup(detail.close)
        rows = {detail.tb.item(i, 0).text(): detail.tb.item(i, 1).text()
                for i in range(detail.tb.rowCount())}
        self.assertEqual(rows["名字"], "FixtureMain")
        self.assertEqual(rows["服务器"], "fixture")
        self.assertEqual(rows["渠道"], "绝区女神")
        self.assertEqual(rows["等级"], "101")
        self.assertEqual(rows["派遣情報"], "456")

    def test_switching_role_clears_previous_assets_and_activities(self):
        home = self.window.dash
        home.set_role(self.bot.role, "h365")
        home.set_resources({"gold": 99})
        home.set_activities({"other": [activity()]}, {1: 2})
        home.set_role(dict(self.bot.role, rid=43), "gjx")
        self.assertEqual(home.res, {})
        self.assertEqual(home._claimable, {})
        self.assertEqual(home._act_groups, {})
        self.assertEqual(home.cards["gold"].lb_v.text(), "—")
        home.set_role(None)
        self.assertEqual(home._role, {})
        self.assertEqual(home._channel, "")

    def test_actual_activity_refresh_icon_starts_the_shared_main_worker(self):
        entered, release, transport, query = self.held_refresh()
        with transport, query:
            self.window.dash.btn_refresh_activities.click()
            self.spin(entered.is_set)
            self.assertEqual(self.window._worker_mode, "dashboard")
            release.set()
            self.wait_refresh()
        self.assertTrue(self.window._last_dashboard_result.ok)

    def test_unknown_channel_is_not_displayed_as_the_default_channel(self):
        from channels import display_name
        for value, expected in (("gjx", "Plus18"), ("P18", "Plus18"),
                                ("h365", "绝区女神"), ("unknown", "unknown"), (None, "")):
            self.assertEqual(display_name(value), expected)


if __name__ == "__main__":
    unittest.main()
