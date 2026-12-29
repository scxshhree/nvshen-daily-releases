"""First-free prayer only, including original-session and durable replay guards."""

from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import daily_runtime as DR
import pyramid_free as P
import task_feature as TF
import task_runner as TR
from test_native_activity_routes import NativeGame


def empty(fields):
    return {field["name"]: "" if field["type"] == "string" else []
            if field["type"] == "array" else 0 for field in fields}


class PyramidGame(NativeGame):
    def __init__(self):
        super().__init__()
        self.event.update(bid=P.BID, camp_id=2611791, panel_type=P.PANEL, cli_type=P.CLI,
                          title="盛典祈願", remain_sec=1000)
        self.end, self.state = 1000, {"end_time": 900, "list": [], "cnt": 0}
        self.money = {"lev": 100, "gold": 1000, "red_gold": 0, "coin": 1000, "activity": 120}
        self.reader.assets = lambda **kwargs: deepcopy(self.money)
        self.client.frames.append((10350, {"holiday_assets": [{"id": P.TICKET, "val": 300}]}))
        self.ack, self.update = {"code": 1, "msg": ""}, True
        self.after_write = lambda: None
        self.catalog_override = lambda value: value
        self.before_wire = lambda: None

    def route(self, command, values):
        self.after_send(command)
        if command == 16601:
            return self.catalog_override({"holiday_list": [deepcopy(self.event)]})
        if command == 16602:
            return {"holiday_list": [{"bid": P.BID, "can_get_num": 0}]}
        if command == 16605:
            if values != {"bid_list": [{"bid": P.BID}]}:
                raise AssertionError("Only the target deadline may be queried")
            return {"status": [{"bid": P.BID, "code": 1, "end_time": self.end}]}
        if command == 30111:
            return deepcopy(self.state)
        if command in (10500, 10501, 10502, 10503):
            return empty(self.client.codec.recv[str(command)])
        if command == 30112:
            if values:
                raise AssertionError("Native first-free request is empty")
            self.before_wire()
            if self.update:
                self.state.update(cnt=1, list=[{"id": 2}])
                self.money["gold"] += 300
            self.after_write()
            return deepcopy(self.ack)
        raise AssertionError("No paid draw, shopping, partner or generic-claim operation")


class PyramidFreeTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.patch = patch.object(P, "RECEIPT_DIR", Path(self.directory.name) / "receipts")
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.game = PyramidGame()

    def run_free(self, params=None, **kwargs):
        return P.run_free(self.game.reader, params, log=lambda _: None, **kwargs)

    def codes(self):
        return [command for command, _ in self.game.client.sent]

    def test_native_first_free_rule_and_ten_slots_match_the_literal_client(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from export_activity_reward_data import table
        path = root / "hotfix_lua/config/holiday_pyramid_data.lua"
        config = table(path, "Config.HolidayPyramidData.data_const")
        slots = table(path, "Config.HolidayPyramidData.data_slot_list")
        self.assertEqual(config["cost"]["val"], [P.TICKET, 100])
        self.assertTrue(all(len(group) == P.SLOTS for group in slots.values()))
        source = (root / "hotfix_lua/game/activity_new/view/action_jzt_panel.lua").read_text(encoding="utf-8")
        self.assertIn("data.cnt == 0", source)
        self.assertIn("self.summon_cnt > 0", source)

    def test_preview_and_disabled_create_no_business_files_and_send_no_writes(self):
        result = self.run_free({"dry_run": True})
        self.assertTrue(result.ok and result.skipped, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.codes(), [16601, 16605, 30111])
        self.assertFalse(P.RECEIPT_DIR.exists())
        self.game.client.sent.clear()
        result = self.run_free({"free_pyramid": False})
        self.assertTrue(result.ok and result.skipped)
        self.assertEqual(self.codes(), [])
        self.assertFalse(P.RECEIPT_DIR.exists())

    def test_one_free_draw_is_reserved_before_wire_independently_checked_and_not_repeated(self):
        def reserved():
            saved = P.read_receipt(tuple(self.game.bot.role[key] for key in ("rid", "srv_id", "name")))
            self.assertEqual(saved["pending"]["camp_id"], self.game.event["camp_id"])
        self.game.before_wire = reserved
        result = self.run_free()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertTrue(result.replies[0]["noSpendObserved"])
        self.assertFalse(result.replies[0]["allLootVerified"])
        self.assertEqual(self.codes().count(30112), 1)
        saved = P.read_receipt((self.game.bot.role["rid"], self.game.bot.role["srv_id"]))
        self.assertIsNone(saved["pending"])
        self.assertEqual(saved["completed"]["slot"], 2)
        again = self.run_free()
        self.assertTrue(again.ok and again.idle)
        self.assertEqual(again.done, 0)
        self.assertEqual(self.codes().count(30112), 1)

    def test_any_already_used_first_free_stays_idle_even_with_hundreds_of_tickets(self):
        for count in (1, 2, 10):
            self.game.state.update(cnt=count, list=[{"id": ident} for ident in range(1, count + 1)])
            result = self.run_free()
            self.assertTrue(result.ok and result.idle, result.detail)
            self.assertEqual(result.done, 0)
        self.assertNotIn(30112, self.codes())
        self.assertFalse(P.RECEIPT_DIR.exists())

    def test_unknown_ack_or_unchanged_count_leaves_pending_across_runs_and_days(self):
        self.game.update = False
        result = self.run_free()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertEqual(self.codes().count(30112), 1)
        self.game.client.now = lambda: 100000
        self.game.client.sent.clear()
        again = self.run_free()
        self.assertFalse(again.ok)
        self.assertEqual(self.codes(), [])
        self.assertTrue(next(P.RECEIPT_DIR.glob("*.json")).is_file())

    def test_unknown_receipt_blocks_in_a_fresh_process(self):
        import subprocess
        import sys
        self.game.update = False
        self.assertFalse(self.run_free().ok)
        source = (
            "from pathlib import Path; import pyramid_free as P;"
            "from test_pyramid_free import PyramidGame;"
            "P.RECEIPT_DIR=Path(" + repr(str(P.RECEIPT_DIR)) + ");"
            "g=PyramidGame();r=P.run_free(g.reader);"
            "assert not r.ok and r.replies[0]['unknownWrite'] and not g.client.sent")
        completed = subprocess.run([sys.executable, "-X", "utf8", "-c", source],
                                   capture_output=True, text=True, timeout=15)
        self.assertEqual(completed.returncode, 0, completed.stderr)

    def test_rejected_or_malformed_ack_never_clears_pending_or_retries(self):
        for index, ack in enumerate(({"code": 0, "msg": "fixture"},
                                     {"code": 1}, {"code": True, "msg": ""},
                                     {"code": 1, "msg": "", "_trailing": 0})):
            self.game = PyramidGame()
            self.game.bot.role["rid"] += index
            self.game.ack = ack
            result = self.run_free()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.codes().count(30112), 1)

    def test_missing_initial_holiday_snapshot_never_sends_even_if_bag_and_money_look_good(self):
        self.game.client.frames = [(code, value) for code, value in self.game.client.frames
                                   if code not in (10350, 10351)]
        result = self.run_free()
        self.assertFalse(result.ok)
        self.assertNotIn(30112, self.codes())
        self.assertIsNone(P.read_receipt((self.game.bot.role["rid"], self.game.bot.role["srv_id"]))["pending"])

    def test_holiday_ticket_drop_and_money_drop_are_not_called_free_success(self):
        for index, kind in enumerate(("ticket", "gold")):
            self.game = PyramidGame()
            self.game.bot.role["rid"] += index
            def charge():
                if kind == "ticket":
                    self.game.client.frames.append((10351, {
                        "holiday_assets": [{"id": P.TICKET, "val": 200}]}))
                else:
                    self.game.money["gold"] = 700
            self.game.after_write = charge
            result = self.run_free()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.codes().count(30112), 1)

    def test_stop_role_socket_transport_and_day_changes_before_write_send_nothing(self):
        for kind in ("stop", "role", "socket", "transport", "day", "expiry"):
            self.game, stopped = PyramidGame(), [False]
            def change(command):
                if command != 10500:
                    return
                if kind == "stop":
                    stopped[0] = True
                elif kind == "role":
                    self.game.bot.role["rid"] += 1
                elif kind == "socket":
                    self.game.client.sock = object()
                elif kind == "transport":
                    self.game.client._transport_err = "synthetic"
                elif kind == "day":
                    self.game.client.now = lambda: 100000
                else:
                    self.game.client.now = lambda: 1000
            self.game.after_send = change
            result = self.run_free(stop=lambda: stopped[0])
            self.assertFalse(result.ok, kind)
            self.assertNotIn(30112, self.codes())

    def test_missing_duplicate_wrong_route_or_expired_activity_never_falls_back(self):
        for kind in ("missing", "duplicate", "panel", "cli", "expired"):
            self.game = PyramidGame()
            if kind == "missing":
                self.game.catalog_override = lambda value: {"holiday_list": []}
            elif kind == "duplicate":
                self.game.catalog_override = lambda value: {"holiday_list": value["holiday_list"] * 2}
            elif kind == "panel":
                self.game.event["panel_type"] = 163
            elif kind == "cli":
                self.game.event["cli_type"] = 15
            else:
                self.game.end = 100
            result = self.run_free()
            self.assertEqual(result.ok, kind == "missing", result.detail)
            self.assertNotIn(30112, self.codes())

    def test_invalid_counts_slots_and_decoder_extras_fail_before_write(self):
        for state in (dict(end_time=1, cnt=0, list=[{"id": 1}]),
                      dict(end_time=1, cnt=2, list=[{"id": 1}, {"id": 1}]),
                      dict(end_time=1, cnt=1, list=[{"id": 11}]),
                      dict(end_time=1, cnt=True, list=[]),
                      dict(end_time=1, cnt=0, list=[], _trailing=0)):
            self.game.state = state
            result = self.run_free()
            self.assertFalse(result.ok, result.detail)
            self.assertNotIn(30112, self.codes())

    def test_bad_options_and_noncallable_stop_fail_without_queries(self):
        for params in (False, [], "", {"dry_run": 0}, {"free_pyramid": 1}):
            result = self.run_free(params)
            self.assertFalse(result.ok)
        self.assertFalse(self.run_free(stop=False).ok)
        self.assertEqual(self.codes(), [])

    def test_completed_receipt_blocks_rolled_back_server_state(self):
        self.assertTrue(self.run_free().ok)
        self.game.state.update(cnt=0, list=[])
        again = self.run_free()
        self.assertFalse(again.ok)
        self.assertEqual(self.codes().count(30112), 1)

    def test_after_write_session_changes_keep_pending_and_never_retry(self):
        for index, kind in enumerate(("role", "socket", "transport", "day", "stop")):
            self.game, stopped = PyramidGame(), [False]
            self.game.bot.role["rid"] += index
            role = (self.game.bot.role["rid"], self.game.bot.role["srv_id"])
            def change():
                if kind == "role":
                    self.game.bot.role["rid"] += 100
                elif kind == "socket":
                    self.game.client.sock = object()
                elif kind == "transport":
                    self.game.client._transport_err = "fixture"
                elif kind == "day":
                    self.game.client.now = lambda: 100000
                else:
                    stopped[0] = True
            self.game.after_write = change
            result = self.run_free(stop=lambda: stopped[0])
            self.assertFalse(result.ok, kind)
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.codes().count(30112), 1)
            self.assertIsNotNone(P.read_receipt(role)["pending"])

    def test_completed_receipt_write_failure_retains_confirmed_count_and_pending(self):
        replace = Path.replace
        def fail_completed(path, target):
            value = json.loads(path.read_text(encoding="utf-8"))
            if value["completed"] is not None:
                raise OSError("fixture disk failure")
            return replace(path, target)
        with patch.object(Path, "replace", fail_completed):
            result = self.run_free()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertTrue(result.replies[0]["unknownWrite"])
        self.assertIsNotNone(P.read_receipt(
            (self.game.bot.role["rid"], self.game.bot.role["srv_id"]))["pending"])
        self.game.client.sent.clear()
        self.assertFalse(self.run_free().ok)
        self.assertEqual(self.codes(), [])

    def test_invalid_holiday_frames_fail_before_write(self):
        for frames in (
                [(10351, {"holiday_assets": [{"id": P.TICKET, "val": 1}]})],
                [(10350, {"holiday_assets": [{"id": P.TICKET, "val": 1}] * 2})],
                [(10350, {"holiday_assets": [{"id": P.TICKET, "val": True}]})],
                [(10350, {"holiday_assets": [], "_trailing": 0})]):
            self.game = PyramidGame()
            self.game.client.frames = frames
            result = self.run_free()
            self.assertFalse(result.ok)
            self.assertNotIn(30112, self.codes())

    def test_fresh_deadline_or_free_state_change_prevents_write(self):
        for kind in ("deadline", "count"):
            self.game = PyramidGame()
            def change(command):
                if command == 10503:
                    if kind == "deadline":
                        self.game.end += 1
                    else:
                        self.game.state.update(cnt=1, list=[{"id": 2}])
            self.game.after_send = change
            result = self.run_free()
            self.assertFalse(result.ok)
            self.assertNotIn(30112, self.codes())

    def test_corrupt_receipt_and_stale_lock_fail_closed(self):
        role = (self.game.bot.role["rid"], self.game.bot.role["srv_id"])
        path = P.receipt_path(role)
        path.parent.mkdir()
        path.write_text("{}", encoding="utf-8")
        self.assertFalse(self.run_free().ok)
        self.assertEqual(self.codes(), [])
        path.unlink()
        path.with_suffix(".lock").write_text("synthetic lock", encoding="utf-8")
        result = self.run_free()
        self.assertFalse(result.ok)
        self.assertNotIn(30112, self.codes())

    def test_ordinary_registered_scoped_task_uses_same_free_engine(self):
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR._mk_actclaim().run(self.game.bot, {
                "params": {"actclaim": {"bids": [P.BID]}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.codes().count(30112), 1)
        self.assertNotIn(16603, self.codes())
        self.assertNotIn(16604, self.codes())

    def test_simple_profile_is_narrow_free_only_and_preserves_user_opt_out(self):
        saved = {"actclaim": {"bids": [1, 2], "free_pyramid": False, "dry_run": True}}
        before = deepcopy(saved)
        keys, params = DR.simple_daily_profile(saved)
        self.assertEqual(keys[-1], "actclaim")
        self.assertEqual(keys.count("actclaim"), 1)
        self.assertEqual(params["actclaim"]["bids"], [P.BID])
        self.assertTrue(params["actclaim"]["pyramid_only"])
        self.assertFalse(params["actclaim"]["free_pyramid"])
        self.assertTrue(params["actclaim"]["dry_run"])
        self.assertEqual(saved, before)
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR._mk_actclaim().run(self.game.bot, {
                "params": params, "log": lambda _: None})
        self.assertTrue(result.ok and result.skipped)
        self.assertEqual(self.codes(), [])

    def test_scoped_daily_branch_does_not_query_other_activities_when_unopened(self):
        self.game.catalog_override = lambda value: {"holiday_list": []}
        _, params = DR.simple_daily_profile()
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR._mk_actclaim().run(self.game.bot, {"params": params, "log": lambda _: None})
        self.assertTrue(result.ok and result.idle, result.detail)
        self.assertEqual(self.codes(), [16601])

    def test_normal_daily_tail_runs_free_engine_only_after_daily_finalization(self):
        from test_daily_reward_tail import TailSession
        from task_registry import TaskResult
        game = TailSession()
        _, params = DR.simple_daily_profile()
        observed = []
        def free(reader, options, log, stop, **kwargs):
            self.assertTrue(game.finalized)
            self.assertTrue(options["pyramid_only"])
            self.assertEqual(options["bids"], [P.BID])
            observed.append(len(game.client.sent))
            return TaskResult(True, 0, "Fixture free already used",
                              [{"kind": "pyramid-first-free", "draws": 0}], idle=True)
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(P, "run_free", side_effect=free):
            result = DR.run_daily_flow(game.bot, params=params, keys=["actclaim"],
                                       log=lambda _: None)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(observed), 1)
        self.assertEqual(result.replies[-1]["key"], "actclaim")
        self.assertEqual(result.replies[-1]["phase"], "daily_rewards")
        self.assertEqual(len(game.client.sent), observed[0])


if __name__ == "__main__":
    unittest.main()
