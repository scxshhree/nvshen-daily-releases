"""Native pass/prayer reward fields, eligibility and state confirmations."""

from copy import deepcopy
import json
from itertools import count
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import battlepass_runtime as R
import task_feature as TF
import task_runner as TR
from test_daily_gift import GiftSession
from test_pyramid_free import empty
import pass_unlock as U


class PassGame(GiftSession):
    identities = count(10000)

    def __init__(self):
        super().__init__()
        self.bot.role["rid"] = next(self.identities)
        self.cli.codec = self.codec
        self.timestamp = 1793116800
        self.cli.now = lambda: self.timestamp
        self.states = {
            24952: {"period": 2, "cur_day": 3, "end_time": self.timestamp + 86400,
                    "lev": 1, "rmb_status": 0, "win_count": 1, "list": []},
            29620: {"end_time": 60000, "activity": 180, "junior_status": 1,
                    "senior_status": 0, "reward_list": []},
            29331: {"end_time": 60000, "group_id": 8, "activity": 0,
                    "junior_status": 0, "senior_status": 0, "reward_list": []},
            25219: {"recruit_list": [
                {"group_id": 1, "free_times": 1, "reset_time": self.timestamp + 86400,
                 "baodi_count": 0, "lucky_holy_eqm": [], "all_award_count": 80,
                 "do_awards": [], "day_count": 0, "is_open": 1}]}}
        self.override = lambda command, values, reply: reply
        self.money = dict(empty(self.codec.recv["10302"]), lev=100, gold=1000)
        self.items = {}
        self.cli.frames = [(10302, deepcopy(self.money)), (10350, {"holiday_assets": []})]

    def bag(self, command):
        page = empty(self.codec.recv[str(command)])
        if command == 10500:
            fields = next(field["fields"] for field in self.codec.recv[str(command)]
                          if field["name"] == "item_list")
            page["item_list"] = [dict(empty(fields), id=index, base_id=bid, quantity=count)
                                 for index, (bid, count) in enumerate(self.items.items(), 1)]
        return page

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body), "Wrong native request fields"
        self.on_send(command)
        if command in (10500, 10501, 10502, 10503):
            reply = self.bag(command)
        elif command in R.QUERIES:
            reply = deepcopy(self.states[command])
        elif command in R.CLAIMS:
            query = R.CLAIMS[command]
            if self.update:
                before = R.state(self.codec, query, self.states[query])
                self.states[query] = R.expected_after(command, before, values)
                if command in (29622, 29333):
                    config = U.load_config()
                    rules = (config["meme"] if command == 29622 else
                             config["holiday"][str(before["group_id"])])
                    row = next(row for row in before["reward_list"]
                               if row["reward_id"] == values["reward_id"])
                    for track, flag, key in (("junior_status", "status1", "items"),
                                             ("senior_status", "status2", "seniorItems")):
                        if before[track] != 1 or row[flag] != 0:
                            continue
                        for bid, count in rules["rewards"][str(values["reward_id"])][key]:
                            field = config["assetFields"].get(str(bid))
                            if field:
                                self.money[field] += count
                            else:
                                self.items[bid] = self.items.get(bid, 0) + count
                    self.cli.frames.append((10302, deepcopy(self.money)))
            reply = {"flag": 1, "msg": ""}
        else:
            raise AssertionError("Purchase, unlock, draw or unrelated command")
        reply = deepcopy(self.override(command, values, reply))
        self.cli.frames.append((command, deepcopy(reply)))
        return reply


def wire_records(records):
    for row in records:
        if "cmd" in row:
            yield row
        elif row.get("kind") == "diamond-pass-operation":
            yield from wire_records(row["verification"][1:])


class PassTests(unittest.TestCase):
    def test_independent_elite_claim_keeps_unrelated_meme_pending(self):
        game = PassGame()
        pending = {"query": 29620, "group": 0, "end_time": game.timestamp + 10000,
                   "day": (game.timestamp + 28800) // 86400,
                   "stage": "claim", "reward_id": 1}
        identity = (game.bot.role['rid'], game.bot.role['srv_id'])
        with U.receipt(identity) as (_, write):
            write(pending)
        result = R.run_battlepass(game, {"claim": True, "unlock_profitable": False},
                                 queries=(24952,), log=lambda _: None)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game), [(24953, {"id": 0})])
        self.assertEqual(U.read_receipt(identity)['pending'], pending)

    def test_native_group_47_thresholds_match_saved_hotupdate(self):
        source = Path(__file__).resolve().parents[1] / 'reports/hotupdate-20261104/lua/src/config/holiday_activity_order_data.lua'
        with patch.object(sys, 'path', [str(Path(__file__).resolve().parents[1] / 'tools'), *sys.path]):
            from export_activity_reward_data import table
        rows = table(source, 'Config.HolidayActivityOrderData.data_group_list')[47]
        self.assertEqual(R.load_rules()['holiday'][47],
                         {row['reward_id']: row['activity'] for row in rows.values()})
        constants = table(source, 'Config.HolidayActivityOrderData.data_group_const')[47]
        expected = {'cost': dict(constants)['junior_unlock'], 'rewards': {
            str(ident): {'need': row['activity'], 'items': row['junior_reward'],
                         'seniorItems': row['senior_reward']} for ident, row in rows.items()}}
        self.assertEqual(U.load_config()['holiday']['47'], expected)
        plan = U.plan_unlock(29331, {
            'group_id': 47, 'junior_status': 0, 'senior_status': 0,
            'end_time': 3600, 'activity': 500, 'reward_list': []})
        self.assertEqual(plan['cost'], 100)
        self.assertEqual(plan['diamondReturn'], 300)
        self.assertEqual(plan['rewardIds'], list(range(1, 10)))

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        replacement = patch.object(U, "RECEIPT_DIR", Path(temporary.name) / "receipts")
        replacement.start()
        self.addCleanup(replacement.stop)

    def run_task(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["battlepass"].run(game.bot, {
                "params": {"battlepass": params}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [(cmd, vals) for cmd, vals in game.calls if cmd in R.CLAIMS]

    def test_three_native_paths_and_idempotent_rerun(self):
        game = PassGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 5)
        self.assertEqual(self.writes(game), [
            (24953, {"id": 0}), (29622, {"reward_id": 1}), (29622, {"reward_id": 2}),
            (25231, {"group_id": 1, "id": 1}), (25231, {"group_id": 1, "id": 2})])
        for row in wire_records(result.replies[1:]):
            fields = game.codec.recv[str(row["cmd"])]
            body = game.codec.enc_fields(fields, row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])
        game.calls.clear()
        rerun = self.run_task(game)
        self.assertTrue(rerun.idle, rerun.detail)
        self.assertEqual(self.writes(game), [])
        self.assertEqual(game.calls, [(cmd, {}) for cmd in R.QUERIES])

    def test_locked_paid_tracks_never_activate_or_claim(self):
        game = PassGame()
        game.states[24952].update(lev=0)
        game.states[29620].update(junior_status=0)
        game.states[25219]["recruit_list"][0]["all_award_count"] = 39
        result = self.run_task(game)
        self.assertTrue(result.idle)
        self.assertEqual(self.writes(game), [])

    def test_already_unlocked_advanced_rewards_are_included_without_purchase(self):
        game = PassGame()
        game.states[24952].update(rmb_status=1, list=[
            {"id": 1, "award_status": 1, "rmb_award_status": 0}])
        game.states[29620].update(junior_status=0, senior_status=1)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 5)
        self.assertEqual(game.states[29620]["reward_list"][0]["status1"], 0)
        self.assertEqual(game.states[29620]["reward_list"][0]["status2"], 1)

    def test_native_threshold_40_not_invented_80_and_closed_group_is_not_claimed(self):
        game = PassGame()
        row = game.states[25219]["recruit_list"][0]
        row["all_award_count"] = 40
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual([vals for cmd, vals in self.writes(game) if cmd == 25231],
                         [{"group_id": 1, "id": 1}])
        row["is_open"] = 0
        game.calls.clear()
        self.assertTrue(self.run_task(game).idle)

    def test_preview_claim_off_and_zero_budget_only_query(self):
        for options in ({"dry_run": True}, {"claim": False}, {"max_claim": 0}):
            game = PassGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok)
            self.assertTrue(result.skipped)
            self.assertEqual(self.writes(game), [])

    def test_bad_options_never_send(self):
        for options in (False, [], {"dry_run": 1}, {"claim": "false"},
                        {"max_claim": True}, {"max_claim": -1}, {"max_claim": 51}):
            game = PassGame()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_budget_preserves_known_remaining_work(self):
        game = PassGame()
        result = self.run_task(game, {"max_claim": 1})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["remainingClaims"], 4)
        self.assertEqual(len(self.writes(game)), 1)

    def test_each_missing_truncated_or_bad_typed_reply_stops(self):
        for target in R.QUERIES:
            for reply in (None, {}, {"_dec_err": "fixture"}):
                game = PassGame()
                game.override = lambda cmd, vals, data: reply if cmd == target else data
                result = self.run_task(game)
                self.assertFalse(result.ok)
                self.assertNotIn(target, [R.CLAIMS[cmd] for cmd, _ in self.writes(game)])
        game = PassGame()
        game.states[24952]["rmb_status"] = True
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_duplicate_unknown_or_bad_status_rows_are_rejected(self):
        for command, field, row in (
                (24952, "list", {"id": 1, "award_status": 0, "rmb_award_status": 0}),
                (29620, "reward_list", {"reward_id": 1, "status1": 0, "status2": 0})):
            game = PassGame()
            game.states[command][field] = [row, deepcopy(row)]
            self.assertFalse(self.run_task(game).ok)
        game = PassGame()
        game.states[25219]["recruit_list"][0]["do_awards"] = [{"award_id": 9}]
        self.assertFalse(self.run_task(game).ok)
        game = PassGame()
        game.states[29620]["senior_status"] = 2
        self.assertFalse(self.run_task(game).ok)

    def test_rejected_or_unknown_claim_never_retries_or_continues(self):
        for ack in (None, {}, {"flag": 0, "msg": ""}, {"flag": True, "msg": ""},
                    {"code": 1, "msg": ""}):
            game = PassGame()
            game.override = lambda cmd, vals, data: ack if cmd == 24953 else data
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [(24953, {"id": 0})])

    def test_ack_alone_is_not_confirmation_for_any_path(self):
        for target, previous in ((24953, 0), (29622, 1), (25231, 3)):
            game = PassGame()
            game.on_send = lambda cmd: setattr(game, "update", False) if cmd == target else None
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, previous)
            self.assertEqual(sum(cmd == target for cmd, _ in self.writes(game)), 1)

    def test_cycle_or_progress_change_does_not_confirm(self):
        for field, value in (("period", 1), ("cur_day", 4), ("lev", 2),
                             ("end_time", 1793216800), ("rmb_status", 1)):
            game = PassGame()
            game.on_send = lambda cmd: game.states[24952].update(
                {field: value}) if cmd == 24953 else None
            self.assertFalse(self.run_task(game).ok)

    def test_relative_fruit_timer_can_decrease_but_not_renew(self):
        game = PassGame()
        game.on_send = lambda cmd: game.states[29620].update(
            end_time=game.states[29620]["end_time"] - 1) if cmd == 29622 else None
        self.assertTrue(self.run_task(game).ok)
        game = PassGame()
        game.on_send = lambda cmd: game.states[29620].update(
            end_time=70000) if cmd == 29622 else None
        self.assertFalse(self.run_task(game).ok)

    def test_prayer_counter_reset_or_loss_of_old_claims_is_not_confirmation(self):
        for reset in (True, False):
            game = PassGame()
            game.states[25219]["recruit_list"][0]["do_awards"] = [{"award_id": 1}]
            def mutate(cmd):
                if cmd == 25231:
                    row = game.states[25219]["recruit_list"][0]
                    row.update({"all_award_count": 0} if reset else {"do_awards": []})
            game.on_send = mutate
            self.assertFalse(self.run_task(game).ok)

    def test_stopped_disconnected_role_transport_and_day_change_stop_without_replay(self):
        for change in ("stop", "socket", "role", "transport", "day"):
            game = PassGame()
            stopped = [False]
            def mutate(cmd):
                if cmd != 24953:
                    return
                if change == "stop":
                    stopped[0] = True
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "role":
                    game.bot.role["rid"] = 99
                elif change == "transport":
                    game.cli._transport_err = "fixture"
                else:
                    game.timestamp += 86400
            game.on_send = mutate
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_rules_match_structured_native_export(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_battlepass_data import build_config
        actual = json.loads(Path(__file__).with_name("battlepass_cfg.json").read_text(encoding="utf-8"))
        self.assertEqual(build_config(), actual)
        self.assertEqual(R.load_rules()["prayer"][1][1], 40)

    def test_registered_default_and_activity_pass_are_not_lost(self):
        game = PassGame()
        game.states[29331].update(activity=120, junior_status=1)
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertGreater(result.done, 5)
        self.assertIn((29333, {"group_id": 8, "reward_id": 1}), self.writes(game))
        self.assertTrue(TR.build_tasks()["battlepass"].default)

    def test_expired_inactive_and_below_threshold_states_are_query_only(self):
        game = PassGame()
        game.states[24952].update(end_time=game.timestamp)
        game.states[29620].update(end_time=0)
        game.states[25219]["recruit_list"][0]["is_open"] = 0
        result = self.run_task(game)
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(self.writes(game), [])

    def test_send_exception_keeps_the_attempt_and_prevents_next_claim(self):
        game = PassGame()
        def fail(cmd):
            if cmd == 29622:
                raise OSError("fixture")
        game.on_send = fail
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game)[-1], (29622, {"reward_id": 1}))
        self.assertIsNone(list(wire_records(result.replies))[-1]["reply"])

    def test_prayer_last_tier_rolls_exactly_one_native_cycle(self):
        game = PassGame()
        row = game.states[25219]["recruit_list"][0]
        row.update(all_award_count=208, do_awards=[{"award_id": i} for i in (1, 2, 3)])
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.states[25219]["recruit_list"][0]["all_award_count"], 8)
        self.assertEqual(game.states[25219]["recruit_list"][0]["do_awards"], [])
        self.assertEqual([values for cmd, values in self.writes(game) if cmd == 25231],
                         [{"group_id": 1, "id": 4}])

    def test_prayer_extra_count_can_claim_next_cycle_without_unknown_replay(self):
        game = PassGame()
        game.states[25219]["recruit_list"][0]["all_award_count"] = 240
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual([vals["id"] for cmd, vals in self.writes(game) if cmd == 25231],
                         [1, 2, 3, 4, 1])
        counts = [record["before"]["recruit_list"][0]["all_award_count"]
                  for record in result.replies if record.get("cmd") == 25231]
        self.assertEqual(counts, [240, 240, 240, 240, 40])

    def test_wrong_cycle_subtraction_or_incomplete_set_is_not_confirmed(self):
        game = PassGame()
        row = game.states[25219]["recruit_list"][0]
        row.update(all_award_count=208, do_awards=[{"award_id": i} for i in (1, 2, 3)])
        before = R.state(game.codec, 25219, game.states[25219])
        after = R.expected_after(25231, before, {"group_id": 1, "id": 4})
        after["recruit_list"][0]["all_award_count"] = 9
        self.assertFalse(R.confirmed_after(25231, before, after, {"group_id": 1, "id": 4}))
        before["recruit_list"][0]["do_awards"].pop()
        after["recruit_list"][0]["all_award_count"] = 8
        self.assertFalse(R.confirmed_after(25231, before, after, {"group_id": 1, "id": 4}))

    def test_actual_native_last_tier_capture_is_exact_rollover_not_arbitrary_reset(self):
        path = Path(__file__).resolve().parents[1] / "reports/python-pass-roster-11-20261028.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        row = next(row for row in receipt["phases"][0]["verification"] if row.get("cmd") == 25231)
        self.assertEqual(row["vals"], {"group_id": 2, "id": 4})
        self.assertFalse(row["confirmed"])
        self.assertTrue(R.confirmed_after(25231, row["before"], row["after"], row["vals"]))
        game = PassGame()
        game.states[25219] = row["before"]
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.states[25219], row["after"])

    def test_captured_main14_shapes_roundtrip_and_same_engine_claims_eleven(self):
        path = Path(__file__).resolve().parents[1] / "reports/python-pass-main14-20261028.json"
        receipt = json.loads(path.read_text(encoding="utf-8"))
        records = receipt["phases"][0]["verification"]
        game = PassGame()
        for cmd in R.QUERIES:
            game.states[cmd] = next(deepcopy(row["reply"]) for row in records
                                    if row.get("cmd") == cmd)
        for row in records:
            if "cmd" not in row:
                continue
            fields = game.codec.recv[str(row["cmd"])]
            body = game.codec.enc_fields(fields, row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 11)


class PassGuardTests(unittest.TestCase):
    def guard(self, game, execute=True, maximum=5):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import BattlepassGuard
        game.cli.frames = list(game.states.items())
        return BattlepassGuard(execute, maximum)

    def send(self, guard, game, cmd=24953, values=None):
        body = game.codec.enc_fields(game.codec.send[str(cmd)], values or {"id": 0})
        guard.check(game.cli, cmd, body)

    def test_ready_original_session_only_and_no_duplicate(self):
        game = PassGame()
        guard = self.guard(game)
        self.send(guard, game)
        with self.assertRaises(PermissionError):
            self.send(guard, game)

    def test_locked_preview_budget_socket_and_purchase_rejected(self):
        for mode in ("locked", "preview", "budget", "socket", "purchase"):
            game = PassGame()
            if mode == "locked":
                game.states[24952]["lev"] = 0
            guard = self.guard(game, mode != "preview", 0 if mode == "budget" else 5)
            if mode == "socket":
                self.send(guard, game)
                game.cli.sock = object()
                game.cli.frames[-1] = (25219, game.states[25219])
            with self.assertRaises(PermissionError):
                if mode == "purchase":
                    guard.check(game.cli, 29621, b"")
                elif mode == "socket":
                    self.send(guard, game, 25231, {"group_id": 1, "id": 1})
                else:
                    self.send(guard, game)

    def test_specific_reward_and_group_must_be_ready(self):
        game = PassGame()
        guard = self.guard(game)
        self.send(guard, game, 29622, {"reward_id": 1})
        self.send(guard, game, 25231, {"group_id": 1, "id": 1})
        with self.assertRaises(PermissionError):
            self.send(guard, game, 29622, {"reward_id": 13})
        with self.assertRaises(PermissionError):
            self.send(guard, game, 25231, {"group_id": 2, "id": 1})

    def test_native_cycle_identity_allows_next_cycle_but_never_same_cycle_replay(self):
        game = PassGame()
        row = game.states[25219]["recruit_list"][0]
        row["all_award_count"] = 240
        guard = self.guard(game, maximum=10)
        values = {"group_id": 1, "id": 1}
        self.send(guard, game, 25231, values)
        with self.assertRaises(PermissionError):
            self.send(guard, game, 25231, values)
        row["all_award_count"] = 40
        game.cli.frames.append((25219, deepcopy(game.states[25219])))
        self.send(guard, game, 25231, values)
        self.assertEqual(len(guard.sent), 2)


class PassMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def setUp(self):
        self._Base.setUp(self)
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        replacement = patch.object(U, "RECEIPT_DIR", Path(temporary.name) / "receipts")
        replacement.start()
        self.addCleanup(replacement.stop)

    def test_normal_main_registered_entry_confirms_and_rerun_never_blind_scans(self):
        game = PassGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        selected = self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["battlepass"], action="run"))
            self.spin(lambda: len(results) == 1)
            self.assertEqual(results[0]["battlepass"].done, 5)
            self.assertTrue(self.window._start_worker(["battlepass"], action="run"))
            self.spin(lambda: len(results) == 2)
        self.assertTrue(results[1]["battlepass"].idle)
        self.assertEqual(len([cmd for cmd, _ in game.calls if cmd in R.CLAIMS]), 5)
        self.assertEqual(selected, self.window.checked_keys())
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()

    def test_purchase_disabled_main_worker_persists_claims_and_never_activates(self):
        game = PassGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        observations = []
        def inspect(command):
            if command != 29622:
                return
            role = (self.bot.role["rid"], self.bot.role["srv_id"])
            saved = U.read_receipt(role)
            self.assertIsNotNone(saved["pending"])
            self.assertEqual(saved["pending"]["stage"], "claim")
            paths = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
            self.assertEqual(len(paths), 1)
            journal = json.loads(paths[0].read_text(encoding="utf-8"))
            self.assertEqual(journal["plan"]["cost"], 0)
            observations.append(saved["pending"]["reward_id"])
        game.on_send = inspect
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = {"battlepass": {"meme_only": True, "unlock_profitable": False}}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["battlepass"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
            self.assertTrue(results[0]["battlepass"].ok, results[0]["battlepass"].detail)
            self.assertEqual(results[0]["battlepass"].done, 2)
            self.assertTrue(self.window._start_worker(["battlepass"], action="run", params=options))
            self.spin(lambda: len(results) == 2)
        self.assertEqual(observations, [1, 2])
        self.assertTrue(results[1]["battlepass"].idle)
        self.assertFalse({command for command, _ in game.calls} & {29332, 29621})
        self.assertEqual(game.money["gold"], 1000)
        self.assertEqual(game.items, {72005: 15, 216001: 5})

    def test_purchase_disabled_gui_unknown_claim_refuses_a_second_worker_without_io(self):
        game = PassGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        game.override = lambda command, values, reply: None if command == 29622 else reply
        results = []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = {"battlepass": {"meme_only": True, "unlock_profitable": False}}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["battlepass"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
            self.assertFalse(results[0]["battlepass"].ok)
            self.assertEqual([command for command, _ in game.calls].count(29622), 1)
            game.calls.clear()
            self.assertTrue(self.window._start_worker(["battlepass"], action="run", params=options))
            self.spin(lambda: len(results) == 2)
        self.assertFalse(results[1]["battlepass"].ok)
        self.assertEqual(game.calls, [])
        self.assertIsNotNone(U.read_receipt((self.bot.role["rid"], self.bot.role["srv_id"]))["pending"])


if __name__ == "__main__":
    unittest.main()
