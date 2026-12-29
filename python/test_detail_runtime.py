"""Actual detail buttons, scoped reward engines and pinned borrowed transport."""

from copy import deepcopy
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtCore, QtWidgets
import activity_rewards as AR
import detail_views as D
import gui_bridge as GB
import query_runtime as Q
import task_feature as TF
import task_runner as TR
from task_registry import TaskResult
import test_main_daily_entry as MAIN
from test_partner_reader_runtime import Client
from test_role_panel_runtime import fixture
import test_reward_runtime as REWARDS
from test_activity_rewards import theme, catalog


def aim(bid=1, state=1):
    return {"bid": bid, "cli_type": 1, "remain_sec": 100, "finish": 1,
            "aim_list": [{"aim": 7, "status": state, "aim_str": "Fixture objective",
                          "item_list": [{"bid": 10001, "num": 2}]}]}


class DetailSession:
    def __init__(self):
        _, source, _, _, _ = fixture()
        self.claimed, self.ack, self.update = False, {"code": 1}, True
        self.after_send = lambda command: None
        self.event = {"bid": 1, "camp_id": 1, "title": "Fixture activity",
                      "panel_type": 16, "remain_sec": 100, "cli_type": 1}
        self.client = Client(handler=self.route)
        self.client.frames = list(source.cli.frames)
        self.client.codec = source.cli.codec
        self.client.now = lambda: 100
        self.client.close = Mock()
        self.bot = SimpleNamespace(cli=self.client, role=dict(source.role), log=lambda _: None,
                                   close=Mock(), ol=SimpleNamespace(fetch_roles=Mock(), connect=Mock()))
        self.reader = TF.RShim(self.client, bot=self.bot)
        self.reader.MIN_GAP = 0

    def route(self, command, values):
        self.after_send(command)
        if command == 16601:
            return {"holiday_list": [dict(self.event)]}
        if command == 16602:
            return {"holiday_list": [{"bid": 1, "can_get_num": 0 if self.claimed else 1}]}
        if command == 16605:
            return {"status": [{"bid": 1, "code": 1, "end_time": 200}]}
        if command == 16603:
            return aim(state=2 if self.claimed else 1)
        if command == 16604:
            if self.update:
                self.claimed = True
            return deepcopy(self.ack)
        raise AssertionError(command)


class ActivityScopeTests(unittest.TestCase):
    activity = REWARDS.RewardRuntimeTests.activity
    detail = REWARDS.RewardRuntimeTests.detail

    def test_explicit_scope_does_not_query_or_claim_another_advertised_activity(self):
        result, calls = self.activity(
            {1: [self.detail(), self.detail(status=2)]}, [{"code": 1}],
            initial={"holiday_list": [{"bid": 1}, {"bid": 2}]},
            ctx={"params": {"actclaim": {"bids": [1]}}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertTrue(all(values.get("bid") == 1 for _, values in calls))

    def test_scoped_theme_handler_receives_only_the_selected_theme_group(self):
        events = {row["bid"]: row for row in (theme(3), theme(7))}
        with patch.object(TR, "state", side_effect=[
                catalog(*events.values()), {"holiday_list": []}]), \
                patch.object(AR, "run_themes", return_value=TaskResult(True, 1, "Fixture")) as run:
            result = TR._mk_actclaim().run(SimpleNamespace(cli=object()), {
                "params": {"actclaim": {"bids": [theme(3)["bid"]]}}, "log": lambda _: None})
        self.assertTrue(result.ok)
        self.assertEqual(set(run.call_args.kwargs["events"]), {theme(3)["bid"]})

    def test_invalid_scope_fails_before_queries_and_empty_scope_is_idle(self):
        for value in ("all", [True], [-1], [1, 1], {}):
            with patch.object(TR, "state") as read:
                result = TR._mk_actclaim().run(SimpleNamespace(), {
                    "params": {"actclaim": {"bids": value}}})
            self.assertFalse(result.ok)
            read.assert_not_called()
        with patch.object(TR, "state") as read:
            result = TR._mk_actclaim().run(SimpleNamespace(), {"params": {"actclaim": {"bids": []}}})
        self.assertTrue(result.ok and result.idle)
        read.assert_not_called()

    def test_closed_selected_activity_is_not_replaced_with_an_open_one(self):
        result, calls = self.activity({}, initial={"holiday_list": [{"bid": 2}]},
                                      ctx={"params": {"actclaim": {"bids": [1]}}})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [])

    def test_corrupt_ack_does_not_count_or_replay_a_mutation(self):
        result, calls = self.activity({1: [self.detail()]},
                                      [{"code": 1, "_trailing": 1}],
                                      ctx={"params": {"actclaim": {"bids": [1]}}})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual([cmd for cmd, _ in calls], [16603, 16604])

    def test_generic_only_requires_one_strictly_scoped_activity(self):
        for scope, flag in ((None, True), (1, True), ([], True), ([1, 2], True), ([1], 1)):
            with patch.object(TR, "state") as read:
                result = TR._mk_actclaim().run(SimpleNamespace(), {
                    "params": {"actclaim": {"bids": scope, "generic_only": flag}}})
            self.assertFalse(result.ok)
            read.assert_not_called()

    def test_generic_only_rejects_special_routes_without_dispatching_handler(self):
        for event in (theme(3), {"bid": 1, "panel_type": 102},
                      {"bid": 993107, "panel_type": 16, "cli_type": 621}):
            with patch.object(TR, "state", side_effect=[
                    catalog(event), {"holiday_list": []}]), \
                    patch.object(AR, "run_themes") as themes, \
                    patch.object(AR, "run_monday_gifts") as monday, \
                    patch.object(TR, "probe_cmd") as query:
                result = TR._mk_actclaim().run(SimpleNamespace(cli=object()), {
                    "params": {"actclaim": {"bids": [event["bid"]], "generic_only": True}}})
            self.assertFalse(result.ok)
            themes.assert_not_called()
            monday.assert_not_called()
            query.assert_not_called()


class DetailSnapshotTests(unittest.TestCase):
    def test_aim_snapshot_distinguishes_empty_from_missing_and_wrong_identity(self):
        reader = SimpleNamespace(send=Mock(), check=Mock())
        reader.send.return_value = dict(aim(), aim_list=[])
        self.assertEqual(Q.activity_aim_snapshot(reader, 1)["aim_list"], [])
        for value in (None, {}, aim(2), dict(aim(), finish=True),
                      dict(aim(), _trailing=1), dict(aim(), aim_list=[aim()["aim_list"][0]] * 2)):
            reader.send.return_value = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                Q.activity_aim_snapshot(reader, 1)

    def test_bad_bid_does_not_send_or_fall_back(self):
        reader = SimpleNamespace(send=Mock())
        for value in (None, True, 0, -1, "1"):
            with self.assertRaises(ValueError):
                Q.activity_aim_snapshot(reader, value)
        reader.send.assert_not_called()

    def test_live_special_activity_placeholder_is_not_verified_progress(self):
        value = dict(aim(), finish=0, aim_list=[
            {"aim": 0, "status": 0, "aim_str": "", "item_list": []}])
        reader = SimpleNamespace(send=Mock(return_value=value), check=Mock())
        with self.assertRaisesRegex(ValueError, "进度未确认"):
            Q.activity_aim_snapshot(reader, 1)

    def test_actual_codec_aims_keep_frontend_condition_and_reward_items(self):
        _, bot, _, _, _ = fixture()
        codec = bot.cli.codec
        value = codec.decode(16603, codec.enc_fields(codec.recv["16603"], aim()))
        reader = SimpleNamespace(send=Mock(return_value=value), check=Mock())
        self.assertEqual(Q.activity_aim_snapshot(reader, 1)["aim_list"][0]["aim_str"],
                         "Fixture objective")

    def test_pinned_bot_preserves_both_io_methods_but_rejects_later_source_change(self):
        game = DetailSession()
        stopped = [False]
        reader = Q.QueryReader(game.reader, lambda: stopped[0])
        bot = Q.PinnedTaskBot(game.bot, reader, lambda _: None)
        self.assertEqual(TR.state(bot.cli, 16601)["holiday_list"][0]["bid"], 1)
        self.assertEqual(bot.ask(16603, {"bid": 1}, want={16603})[0][1]["bid"], 1)
        before = list(game.client.sent)
        stopped[0] = True
        with self.assertRaises(Q.QueryStopped):
            bot.cli.send(16604, {"bid": 1, "aim": 7, "arg": 0})
        self.assertEqual(game.client.sent, before)
        game.bot.ol.fetch_roles.assert_not_called()
        game.client.close.assert_not_called()


class DetailMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        self.game = DetailSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.dialogs = []
        original = TF._ask
        def immediate(client, command, values=None, **options):
            options["quiet"] = 0
            return original(client, command, values, **options)
        self.extra = [
            patch.object(TF, "make_r", return_value=self.game.reader),
            patch.object(TF, "_ask", side_effect=immediate),
        ]
        for item in self.extra:
            item.start()
        self.addCleanup(self.cleanup_details)

    def cleanup_details(self):
        for release in self.events:
            release.set()
        if self.window.worker is not None:
            self.window.worker.stop()
            self.window.worker.wait(5000)
        self.app.processEvents()
        for dialog in reversed(self.dialogs):
            dialog.close()
            dialog.deleteLater()
        self.app.processEvents()
        for item in reversed(self.extra):
            item.stop()

    def dialog(self, kind):
        if kind == "resources":
            dialog = D.ResourceDetail(self.window, owner=self.window)
        elif kind == "group":
            dialog = D.ActivityDetail(self.window, "other", "Fixture", [self.game.event], {1: 1},
                                      owner=self.window)
        else:
            dialog = D.ActivityOneDetail(self.window, self.game.event, self.window)
        self.dialogs.append(dialog)
        return dialog

    def settle(self, dialog):
        self.spin(lambda: not self.window._operation_active() and not dialog.has_active_work())

    def test_actual_resource_button_uses_valid_current_push_without_reinitializing(self):
        dialog = self.dialog("resources")
        dialog.btn_refresh.click()
        self.settle(dialog)
        self.assertTrue(dialog.last_result.ok)
        self.assertEqual(len(dialog.res), 44)
        self.assertEqual(self.game.client.sent, [])
        self.assertIs(self.window.get_bot(), self.bot)

    def test_aim_button_runs_background_and_renders_frontend_columns(self):
        dialog = self.dialog("aims")
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        threads = []
        def query(*args):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query):
            dialog.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertNotEqual(threads, [threading.get_ident()])
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(dialog.btn_refresh.isEnabled())
            self.window.on_simple_daily()
            self.assertEqual(self.window._worker_mode, "detail")
            release.set()
            self.settle(dialog)
        self.assertTrue(dialog.last_result.ok)
        self.assertEqual(dialog.tb.item(0, 1).text(), "Fixture objective")
        self.assertEqual(dialog.tb.item(0, 2).text(), "可领取")

    def test_group_refresh_updates_dashboard_without_claims(self):
        dialog = self.dialog("group")
        dialog.btn_refresh.click()
        self.settle(dialog)
        self.assertTrue(dialog.last_result.ok)
        self.assertEqual([cmd for cmd, _ in self.game.client.sent], [16601, 16605, 16602])
        self.assertEqual(self.window.dash._claimable, {1: 1})

    def test_actual_group_claim_runs_registered_engine_and_rechecks_status(self):
        dialog = self.dialog("group")
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            dialog.btn_claim.click()
            self.settle(dialog)
        self.assertTrue(dialog.last_result.ok, dialog.last_result.detail)
        self.assertEqual(dialog.last_result.done, 1)
        calls = [cmd for cmd, _ in self.game.client.sent]
        self.assertEqual(calls[:5], [16601, 16602, 16603, 16604, 16603])
        self.assertEqual(calls.count(16604), 1)
        self.assertEqual(dialog.claimable, {})
        self.game.bot.ol.fetch_roles.assert_not_called()
        self.game.client.close.assert_not_called()

    def test_unknown_claim_does_not_retry_or_query_a_fake_success(self):
        dialog = self.dialog("group")
        self.game.ack = None
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            dialog.btn_claim.click()
            self.settle(dialog)
        self.assertFalse(dialog.last_result.ok)
        self.assertEqual(dialog.last_result.done, 0)
        self.assertEqual([cmd for cmd, _ in self.game.client.sent], [16601, 16602, 16603, 16604])
        self.assertIn("未完成", dialog.lb_status.text())

    def test_accepted_claim_without_changed_state_is_not_confirmed(self):
        dialog = self.dialog("group")
        self.game.update = False
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            dialog.btn_claim.click()
            self.settle(dialog)
        self.assertFalse(dialog.last_result.ok)
        self.assertEqual(dialog.last_result.done, 0)
        self.assertEqual([cmd for cmd, _ in self.game.client.sent].count(16604), 1)

    def test_no_confirmation_or_stale_role_dialog_never_sends(self):
        dialog = self.dialog("group")
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.No):
            dialog.btn_claim.click()
        self.assertEqual(self.game.client.sent, [])
        self.window.bot = SimpleNamespace(role=dict(self.bot.role), close=Mock())
        self.assertFalse(dialog.request("activity_claim", {"bids": [1]}))
        self.assertEqual(self.game.client.sent, [])

    def test_two_open_detail_dialogs_share_main_reservation_and_stop(self):
        first, second = self.dialog("aims"), self.dialog("resources")
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query):
            first.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(second.refresh())
            first.btn_stop.click()
            release.set()
            self.settle(first)
        self.assertFalse(first.last_result.ok)
        self.assertEqual(self.game.client.sent, [])
        self.assertTrue(self.window.btn_daily.isEnabled())

    def test_dialog_close_waits_nonblocking_without_closing_borrowed_socket(self):
        dialog = self.dialog("aims")
        dialog.show()
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query):
            dialog.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(dialog.close())
            release.set()
            self.spin(lambda: not dialog.isVisible() and not dialog.has_active_work())
        self.game.client.close.assert_not_called()
        self.bot.close.assert_not_called()

    def test_early_done_does_not_apply_or_unlock_before_thread_finish(self):
        dialog = self.dialog("resources")
        published, release = self.event(), self.event()
        def run(worker):
            worker.snapshot = {"assets": self.game.reader.assets()}
            worker.done.emit({"detail": TaskResult(True, 0, "Fixture")})
            published.set()
            release.wait(4)
        with patch.object(GB.GuiDetailWorker, "run", run):
            dialog.btn_refresh.click()
            self.spin(published.is_set)
            self.assertTrue(dialog.has_active_work())
            self.assertEqual(dialog.res, {})
            self.assertFalse(self.window.btn_daily.isEnabled())
            release.set()
            self.settle(dialog)
        self.assertEqual(len(dialog.res), 44)

    def test_start_failure_releases_both_main_and_detail_controls(self):
        dialog = self.dialog("resources")
        for method in ("__init__", "start"):
            with patch.object(GB.GuiDetailWorker, method, side_effect=RuntimeError("Fixture")):
                self.assertFalse(dialog.refresh())
            self.assertFalse(self.window._operation_active())
            self.assertFalse(dialog.has_active_work())
            self.assertTrue(dialog.btn_refresh.isEnabled())
            self.assertTrue(self.window.btn_daily.isEnabled())

    def test_late_connection_change_does_not_replace_previous_data(self):
        dialog = self.dialog("aims")
        dialog.tb.insertRow(0)
        dialog.tb.setItem(0, 0, QtWidgets.QTableWidgetItem("Previous"))
        self.game.after_send = lambda command: setattr(self.bot, "cli", object())
        dialog.btn_refresh.click()
        self.settle(dialog)
        self.assertFalse(dialog.last_result.ok)
        self.assertEqual(dialog.tb.item(0, 0).text(), "Previous")

    def test_partial_claim_failure_keeps_the_verified_count_in_dialog(self):
        dialog = self.dialog("group")
        partial = TaskResult(False, 1, "Fixture later result unknown", [{"confirmed": True}])
        with patch.object(TR.Runner, "run_task", return_value=partial), \
                patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            dialog.btn_claim.click()
            self.settle(dialog)
        self.assertEqual(dialog.last_result.done, 1)
        self.assertFalse(dialog.last_result.ok)
        self.assertIn("已独立确认 1 项", dialog.lb_status.text())

    def test_main_close_waits_for_a_detail_operation_before_closing_transport(self):
        dialog = self.dialog("aims")
        self.window.show()
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query):
            dialog.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.close())
            self.bot.close.assert_not_called()
            release.set()
            self.spin(lambda: not self.window.isVisible())
        self.assertFalse(dialog.has_active_work())
        self.bot.close.assert_called_once()

    def test_parent_dialog_close_stops_and_waits_for_its_busy_child(self):
        parent, child = self.dialog("group"), self.dialog("aims")
        parent.push(child)
        parent.show()
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query):
            child.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(parent.close())
            release.set()
            self.spin(lambda: not parent.isVisible())
        self.assertFalse(child.isVisible())
        self.assertFalse(child.last_result.ok)

    def test_error_after_start_preserves_live_worker_and_dialog_reservation(self):
        dialog = self.dialog("aims")
        entered, release = self.event(), self.event()
        original_query, original_start = Q.activity_aim_snapshot, GB.GuiDetailWorker.start
        def query(*args):
            entered.set()
            release.wait(4)
            return original_query(*args)
        def start(worker):
            original_start(worker)
            entered.wait(2)
            raise RuntimeError("Fixture post-start failure")
        with patch.object(Q, "activity_aim_snapshot", side_effect=query), \
                patch.object(GB.GuiDetailWorker, "start", start):
            self.assertFalse(dialog.refresh())
            self.assertTrue(dialog.has_active_work())
            self.assertTrue(self.window._operation_active())
            self.assertFalse(dialog.btn_refresh.isEnabled())
            release.set()
            self.settle(dialog)
        self.assertFalse(dialog.last_result.ok)

    def test_denied_detail_authorization_never_sends_or_marks_success(self):
        dialog = self.dialog("resources")
        with patch.object(MAIN.LG, "check", return_value=(False, "fake", "Fixture")):
            dialog.btn_refresh.click()
            self.settle(dialog)
        self.assertFalse(dialog.last_result.ok)
        self.assertEqual(dialog.res, {})
        self.assertEqual(self.game.client.sent, [])

    def test_client_condition_markup_is_readable_with_a_full_text_tooltip(self):
        dialog = self.dialog("aims")
        value = aim()
        value["aim_list"][0]["aim_str"] = "累計登陸<div fontcolor=#00ff00>6天</div>"
        dialog.apply_snapshot(value)
        item = dialog.tb.item(0, 1)
        self.assertNotIn("<", item.text())
        self.assertIn("6天", item.text())
        self.assertEqual(item.toolTip(), item.text())

    def ready_single(self):
        parent = self.dialog("group")
        from activity_cadence import split
        groups, _ = split([self.game.event], ends={1: {"code": 1, "end_time": 200}})
        parent.kind = next(kind for kind, rows in groups.items() if rows)
        parent.tb.cellDoubleClicked.emit(0, 0)
        child = parent._child
        self.dialogs.append(child)
        child.btn_refresh.click()
        self.settle(child)
        self.assertTrue(child.btn_claim.isEnabled())
        self.game.client.sent.clear()
        return parent, child

    def test_single_activity_button_runs_scoped_engine_and_updates_all_three_views(self):
        parent, child = self.ready_single()
        original_acts = list(parent.acts)
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes) as confirm:
            child.btn_claim.click()
            self.settle(child)
        confirm.assert_called_once()
        self.assertTrue(child.last_result.ok, child.last_result.detail)
        self.assertEqual(child.last_result.done, 1)
        self.assertEqual(child.tb.item(0, 2).text(), "已领取")
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertEqual(parent.acts, original_acts)
        self.assertEqual(parent.claimable, {})
        self.assertEqual(self.window.dash._claimable, {})
        self.assertIn("独立确认领取 1 项", child.lb_status.text())
        calls = self.game.client.sent
        self.assertEqual([cmd for cmd, _ in calls][:6],
                         [16603, 16601, 16602, 16603, 16604, 16603])
        self.assertEqual([values for cmd, values in calls if cmd == 16604],
                         [{"bid": 1, "aim": 7, "arg": 0}])
        self.game.client.close.assert_not_called()
        self.game.bot.ol.connect.assert_not_called()

    def test_single_claim_no_confirmation_or_no_refreshed_info_never_sends(self):
        child = self.dialog("aims")
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertFalse(child._claim())
        _, child = self.ready_single()
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.No):
            child.btn_claim.click()
        self.assertEqual(self.game.client.sent, [])

    def test_single_refresh_failure_disables_previously_ready_claim(self):
        _, child = self.ready_single()
        with patch.object(Q, "activity_aim_snapshot", side_effect=ValueError("Fixture bad reply")):
            child.btn_refresh.click()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertIsNone(child.info)
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertEqual(child.tb.item(0, 2).text(), "可领取")
        self.assertFalse(child._claim())
        self.assertEqual(self.game.client.sent, [])

    def test_single_claim_unknown_ack_and_unchanged_poststate_never_count_or_replay(self):
        for ack, update in ((None, True), ({"code": 1}, False)):
            self.game.claimed = False
            _, child = self.ready_single()
            self.game.ack, self.game.update = ack, update
            with patch.object(QtWidgets.QMessageBox, "question",
                              return_value=QtWidgets.QMessageBox.Yes):
                child.btn_claim.click()
                self.settle(child)
            self.assertFalse(child.last_result.ok)
            self.assertEqual(child.last_result.done, 0)
            self.assertIsNone(child.info)
            self.assertFalse(child.btn_claim.isEnabled())
            self.assertEqual([cmd for cmd, _ in self.game.client.sent].count(16604), 1)

    def test_single_claim_placeholder_is_rejected_before_registry_or_mutation(self):
        _, child = self.ready_single()
        with patch.object(Q, "activity_aim_snapshot", side_effect=ValueError("进度未确认")), \
                patch.object(TR.Runner, "run_task") as run, \
                patch.object(QtWidgets.QMessageBox, "question",
                             return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        run.assert_not_called()
        self.assertEqual(self.game.client.sent, [])

    def test_single_claim_later_registry_placeholder_is_also_rejected_before_mutation(self):
        _, child = self.ready_single()
        original = self.game.route
        reads = []
        def route(command, values):
            value = original(command, values)
            if command == 16603:
                reads.append(command)
                if len(reads) > 1:
                    value["aim_list"] = [{"aim": 0, "status": 1, "aim_str": "", "item_list": []}]
            return value
        self.game.client.handler = route
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertEqual(child.last_result.done, 0)
        self.assertNotIn(16604, [cmd for cmd, _ in self.game.client.sent])

    def test_single_claim_partial_confirmation_survives_overview_refresh_failure(self):
        _, child = self.ready_single()
        with patch.object(Q, "dashboard_snapshot", side_effect=ValueError("Fixture overview failed")), \
                patch.object(QtWidgets.QMessageBox, "question",
                             return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertEqual(child.last_result.done, 1)
        self.assertIn("已独立确认 1 项", child.lb_status.text())
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertEqual([cmd for cmd, _ in self.game.client.sent].count(16604), 1)

    def test_single_claim_busy_stop_preserves_reservation_until_real_finish(self):
        _, child = self.ready_single()
        entered, release = self.event(), self.event()
        original = Q.activity_aim_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(Q, "activity_aim_snapshot", side_effect=query), \
                patch.object(QtWidgets.QMessageBox, "question",
                             return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.spin(entered.is_set)
            self.assertTrue(child.has_active_work())
            self.assertFalse(child.btn_claim.isEnabled())
            self.assertFalse(self.window.btn_daily.isEnabled())
            child.btn_stop.click()
            self.assertTrue(child.has_active_work())
            release.set()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertEqual(self.game.client.sent, [])
        self.assertFalse(child.btn_claim.isEnabled())

    def test_single_claim_special_panel_cannot_enable_generic_button(self):
        child = self.dialog("aims")
        child.act = dict(child.act, panel_type=102)
        child.apply_snapshot(aim())
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertFalse(child._claim())


if __name__ == "__main__":
    unittest.main()
