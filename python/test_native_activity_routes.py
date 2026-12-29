"""Native entry overrides exercised through readers, reward routing and real Qt."""

from copy import deepcopy
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import detail_views as D
import gui_bridge as GB
import query_runtime as Q
import task_feature as TF
import task_runner as TR
import test_detail_runtime as DETAILS
import test_main_daily_entry as MAIN


class NativeGame(DETAILS.DetailSession):
    def __init__(self, bid=93208):
        super().__init__()
        panel, cli, command, kind = Q.NATIVE_ACTIVITY_ROUTES[bid]
        fields = self.client.codec.recv["16601"][0]["fields"]
        self.event = {field["name"]: "" if field["type"] == "string" else 0 for field in fields}
        self.event.update(bid=bid, camp_id=93100 if bid == 93208 else 2611792,
                          panel_type=panel, cli_type=cli, remain_sec=100,
                          title="精英招募" if bid == 93208 else "限時兌換")
        self.state = (
            dict(camp_id=93100, free_time=0, gold_times=0, times=0,
                 start_time=1, end_time=200, must_count=0, lucky_bid=0)
            if kind == "elite" else
            dict(bid=bid, end_time=100, exchange_list=[
                dict(exchange_id=1, limit=1, cnt=0, type=1, discount=100,
                     src_bid=714703, src_num=8000, target_bid=29906, target_num=50)]))
        self.query = command
        self.reader.send = lambda command, values=None, **kwargs: TF._ask(
            self.client, command, values, secs=.003, quiet=0)

    def route(self, command, values):
        self.after_send(command)
        if command == 16601:
            return {"holiday_list": [deepcopy(self.event)]}
        if command == 16602:
            return {"holiday_list": [{"bid": self.event["bid"], "can_get_num": 1}]}
        if command == self.query:
            if values != {"bid": self.event["bid"]}:
                raise AssertionError("Native query requires the actual activity ID")
            return deepcopy(self.state)
        raise AssertionError("No generic placeholder, legacy query, selection, draw or exchange")


class NativeActivityQueryTests(unittest.TestCase):
    def test_both_entries_use_scoped_native_queries_not_legacy_or_placeholder(self):
        for bid in Q.NATIVE_ACTIVITY_ROUTES:
            game = NativeGame(bid)
            value = Q.activity_detail_snapshot(Q.QueryReader(game.reader), bid)
            self.assertEqual(value["route"], "native-readonly")
            self.assertEqual(value["nativeState"], game.state)
            self.assertEqual(game.client.sent, [(16601, {}), (game.query, {"bid": bid})])
            self.assertNotIn("aim_list", value)

    def test_invalid_bid_closed_catalog_changed_panel_or_entry_refuse_before_native_query(self):
        for change in ("panel", "entry", "closed", "campaign", "duplicate"):
            game = NativeGame()
            if change == "panel":
                game.event["panel_type"] = 16
            elif change == "entry":
                game.event["cli_type"] = 15
            elif change == "closed":
                game.event["remain_sec"] = 0
            elif change == "campaign":
                game.event["camp_id"] = 0
            else:
                game.client.handler = lambda command, values: {
                    "holiday_list": [game.event, game.event]}
            with self.subTest(change=change), self.assertRaises(ValueError):
                Q.native_activity_snapshot(game.reader, 93208)
            self.assertEqual(game.client.sent, [(16601, {})])
        game = NativeGame()
        for bid in (True, 1, "93208", None):
            with self.assertRaises(ValueError):
                Q.native_activity_snapshot(game.reader, bid)
        self.assertEqual(game.client.sent, [])

    def test_state_missing_wrong_identity_trailing_expired_or_bad_cost_fails(self):
        cases = ((93208, "missing"), (93208, "campaign"), (93208, "trailing"),
                 (93208, "expired"), (997031, "bid"), (997031, "cost"),
                 (997031, "quota"), (997031, "duplicate"))
        for bid, change in cases:
            game = NativeGame(bid)
            if change == "missing":
                game.state.pop("free_time")
            elif change == "campaign":
                game.state["camp_id"] += 1
            elif change == "trailing":
                game.state["_trailing"] = 0
            elif change == "expired":
                game.state["end_time"] = 100
            elif change == "bid":
                game.state["bid"] = 993206
            elif change == "cost":
                game.state["exchange_list"][0]["src_num"] = 0
            elif change == "quota":
                game.state["exchange_list"][0]["cnt"] = 2
            else:
                game.state["exchange_list"].append(deepcopy(game.state["exchange_list"][0]))
            with self.subTest(bid=bid, change=change), self.assertRaises(ValueError):
                Q.native_activity_snapshot(game.reader, bid)
            self.assertEqual(len(game.client.sent), 2)

    def test_role_socket_stop_transport_or_server_day_change_never_retries(self):
        for change in ("role", "socket", "stop", "transport", "day"):
            game, stopped = NativeGame(), [False]
            reader = Q.QueryReader(game.reader, lambda: stopped[0])
            def after(command):
                if command != 16601:
                    return
                if change == "role":
                    game.bot.role["rid"] += 1
                elif change == "socket":
                    game.client.sock = object()
                elif change == "stop":
                    stopped[0] = True
                elif change == "transport":
                    game.client._transport_err = "synthetic"
                else:
                    game.client.now = lambda: 100000
            game.after_send = after
            with self.subTest(change=change), self.assertRaises(RuntimeError):
                Q.native_activity_snapshot(reader, 93208)
            self.assertEqual(game.client.sent, [(16601, {})])

    def test_ordinary_reward_router_reads_native_state_but_never_selects_or_consumes(self):
        for bid in Q.NATIVE_ACTIVITY_ROUTES:
            game = NativeGame(bid)
            with patch.object(TF, "make_r", return_value=game.reader):
                result = TR._mk_actclaim().run(game.bot, {
                    "params": {"actclaim": {"dry_run": True, "bids": [bid]}},
                    "log": lambda _: None})
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(result.done, 0)
            self.assertEqual([command for command, _ in game.client.sent],
                             [16601, 16602, game.query])
            self.assertTrue(result.replies[0]["manual"])
            self.assertFalse(result.replies[0]["confirmed"])


class NativeActivityQtTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        self.game = NativeGame()
        self.bot = self.game.bot
        self.connect_fixture()
        self.dialogs = []
        self.reader_patch = patch.object(TF, "make_r", return_value=self.game.reader)
        self.reader_patch.start()
        self.addCleanup(self.reader_patch.stop)
        self.addCleanup(self.cleanup_dialogs)

    def cleanup_dialogs(self):
        if self.window.worker is not None:
            self.window.worker.stop()
            self.window.worker.wait(5000)
        self.app.processEvents()
        for dialog in self.dialogs:
            dialog.close()
        self.app.processEvents()

    def detail(self):
        dialog = D.ActivityOneDetail(self.window, self.game.event, self.window)
        self.dialogs.append(dialog)
        return dialog

    def test_real_main_detail_button_renders_native_partner_state_without_enabling_claim(self):
        dialog = self.detail()
        dialog.btn_refresh.click()
        self.spin(lambda: not self.window._operation_active() and not dialog.has_active_work())
        self.assertTrue(dialog.last_result.ok, dialog.last_result.detail)
        self.assertEqual(dialog.info["route"], "native-readonly")
        self.assertEqual(dialog.tb.item(1, 1).text(), "可用")
        self.assertEqual(dialog.tb.item(2, 1).text(), "未选择")
        self.assertFalse(dialog.btn_claim.isEnabled())
        self.assertFalse(dialog._claim())
        self.assertEqual([command for command, _ in self.game.client.sent], [16601, 30300])
        self.assertIs(self.window.get_bot(), self.bot)
        self.assertTrue(self.window.btn_daily.isEnabled())

    def test_real_main_exchange_detail_renders_material_cost_and_prize_not_free_reward(self):
        self.game = NativeGame(997031)
        self.bot = self.game.bot
        self.connect_fixture()
        self.reader_patch.stop()
        self.reader_patch = patch.object(TF, "make_r", return_value=self.game.reader)
        self.reader_patch.start()
        self.addCleanup(self.reader_patch.stop)
        dialog = self.detail()
        dialog.btn_refresh.click()
        self.spin(lambda: not self.window._operation_active() and not dialog.has_active_work())
        self.assertTrue(dialog.last_result.ok, dialog.last_result.detail)
        self.assertEqual(dialog.tb.rowCount(), 1)
        self.assertIn("8000", dialog.tb.item(0, 1).text())
        self.assertIn("50", dialog.tb.item(0, 3).text())
        self.assertFalse(dialog.btn_claim.isEnabled())
        self.assertEqual([command for command, _ in self.game.client.sent], [16601, 29363])

    def test_forced_single_claim_worker_rejects_native_page_before_mutation(self):
        worker = GB.GuiDetailWorker(self.bot, "activity_one_claim", {"bid": 93208})
        results = []
        worker.done.connect(results.append)
        worker.run()
        result = results[0]["detail"]
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertIn("未执行通用领奖", result.detail)
        self.assertEqual([command for command, _ in self.game.client.sent], [16601, 30300])


if __name__ == "__main__":
    unittest.main()
