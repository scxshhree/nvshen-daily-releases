"""Resource-dungeon free routing, counters, settlement and actual GUI regressions."""

from copy import deepcopy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import stonedun_runtime as S
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_quick_battle_runtime import QuickGame


class StoneGame(QuickGame):
    def __init__(self, used=0):
        super().__init__()
        self.clock = 100000
        self.cli.now = lambda: self.clock
        self.cli.frames = []
        self.cli.frames.append((10306, {"power": 10000000, "max_power": 10000000}))
        self.cli.frames.append((10301, dict(self.bot.role, lev=100, vip_lev=0,
                                           power=10000000, max_power=10000000)))
        self.current = {"list": [{"type": i, "day_num": used} for i in range(1, 7)],
                        "pass_list": [{"id": i} for i in (109, 209, 309, 409, 507, 609)]}
        self.override = lambda command, value: value
        self.result = 1
        self.busy = 0
        self.ack = {"code": 1, "msg": ""}

    def assets(self, **kwargs):
        return {"red_gold": 0, **super().assets(**kwargs)}

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 13030:
            reply = self.current
        elif command == 20030:
            reply = {"is_in_combat": self.busy}
        elif command in (13031, 13032):
            rules = S.load_rules()
            kind = next(int(key) for key, row in rules["types"].items()
                        if str(values["id"]) in row["stages"])
            row = next(row for row in self.current["list"] if row["type"] == kind)
            if row["day_num"] >= 2:
                raise AssertionError("Forbidden paid attempt")
            if self.update:
                row["day_num"] += 1
                if command == 13031 and self.result == 1:
                    self.current["pass_list"].append({"id": values["id"]})
            if command == 13031:
                self.cli.frames.append((20006, {"combat_type": 14, "result": self.result}))
            self.post()
            reply = dict(self.ack, **({"id": values["id"]} if command == 13032 else {}))
        else:
            raise AssertionError("Unexpected buy, formation save, skip or unrelated command")
        reply = deepcopy(self.override(command, reply))
        self.cli.frames.append((command, deepcopy(reply)))
        return reply


class StoneTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["stonedun"].run(game.bot, {
                "params": {"stonedun": options}, "log": lambda _: None, "stop": stop})

    def writes(self, game):
        return [(code, values) for code, values in game.calls if code in (13031, 13032)]

    def test_six_types_two_free_attempts_exact_ids_and_repeat_idle(self):
        game = StoneGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 12)
        self.assertEqual(result.replies[0]["perType"], {str(i): 2 for i in range(1, 7)})
        self.assertEqual([values["id"] for code, values in self.writes(game)],
                         [109, 209, 309, 409, 507, 609] * 2)
        self.assertTrue(all(code == 13032 for code, _ in self.writes(game)))
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(len(self.writes(game)), 12)
        for row in result.replies[1:]:
            body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])

    def test_saved_two_rounds_is_preserved_and_each_type_stops_before_paid(self):
        game = StoneGame()
        result = self.run_task(game, {"max_sweep": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 12)
        game = StoneGame(1)
        self.assertEqual(self.run_task(game).done, 6)
        game = StoneGame(3)
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(self.writes(game), [])

    def test_short_daily_clears_all_free_types_without_challenging(self):
        from daily_runtime import simple_daily_profile
        _, params = simple_daily_profile()
        game = StoneGame()
        result = self.run_task(game, params["stonedun"])
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.writes(game)), 12)
        self.assertTrue(all(command == 13032 for command, _ in self.writes(game)))
        self.assertTrue(params["stonedun"]["clear_free"])

    def test_empty_types_zero_preview_or_disabled_actions_are_readonly(self):
        for options in ({"types": []}, {"max_sweep": 0}, {"dry_run": True},
                        {"sweep": False, "do_challenge": False}):
            game = StoneGame()
            self.assertTrue(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [(13030, {})])
            self.assertEqual(game.assets_calls, 0)

    def test_one_round_cap_does_not_silently_expand_to_two(self):
        game = StoneGame()
        result = self.run_task(game, {"max_sweep": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 6)
        self.assertTrue(all(row["day_num"] == 1 for row in game.current["list"]))

    def test_only_native_passed_stages_are_swept_never_try_foreign_vip_stage(self):
        game = StoneGame()
        game.current["pass_list"] = [{"id": 503}, {"id": 609}]
        result = self.run_task(game, {"types": [5], "do_challenge": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(13032, {"id": 503})] * 2)

    def test_no_eligible_stage_remains_failure_not_fake_exhaustion(self):
        game = StoneGame()
        game.current["pass_list"] = []
        result = self.run_task(game, {"types": [5], "do_challenge": False})
        self.assertFalse(result.ok)
        self.assertFalse(result.idle)
        self.assertEqual(game.current["list"][4]["day_num"], 0)
        self.assertEqual(self.writes(game), [])

    def test_explicit_challenge_uses_first_unpassed_native_predecessor_and_real_result(self):
        game = StoneGame()
        game.current["pass_list"] = [{"id": 101}]
        result = self.run_task(game, {"types": [1], "sweep": False, "max_sweep": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(13031, {"id": 102})])
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["battles"], 1)
        self.assertIn({"id": 102}, game.current["pass_list"])

    def test_power_level_and_native_type_unlock_filter_routes(self):
        game = StoneGame()
        game.cli.frames[0] = (10306, {"power": 60000, "max_power": 60000})
        game.current["pass_list"] = [{"id": 501}, {"id": 507}]
        result = self.run_task(game, {"types": [5], "do_challenge": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(13032, {"id": 501})] * 2)
        game = StoneGame()
        game.asset_reply = dict(game.assets(refresh=True), lev=69)
        game.current["list"] = [row for row in game.current["list"] if row["type"] != 5]
        self.assertTrue(self.run_task(game, {"types": [5]}).idle)
        self.assertEqual(self.writes(game), [])
        game = StoneGame()
        game.asset_reply = dict(game.assets(refresh=True), lev=80)
        game.current["pass_list"] = []
        result = self.run_task(game, {"types": [5], "max_sweep": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(13031, {"id": 501})])

    def test_busy_or_unknown_settlement_does_not_restart(self):
        game = StoneGame()
        game.current["pass_list"] = []
        game.busy = 1
        self.assertFalse(self.run_task(game, {"types": [1]}).ok)
        self.assertEqual(self.writes(game), [])
        game = StoneGame()
        game.current["pass_list"] = []
        with patch("daily_runtime.wait_battle", return_value=None):
            self.assertFalse(self.run_task(game, {"types": [1]}).ok)
        self.assertEqual(len(self.writes(game)), 1)

    def test_actual_loss_preserves_counter_and_stops_all_followup_attempts(self):
        game = StoneGame()
        game.current["pass_list"] = []
        game.result = 0
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["lost"])
        self.assertEqual(result.done, 1)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertEqual(game.current["pass_list"], [])

    def test_malformed_or_missing_counter_list_and_unknown_pass_never_writes(self):
        base = StoneGame().current
        for reply in (None, {}, dict(base, list=base["list"] * 2),
                      dict(base, list=[{"type": 1, "day_num": True}]),
                      dict(base, list=[{"type": 1, "day_num": 10}]),
                      dict(base, pass_list=[{"id": 9999}]),
                      dict(base, pass_list=base["pass_list"] * 2),
                      dict(base, _trailing=0)):
            game = StoneGame()
            game.override = lambda cmd, value: reply if cmd == 13030 else value
            self.assertFalse(self.run_task(game).ok, reply)
            self.assertEqual(self.writes(game), [])

    def test_missing_unlocked_type_is_not_assumed_zero_or_exhausted(self):
        game = StoneGame()
        game.current["list"].pop()
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_unknown_refused_boolean_or_wrong_sweep_ack_stops_once(self):
        for reply in (None, {}, {"code": 0, "msg": "", "id": 109},
                      {"code": True, "msg": "", "id": 109},
                      {"code": 1, "msg": "", "id": 108},
                      {"code": 1, "msg": "", "id": 109, "extra": 0}):
            game = StoneGame()
            game.override = lambda cmd, value: reply if cmd == 13032 else value
            result = self.run_task(game)
            self.assertFalse(result.ok, reply)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_ack_without_exact_counter_or_unrelated_state_or_free_assets_is_not_success(self):
        for fault in ("no-update", "other", "pass", "gold", "red", "coin"):
            game = StoneGame()
            if fault == "no-update":
                game.update = False
            else:
                def mutate():
                    if fault == "other":
                        game.current["list"][1]["day_num"] = 1
                    elif fault == "pass":
                        game.current["pass_list"].pop()
                    elif fault == "gold":
                        game.gold -= 1
                    else:
                        game.asset_reply = dict(game.assets(refresh=True),
                                                **{"red_gold" if fault == "red" else "coin": -1})
                game.post = mutate
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_partial_confirmed_work_survives_next_unknown_attempt(self):
        game = StoneGame()
        game.override = lambda cmd, value: None if cmd == 13032 and len(self.writes(game)) == 2 else value
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["swept"], 1)

    def test_stop_role_socket_client_transport_or_day_change_never_replays(self):
        for fault in ("stop", "role", "socket", "bot", "transport", "day"):
            game = StoneGame()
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
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(game.calls[-1][0], 13032)

    def test_pre_stop_bad_options_and_stale_preflight_never_write(self):
        game = StoneGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        for options in ([], False, {"sweep": "false"}, {"dry_run": 1}, {"max_sweep": True},
                        {"max_sweep": -1}, {"max_sweep": 13}, {"types": [True]},
                        {"types": [1, 1]}, {"types": [7]}, {"dun_id": 2}, {"wait_seconds": 0}):
            game = StoneGame()
            self.assertFalse(self.run_task(game, options).ok, options)
            self.assertEqual(game.calls, [])
        game = StoneGame()
        game.on_send = lambda code: game.current["list"][1].update(day_num=1) if (
            code == 13030 and len(game.calls) == 2) else None
        self.assertFalse(self.run_task(game).ok)
        self.assertEqual(self.writes(game), [])

    def test_missing_or_corrupt_latest_power_prevents_writes_without_fallback(self):
        for frames in ([], [(10306, {"power": 10000, "max_power": True})],
                       [(10306, {"power": 1, "max_power": 10000000}), (10306, {})]):
            game = StoneGame()
            game.cli.frames = frames
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_export_package_inventory_and_all_six_native_types(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_stonedun_data import build_config
        import build_exe as B
        import build_release as BR
        name = "stonedun_cfg.json"
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(name).read_text(encoding="utf-8")))
        rules = S.load_rules()
        self.assertEqual(sum(len(row["stages"]) for row in rules["types"].values()), 54)
        self.assertEqual(rules["types"]["6"]["activate"], [["lev", 26]])
        self.assertIn("stonedun_runtime", B.HIDDEN)
        self.assertIn("stonedun_runtime.py", BR.RUNTIME)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        self.assertIn((name, "."), B.DEV_DATAS)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            path.write_text(json.dumps({"stonedun": {"max_sweep": 2, "dry_run": False}}), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                self.assertEqual(TC.load_params()["stonedun"]["max_sweep"], 2)
            self.assertEqual(path.read_bytes(), before)
        self.assertFalse(TR.build_tasks()["stonedun"].default)

    def test_captured_two_channel_previews_and_ten_sweep_transitions(self):
        root = Path(__file__).resolve().parents[1] / "reports"
        for name in ("main14-preview", "h365-preview-retry"):
            receipt = json.loads((root / ("python-stonedun-" + name + "-20261028.json")).read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            game = StoneGame()
            game.current = deepcopy(receipt["statesAfter"]["stonedun"])
            result = self.run_task(game, {"dry_run": True})
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["lastState"], S.state(game.codec, game.current))
            self.assertEqual(self.writes(game), [])
            for row in result.replies[1:]:
                wire = game.codec.enc_fields(game.codec.recv["13030"], row["reply"])
                self.assertEqual(game.codec.decode(13030, wire), row["reply"])
        receipt = json.loads((root / "python-stonedun-main14-first-20261028.json").read_text(encoding="utf-8"))
        game = StoneGame()
        writes = [row for row in receipt["phases"][0]["verification"] if row.get("cmd") == 13032]
        self.assertEqual(len(writes), 10)
        for row in writes:
            self.assertTrue(S.confirmed(row["before"], row["after"], row["type"], 13032, row["target"]))
            wire = game.codec.enc_fields(game.codec.recv["13032"], row["reply"])
            self.assertEqual(game.codec.decode(13032, wire), row["reply"])
        initial = next(row["reply"] for row in receipt["phases"][0]["verification"] if row.get("cmd") == 13030)
        game.current = deepcopy(initial)
        result = self.run_task(game, {"sweep": True, "do_challenge": False, "max_sweep": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 10)
        self.assertEqual(result.replies[0]["lastState"], S.state(game.codec, receipt["statesAfter"]["stonedun"]))

    def test_real_wire_guard_accepts_only_fresh_cleared_free_sweep_once(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import ResourceDungeonGuard
        game = StoneGame()
        game.send(13030)
        body = game.codec.enc_fields(game.codec.send["13032"], {"id": 109})
        guard = ResourceDungeonGuard(True, 12)
        guard.check(game.cli, 13032, body)
        with self.assertRaises(PermissionError):
            guard.check(game.cli, 13032, body)
        for fault in ("preview", "paid", "unpassed", "challenge", "wrong-id", "zero"):
            game = StoneGame(2 if fault == "paid" else 0)
            if fault == "unpassed":
                game.current["pass_list"] = []
            game.send(13030)
            guard = ResourceDungeonGuard(fault != "preview", 0 if fault == "zero" else 12)
            payload = game.codec.enc_fields(game.codec.send["13032"],
                                           {"id": 9999 if fault == "wrong-id" else 109})
            with self.assertRaises(PermissionError, msg=fault):
                guard.check(game.cli, 13031 if fault == "challenge" else 13032, payload)

    def test_config_error_and_send_exception_never_replays(self):
        for fault in ("price", "missing", "stage"):
            value = json.loads(Path(__file__).with_name("stonedun_cfg.json").read_text(encoding="utf-8"))
            if fault == "price":
                value["types"]["1"]["attempts"]["1"]["cost"] = 50
            elif fault == "missing":
                value["types"].pop("6")
            else:
                value["types"]["5"]["stages"]["507"]["dun_type"] = 6
            game = StoneGame()
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.run_task(game).ok, fault)
            self.assertEqual(game.calls, [])
        game = StoneGame()
        def interrupt(command):
            if command == 13032:
                raise OSError("fixture")
        game.on_send = interrupt
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertIsNone(result.replies[-1]["reply"])


class StoneMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_worker_confirms_free_sweeps_and_preserves_settings(self):
        game = StoneGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        selection, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        options = deepcopy(settings)
        options["stonedun"] = {"types": [1], "do_challenge": False, "max_sweep": 2}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["stonedun"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["stonedun"].ok, results[0]["stonedun"].detail)
        self.assertEqual(results[0]["stonedun"].done, 2)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())


class StoneDailyTests(unittest.TestCase):
    def run_flow(self, game, params=None, keys=None):
        import daily_runtime as DR
        from task_registry import TaskResult
        original = game.send
        def send(command, values=None, **kwargs):
            if command == 10400:
                game.calls.append((command, dict(values or {})))
                return {"quest_list": [{"id": qid, "finish": 2, "progress": []}
                                       for qid in TF.QUEST_ACT]}
            if command == 20300:
                game.calls.append((command, {}))
                return {"activity_box": [{"activity": tier} for tier in DR.TIERS]}
            return original(command, values, **kwargs)
        game.send = send
        with patch.object(TF, "make_r", return_value=game), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            return DR.run_daily_flow(game.bot, params=params or {}, log=lambda _: None,
                                     keys=["stonedun"] if keys is None else keys)

    def test_completed_activity_does_not_discard_other_ten_free_sweeps(self):
        game = StoneGame()
        game.current["list"][0]["day_num"] = 2
        result = self.run_flow(game, {"stonedun": {"clear_free": True, "max_sweep": 2}})
        self.assertTrue(result.ok, result.detail)
        phase = next(row for row in result.replies if row.get("key") == "stonedun")
        self.assertEqual(phase["done"], 10)
        self.assertEqual(phase["phase"], "daily_resources")
        self.assertTrue(all(code == 13032 for code, _ in game.calls if code in (13031, 13032)))

    def test_completed_daily_never_turns_saved_challenge_on_for_free_cleanup(self):
        game = StoneGame()
        game.current["pass_list"] = []
        result = self.run_flow(game, {"stonedun": {"clear_free": True, "do_challenge": True}})
        self.assertFalse(result.ok)
        self.assertFalse(any(code in (13031, 13032) for code, _ in game.calls))

    def test_master_preview_no_gameplay_unselected_zero_disabled_or_explicit_filter_are_respected(self):
        for params, keys in (
                ({"actchain": {"dry_run": True}, "stonedun": {"clear_free": True}}, None),
                ({"actchain": {"do_gameplay": False}, "stonedun": {"clear_free": True}}, None),
                ({"stonedun": {"clear_free": True}}, []),
                ({"stonedun": {"clear_free": False}}, None),
                ({"stonedun": {"clear_free": True, "max_sweep": 0}}, None),
                ({"stonedun": {"clear_free": True, "sweep": False}}, None),
                ({"stonedun": {"clear_free": True, "types": []}}, None)):
            game = StoneGame()
            self.assertTrue(self.run_flow(game, params, keys).ok, params)
            self.assertFalse(any(code in (13031, 13032) for code, _ in game.calls))
        game = StoneGame()
        result = self.run_flow(game, {"stonedun": {"clear_free": True, "types": [4], "max_sweep": 1}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual([(code, values) for code, values in game.calls if code == 13032],
                         [(13032, {"id": 209})])

    def test_failure_after_daily_completed_is_not_a_green_workflow(self):
        game = StoneGame()
        game.override = lambda cmd, value: None if cmd == 13032 else value
        result = self.run_flow(game, {"stonedun": {"clear_free": True}})
        self.assertFalse(result.ok)
        self.assertEqual(sum(code == 13032 for code, _ in game.calls), 1)

    def test_short_profile_preserves_settings_preview_zero_filter_and_optout(self):
        import daily_runtime as DR
        saved = {"stonedun": {"max_sweep": 0, "types": [5], "dry_run": True, "clear_free": False}}
        before = deepcopy(saved)
        _, params = DR.simple_daily_profile(saved)
        self.assertEqual(params["stonedun"]["max_sweep"], 0)
        self.assertEqual(params["stonedun"]["types"], [5])
        self.assertTrue(params["stonedun"]["dry_run"])
        self.assertFalse(params["stonedun"]["clear_free"])
        self.assertFalse(params["stonedun"]["do_challenge"])
        self.assertEqual(saved, before)


if __name__ == "__main__":
    unittest.main()
