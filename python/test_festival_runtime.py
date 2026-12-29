"""Dedicated current-camp task fixtures, real Codec, registered engines and Qt."""

from copy import deepcopy
from pathlib import Path
import importlib.util
import sys
import threading
import unittest
from unittest.mock import patch

from PyQt5 import QtWidgets
import activity_hub as AH
import festival_runtime as F
import query_runtime as Q
import task_feature as TF
import task_runner as TR
import test_detail_runtime as D
from task_registry import TaskResult


def quest(ident=13790, finish=1, **changes):
    return dict({"id": ident, "finish": finish, "end_time": 200, "finish_time": 0,
                 "progress": [{"id": 1, "finish": 1, "target": 0, "target_val": 1, "value": 1}]},
                **changes)


class FestivalSession(D.DetailSession):
    def __init__(self):
        super().__init__()
        self.event.update(bid=93018, camp_id=80632, panel_type=102, cli_type=55,
                          title="盛典活躍挑戰")
        self.rows = [quest(), quest(13791, 0)]
        self.camp, self.update, self.ack = 80632, True, {"code": 1, "id": 13790, "msg": ""}
        self.after_reply = lambda command: None

    def route(self, command, values):
        self.after_send(command)
        if command == 16601:
            value = {"holiday_list": [dict(self.event)]}
        elif command == 16602:
            value = {"holiday_list": [{"bid": 93018,
                                      "can_get_num": sum(row["finish"] == 1 for row in self.rows)}]}
        elif command == 16605:
            value = {"status": [{"bid": 93018, "code": 1, "end_time": 200}]}
        elif command in (24810, 24813):
            value = {"camp_id": self.camp, "quest_list": deepcopy(self.rows)}
        elif command in (24812, 24814):
            if self.update:
                for row in self.rows:
                    if row["id"] == values["id"]:
                        row["finish"] = 2
            value = deepcopy(self.ack)
            if value and value.get("id") == 13790 and values["id"] != 13790:
                value["id"] = values["id"]
        else:
            raise AssertionError(command)
        self.after_reply(command)
        return value


class FestivalRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.game = FestivalSession()
        self.stop = False
        self.reader = Q.QueryReader(self.game.reader, lambda: self.stop)
        original = TF._ask
        def immediate(client, command, values=None, **options):
            options["quiet"] = 0
            return original(client, command, values, **options)
        if not hasattr(self, "_ask_patch"):
            self._ask_patch = patch.object(TF, "_ask", side_effect=immediate)
            self._ask_patch.start()
            self.addCleanup(self._ask_patch.stop)

    def run_task(self, params=None):
        with patch.object(TF, "make_r", return_value=self.game.reader):
            return TF.mk_festival().run(self.game.bot, {
                "params": {"festival": params or {}}, "log": lambda _: None,
                "stop": lambda: self.stop})

    def sent(self):
        return [code for code, _ in self.game.client.sent]

    def test_snapshot_uses_current_catalog_camp_client_text_and_all_reward_items(self):
        value = F.snapshot(self.reader)
        self.assertEqual(self.sent(), [16601, 24810])
        self.assertEqual(value["camp_id"], 80632)
        self.assertIn("每日登錄游戲", value["aim_list"][0]["aim_str"])
        self.assertIn("1/1", value["aim_list"][0]["aim_str"])
        self.assertEqual(value["aim_list"][0]["item_list"],
                         [{"bid": 3, "num": 50}, {"bid": 714703, "num": 200}])
        self.assertEqual(value["aim_list"][1]["status"], 0)

    def test_actual_codec_task_snapshot_contract(self):
        value = {"camp_id": 80632, "quest_list": [quest()]}
        codec = self.game.client.codec
        raw = codec.enc_fields(codec.recv["24810"], value)
        self.assertEqual(F.quest_rows(codec.decode(24810, raw), 80632)[13790], quest())

    def test_exercise_claim_uses_its_own_commands_and_readback(self):
        self.game.event.update(bid=F.EXERCISE_BID, cli_type=15, title="Active challenge")
        result = F.run_festival(self.reader, activity_bid=F.EXERCISE_BID)
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.sent(), [16601, 24813, 24814, 16601, 24813])

    def test_exercise_wrong_camp_never_claims(self):
        self.game.event.update(bid=F.EXERCISE_BID, cli_type=15)
        self.game.camp += 1
        result = F.run_festival(self.reader, activity_bid=F.EXERCISE_BID)
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(), [16601, 24813])

    def test_bad_catalog_identity_and_closed_activity_do_not_query_tasks(self):
        for changes in ({"bid": 93019}, {"camp_id": True}, {"panel_type": 16},
                        {"cli_type": 56}, {"remain_sec": 0}, {"title": ""}):
            self.setUp()
            self.game.event.update(changes)
            result = self.run_task()
            self.assertFalse(result.ok)
            self.assertEqual(self.sent(), [16601])

    def test_duplicate_catalog_and_bad_task_header_reject_partial_progress(self):
        for value in ({}, None, {"holiday_list": [self.game.event] * 2},
                      {"holiday_list": [self.game.event], "_trailing": 1}):
            with self.assertRaises(ValueError):
                F.catalog_event(value)
        for value in ({}, None, {"camp_id": True, "quest_list": []},
                      {"camp_id": 80633, "quest_list": []},
                      {"camp_id": 80632, "quest_list": None},
                      {"camp_id": 80632, "quest_list": [quest()] * 2}):
            with self.assertRaises(ValueError):
                F.quest_rows(value, 80632)

    def test_empty_valid_tasks_differ_from_missing_reply(self):
        self.game.rows = []
        result = self.run_task()
        self.assertTrue(result.ok and result.idle)
        self.assertEqual(result.done, 0)
        self.assertNotIn(24812, self.sent())
        self.assertEqual(F.quest_rows({"camp_id": 80632, "quest_list": []}, 80632), {})

    def test_invalid_typed_task_fields_and_progress_reject_entire_snapshot(self):
        bad = [quest(id=True), quest(finish=True), quest(finish=4),
               quest(end_time=-1), quest(finish_time="1"), quest(progress=None),
               quest(progress=[quest()["progress"][0]] * 2)]
        for field in ("target", "target_val", "value", "id", "finish"):
            row = quest()
            row["progress"][0][field] = True
            bad.append(row)
        for row in bad:
            with self.subTest(row=row), self.assertRaises(ValueError):
                F.quest_rows({"camp_id": 80632, "quest_list": [quest(13791), row]}, 80632)

    def test_missing_camp_config_claims_server_ready_without_guessing_rewards(self):
        with patch.object(F, "load_config", return_value={"1_13790": {"id": 13790}}):
            result = self.run_task()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.sent().count(24812), 1)

    def test_invalid_config_reward_or_description_never_claims(self):
        original = F.load_config()
        for changes in ({"award": []}, {"award": [[True, 50]]}, {"desc": ""},
                        {"award": [[3, 0]]}, {"camp_id": 80633}):
            config = deepcopy(original)
            config["80632_13790"].update(changes)
            with patch.object(F, "load_config", return_value=config):
                result = self.run_task()
            self.assertFalse(result.ok)
            self.assertNotIn(24812, self.sent())

    def test_registered_festival_requires_ack_and_same_camp_independent_status2(self):
        result = self.run_task()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.sent(), [16601, 24810, 24812, 16601, 24810])
        self.assertEqual(result.replies[-1], {
            "cmd": 24812, "camp_id": 80632, "id": 13790, "end_time": 200, "confirmed": True})

    def test_rejected_unknown_trailing_wrong_task_ack_never_replays_or_counts(self):
        for ack in (None, {}, {"code": True, "id": 13790},
                    {"code": 256, "id": 13790}, {"code": 1, "id": 13791},
                    {"code": 1, "id": 13790, "_trailing": 1}):
            self.setUp()
            self.game.ack = ack
            result = self.run_task()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.sent(), [16601, 24810, 24812])

    def test_ack_without_state_change_or_disappeared_task_is_not_confirmed(self):
        for missing in (False, True):
            self.setUp()
            self.game.update = False
            if missing:
                self.game.after_reply = lambda cmd: self.game.rows.clear() if cmd == 24812 else None
            result = self.run_task()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.sent().count(24812), 1)

    def test_camp_change_after_mutation_is_failure_without_replay(self):
        self.game.after_reply = lambda cmd: setattr(self.game, "camp", 80633) if cmd == 24812 else None
        result = self.run_task()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.sent().count(24812), 1)

    def test_expected_camp_mismatch_never_claims_a_different_current_period(self):
        result = self.run_task({"expected_camp": 80633})
        self.assertFalse(result.ok)
        self.assertNotIn(24812, self.sent())

    def test_task_reset_deadline_change_cannot_count_as_same_task_confirmation(self):
        def change(command):
            if command == 24812:
                self.game.rows[0]["end_time"] = 300
        self.game.after_reply = change
        result = self.run_task()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.sent().count(24812), 1)

    def test_partial_confirmed_count_survives_later_failure(self):
        self.game.rows[1]["finish"] = 1
        original = self.game.route
        claims = []
        def route(cmd, values):
            if cmd == 24812:
                claims.append(values["id"])
                if len(claims) == 2:
                    return None
            return original(cmd, values)
        self.game.client.handler = route
        result = self.run_task()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(claims, [13790, 13791])
        self.assertEqual(sum(row.get("confirmed") is True for row in result.replies), 1)

    def test_zero_budget_dry_and_expired_or_unfinished_tasks_never_mutate(self):
        for params in ({"max_claim": 0}, {"dry_run": True}):
            result = self.run_task(params)
            self.assertTrue(result.ok, result.detail)
            self.assertNotIn(24812, self.sent())
        for row in (quest(finish=0), quest(finish=2), quest(finish=3), quest(end_time=100)):
            self.game.rows = [row]
            result = self.run_task()
            self.assertTrue(result.ok and result.idle)
            self.assertNotIn(24812, self.sent())

    def test_invalid_parameters_never_query(self):
        for params in ([], {"dry_run": 1}, {"max_claim": True}, {"max_claim": -1},
                       {"max_claim": 201}, {"max_claim": "1"}):
            result = F.run_festival(self.reader, params)
            self.assertFalse(result.ok)
            self.assertEqual(self.sent(), [])

    def test_cancel_before_query_and_after_ack_does_not_replay(self):
        self.stop = True
        self.assertFalse(self.run_task().ok)
        self.assertEqual(self.sent(), [])
        self.stop = False
        self.game.after_reply = lambda cmd: setattr(self, "stop", True) if cmd == 24812 else None
        result = self.run_task()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.sent(), [16601, 24810, 24812])

    def test_changed_client_after_task_read_never_claims_or_reconnects(self):
        self.game.after_reply = lambda cmd: setattr(self.game.bot, "cli", object()) if cmd == 24810 else None
        result = self.run_task()
        self.assertFalse(result.ok)
        self.assertNotIn(24812, self.sent())
        self.game.bot.ol.connect.assert_not_called()
        self.game.client.close.assert_not_called()

    def test_catalog_scoped_activity_engine_routes_to_same_dedicated_runtime(self):
        with patch.object(TF, "make_r", return_value=self.game.reader), \
                patch.object(TR, "state", side_effect=lambda cli, cmd: self.game.route(cmd, {})):
            result = TR._mk_actclaim().run(self.game.bot, {
                "params": {"actclaim": {"bids": [93018]}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertNotIn(16603, self.sent())

    def test_legacy_hub_delegates_and_never_guesses_status_fields(self):
        count, records = AH.handle_quest(self.game.reader, self.game.event, dry=False)
        self.assertEqual(count, 1)
        self.assertTrue(records[-1]["ok"])
        self.assertEqual(self.sent().count(24812), 1)
        self.game.client.sent.clear()
        count, records = AH.handle_quest(self.game.reader, {"bid": 93019}, dry=False)
        self.assertEqual(count, 0)
        self.assertFalse(records[-1]["ok"])
        self.assertEqual(self.sent(), [])

    def test_composite_keeps_festival_toggle_and_propagates_verified_failure(self):
        partial = TaskResult(False, 2, "Fixture partial", [{"confirmed": True}])
        with patch.object(TF, "make_r", return_value=self.game.reader), \
                patch.object(F, "run_festival", return_value=partial):
            result = TF.mk_festivalclaim().run(self.game.bot, {
                "params": {"festivalclaim": {"do_holiday": True, "do_hook": True}},
                "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual(self.sent(), [])

    def test_composite_off_is_noop_and_dry_is_readonly(self):
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TF.mk_festivalclaim().run(self.game.bot, {"params": {
                "festivalclaim": {"do_festival": False, "do_holiday": False, "do_hook": False}}})
            self.assertTrue(result.ok and result.idle)
            self.assertEqual(self.sent(), [])
            result = TF.mk_festivalclaim().run(self.game.bot, {"params": {
                "festivalclaim": {"dry_run": True, "do_holiday": False, "do_hook": False}}})
            self.assertTrue(result.ok and result.skipped)
            self.assertNotIn(24812, self.sent())

    def test_composite_other_activities_are_explicitly_scoped_without_festival_replay(self):
        seen = []
        def claim(bot, ctx):
            seen.append(ctx["params"]["actclaim"])
            return TaskResult(True, 1, "Fixture generic")
        from task_registry import Task
        other = dict(self.game.event, bid=1, panel_type=16)
        original = self.game.route
        def route(command, values):
            return {"holiday_list": [self.game.event, other]} if command == 16601 else original(command, values)
        self.game.client.handler = route
        with patch.object(TF, "make_r", return_value=self.game.reader), \
                patch.object(TR, "build_tasks", return_value={
                    "actclaim": Task("actclaim", "Fixture", "Fixture", claim)}):
            result = TF.mk_festivalclaim().run(self.game.bot, {"params": {
                "festivalclaim": {"do_festival": False, "do_hook": False}}})
        self.assertTrue(result.ok)
        self.assertEqual(seen, [{"dry_run": False, "bids": [1], "generic_only": False}])
        self.assertEqual(self.sent(), [16601])

    def test_composite_actual_generic_engine_requires_ack_then_poststate(self):
        for update in (True, False):
            game = D.DetailSession()
            game.update = update
            with patch.object(TF, "make_r", return_value=game.reader):
                result = TF.mk_festivalclaim().run(game.bot, {"params": {
                    "festivalclaim": {"do_festival": False, "do_hook": False}},
                    "log": lambda _: None})
            self.assertEqual(result.ok, update, result.detail)
            self.assertEqual(result.done, int(update))
            self.assertEqual([cmd for cmd, _ in game.client.sent].count(16604), 1)
            self.assertEqual([cmd for cmd, _ in game.client.sent][-1], 16603)

    def test_composite_cancellation_and_bad_boolean_never_start_queries(self):
        for key in ("dry_run", "do_festival", "do_holiday", "do_hook"):
            with patch.object(TF, "make_r", return_value=self.game.reader):
                result = TF.mk_festivalclaim().run(self.game.bot, {"params": {
                    "festivalclaim": {key: 1}}})
            self.assertFalse(result.ok)
            self.assertEqual(self.sent(), [])
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TF.mk_festivalclaim().run(self.game.bot, {"stop": lambda: True})
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(), [])


class FestivalGuiTests(unittest.TestCase):
    setUpClass = classmethod(D.DetailMainTests.setUpClass.__func__)
    cleanup_window = D.DetailMainTests.cleanup_window
    connect_fixture = D.DetailMainTests.connect_fixture
    spin = D.DetailMainTests.spin
    event = D.DetailMainTests.event
    cleanup_details = D.DetailMainTests.cleanup_details
    settle = D.DetailMainTests.settle
    dialog = D.DetailMainTests.dialog

    def setUp(self):
        D.DetailMainTests.setUp(self)
        self.game = FestivalSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.extra.append(patch.object(TF, "make_r", return_value=self.game.reader))
        self.extra[-1].start()

    def test_actual_detail_refresh_and_claim_sync_parent_and_homepage(self):
        parent = self.dialog("group")
        from activity_cadence import split
        groups, _ = split([self.game.event], ends={93018: {"code": 1, "end_time": 200}})
        parent.kind = next(kind for kind, rows in groups.items() if rows)
        parent.tb.cellDoubleClicked.emit(0, 0)
        child = parent._child
        self.dialogs.append(child)
        child.btn_refresh.click()
        self.settle(child)
        self.assertTrue(child.last_result.ok, child.last_result.detail)
        self.assertIn("每日登錄游戲", child.tb.item(0, 1).text())
        self.assertTrue(child.btn_claim.isEnabled())
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.settle(child)
        self.assertTrue(child.last_result.ok, child.last_result.detail)
        self.assertEqual(child.last_result.done, 1)
        self.assertEqual(child.tb.item(0, 2).text(), "已领取")
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertEqual(parent.claimable, {})
        self.assertEqual(self.window.dash._claimable, {})
        self.assertNotIn(16603, [cmd for cmd, _ in self.game.client.sent])
        self.assertNotIn(16604, [cmd for cmd, _ in self.game.client.sent])

    def test_detail_query_runs_off_gui_and_cancellation_preserves_transport(self):
        child = self.dialog("aims")
        entered, release, threads = self.event(), self.event(), []
        original = F.snapshot
        def read(reader):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(reader)
        with patch.object(F, "snapshot", side_effect=read):
            child.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertNotEqual(threads, [threading.get_ident()])
            self.assertFalse(self.window.btn_daily.isEnabled())
            child.btn_stop.click()
            release.set()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertFalse(child.btn_claim.isEnabled())
        self.assertEqual(self.game.client.sent, [])
        self.game.client.close.assert_not_called()

    def test_expired_tasks_render_frontend_state_instead_of_throwing(self):
        self.game.rows[0]["finish"] = 3
        child = self.dialog("aims")
        child.btn_refresh.click()
        self.settle(child)
        self.assertTrue(child.last_result.ok)
        self.assertEqual(child.tb.item(0, 2).text(), "已过期")
        self.assertFalse(child.btn_claim.isEnabled())

    def test_refreshed_camp_change_before_claim_refuses_new_period(self):
        child = self.dialog("aims")
        child.btn_refresh.click()
        self.settle(child)
        self.game.event["camp_id"] = self.game.camp = 80635
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes):
            child.btn_claim.click()
            self.settle(child)
        self.assertFalse(child.last_result.ok)
        self.assertEqual(child.last_result.done, 0)
        self.assertNotIn(24812, [cmd for cmd, _ in self.game.client.sent])


class FestivalExportTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tools = Path(__file__).resolve().parents[1] / "tools"
        spec = importlib.util.spec_from_file_location("festival_export_fixture", tools / "export_festival_data.py")
        cls.exporter = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.exporter)

    def test_real_export_matches_declared_hotfix_entries_and_lua_last_assignment(self):
        root = Path(__file__).resolve().parents[1]
        rows, layers, evidence = self.exporter.extract(
            (root / "hotfix/config/holiday_lanterm_adventure_data.luac").read_bytes())
        bundled = F.load_config()
        self.assertTrue(all(bundled.get(key) == row for key, row in rows.items()
                            if row["camp_id"] != 999036))
        self.assertEqual(layers, 1)
        self.assertEqual(len(rows), 5899)
        self.assertEqual(evidence["declaredLiterals"], 5903)
        self.assertEqual(len(evidence["duplicateKeysLastWins"]), 4)
        self.assertEqual(rows["80209_9121"]["s_id"], 9)
        self.assertEqual(rows["80209_9121"]["award"], [[3, 180]])

    def test_current_native_bytecode_export_has_exact_new_camp_and_unchanged_shared_rows(self):
        root = Path(__file__).resolve().parents[1]
        rows, layers, evidence = self.exporter.extract(
            (root / "reports/native-festival-current-20261029.lua").read_bytes())
        self.assertEqual(rows, F.load_config())
        self.assertEqual(layers, 0)
        self.assertEqual(len(rows), 5949)
        self.assertEqual(evidence["declaredLiterals"], 5953)
        ids = {row["id"] for row in rows.values() if row["camp_id"] == 80638}
        self.assertEqual(ids, set(range(13890, 13940)))
        self.assertEqual(rows["80638_13890"]["desc"], "每日登錄游戲")
        self.assertEqual(rows["80638_13890"]["award"], [[3, 50], [714703, 200]])
        receipt = __import__("json").loads(
            (root / "reports/native-festival-production-refresh-20261029.json").read_text(
                encoding="utf-8"))
        self.assertEqual((receipt["addedQuests"], receipt["removedQuests"]), (89, 39))
        self.assertEqual(receipt["reviewedRemovedCamps"], [999036])

    def test_declared_count_bad_keys_and_truncated_table_never_export(self):
        for raw in (b"return {}", b"Config.HolidayLantermAdventureData.data_lanterm_adventure_length=2\n"
                    b'Config.HolidayLantermAdventureData.data_lanterm_adventure={["1_2"]={camp_id=1,id=3}}'):
            with self.assertRaises((ValueError, KeyError)):
                self.exporter.extract(raw)


if __name__ == "__main__":
    unittest.main()
