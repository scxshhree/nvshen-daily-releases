"""Ordinary partner/bag panels: validated snapshots and cooperative Qt lifetime."""

import copy
import os
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets
import panel_bag as B
import panel_partner as P
import panel_window as PW
import query_runtime as Q
import task_feature as TF
import task_runner as TR
from test_role_panel_runtime import fixture
from test_bag_snapshot_runtime import page


def partner_page(rows=None):
    return {"sort_type": 1, "num": 300, "buy_num": 0, "partners": [
        {"partner_id": 1, "bid": 10101, "lev": 10, "star": 1, "power": 200,
         "break_lev": 0, "resonate_lev": 0, "resonate_break_lev": 0}
    ] if rows is None else rows}


class QueryFixture:
    def __init__(self):
        self.reader, self.bot, _, _, _ = fixture()
        self.values = {11025: partner_page(), 11000: partner_page(),
                       **{cmd: page(cmd, 100) for cmd in range(10500, 10504)}}
        self.commands = []
        self.before_reply = lambda command: None
        self.stopped = False
        def send(command, values, **kwargs):
            self.commands.append(command)
            self.before_reply(command)
            result = self.values[command]
            if isinstance(result, Exception):
                raise result
            return copy.deepcopy(result)
        self.reader.send = send

    def stop(self):
        self.stopped = True


class ReadonlyQueryTests(unittest.TestCase):
    def setUp(self):
        self.f = QueryFixture()

    def test_query_guard_cancellation_is_latched_and_never_sends_again(self):
        reader = Q.QueryReader(self.f.reader, lambda: self.f.stopped)
        self.f.before_reply = lambda command: self.f.stop()
        with self.assertRaises(Q.QueryStopped):
            reader.send(11025)
        self.f.stopped = False
        with self.assertRaises(Q.QueryStopped):
            reader.send(11000)
        self.assertEqual(self.f.commands, [11025])

    def test_reader_and_socket_changes_after_inflight_query_fail_closed(self):
        for kind in ("client", "socket", "bot"):
            with self.subTest(kind=kind):
                self.f = QueryFixture()
                reader = Q.QueryReader(self.f.reader)
                def replace(command):
                    if kind == "client":
                        self.f.reader.cli = object()
                    elif kind == "socket":
                        self.f.bot.cli.sock = None
                    else:
                        self.f.bot.cli = object()
                self.f.before_reply = replace
                with self.assertRaises(Q.QueryStopped):
                    reader.send(11025)
                self.assertEqual(self.f.commands, [11025])

    def test_partner_real_codec_snapshot_preserves_ids_and_frontend_name(self):
        codec = self.f.bot.cli.codec
        self.f.values[11025] = codec.decode(
            11025, codec.enc_fields(codec.recv["11025"], partner_page()))
        rows = P.fetch_partners(self.f.reader, log=lambda _: None)
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["partner_id"], 1)
        self.assertEqual(rows[0]["name"], P.load_partner_base()[10101]["name"])
        self.assertEqual(self.f.commands, [11025])

    def test_valid_empty_partner_list_does_not_trigger_legacy_fallback(self):
        self.f.values[11025] = partner_page([])
        with patch.object(TF, "make_r", return_value=self.f.reader):
            result = P.run(self.f.bot, log=lambda _: None)
        self.assertTrue(result["ok"])
        self.assertEqual(result["partners"], [])
        self.assertEqual(self.f.commands, [11025])

    def test_missing_partner_reply_falls_back_once_but_bad_reply_never_does(self):
        self.f.values[11025] = None
        self.assertEqual(len(P.fetch_partners(self.f.reader, log=lambda _: None)), 1)
        self.assertEqual(self.f.commands, [11025, 11000])
        for value in ({}, dict(partner_page(), _trailing=1), {"partners": []}):
            with self.subTest(value=value):
                self.f.commands.clear()
                self.f.values[11025] = value
                with self.assertRaises(ValueError):
                    P.fetch_partners(self.f.reader, log=lambda _: None)
                self.assertEqual(self.f.commands, [11025])

    def test_partner_bad_identity_duplicate_id_and_boolean_counts_refuse_whole_list(self):
        bad = [dict(partner_page(), num=True), dict(partner_page(), partners=None),
               partner_page(partner_page()["partners"] * 2)]
        for key, value in (("partner_id", True), ("bid", 0), ("lev", 65536),
                           ("star", -1), ("power", True), ("resonate_lev", "0")):
            bad.append(partner_page([dict(partner_page()["partners"][0], **{key: value})]))
        for value in bad:
            with self.subTest(value=value):
                self.f.values[11025] = value
                with self.assertRaises(ValueError):
                    P.fetch_partners(self.f.reader, log=lambda _: None)

    def test_partner_stop_during_query_does_not_fallback_or_publish_success(self):
        self.f.before_reply = lambda command: self.f.stop()
        with patch.object(TF, "make_r", return_value=self.f.reader):
            result = P.run(self.f.bot, log=lambda _: None, stop=lambda: self.f.stopped)
        self.assertFalse(result["ok"])
        self.assertEqual(self.f.commands, [11025])

    def test_partner_connection_replacement_prevents_fallback(self):
        self.f.before_reply = lambda command: setattr(self.f.reader, "cli", object())
        with self.assertRaises(Q.QueryStopped):
            P.fetch_partners(self.f.reader, log=lambda _: None)
        self.assertEqual(self.f.commands, [11025])

    def test_bag_four_pages_use_actual_frontend_categories(self):
        bags = B.fetch_all_bags(self.f.reader, names={100: "FixtureItem"})
        self.assertEqual(list(bags), list(B.BAG_ORDER))
        self.assertEqual(self.f.commands, list(range(10500, 10504)))
        self.assertEqual(list(B.BAG_TITLES.values()), ["背包", "裝備", "家園", "寵物道具背包"])
        self.assertTrue(all(rows[0]["quantity"] == 2 for rows in bags.values()))

    def test_bag_missing_page_is_not_a_valid_empty_bag(self):
        for value in (None, {}, dict(page(), _trailing=1), dict(page(), item_list=None),
                      dict(page(), item_list=page()["item_list"] * 2)):
            with self.subTest(value=value):
                self.f.values[10500] = value
                with self.assertRaises(ValueError):
                    B.fetch_bag(self.f.reader, names={})
        self.f.values[10500] = dict(page(), item_list=[])
        self.assertEqual(B.fetch_bag(self.f.reader, names={}), [])

    def test_cancelled_bag_send_does_not_advance_to_other_pages(self):
        self.f.before_reply = lambda command: self.f.stop()
        reader = Q.QueryReader(self.f.reader, lambda: self.f.stopped)
        with self.assertRaises(Q.QueryStopped):
            B.fetch_all_bags(reader, names={})
        self.assertEqual(self.f.commands, [10500])

    def test_registered_bag_and_panel_share_same_snapshot_validator(self):
        bad = dict(page(), item_list=[{"id": 1, "base_id": 100, "quantity": True}])
        with self.assertRaises(ValueError):
            Q.bag_snapshot_rows(bad)
        with patch.object(TR, "ask", return_value=bad):
            result = TR._mk_bag().run(self.f.bot, {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertTrue(all(not row["verified"] for row in result.replies))

    def test_partner_query_preserves_multi_reply_collection_window(self):
        for command in (11000, 11025):
            with self.subTest(command=command):
                client = SimpleNamespace(send=Mock())
                def pump(**options):
                    self.assertNotIn("until", options)
                    return [(command, partner_page())]
                client.pump = pump
                self.assertEqual(TR.ask(client, command), partner_page())

    def test_partner_collects_every_new_group_not_only_the_last_reply(self):
        first = partner_page()["partners"][0]
        second = dict(first, partner_id=2, power=300)
        groups = [partner_page([first]), partner_page([second])]
        self.f.values[11025] = groups[-1]
        self.f.before_reply = lambda command: self.f.bot.cli.frames.extend(
            (command, group) for group in groups)
        evidence = {}
        rows = P.fetch_partners(self.f.reader, log=lambda _: None, evidence=evidence)
        self.assertEqual({row["partner_id"] for row in rows}, {1, 2})
        self.assertEqual(evidence["frames"], 2)
        self.assertEqual(self.f.commands, [11025])

    def test_partner_repeated_id_across_groups_uses_newest_valid_update(self):
        first = partner_page()["partners"][0]
        groups = [partner_page([first]), partner_page([dict(first, power=999)])]
        self.f.values[11025] = groups[-1]
        self.f.before_reply = lambda command: self.f.bot.cli.frames.extend(
            (command, group) for group in groups)
        rows = P.fetch_partners(self.f.reader, log=lambda _: None)
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["power"], 999)

    def test_bad_first_group_is_not_hidden_by_a_good_last_group(self):
        groups = [dict(partner_page(), _dec_err="fixture"), partner_page()]
        self.f.values[11025] = groups[-1]
        self.f.before_reply = lambda command: self.f.bot.cli.frames.extend(
            (command, group) for group in groups)
        with self.assertRaises(ValueError):
            P.fetch_partners(self.f.reader, log=lambda _: None)
        self.assertEqual(self.f.commands, [11025])


class ReadonlyPanelQtTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.f = QueryFixture()
        self.windows, self.events = [], []
        self.source = [self.f.bot]
        self.patches = [
            patch.object(PW, "load_account_pool", return_value=[]),
            patch.object(TF, "make_r", return_value=self.f.reader),
            patch.object(PW, "make_reader", return_value=self.f.reader),
            patch.object(B, "load_item_names", return_value={100: "FixtureItem"}),
            patch.object(QtCore.QThread, "terminate", side_effect=AssertionError("No terminate")),
        ]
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
        self.assertTrue(condition(), "Qt query did not settle")
        self.app.processEvents()

    def root(self, kind):
        spec = ("Partner", "panel_partner", "PartnerPanel") if kind == "partner" else (
            "Bag", "panel_bag", "BagPanel")
        with patch.object(PW, "PANEL_SPECS", [spec]):
            root = PW.GamePanels()
        self.windows.append(root)
        root.attach_bot(self.f.bot)
        return root, root.panels[0][1]

    def standalone(self, kind):
        panel = (P.PartnerPanel if kind == "partner" else B.BagPanel)(
            bot_getter=lambda: self.source[0])
        self.windows.append(panel)
        return panel

    def hold(self):
        entered, release = threading.Event(), threading.Event()
        self.events.append(release)
        threads = []
        def block(command):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
        self.f.before_reply = block
        return entered, release, threads

    def displayed_count(self, panel, kind):
        return len(panel._rows) if kind == "partner" else len(panel._bags["bag"])

    def test_both_buttons_run_off_gui_reserve_host_and_refuse_duplicate(self):
        for kind in ("partner", "bag"):
            with self.subTest(kind=kind):
                root, panel = self.root(kind)
                entered, release, threads = self.hold()
                caller, ticks = threading.get_ident(), []
                timer = QtCore.QTimer(root)
                timer.timeout.connect(lambda: ticks.append(1))
                timer.start(1)
                panel.btn_refresh.click()
                self.spin(entered.is_set)
                self.spin(lambda: len(ticks) >= 2)
                self.assertNotEqual(threads[0], caller)
                self.assertIs(root._panel_operation, panel)
                self.assertFalse(root.btn_logout.isEnabled())
                self.assertFalse(panel.refresh())
                release.set()
                self.spin(lambda: not panel.has_active_work())
                timer.stop()
                self.assertIsNone(root._panel_operation)
                self.assertTrue(panel.btn_refresh.isEnabled())
                self.assertEqual(self.displayed_count(panel, kind), 1)

    def test_root_serial_refresh_can_invoke_disabled_child_and_waits(self):
        for kind in ("partner", "bag"):
            with self.subTest(kind=kind):
                root, panel = self.root(kind)
                entered, release, _ = self.hold()
                done = QtTest.QSignalSpy(root.refresh_finished)
                root.refresh_current()
                self.spin(entered.is_set)
                self.assertEqual(len(done), 0)
                release.set()
                self.spin(lambda: len(done) == 1)
                self.assertEqual(self.displayed_count(panel, kind), 1)
                self.assertTrue(panel.btn_refresh.isEnabled())

    def test_root_close_is_nonblocking_cancels_after_inflight_and_preserves_socket(self):
        for kind in ("partner", "bag"):
            with self.subTest(kind=kind):
                self.f.commands.clear()
                root, panel = self.root(kind)
                root.show()
                entered, release, _ = self.hold()
                panel.btn_refresh.click()
                self.spin(entered.is_set)
                started = time.monotonic()
                self.assertFalse(root.close())
                self.assertLess(time.monotonic() - started, .2)
                release.set()
                self.spin(lambda: root._closed)
                self.assertEqual(len(self.f.commands), 1)
                self.assertEqual(self.displayed_count(panel, kind), 0)
                self.f.bot.close.assert_not_called()
                self.f.bot.cli.close.assert_not_called()

    def test_standalone_close_is_cooperative_without_destroying_live_worker(self):
        for kind in ("partner", "bag"):
            with self.subTest(kind=kind):
                panel = self.standalone(kind)
                panel.show()
                entered, release, _ = self.hold()
                panel.btn_refresh.click()
                self.spin(entered.is_set)
                self.assertFalse(panel.close())
                self.assertTrue(panel.has_active_work())
                release.set()
                self.spin(lambda: not panel.isVisible())
                self.assertEqual(self.displayed_count(panel, kind), 0)
                self.f.bot.close.assert_not_called()

    def test_late_source_change_rejects_results_for_both_panels(self):
        for kind in ("partner", "bag"):
            with self.subTest(kind=kind):
                self.source[0] = self.f.bot
                panel = self.standalone(kind)
                entered, release, _ = self.hold()
                panel.btn_refresh.click()
                self.spin(entered.is_set)
                self.source[0] = SimpleNamespace(cli=object())
                release.set()
                self.spin(lambda: not panel.has_active_work())
                self.assertEqual(self.displayed_count(panel, kind), 0)

    def test_early_bag_result_signal_cannot_apply_or_release_controls(self):
        root, panel = self.root("bag")
        published, release = threading.Event(), threading.Event()
        self.events.append(release)
        def run(worker):
            worker.result = ({"lev": 100, "coin": 1, "activity": 100},
                             {key: [{"base_id": 100, "quantity": 1, "name": "Item"}]
                              for key in B.BAG_ORDER})
            worker.fetched.emit(*worker.result)
            published.set()
            release.wait(4)
        with patch.object(B._FetchWorker, "run", run):
            panel.btn_refresh.click()
            self.spin(published.is_set)
            self.spin(lambda: panel._pending_result is not None)
            self.assertEqual(self.displayed_count(panel, "bag"), 0)
            self.assertIs(root._panel_operation, panel)
            self.assertFalse(panel.btn_refresh.isEnabled())
            release.set()
            self.spin(lambda: not panel.has_active_work())
        self.assertEqual(self.displayed_count(panel, "bag"), 1)
        self.assertNotIn(panel._worker, B._LIVE_WORKERS)

    def test_bag_stop_does_not_wait_for_its_own_or_other_panel_workers(self):
        first, second = self.standalone("bag"), self.standalone("bag")
        entered, release, _ = self.hold()
        first.btn_refresh.click()
        self.spin(entered.is_set)
        second.btn_refresh.click()
        self.spin(lambda: second._worker is not None and second._worker.isRunning())
        started = time.monotonic()
        self.assertFalse(first.stop())
        self.assertLess(time.monotonic() - started, .2)
        self.assertFalse(second._worker.isInterruptionRequested())
        release.set()
        self.spin(lambda: not first.has_active_work() and not second.has_active_work())

    def test_bag_logging_callback_is_only_called_on_gui_thread(self):
        panel = self.standalone("bag")
        threads = []
        panel._log = lambda message: threads.append(threading.get_ident())
        panel.btn_refresh.click()
        self.spin(lambda: not panel.has_active_work())
        self.assertTrue(threads)
        self.assertEqual(set(threads), {threading.get_ident()})

    def test_valid_empty_bag_is_distinct_from_missing_page(self):
        panel = self.standalone("bag")
        for cmd in range(10500, 10504):
            self.f.values[cmd] = dict(page(), item_list=[])
        done = QtTest.QSignalSpy(panel.refresh_finished)
        panel.btn_refresh.click()
        self.spin(lambda: len(done) == 1)
        self.assertTrue(done[0][0])
        self.assertIn("已确认", panel.lb_status.text())
        self.f.values[10500] = None
        panel.btn_refresh.click()
        self.spin(lambda: len(done) == 2)
        self.assertFalse(done[1][0])
        self.assertIn("未", panel.lb_status.text())

    def test_constructor_or_start_failure_restores_reservation_and_button(self):
        for kind, worker in (("partner", P._PartnerFetchWorker), ("bag", B._FetchWorker)):
            for method in ("__init__", "start"):
                with self.subTest(kind=kind, method=method):
                    root, panel = self.root(kind)
                    with patch.object(worker, method, side_effect=RuntimeError("fixture")):
                        self.assertFalse(panel.refresh())
                    self.assertFalse(panel.has_active_work())
                    self.assertIsNone(root._panel_operation)
                    self.assertTrue(panel.btn_refresh.isEnabled())
                    self.assertTrue(root.btn_login.isEnabled())

    def test_partner_initial_power_sort_and_user_sort_survive_refresh(self):
        panel = self.standalone("partner")
        header = panel.table.horizontalHeader()
        self.assertEqual(header.sortIndicatorSection(), P.COL_POWER)
        self.assertEqual(header.sortIndicatorOrder(), QtCore.Qt.DescendingOrder)
        panel.table.sortItems(P.COL_LEV, QtCore.Qt.AscendingOrder)
        panel.btn_refresh.click()
        self.spin(lambda: not panel.has_active_work())
        self.assertEqual(header.sortIndicatorSection(), P.COL_LEV)
        self.assertEqual(header.sortIndicatorOrder(), QtCore.Qt.AscendingOrder)


if __name__ == "__main__":
    unittest.main()
