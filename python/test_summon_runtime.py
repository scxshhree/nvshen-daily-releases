"""Item lottery budgets, read-only previews, native packets and no replay."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

import summon_runtime as S
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_quick_battle_runtime import QuickGame


def empty(fields):
    return {field["name"]: [] if field["type"] == "array"
            else "" if field["type"] == "string" else 0 for field in fields}


class SummonGame(QuickGame):
    def __init__(self, kind="totem", items=20):
        super().__init__(items=items)
        self.kind, self.rule = kind, S.load_rules(kind)
        self.gold, self.red = 10000, 50
        self.entry = empty(self.codec.recv["16601"][0]["fields"])
        self.entry.update(bid=self.rule["bid"], title=S.NAMES[kind], remain_sec=200000)
        self.entries = [self.entry]
        if kind == "totem":
            self.state = empty(self.codec.recv["16603"])
            self.state.update(bid=self.rule["bid"], remain_sec=200000, args=[
                {"args_key": 1, "args_val": 10, "args_str": ""},
                {"args_key": 2, "args_val": 10, "args_str": ""}])
        else:
            self.state = {"end_time": 200000, "left_times": 10, "left_must_times": 70,
                          "progress": 0, "progress_rewards": []}
        self.override = lambda command, value: value
        self.reward_gold = 0
        self.emit_assets = True
        self.asset_push = lambda value: value
        self.resource_post = lambda: None
        self.cli.frames = []

    def bag(self):
        value = super().bag()
        for row in value["item_list"]:
            row["base_id"] = self.rule["item"]
        return value

    def assets(self, **kwargs):
        self.assets_calls += 1
        self.resource_post()
        return self.asset_reply if self.asset_reply is not None else {
            "gold": self.gold, "red_gold": self.red, "lev": 100, "coin": 1000, "activity": 100}

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 16601:
            reply = {"holiday_list": self.entries}
        elif command in (16603, 29701):
            reply = self.state
        elif command == 10500:
            reply = self.bag()
        elif command in (29352, 29702):
            count = 10 if values["type2"] == 2 else 1
            if self.update:
                if values["type1"] == 1:
                    self.items -= count
                else:
                    self.gold -= self.rule["ten" if count == 10 else "single"][1]
                    if self.kind == "totem":
                        self.state["args"][1]["args_val"] -= count
                    else:
                        self.state["left_times"] -= count
                if self.kind == "wish":
                    self.state["progress"] += count
                    self.state["left_must_times"] = (
                        self.state["left_must_times"] - count - 1) % self.rule["pity"] + 1
                self.gold += self.reward_gold
            self.post()
            if self.emit_assets:
                money = empty(self.codec.recv["10302"])
                money.update(gold=self.gold, red_gold=self.red, lev=100, coin=1000, activity=100)
                self.cli.frames.append((10302, self.asset_push(money)))
            reply = {"code": 1, "msg": ""}
            if self.kind == "totem":
                reply["left_cnt"] = self.state["args"][1]["args_val"]
        else:
            raise AssertionError("No sacrifice, purchases or guessed lottery commands")
        return deepcopy(self.override(command, reply))


class SummonTests(unittest.TestCase):
    def run_task(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()[game.kind].run(game.bot, {
                "params": {game.kind: params}, "log": lambda _: None, "stop": stop})

    def writes(self, game):
        return [row for row in game.calls if row[0] in (29352, 29702, 11075, 11076)]

    def execute(self, **options):
        return dict({"dry_run": False, "allow_items": True, "times": 1}, **options)

    def test_native_config_export_matches_checked_in_asset(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_summon_data import build_config
        import json
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(
            "summon_cfg.json").read_text(encoding="utf-8")))

    def test_default_gui_and_direct_call_are_readonly_even_with_full_partner_bag(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            with patch("draw_guard.ensure_slots", side_effect=AssertionError("Preview sacrificed")):
                result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(self.writes(game), [])
            self.assertEqual(result.done, 0)
            self.assertTrue(TC.defaults(kind)["dry_run"])
            self.assertFalse(TC.defaults(kind)["allow_diamonds"])
            self.assertFalse(TC.defaults(kind)["allow_items"])

    def test_zero_times_or_rounds_remain_readonly_and_never_expand_to_ten(self):
        for kind in S.NAMES:
            for ps in ({"times": 0}, {"rounds": 0}):
                game = SummonGame(kind)
                result = self.run_task(game, dict(self.execute(), **ps))
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 0)
                self.assertEqual(self.writes(game), [])

    def test_no_consent_and_zero_paid_budget_do_not_spend(self):
        for kind in S.NAMES:
            for params in ({"dry_run": False}, {"dry_run": False, "use_type": 2},
                           {"dry_run": False, "use_type": 2, "allow_diamonds": True}):
                game = SummonGame(kind)
                result = self.run_task(game, params)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(self.writes(game), [])

    def test_single_and_ten_item_draws_use_correct_typed_packet_and_actual_draw_count(self):
        for kind in S.NAMES:
            for count in (1, 10):
                game = SummonGame(kind)
                result = self.run_task(game, self.execute(times=count, rounds=2))
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, count * 2)
                self.assertEqual(game.items, 20 - count * 2)
                self.assertEqual(game.gold, 10000)
                expected = {"type1": 1, "type2": 1 if count == 1 else 2}
                if kind == "totem":
                    expected["group_id"] = 10
                self.assertEqual(self.writes(game), [
                    (29352 if kind == "totem" else 29702, expected)] * 2)
                for record in result.replies[1:]:
                    body = game.codec.enc_fields(game.codec.recv[str(record["cmd"])], record["reply"])
                    self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])

    def test_explicit_diamonds_obey_exact_batch_cost_quota_and_total_budget(self):
        for kind in S.NAMES:
            for count in (1, 10):
                game = SummonGame(kind)
                cost = game.rule["single" if count == 1 else "ten"][1]
                params = dict(self.execute(times=count, rounds=20), use_type=2,
                              allow_diamonds=True, max_diamonds=cost)
                result = self.run_task(game, params)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, count)
                self.assertEqual(game.gold, 10000 - cost)
                self.assertEqual(game.items, 20)
                self.assertEqual(len(self.writes(game)), 1)
                self.assertEqual(result.replies[0]["requestedDiamondCost"], cost)

    def test_insufficient_items_do_not_fallback_to_diamonds_or_sacrifice(self):
        for kind in S.NAMES:
            game = SummonGame(kind, items=9)
            result = self.run_task(game, self.execute(times=10))
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_missing_catalog_is_idle_but_missing_reply_is_failure(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            game.entries = []
            result = self.run_task(game, self.execute())
            self.assertTrue(result.ok)
            self.assertTrue(result.idle)
            self.assertEqual(game.calls, [(16601, {})])
            for reply in (None, {}, {"holiday_list": [], "_trailing": 0}):
                game = SummonGame(kind)
                game.override = lambda command, value: reply if command == 16601 else value
                self.assertFalse(self.run_task(game, self.execute()).ok)
                self.assertEqual(self.writes(game), [])

    def test_totem_exchange_day_never_queries_bag_or_spends(self):
        game = SummonGame()
        game.state["remain_sec"] = 86400
        result = self.run_task(game, self.execute())
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertNotIn(10500, [row[0] for row in game.calls])
        self.assertEqual(self.writes(game), [])

    def test_alternate_wish_pool_or_wrong_totem_group_never_draws(self):
        game = SummonGame("wish")
        game.entries.append(dict(game.entry, bid=993064))
        self.assertFalse(self.run_task(game, self.execute()).ok)
        self.assertEqual(self.writes(game), [])
        game = SummonGame()
        game.state["args"][0]["args_val"] = 11
        self.assertFalse(self.run_task(game, self.execute()).ok)
        self.assertEqual(self.writes(game), [])

    def test_unknown_rejected_malformed_ack_never_raw_fallback_or_next_round(self):
        for kind in S.NAMES:
            for code in (None, 0, True, 256):
                game = SummonGame(kind)
                def ack(command, value):
                    if command in (29352, 29702):
                        return None if code is None else dict(value, code=code)
                    return value
                game.override = ack
                result = self.run_task(game, self.execute(rounds=3))
                self.assertFalse(result.ok, result.detail)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(self.writes(game)), 1)
                self.assertEqual(result.replies[0]["unknownWrite"], code != 0)

    def test_ack_without_actual_consumption_is_not_success(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            game.update = False
            result = self.run_task(game, self.execute(rounds=3))
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_wish_information_push_without_draw_ack_is_not_success(self):
        game = SummonGame("wish")
        game.override = lambda cmd, value: deepcopy(game.state) if cmd == 29702 else value
        result = self.run_task(game, self.execute())
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)

    def test_bad_parameters_send_nothing(self):
        for kind in S.NAMES:
            for params in (False, [], {"dry_run": 1}, {"allow_items": "true"},
                           {"allow_diamonds": 1}, {"times": True}, {"times": 2},
                           {"times": -1}, {"rounds": True}, {"rounds": 21},
                           {"use_type": 0}, {"use_type": True}, {"max_diamonds": -1}):
                game = SummonGame(kind)
                self.assertFalse(self.run_task(game, params).ok, params)
                self.assertEqual(game.calls, [])

    def test_invalid_state_and_bag_fail_before_writes(self):
        for kind in S.NAMES:
            command = 16603 if kind == "totem" else 29701
            for code, bad in ((command, None), (command, {}),
                              (command, {"_trailing": 0}), (10500, {}),
                              (10500, {"volume": 100, "open_times": 0, "item_list": [True]})):
                game = SummonGame(kind)
                game.override = lambda c, value: bad if c == code else value
                self.assertFalse(self.run_task(game, self.execute()).ok)
                self.assertEqual(self.writes(game), [])

    def test_confirmed_first_batch_survives_unknown_second_batch(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            game.override = lambda c, value: None if c in (29352, 29702) and len(
                self.writes(game)) == 2 else value
            result = self.run_task(game, self.execute(rounds=3))
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 1)
            self.assertEqual(len(self.writes(game)), 2)
            self.assertTrue(result.replies[0]["unknownWrite"])

    def test_stop_role_socket_transport_or_reader_change_never_continues(self):
        for kind in S.NAMES:
            for mode in ("stop", "role", "socket", "transport", "reader", "bot"):
                game = SummonGame(kind)
                stopped = [False]
                def change():
                    if mode == "stop":
                        stopped[0] = True
                    elif mode == "role":
                        game.bot.role["rid"] += 1
                    elif mode == "socket":
                        game.cli.sock = object()
                    elif mode == "transport":
                        game.cli._transport_err = "fixture"
                    elif mode == "reader":
                        game.cli = object()
                    else:
                        game.bot.cli = object()
                game.post = change
                result = self.run_task(game, self.execute(rounds=3), stop=lambda: stopped[0])
                self.assertFalse(result.ok, mode)
                self.assertEqual(game.calls[-1][0], 29352 if kind == "totem" else 29702)
                self.assertEqual(len(self.writes(game)), 1)

    def test_resource_callback_session_change_is_checked_before_sending(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            game.resource_post = lambda: setattr(game.cli, "sock", object())
            self.assertFalse(self.run_task(game, self.execute()).ok)
            self.assertEqual(self.writes(game), [])

    def test_wish_pity_rollover_and_random_diamond_prizes_do_not_claim_gross_debit(self):
        game = SummonGame("wish")
        game.state["left_must_times"] = 1
        game.reward_gold = 20
        result = self.run_task(game, self.execute())
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.state["left_must_times"], 70)
        self.assertEqual(result.replies[0]["netDiamondChange"], 20)
        self.assertEqual(result.replies[0]["requestedDiamondCost"], 0)

    def test_pre_stop_and_cross_day_never_replay(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            self.assertFalse(self.run_task(game, stop=lambda: True).ok)
            self.assertEqual(game.calls, [])
            game = SummonGame(kind)
            now = [datetime(2026, 10, 29, 23, 59, 59,
                            tzinfo=timezone(timedelta(hours=8)))]
            game.post = lambda: now.__setitem__(0, now[0] + timedelta(seconds=2))
            with patch.object(S, "datetime", SimpleNamespace(now=lambda tz: now[0])):
                self.assertFalse(self.run_task(game, self.execute(rounds=3)).ok)
            self.assertEqual(len(self.writes(game)), 1)

    def test_package_inventories_and_all_seven_splits_keep_new_engine_and_data(self):
        import build_exe as B
        import build_release as BR
        name = "summon_cfg.json"
        self.assertIn("summon_runtime", B.HIDDEN)
        self.assertIn("summon_runtime.py", BR.RUNTIME)
        self.assertIn("summon_runtime.py", BR.SPLIT_CORE_SEEDS)
        self.assertIn((name, "."), B.DEV_DATAS)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        with tempfile.TemporaryDirectory() as folder, patch.object(B, "MODE", "release"):
            pairs = B._resolve_datas(str(Path(folder) / "clean"))
            source = next(Path(src) for src, _ in pairs if Path(src).name == name)
            self.assertEqual(source.read_bytes(), Path(__file__).with_name(name).read_bytes())
        plan = BR._split_plan(verbose=False)
        self.assertEqual(len(plan), 7)
        for package in plan:
            self.assertIn("summon_runtime.py", package["files"])
            self.assertIn(name, package["data"])

    def test_probes_are_readonly_and_compatibility_helpers_use_same_engine(self):
        from totem_stargod import totem_draw
        from wish_draw import run_wish, wish_draw
        self.assertIsNone(TR.build_tasks()["totem"].probe)
        self.assertEqual(TR.build_tasks()["wish"].probe, 29701)
        game = SummonGame()
        self.assertTrue(totem_draw(game)["ok"])
        self.assertEqual(self.writes(game), [])
        game = SummonGame("wish")
        self.assertTrue(wish_draw(game)["ok"])
        self.assertTrue(run_wish(game)["ok"])
        self.assertEqual(self.writes(game), [])
        self.assertEqual(run_wish(game, times=10, rounds=2, dry=False,
                                  allow_items=True)["draws"], 20)

    def test_actual_two_channel_native_packets_keep_preview_and_current_frontend_name(self):
        import json
        for channel in ("main14", "h365"):
            receipt = json.loads((Path(__file__).resolve().parents[1] /
                                 f"reports/python-summon-{channel}-preview-20261029.json"
                                 ).read_text(encoding="utf-8"))
            for kind in S.NAMES:
                game = SummonGame(kind)
                actual = receipt["before"][kind]
                game.entry = deepcopy(actual["entry"])
                game.entries = [game.entry]
                game.state = deepcopy(actual["state"])
                result = self.run_task(game)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(self.writes(game), [])
                self.assertEqual(TR.build_tasks()[kind].name, game.entry["title"])
                self.assertIn(game.entry["title"], TC.TASK_PARAMS[kind]["title"])
                for record in result.replies[1:]:
                    body = game.codec.enc_fields(game.codec.recv[str(record["cmd"])], record["reply"])
                    self.assertEqual(game.codec.decode(record["cmd"], body), record["reply"])

    def test_post_draw_wrong_quota_pity_items_or_excess_cost_never_continues(self):
        for kind in S.NAMES:
            for fault in ("quota", "items", "cost", "red", "progress"):
                game = SummonGame(kind)
                def change():
                    if fault == "quota":
                        if kind == "totem":
                            game.state["args"][1]["args_val"] -= 1
                        else:
                            game.state["left_times"] -= 1
                    elif fault == "items":
                        game.items += 1
                    elif fault == "cost":
                        game.gold -= 1
                    elif fault == "red":
                        game.red -= 1
                    elif kind == "wish":
                        game.state["progress"] += 1
                    else:
                        game.state["finish"] += 1
                game.post = change
                result = self.run_task(game, self.execute(rounds=3))
                self.assertFalse(result.ok, fault)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(self.writes(game)), 1)

    def test_paid_ten_draw_cannot_mix_partial_quota_with_items(self):
        for kind in S.NAMES:
            game = SummonGame(kind)
            if kind == "totem":
                game.state["args"][1]["args_val"] = 9
            else:
                game.state["left_times"] = 9
            params = dict(self.execute(times=10), use_type=2, allow_diamonds=True,
                          max_diamonds=10000)
            result = self.run_task(game, params)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.writes(game), [])

    def test_single_reply_wait_requires_draw_ack_not_information_or_notice_push(self):
        for command in (29352, 29701, 29702):
            reply = ({"code": 1, "msg": "", "left_cnt": 9} if command == 29352
                     else SummonGame("wish").state if command == 29701
                     else {"code": 1, "msg": ""})
            cli = SimpleNamespace(send=Mock(), pump=Mock(side_effect=[
                [(12741, {"msg": "notice"})], [(command, reply)]]))
            self.assertEqual(TF._ask(cli, command, {}, secs=1), reply)
            self.assertEqual(cli.pump.call_count, 2)
            cli.send.assert_called_once_with(command, {})
            for call in cli.pump.call_args_list:
                self.assertTrue(call.kwargs["until"](command))
                self.assertFalse(call.kwargs["until"](12741))
                if command == 29702:
                    self.assertFalse(call.kwargs["until"](29701))

    def test_old_or_malformed_asset_push_cannot_confirm_a_new_draw(self):
        for kind in S.NAMES:
            for fault in ("old", "malformed", "mismatch"):
                game = SummonGame(kind)
                game.emit_assets = fault != "old"
                if fault == "malformed":
                    game.asset_push = lambda value: dict(value, _trailing=0)
                elif fault == "mismatch":
                    game.asset_push = lambda value: dict(value, gold=value["gold"] + 1)
                old = empty(game.codec.recv["10302"])
                old.update(gold=game.gold, red_gold=game.red, lev=100)
                game.cli.frames.append((10302, old))
                result = self.run_task(game, self.execute(rounds=3))
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(self.writes(game)), 1)


class SummonMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_ordinary_gui_worker_preview_and_positive_draw_keep_controls_and_selection(self):
        game = SummonGame("wish")
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        before = self.window.checked_keys()
        params = deepcopy(self.window.params)
        params["wish"] = {"dry_run": True}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["wish"], action="run", params=params))
            self.spin(lambda: len(results) == 1)
            self.assertTrue(results[0]["wish"].skipped)
            self.assertEqual(game.items, 20)
            params["wish"] = {"dry_run": False, "allow_items": True, "times": 10}
            self.assertTrue(self.window._start_worker(["wish"], action="run", params=params))
            self.spin(lambda: len(results) == 2)
        self.assertTrue(results[1]["wish"].ok, results[1]["wish"].detail)
        self.assertEqual(results[1]["wish"].done, 10)
        self.assertEqual(game.items, 10)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
