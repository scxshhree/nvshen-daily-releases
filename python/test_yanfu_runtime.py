"""Treasure claims, opt-in upgrades and the normal Qt worker contract."""

from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import battlepass_runtime as P
import task_config as TC
import task_feature as TF
import task_runner as TR
import yanfu_runtime as Y
from test_quick_battle_runtime import QuickGame


class TreasureGame(QuickGame):
    def __init__(self):
        super().__init__(items=10000)
        self.clock, self.coin = 100000, 10000000
        self.cli.now = lambda: self.clock
        self.treasures = {"list": [
            {"id": ident, "lev": 5, "star": 2, "is_control": 0,
             "attrs": [{"attr_id": 101, "attr_val": 100}],
             "eff_times": 0, "eff_add": 0} for ident in (1001, 1002)]}
        self.total = {"power": 100, "attrs": [{"attr_id": 101, "attr_val": 100}]}
        self.reward = {"end_time": 60000, "activity": 180, "junior_status": 1,
                       "senior_status": 0, "reward_list": []}
        self.override = lambda command, reply: reply
        self.cli.frames = [(29620, deepcopy(self.reward))]

    def bag(self):
        value = super().bag()
        for row in value["item_list"]:
            row["base_id"] = 72005
        return value

    def assets(self, **kwargs):
        return dict(super().assets(**kwargs), coin=self.coin)

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        wire = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], wire)
        assert decoded == values and used == len(wire)
        self.on_send(command)
        if command == 29604:
            reply = self.treasures
        elif command == 29607:
            reply = self.total
        elif command == 29620:
            reply = self.reward
        elif command == 10500:
            reply = self.bag()
        elif command == 29622:
            if self.update:
                before = P.state(self.codec, 29620, self.reward)
                self.reward = P.expected_after(command, before, values)
            self.post()
            reply = {"flag": 1, "msg": ""}
        elif command == 29601:
            row = next(row for row in self.treasures["list"] if row["id"] == values["id"])
            cost = Y.upgrade_cost(row)
            if self.update:
                self.coin -= cost[1]
                self.items -= cost[72005]
                row["lev"] += 1
                row["attrs"][0]["attr_val"] += 10
            self.post()
            reply = {"flag": 1, "msg": "", "id": values["id"]}
        else:
            raise AssertionError("No activation, star-up, control, unlock, purchase or other pass")
        reply = deepcopy(self.override(command, reply))
        self.cli.frames.append((command, reply))
        return reply


class TreasureTests(unittest.TestCase):
    def run_task(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["yanfu"].run(game.bot, {
                "params": {"yanfu": params}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [row for row in game.calls if row[0] in (29601, 29622)]

    def test_claims_native_earned_unlocked_tiers_and_repeat_is_idle(self):
        game = TreasureGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(self.writes(game), [(29622, {"reward_id": 1}), (29622, {"reward_id": 2})])
        self.assertEqual(result.replies[0]["remainingClaims"], 0)
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(game.assets_calls, 0)
        for row in result.replies[1:]:
            wire = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], wire), row["reply"])

    def test_preview_zero_budget_claim_disabled_or_locked_never_writes(self):
        for options in ({"dry_run": True}, {"max_claim": 0}, {"claim": False}):
            game = TreasureGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.writes(game), [])
        for changes in ({"junior_status": 0}, {"end_time": 0}, {"activity": 0}):
            game = TreasureGame()
            game.reward.update(changes)
            self.assertTrue(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_senior_only_and_both_entitlements_use_same_exact_native_transition(self):
        for junior in (0, 1):
            game = TreasureGame()
            game.reward.update(junior_status=junior, senior_status=1)
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            row = game.reward["reward_list"][0]
            self.assertEqual((row["status1"], row["status2"]), (junior, 1))

    def test_budget_limits_claims_without_expanding_upgrades(self):
        game = TreasureGame()
        result = self.run_task(game, {"max_claim": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["remainingClaims"], 1)
        self.assertEqual(len(self.writes(game)), 1)

    def test_unknown_refused_or_fake_success_stops_without_replay(self):
        for fault in ("missing", "refused", "truncated", "extended", "unchanged", "wrong-flag"):
            game = TreasureGame()
            if fault == "unchanged":
                game.update = False
            else:
                reply = {"missing": None, "refused": {"flag": 0, "msg": ""},
                         "truncated": {"flag": 1}, "extended": {"flag": 1, "msg": "", "extra": 0},
                         "wrong-flag": {"flag": True, "msg": ""}}[fault]
                game.override = lambda cmd, value: reply if cmd == 29622 else value
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_claim_wrong_other_tier_entitlement_activity_or_timer_fails(self):
        for fault in ("activity", "entitlement", "timer", "other-tier"):
            game = TreasureGame()
            def mutate():
                if fault == "activity":
                    game.reward["activity"] += 1
                elif fault == "entitlement":
                    game.reward["senior_status"] = 1
                elif fault == "timer":
                    game.reward["end_time"] += 1
                else:
                    game.reward["reward_list"][-1]["status1"] = 1
            game.post = mutate
            self.assertFalse(self.run_task(game).ok, fault)
            self.assertEqual(len(self.writes(game)), 1)

    def test_relative_countdown_may_fall_by_elapsed_but_not_unbounded(self):
        game = TreasureGame()
        game.post = lambda: game.reward.update(end_time=game.reward["end_time"] - 1)
        self.assertTrue(self.run_task(game).ok)
        game = TreasureGame()
        game.post = lambda: game.reward.update(end_time=game.reward["end_time"] - 100)
        self.assertFalse(self.run_task(game).ok)

    def test_partial_confirmed_claim_remains_when_next_is_unknown(self):
        game = TreasureGame()
        game.override = lambda cmd, value: None if cmd == 29622 and len(self.writes(game)) == 2 else value
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["claims"], 1)
        self.assertEqual(len(self.writes(game)), 2)
        self.assertIsNone(next(row for row in reversed(result.replies) if row.get("cmd") == 29622)["reply"])

    def test_upgrade_requires_opt_in_and_exact_next_level_cost_for_each_distinct_item(self):
        game = TreasureGame()
        before_items, before_coin = game.items, game.coin
        cost = Y.upgrade_cost(game.treasures["list"][0])
        result = self.run_task(game, {"claim": False, "upgrade": True, "max_upgrades": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(self.writes(game), [(29601, {"id": 1001}), (29601, {"id": 1002})])
        self.assertEqual((game.coin, game.items), (before_coin - 2 * cost[1],
                                                 before_items - 2 * cost[72005]))
        self.assertEqual([row["lev"] for row in game.treasures["list"]], [6, 6])

    def test_star_ceiling_material_shortage_zero_budget_and_preview_prevent_upgrades(self):
        for fault in ("ceiling", "coin", "material", "zero", "preview"):
            game = TreasureGame()
            options = {"claim": False, "upgrade": True}
            if fault == "ceiling":
                for row in game.treasures["list"]:
                    row.update(lev=10, star=1)
            elif fault == "coin":
                game.coin = 0
            elif fault == "material":
                game.items = 0
            elif fault == "zero":
                options["max_upgrades"] = 0
            else:
                options["dry_run"] = True
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.writes(game), [], fault)

    def test_upgrade_wrong_ack_missing_state_material_coin_or_diamond_fails_once(self):
        for fault in ("ack", "unchanged", "material", "coin", "diamond", "other", "attrs"):
            game = TreasureGame()
            if fault == "ack":
                game.override = lambda cmd, value: dict(value, id=1002) if cmd == 29601 else value
            elif fault == "unchanged":
                game.update = False
            else:
                def mutate():
                    if fault == "material":
                        game.items += 1
                    elif fault == "coin":
                        game.coin += 1
                    elif fault == "diamond":
                        game.gold -= 1
                    elif fault == "attrs":
                        game.treasures["list"][0]["attrs"][0]["attr_val"] = 1
                    else:
                        game.treasures["list"][1]["lev"] += 1
                game.post = mutate
            result = self.run_task(game, {"claim": False, "upgrade": True})
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_unknown_missing_duplicate_or_untyped_queries_are_failures_not_idle(self):
        for cmd, value in ((29604, None), (29604, {}), (29607, None), (29620, {}),
                           (29604, {"list": [dict(TreasureGame().treasures["list"][0], id=65535)]}),
                           (29604, {"list": TreasureGame().treasures["list"] * 2}),
                           (29620, dict(TreasureGame().reward, junior_status=True))):
            game = TreasureGame()
            game.override = lambda command, reply: value if cmd == command else reply
            result = self.run_task(game)
            self.assertFalse(result.ok, value)
            self.assertFalse(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_invalid_options_fail_before_network(self):
        for options in (False, [], {"dry_run": 1}, {"claim": "true"}, {"upgrade": 1},
                        {"max_claim": -1}, {"max_claim": True}, {"max_upgrades": 51}):
            game = TreasureGame()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_stop_role_socket_bot_transport_or_day_change_stops_without_replay(self):
        for fault in ("stop", "role", "socket", "bot", "transport", "day"):
            game = TreasureGame()
            stopped = [False]
            def mutate():
                if fault == "stop":
                    stopped[0] = True
                elif fault == "role":
                    game.bot.role["rid"] += 1
                elif fault == "socket":
                    game.cli.sock = object()
                elif fault == "bot":
                    game.bot.cli = object()
                elif fault == "transport":
                    game.cli._transport_err = "fixture"
                else:
                    game.clock += 86400
            game.post = mutate
            self.assertFalse(self.run_task(game, stop=lambda: stopped[0]).ok, fault)
            self.assertEqual(game.calls[-1][0], 29622)
        game = TreasureGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_config_export_and_all_package_inventories(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_yanfu_data import build_config
        import build_exe as B
        import build_release as BR
        name = "yanfu_cfg.json"
        self.assertEqual(build_config(), Y.load_rules())
        self.assertEqual([len(Y.load_rules()[key]) for key in ("items", "levels", "stars")],
                         [42, 220, 18])
        self.assertIn("yanfu_runtime", B.HIDDEN)
        self.assertIn("yanfu_runtime.py", BR.RUNTIME)
        self.assertIn((name, "."), B.DEV_DATAS)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        with tempfile.TemporaryDirectory() as folder, patch.object(B, "MODE", "release"):
            pairs = B._resolve_datas(str(Path(folder) / "clean"))
            source = next(Path(src) for src, _ in pairs if Path(src).name == name)
            self.assertEqual(source.read_bytes(), Path(__file__).with_name(name).read_bytes())

    def test_native_name_defaults_and_explicit_saved_readonly_are_preserved(self):
        self.assertEqual(TR.build_tasks()["yanfu"].name, "閻浮寶樹")
        self.assertFalse(TR.build_tasks()["yanfu"].default)
        self.assertFalse(TC.defaults("yanfu")["upgrade"])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            path.write_text(json.dumps({"yanfu": {"dry_run": True, "upgrade": True}}), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                options = TC.load_params()["yanfu"]
            self.assertTrue(options["dry_run"])
            self.assertTrue(options["upgrade"])
            self.assertEqual(path.read_bytes(), before)

    def test_captured_two_channel_preview_codec_and_same_engine_readonly(self):
        for channel in ("main14", "h365"):
            path = Path(__file__).resolve().parents[1] / (
                "reports/python-yanfu-" + channel + "-preview-20261028.json")
            receipt = json.loads(path.read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            game = TreasureGame()
            records = receipt["phases"][0]["verification"]
            for command, field in ((29604, "treasures"), (29607, "total"), (29620, "reward")):
                setattr(game, field, deepcopy(next(
                    row["reply"] for row in records if row.get("cmd") == command)))
            for row in records:
                if row.get("cmd"):
                    wire = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
                    self.assertEqual(game.codec.decode(row["cmd"], wire), row["reply"])
            result = self.run_task(game, {"dry_run": True})
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["lastState"],
                             Y.state(game.codec, receipt["statesAfter"]["yanfu"]))
            self.assertEqual(self.writes(game), [])

    def test_upgrade_cap_never_repeats_same_treasure_and_partial_is_retained(self):
        game = TreasureGame()
        result = self.run_task(game, {"claim": False, "upgrade": True, "max_upgrades": 50})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        game = TreasureGame()
        game.override = lambda cmd, value: None if cmd == 29601 and len(self.writes(game)) == 2 else value
        result = self.run_task(game, {"claim": False, "upgrade": True})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["upgrades"], 1)

    def test_fresh_upgrade_list_and_unique_bag_stacks_are_required_before_spend(self):
        game = TreasureGame()
        def changed(command):
            if command == 29604 and sum(cmd == 29604 for cmd, _ in game.calls) == 2:
                game.treasures["list"][0]["is_control"] = 1
        game.on_send = changed
        self.assertFalse(self.run_task(game, {"claim": False, "upgrade": True}).ok)
        self.assertEqual(self.writes(game), [])
        game = TreasureGame()
        game.override = lambda cmd, value: dict(value, item_list=value["item_list"] * 2) if cmd == 10500 else value
        self.assertFalse(self.run_task(game, {"claim": False, "upgrade": True}).ok)
        self.assertEqual(self.writes(game), [])

    def test_invalid_native_config_stops_before_any_queries(self):
        for fault in ("schema", "items", "cost"):
            game = TreasureGame()
            value = Y.load_rules()
            if fault == "schema":
                value["schema"] = 2
            elif fault == "items":
                value["items"]["1001"]["id"] = True
            else:
                value["levels"]["4_2"]["expend"][0][1] = -1
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.run_task(game).ok)
            self.assertEqual(game.calls, [])

    def test_native_next_level_and_star_boundary_and_send_exception(self):
        game = TreasureGame()
        row = game.treasures["list"][0]
        rules = Y.load_rules()
        self.assertEqual(Y.upgrade_cost(row), dict(rules["levels"]["4_6"]["expend"]))
        self.assertIsNone(Y.upgrade_cost(dict(row, lev=10, star=1)))
        self.assertEqual(Y.upgrade_cost(dict(row, lev=10, star=2)),
                         dict(rules["levels"]["4_11"]["expend"]))
        game.on_send = lambda cmd: (_ for _ in ()).throw(OSError("fixture")) if cmd == 29622 else None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertIsNone(result.replies[-1]["reply"])


class TreasureGuardTests(unittest.TestCase):
    def test_guard_permits_only_current_entitled_reward_not_unrelated_pass_or_upgrade(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import YanfuClaimGuard
        game, guard = TreasureGame(), YanfuClaimGuard(True, 1)
        body = game.codec.enc_fields(game.codec.send["29622"], {"reward_id": 1})
        guard.check(game.cli, 29622, body)
        with self.assertRaises(PermissionError):
            guard.check(game.cli, 29622, body)
        for command in (29600, 29601, 29602, 29603, 29621, 24953, 29333, 25231):
            with self.assertRaises(PermissionError):
                guard.check(game.cli, command, b"")
        for enabled, maximum in ((False, 1), (True, 0)):
            with self.assertRaises(PermissionError):
                YanfuClaimGuard(enabled, maximum).check(game.cli, 29622, body)


class TreasureMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_worker_claims_and_preserves_gui_state(self):
        game = TreasureGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        before, results = self.window.checked_keys(), []
        options = deepcopy(self.window.params)
        options["yanfu"] = {"claim": True, "upgrade": False, "dry_run": False}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["yanfu"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["yanfu"].ok, results[0]["yanfu"].detail)
        self.assertEqual(results[0]["yanfu"].done, 2)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertEqual([row["lev"] for row in game.treasures["list"]], [5, 5])


if __name__ == "__main__":
    unittest.main()
