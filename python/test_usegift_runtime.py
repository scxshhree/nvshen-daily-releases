"""Selectable gifts never consume without selection and exact delivery evidence."""

from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import task_config as TC
import task_feature as TF
import task_runner as TR
import usegift_runtime as U
from test_quick_battle_runtime import QuickGame


class TokenGame(QuickGame):
    def __init__(self, quantity=3):
        super().__init__(items=1)
        self.clock = 100000
        self.cli.now = lambda: self.clock
        template = super().bag()["item_list"][0]
        self.inventory = [
            dict(template, id=945, base_id=39158, quantity=quantity),
            dict(template, id=946, base_id=17210, quantity=2),
            dict(template, id=947, base_id=10004, quantity=5)]
        self.override = lambda command, reply: reply
        self.rewards = [{"bid": 17210, "num": 1}]

    def bag(self):
        return {"volume": 100, "open_times": 0, "item_list": deepcopy(self.inventory)}

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 10500:
            reply = self.bag()
        elif command == 10515:
            if self.update:
                target = next(row for row in self.inventory if row["id"] == values["id"])
                target["quantity"] -= 1
                if not target["quantity"]:
                    self.inventory.remove(target)
                for reward in self.rewards:
                    row = next((row for row in self.inventory if row["base_id"] == reward["bid"]), None)
                    if row is None:
                        row = dict(self.inventory[0], id=2000 + reward["bid"],
                                   base_id=reward["bid"], quantity=0)
                        self.inventory.append(row)
                    row["quantity"] += reward["num"]
            self.post()
            reply = {"flag": 1, "base_id": 39158, "msg": ""}
        else:
            raise AssertionError("Unexpected purchase or unrelated operation")
        return deepcopy(self.override(command, reply))


class TokenTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["usegift"].run(game.bot, {
                "params": {"usegift": options}, "stop": stop, "log": lambda _: None})

    def execute(self, game, **options):
        return self.run_task(game, {"use": True, "dry_run": False,
                                    "sub_bid": 17210, "sort_id": 1, **options})

    def writes(self, game):
        return [row for row in game.calls if row[0] == 10515]

    def test_defaults_disabled_preview_empty_and_zero_are_readonly(self):
        for options in (None, {"use": True}, {"use": False, "dry_run": False},
                        {"use": True, "dry_run": False, "max_use": 0},
                        {"use": True, "dry_run": False, "bids": []}):
            game = TokenGame()
            original = game.bag()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(game.calls, [(10500, {})])
            self.assertEqual(game.bag(), original)
            self.assertEqual(game.assets_calls, 0)
        self.assertEqual(self.run_task(TokenGame(), {"bids": []}).replies[0]["available"], 0)

    def test_missing_selection_or_group_never_consumes(self):
        for options in ({"sub_bid": 0}, {"sort_id": 0}, {"sub_bid": 17211},
                        {"sub_bid": 17210, "sort_id": 2}, {"sub_bid": 10004}):
            game = TokenGame()
            self.assertFalse(self.execute(game, **options).ok, options)
            self.assertEqual(self.writes(game), [])

    def test_quantity_budget_applies_to_items_in_same_stack_not_stack_count(self):
        game = TokenGame(4)
        result = self.execute(game, max_use=3)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(result.replies[0]["rewards"], {"17210": 3})
        self.assertEqual([values["id"] for _, values in self.writes(game)], [945] * 3)
        self.assertEqual(game.inventory[0]["quantity"], 1)
        for _, values in self.writes(game):
            self.assertEqual(values, {"id": 945, "quantity": 1, "args": [
                {"name": 1, "value": 17210, "str": ""},
                {"name": 2, "value": 1, "str": ""}]})
        for row in result.replies[1:]:
            wire = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], wire), row["reply"])

    def test_multiple_stacks_exhaustion_and_repeated_empty_are_idle(self):
        game = TokenGame(1)
        game.inventory.append(dict(game.inventory[0], id=949))
        result = self.execute(game, max_use=10)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual([values["id"] for _, values in self.writes(game)], [945, 949])
        self.assertTrue(self.execute(game).idle)
        self.assertEqual(len(self.writes(game)), 2)

    def test_second_native_choice_creates_new_reward_stack(self):
        game = TokenGame()
        game.rewards = [{"bid": 17211, "num": 1}]
        result = self.execute(game, sub_bid=17211, sort_id=2)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["rewards"], {"17211": 1})

    def test_native_group_includes_every_reward_not_only_sub_bid(self):
        rules = U.load_rules()
        for row in rules["39158"]["choices"]:
            row["sort_id"] = 1
        game = TokenGame()
        game.rewards = [{"bid": 17210, "num": 1}, {"bid": 17211, "num": 1}]
        with patch.object(U, "load_rules", return_value=rules):
            result = self.execute(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game)[0][1]["args"], [
            {"name": 1, "value": 17210, "str": ""},
            {"name": 1, "value": 17211, "str": ""},
            {"name": 2, "value": 1, "str": ""}])

    def test_level_filter_matches_native_panel_and_blocks_unavailable_group(self):
        rules = U.load_rules()
        rules["39158"]["choices"][0]["min_lev"] = 101
        game = TokenGame()
        with patch.object(U, "load_rules", return_value=rules):
            self.assertFalse(self.execute(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_invalid_options_stop_before_queries(self):
        for options in ([], False, {"use": 1}, {"dry_run": "false"},
                        {"max_use": True}, {"max_use": -1}, {"max_use": 11},
                        {"sub_bid": True}, {"sort_id": "1"}, {"bids": None},
                        {"bids": [True]}, {"bids": [39158, 39158]}, {"bids": [39159]}):
            game = TokenGame()
            self.assertFalse(self.run_task(game, options).ok, options)
            self.assertEqual(game.calls, [])

    def test_missing_corrupt_duplicate_bag_is_failure_not_idle(self):
        game = TokenGame()
        duplicate = game.bag()
        duplicate["item_list"] *= 2
        for reply in (None, {}, duplicate, dict(game.bag(), volume=True),
                      dict(game.bag(), _trailing=0)):
            game = TokenGame()
            game.override = lambda cmd, value: reply if cmd == 10500 else value
            result = self.execute(game)
            self.assertFalse(result.ok, reply)
            self.assertFalse(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_unknown_refused_mistyped_wrong_identity_ack_is_not_retried(self):
        for reply in (None, {}, {"flag": 0, "base_id": 39158, "msg": ""},
                      {"flag": True, "base_id": 39158, "msg": ""},
                      {"flag": 1, "base_id": 945, "msg": ""},
                      {"flag": 1, "base_id": 39158, "msg": "", "extra": 0},
                      {"code": 1}):
            game = TokenGame()
            game.override = lambda cmd, value: reply if cmd == 10515 else value
            result = self.execute(game, max_use=10)
            self.assertFalse(result.ok, reply)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_success_ack_requires_exact_deduction_reward_and_unchanged_other_stacks(self):
        for fault in ("no-update", "reward", "gift", "unrelated", "gold", "coin", "level", "instance"):
            game = TokenGame()
            if fault == "no-update":
                game.update = False
            else:
                def mutate():
                    if fault == "reward":
                        game.inventory[1]["quantity"] -= 1
                    elif fault == "gift":
                        game.inventory[0]["quantity"] += 1
                    elif fault == "unrelated":
                        game.inventory[2]["quantity"] -= 1
                    elif fault == "gold":
                        game.gold -= 1
                    elif fault == "coin":
                        game.asset_reply = dict(game.assets(refresh=True), coin=999)
                    elif fault == "level":
                        game.asset_reply = dict(game.assets(refresh=True), lev=101)
                    else:
                        game.inventory[0]["id"] += 1
                game.post = mutate
            result = self.execute(game, max_use=10)
            self.assertFalse(result.ok, fault)
            self.assertEqual(len(self.writes(game)), 1)

    def test_partial_confirmed_uses_remain_when_next_reply_unknown(self):
        game = TokenGame()
        game.override = lambda cmd, value: None if cmd == 10515 and len(self.writes(game)) == 2 else value
        result = self.execute(game, max_use=3)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["used"], 1)
        self.assertEqual(len(self.writes(game)), 2)

    def test_stop_identity_socket_client_transport_or_day_change_stops_without_replay(self):
        for fault in ("stop", "role", "socket", "bot", "transport", "day"):
            game = TokenGame()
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
            result = self.run_task(game, {"use": True, "dry_run": False,
                                        "sub_bid": 17210}, lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(game.calls[-1][0], 10515)

    def test_pre_stop_stale_bag_and_resource_read_stop_never_write(self):
        game = TokenGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game = TokenGame()
        game.on_send = lambda cmd: game.inventory[0].update(quantity=9) if len(game.calls) == 2 else None
        self.assertFalse(self.execute(game).ok)
        self.assertEqual(self.writes(game), [])
        game = TokenGame()
        stopped = [False]
        original = game.assets
        def assets(**kwargs):
            stopped[0] = True
            return original(**kwargs)
        game.assets = assets
        self.assertFalse(self.run_task(game, {"use": True, "dry_run": False,
                                             "sub_bid": 17210}, lambda: stopped[0]).ok)
        self.assertEqual(self.writes(game), [])

    def test_send_exception_is_recorded_and_not_retried(self):
        game = TokenGame()
        def interrupt(command):
            if command == 10515:
                raise OSError("fixture")
        game.on_send = interrupt
        result = self.execute(game, max_use=10)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertIsNone(result.replies[-1]["reply"])

    def test_invalid_config_is_not_silently_accepted(self):
        original = json.loads(Path(__file__).with_name("usegift_cfg.json").read_text(encoding="utf-8"))
        for fault in ("schema", "range", "delivery", "duplicate", "quantity"):
            value = deepcopy(original)
            if fault == "schema":
                value["schema"] = 2
            elif fault == "range":
                value["gifts"]["39159"] = value["gifts"]["39158"]
            elif fault == "delivery":
                value["gifts"]["39158"]["choices"][0]["bid"] = 1
            elif fault == "duplicate":
                value["gifts"]["39158"]["choices"] *= 2
            else:
                value["gifts"]["39158"]["choices"][0]["num"] = True
            game = TokenGame()
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.execute(game).ok, fault)
            self.assertEqual(game.calls, [])

    def test_export_inventory_and_saved_settings_preserve_readonly(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_usegift_data import build_config
        import build_exe as B
        import build_release as BR
        name = "usegift_cfg.json"
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(name).read_text(encoding="utf-8")))
        self.assertIn("usegift_runtime", B.HIDDEN)
        self.assertIn("usegift_runtime.py", BR.RUNTIME)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        self.assertIn((name, "."), B.DEV_DATAS)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            path.write_text(json.dumps({"usegift": {"use": False, "dry_run": True,
                                                    "sub_bid": 0, "max_use": 1}}), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                values = TC.load_params()["usegift"]
            self.assertTrue(values["dry_run"])
            self.assertFalse(values["use"])
            self.assertEqual(path.read_bytes(), before)
        self.assertFalse(TR.build_tasks()["usegift"].default)

    def test_actual_clean_staging_has_exact_config(self):
        import build_exe as B
        with tempfile.TemporaryDirectory() as folder, patch.object(B, "MODE", "release"):
            pairs = B._resolve_datas(str(Path(folder) / "clean"))
            source = next(Path(src) for src, _ in pairs if Path(src).name == "usegift_cfg.json")
            self.assertEqual(source.read_bytes(), Path(__file__).with_name("usegift_cfg.json").read_bytes())

    def test_two_channel_real_bags_roundtrip_and_replay_without_consumption(self):
        for name in ("main14", "h365"):
            path = Path(__file__).resolve().parents[1] / (
                "reports/python-usegift-" + name + "-preview-20261028.json")
            receipt = json.loads(path.read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            game = TokenGame()
            record = next(row for row in receipt["phases"][0]["verification"]
                          if row.get("cmd") == 10500)
            body = game.codec.enc_fields(game.codec.recv["10500"], record["reply"])
            self.assertEqual(game.codec.decode(10500, body), record["reply"])
            game.bag = lambda: deepcopy(record["reply"])
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["lastState"], U.state(
                game.codec, receipt["statesAfter"]["usegift"]))
            self.assertEqual(self.writes(game), [])


class TokenMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_worker_and_gui_summary_confirm_one_token(self):
        game = TokenGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        selection, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        options = deepcopy(settings)
        options["usegift"] = {"use": True, "dry_run": False, "sub_bid": 17210}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["usegift"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["usegift"].ok, results[0]["usegift"].detail)
        self.assertEqual(results[0]["usegift"].done, 1)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())


if __name__ == "__main__":
    unittest.main()
