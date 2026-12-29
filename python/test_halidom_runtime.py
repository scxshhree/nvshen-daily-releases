"""Badge energizing requires exact progression and costs, not success ACK alone."""

from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import halidom_runtime as H
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_quick_battle_runtime import QuickGame


class BadgeGame(QuickGame):
    def __init__(self):
        super().__init__(items=1000)
        self.coin, self.clock = 100000000, 100000
        self.cli.now = lambda: self.clock
        self.badges = {"list": [{"id": ident, "lev": 1, "exp": 0, "step": 0,
                                "all_attr": [{"name": 101, "val": 10}]} for ident in (1, 2)]}
        self.energies = {17000 + i: 1000 for i in range(1, 6)}
        self.override = lambda command, reply: reply

    def bag(self):
        template = super().bag()["item_list"][0]
        rows = [dict(template, id=i, base_id=ident, quantity=amount)
                for i, (ident, amount) in enumerate(self.energies.items(), 1)]
        return {"volume": 100, "open_times": 0, "item_list": rows}

    def assets(self, **kwargs):
        return dict(super().assets(**kwargs), coin=self.coin)

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 22200:
            reply = self.badges
        elif command == 10500:
            reply = self.bag()
        elif command == 22203:
            row = next(row for row in self.badges["list"] if row["id"] == values["id"])
            rule = H.load_rules()[str(row["id"])]["levels"][str(row["lev"])]
            if self.update:
                next_level, next_exp = H.progression(row)
                for ident, amount in rule["cost"]:
                    if ident == 1:
                        self.coin -= amount
                    else:
                        self.energies[ident] -= amount
                row.update(lev=next_level, exp=next_exp)
                row["all_attr"][0]["val"] += 1
            self.post()
            reply = {"code": 1, "msg": "", "id": values["id"]}
        else:
            raise AssertionError("No activation, advancement, partner selection or purchase")
        return deepcopy(self.override(command, reply))


class BadgeTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["halidom"].run(game.bot, {
                "params": {"halidom": options}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [row for row in game.calls if row[0] in (22202, 22203, 22204)]

    def execute(self, game, **options):
        return self.run_task(game, {"do": True, "dry_run": False, **options})

    def test_default_saved_preview_disabled_and_zero_caps_are_readonly(self):
        for options in (None, {"do": True}, {"do": False, "dry_run": False},
                        {"do": True, "dry_run": False, "times": 0},
                        {"do": True, "dry_run": False, "per_id": 0}):
            game = BadgeGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(game.calls, [(22200, {})])
            self.assertEqual(game.assets_calls, 0)
        self.assertTrue(TC.defaults("halidom")["dry_run"])
        self.assertFalse(TC.defaults("halidom")["do"])

    def test_native_current_level_costs_and_exp_rollover_are_exact(self):
        game = BadgeGame()
        result = self.execute(game, times=3, per_id=3)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual((game.badges["list"][0]["lev"], game.badges["list"][0]["exp"]), (2, 10))
        self.assertEqual(game.energies[17001], 984)
        self.assertEqual(game.coin, 100000000 - 50000 - 50000 - 80000)
        self.assertEqual(result.replies[0]["perBadge"], {"1": 3})
        for record in result.replies[1:]:
            wire = game.codec.enc_fields(game.codec.recv[str(record["cmd"])], record["reply"])
            self.assertEqual(game.codec.decode(record["cmd"], wire), record["reply"])

    def test_total_and_per_badge_budget_remain_independent(self):
        game = BadgeGame()
        result = self.execute(game, times=3, per_id=2)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(result.replies[0]["perBadge"], {"1": 2, "2": 1})

    def test_full_level_and_resource_shortage_never_send_or_buy(self):
        for fault in ("max", "energy", "coin", "empty"):
            game = BadgeGame()
            if fault == "max":
                for row in game.badges["list"]:
                    row.update(lev=100, exp=0)
            elif fault == "energy":
                game.energies = {bid: 0 for bid in game.energies}
            elif fault == "coin":
                game.coin = 0
            else:
                game.badges["list"] = []
            result = self.execute(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_activation_or_advancement_never_sends_empty_lists_or_spends_before_failure(self):
        for option in ("unlock", "advance"):
            game = BadgeGame()
            result = self.execute(game, **{option: True})
            self.assertFalse(result.ok)
            self.assertEqual(game.calls, [(22200, {})])
            self.assertEqual(result.done, 0)
            self.assertTrue(result.replies[0]["manualActions"])

    def test_unknown_refused_boolean_truncated_or_wrong_id_ack_stops_once(self):
        for reply in (None, {}, {"code": 0, "msg": "", "id": 1},
                      {"code": True, "msg": "", "id": 1}, {"code": 1, "msg": "", "id": 2},
                      {"code": 1, "msg": "", "id": 1, "extra": 0}):
            game = BadgeGame()
            game.override = lambda cmd, value: reply if cmd == 22203 else value
            result = self.execute(game)
            self.assertFalse(result.ok, reply)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_ack_without_exact_progress_resources_or_unchanged_others_is_not_success(self):
        for fault in ("no-update", "exp", "level", "step", "other", "energy", "other-energy",
                      "coin", "gold", "attrs"):
            game = BadgeGame()
            if fault == "no-update":
                game.update = False
            else:
                def mutate():
                    row = game.badges["list"][0]
                    if fault == "exp":
                        row["exp"] += 1
                    elif fault == "level":
                        row["lev"] += 1
                    elif fault == "step":
                        row["step"] += 1
                    elif fault == "other":
                        game.badges["list"][1]["exp"] = 10
                    elif fault == "energy":
                        game.energies[17001] += 1
                    elif fault == "other-energy":
                        game.energies[17002] -= 1
                    elif fault == "coin":
                        game.coin += 1
                    elif fault == "gold":
                        game.gold -= 1
                    else:
                        row["all_attr"][0]["val"] = 0
                game.post = mutate
            result = self.execute(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_partial_confirmed_work_survives_next_unknown_attempt(self):
        game = BadgeGame()
        game.override = lambda cmd, value: None if cmd == 22203 and len(self.writes(game)) == 2 else value
        result = self.execute(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["energized"], 1)
        self.assertEqual(len(self.writes(game)), 2)

    def test_stop_role_socket_transport_or_day_change_never_replays(self):
        for fault in ("stop", "role", "socket", "bot", "transport", "day"):
            game = BadgeGame()
            stopped = [False]
            def change():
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
            game.post = change
            self.assertFalse(self.run_task(game, {"do": True, "dry_run": False},
                                           stop=lambda: stopped[0]).ok, fault)
            self.assertEqual(game.calls[-1][0], 22203)

    def test_pre_stop_invalid_options_or_config_never_queries(self):
        for options in ([], False, {"do": "false"}, {"dry_run": 1}, {"times": True},
                        {"times": -1}, {"times": 201}, {"per_id": 51}, {"unlock": 1}):
            game = BadgeGame()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])
        game = BadgeGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        for value in ({"schema": 2}, {"schema": 1, "badges": {}}):
            game = BadgeGame()
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.execute(game).ok)
            self.assertEqual(game.calls, [])

    def test_missing_duplicate_or_unknown_badge_and_bad_attributes_fail_not_idle(self):
        for value in (None, {}, {"list": BadgeGame().badges["list"] * 2},
                      {"list": [dict(BadgeGame().badges["list"][0], id=99)]},
                      {"list": [dict(BadgeGame().badges["list"][0], exp=True)]},
                      {"list": [dict(BadgeGame().badges["list"][0], all_attr=[{"name": 0, "val": 1}])]}):
            game = BadgeGame()
            game.override = lambda cmd, reply: value if cmd == 22200 else reply
            result = self.execute(game)
            self.assertFalse(result.ok, value)
            self.assertFalse(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_fresh_preflight_and_unique_material_stacks_are_required(self):
        game = BadgeGame()
        game.on_send = lambda cmd: game.badges["list"][1].update(exp=10) if (
            cmd == 22200 and sum(code == 22200 for code, _ in game.calls) == 2) else None
        self.assertFalse(self.execute(game).ok)
        self.assertEqual(self.writes(game), [])
        game = BadgeGame()
        game.override = lambda cmd, reply: dict(reply, item_list=reply["item_list"] * 2) if cmd == 10500 else reply
        self.assertFalse(self.execute(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_export_package_config_default_and_saved_readonly_preserved(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_halidom_data import build_config
        import build_exe as B
        import build_release as BR
        name = "halidom_cfg.json"
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(name).read_text(encoding="utf-8")))
        self.assertEqual(len(H.load_rules()), 5)
        self.assertEqual(sum(len(row["levels"]) for row in H.load_rules().values()), 500)
        self.assertIn("halidom_runtime", B.HIDDEN)
        self.assertIn("halidom_runtime.py", BR.RUNTIME)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        self.assertIn((name, "."), B.DEV_DATAS)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            path.write_text(json.dumps({"halidom": {"do": False, "dry_run": True}}), encoding="utf-8")
            original = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                self.assertTrue(TC.load_params()["halidom"]["dry_run"])
            self.assertEqual(path.read_bytes(), original)
        self.assertFalse(TR.build_tasks()["halidom"].default)

    def test_captured_two_channel_previews_roundtrip_and_same_engine_readonly(self):
        for channel in ("main14", "h365"):
            path = Path(__file__).resolve().parents[1] / (
                "reports/python-halidom-" + channel + "-preview-20261028.json")
            receipt = json.loads(path.read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            game = BadgeGame()
            record = next(row for row in receipt["phases"][0]["verification"] if row.get("cmd") == 22200)
            body = game.codec.enc_fields(game.codec.recv["22200"], record["reply"])
            self.assertEqual(game.codec.decode(22200, body), record["reply"])
            game.badges = deepcopy(record["reply"])
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["lastState"], H.state(
                game.codec, receipt["statesAfter"]["halidom"]))
            self.assertEqual(self.writes(game), [])

    def test_native_last_level_zero_total_and_final_rollover_do_not_divide_by_zero(self):
        game = BadgeGame()
        rule = H.load_rules()["1"]["levels"]["99"]
        game.badges["list"] = [dict(game.badges["list"][0], lev=99, exp=rule["total"] - rule["gain"])]
        self.assertEqual(H.progression(game.badges["list"][0]), (100, 0))
        result = self.execute(game, times=20)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual((game.badges["list"][0]["lev"], game.badges["list"][0]["exp"]), (100, 0))
        self.assertIsNone(H.progression(game.badges["list"][0]))
        self.assertEqual(len(self.writes(game)), 1)

    def test_no_artificial_star_or_step_ceiling_for_native_energy_progress(self):
        game = BadgeGame()
        game.badges["list"] = [dict(game.badges["list"][0], lev=11, exp=20, step=0)]
        result = self.execute(game, times=1)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual((game.badges["list"][0]["lev"], game.badges["list"][0]["exp"],
                          game.badges["list"][0]["step"]), (12, 0, 0))

    def test_bad_native_gain_or_cost_config_never_spends(self):
        for fault in ("zero", "wrong-material", "gap", "bad-max"):
            value = json.loads(Path(__file__).with_name("halidom_cfg.json").read_text(encoding="utf-8"))
            badge = value["badges"]["1"]
            if fault == "zero":
                badge["levels"]["1"]["gain"] = 0
            elif fault == "wrong-material":
                badge["levels"]["1"]["cost"][0][0] = 17005
            elif fault == "gap":
                badge["levels"].pop("10")
            else:
                badge["levels"]["100"]["gain"] = 10
            game = BadgeGame()
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.execute(game).ok)
            self.assertEqual(game.calls, [])

    def test_send_exception_records_attempt_and_does_not_retry(self):
        game = BadgeGame()
        game.on_send = lambda cmd: (_ for _ in ()).throw(OSError("fixture")) if cmd == 22203 else None
        result = self.execute(game)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertIsNone(result.replies[-1]["reply"])

    def test_resource_read_stop_or_cross_day_blocks_initial_write(self):
        for fault in ("stop", "day"):
            game = BadgeGame()
            original = game.assets
            stopped = [False]
            def assets(**kwargs):
                if fault == "stop":
                    stopped[0] = True
                else:
                    game.clock += 86400
                return original(**kwargs)
            game.assets = assets
            result = self.run_task(game, {"do": True, "dry_run": False}, stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(self.writes(game), [])

    def test_attribute_order_is_canonical_but_other_badge_loss_is_not_confirmation(self):
        game = BadgeGame()
        value = deepcopy(game.badges)
        value["list"].reverse()
        self.assertEqual(H.state(game.codec, value), H.state(game.codec, game.badges))
        game.post = lambda: game.badges["list"].pop()
        self.assertFalse(self.execute(game).ok)
        self.assertEqual(len(self.writes(game)), 1)

    def test_actual_sanitized_staging_contains_exact_native_config(self):
        import build_exe as B
        with tempfile.TemporaryDirectory() as folder, patch.object(B, "MODE", "release"):
            pairs = B._resolve_datas(str(Path(folder) / "clean"))
            source = next(Path(src) for src, _ in pairs if Path(src).name == "halidom_cfg.json")
            self.assertEqual(source.read_bytes(), Path(__file__).with_name("halidom_cfg.json").read_bytes())


class BadgeMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_worker_confirms_energy_and_preserves_gui_selection(self):
        game = BadgeGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        original, results = self.window.checked_keys(), []
        options = deepcopy(self.window.params)
        options["halidom"] = {"do": True, "dry_run": False, "times": 1}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["halidom"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["halidom"].ok, results[0]["halidom"].detail)
        self.assertEqual(results[0]["halidom"].done, 1)
        self.assertEqual(self.window.checked_keys(), original)
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
