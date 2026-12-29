"""Temple previews never claim; native costs and exact state confirm enabled actions."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import stargod_runtime as S
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_quick_battle_runtime import QuickGame


class TempleGame(QuickGame):
    def __init__(self, level=25, pending=30, items=20):
        super().__init__(items=items)
        self.state = {"star_god_level": level, "star_zf_level": 2, "unget_item_cnt": pending}
        self.override = lambda command, reply: reply
        self.cli.frames = [(30900, deepcopy(self.state)), (10500, self.bag())]

    def bag(self):
        value = super().bag()
        for row in value["item_list"]:
            row["base_id"] = 206100100
        return value

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, values))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 30900:
            reply = self.state
        elif command == 10500:
            reply = self.bag()
        elif command == 30901:
            amount = self.state["unget_item_cnt"]
            if self.update:
                self.items += amount
                self.state["unget_item_cnt"] = 0
            self.post()
            reply = {"result": 1, "msg": "", "item_id": 206100100, "num": amount}
        elif command == 30902:
            if self.update:
                self.items -= 10 + 5 * (self.state["star_god_level"] // 50)
                self.state["star_god_level"] += 1
            self.post()
            reply = {"result": 1, "msg": "", "star_god_level": self.state["star_god_level"]}
        else:
            raise AssertionError("No blessing, summon, purchase or guessed legacy protocol")
        return deepcopy(self.override(command, reply))


class TempleTests(unittest.TestCase):
    def run_task(self, game, params=None, stop=None):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()["stargodup"].run(game.bot, {
                "params": {"stargodup": params}, "stop": stop, "log": lambda _: None})

    def writes(self, game):
        return [command for command, _ in game.calls if command in (30901, 30902)]

    def test_default_preview_does_not_claim_even_with_pending_stones_and_materials(self):
        game = TempleGame()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(self.writes(game), [])
        self.assertEqual((game.items, game.state["unget_item_cnt"]), (20, 30))
        self.assertEqual(game.assets_calls, 0)
        self.assertEqual(result.replies[0]["previewUpgrades"], 1)

    def test_actual_two_channel_preview_packets_roundtrip_and_same_engine_readonly(self):
        for channel in ("main14", "h365"):
            receipt = json.loads((Path(__file__).resolve().parents[1] /
                                 ("reports/python-stargod-" + channel + "-preview-20261028.json")
                                 ).read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            self.assertTrue(receipt["independentStateVerified"])
            records = receipt["phases"][0]["verification"]
            game = TempleGame()
            game.state = deepcopy(next(row["reply"] for row in records if row.get("cmd") == 30900))
            bag = next(row["reply"] for row in records if row.get("cmd") == 10500)
            game.items = S.stones(game.codec, bag)
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(result.replies[0]["lastState"], receipt["statesAfter"]["stargodup"])
            self.assertEqual(result.replies[0]["lastStones"], game.items)
            self.assertEqual(self.writes(game), [])
            for row in records:
                if row.get("cmd"):
                    body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
                    self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])

    def test_invalid_missing_or_noncontiguous_config_never_queries(self):
        for value in ({"schema": 2}, {"schema": 1, "materialId": 1, "levels": {}},
                      {"schema": 1, "materialId": 1,
                       "levels": {"1": {"level": 1, "consume": [[1, 10]]}}}):
            game = TempleGame()
            with patch("pathlib.Path.read_text", return_value=json.dumps(value)):
                self.assertFalse(self.run_task(game, {"dry_run": False}).ok)
            self.assertEqual(game.calls, [])

    def test_zero_rounds_preview_and_both_disabled_are_readonly(self):
        for params in ({"dry_run": False, "rounds": 0},
                       {"dry_run": True, "rounds": 20},
                       {"dry_run": False, "claim": False, "upgrade": False}):
            game = TempleGame()
            self.assertTrue(self.run_task(game, params).ok)
            self.assertEqual(self.writes(game), [])

    def test_claim_only_requires_exact_pending_reset_bag_credit_and_same_levels(self):
        game = TempleGame()
        result = self.run_task(game, {"dry_run": False, "upgrade": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.writes(game), [30901])
        self.assertEqual((game.items, game.state["star_god_level"]), (50, 25))
        self.assertEqual(result.replies[0]["claimedStones"], 30)
        self.assertTrue(self.run_task(game, {"dry_run": False, "upgrade": False}).idle)
        self.assertEqual(self.writes(game), [30901])
        for row in result.replies[1:]:
            body = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], body), row["reply"])

    def test_native_current_level_cost_does_not_jump_at_25_or_use_next_level_cost_at_49(self):
        for level, cost in ((25, 10), (49, 10), (50, 15), (75, 15), (100, 20), (499, 55)):
            game = TempleGame(level, 0, cost)
            result = self.run_task(game, {"dry_run": False, "rounds": 1})
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 1)
            self.assertEqual(self.writes(game), [30902])
            self.assertEqual((game.items, game.state["star_god_level"]), (0, level + 1))

    def test_claim_then_bounded_upgrades_preserve_level_and_cost_totals(self):
        game = TempleGame(level=49, pending=30, items=10)
        result = self.run_task(game, {"dry_run": False, "rounds": 2})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [30901, 30902, 30902])
        self.assertEqual(result.done, 3)
        self.assertEqual((game.state["star_god_level"], game.items), (51, 15))
        self.assertEqual(result.replies[0]["spentStones"], 25)

    def test_insufficient_materials_and_max_level_never_attempt_upgrade_or_purchase(self):
        for level, items in ((25, 9), (50, 14), (500, 1000)):
            game = TempleGame(level, 0, items)
            result = self.run_task(game, {"dry_run": False})
            self.assertTrue(result.ok)
            self.assertTrue(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_bad_options_fail_before_any_query(self):
        for params in (False, [], {"claim": 1}, {"upgrade": "false"}, {"dry_run": 0},
                       {"rounds": True}, {"rounds": -1}, {"rounds": 21}):
            game = TempleGame()
            self.assertFalse(self.run_task(game, params).ok)
            self.assertEqual(game.calls, [])

    def test_missing_truncated_extended_unknown_level_or_duplicate_bag_stacks_fail(self):
        for command, reply in ((30900, None), (30900, {}), (10500, {}),
                               (30900, {"star_god_level": 501, "star_zf_level": 2, "unget_item_cnt": 0}),
                               (30900, {"star_god_level": 25, "star_zf_level": 2,
                                        "unget_item_cnt": True}),
                               (30900, dict(TempleGame().state, _trailing=0))):
            game = TempleGame()
            game.override = lambda cmd, value: reply if cmd == command else value
            self.assertFalse(self.run_task(game, {"dry_run": False}).ok)
            self.assertEqual(self.writes(game), [])
        game = TempleGame()
        bag = game.bag()
        bag["item_list"] *= 2
        game.override = lambda cmd, value: bag if cmd == 10500 else value
        self.assertFalse(self.run_task(game, {"dry_run": False}).ok)
        self.assertEqual(self.writes(game), [])

    def test_unknown_refused_wrong_material_or_quantity_claim_ack_never_replays(self):
        for reply in (None, {}, {"result": 0, "msg": "", "item_id": 206100100, "num": 30},
                      {"result": True, "msg": "", "item_id": 206100100, "num": 30},
                      {"result": 1, "msg": "", "item_id": 3, "num": 30},
                      {"result": 1, "msg": "", "item_id": 206100100, "num": 29}):
            game = TempleGame()
            game.override = lambda cmd, value: reply if cmd == 30901 else value
            result = self.run_task(game, {"dry_run": False})
            self.assertFalse(result.ok, reply)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [30901])

    def test_claim_ack_without_state_or_inventory_and_other_changes_are_not_credited(self):
        for fault in ("no-update", "quantity", "level", "blessing", "diamonds"):
            game = TempleGame()
            if fault == "no-update":
                game.update = False
            else:
                def mutate():
                    if fault == "quantity":
                        game.items -= 1
                    elif fault == "level":
                        game.state["star_god_level"] += 1
                    elif fault == "blessing":
                        game.state["star_zf_level"] += 1
                    else:
                        game.gold -= 1
                game.post = mutate
            result = self.run_task(game, {"dry_run": False})
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [30901])

    def test_upgrade_refusal_wrong_level_and_unconfirmed_materials_do_not_continue(self):
        for fault in ("unknown", "refusal", "wrong-level", "no-update", "wrong-cost", "diamonds"):
            game = TempleGame(pending=0)
            if fault == "unknown":
                game.override = lambda cmd, value: None if cmd == 30902 else value
            elif fault == "refusal":
                game.override = lambda cmd, value: dict(value, result=0) if cmd == 30902 else value
            elif fault == "wrong-level":
                game.override = lambda cmd, value: dict(value, star_god_level=27) if cmd == 30902 else value
            elif fault == "no-update":
                game.update = False
            elif fault == "wrong-cost":
                game.post = lambda: setattr(game, "items", game.items + 1)
            else:
                game.post = lambda: setattr(game, "gold", game.gold - 1)
            result = self.run_task(game, {"dry_run": False, "rounds": 2})
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(self.writes(game), [30902])

    def test_confirmed_claim_survives_unknown_upgrade_and_unknown_attempt_is_retained(self):
        game = TempleGame()
        game.override = lambda cmd, value: None if cmd == 30902 else value
        result = self.run_task(game, {"dry_run": False})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["claimedStones"], 30)
        self.assertEqual(self.writes(game), [30901, 30902])
        self.assertIsNone(result.replies[-1]["reply"])

    def test_stop_or_role_socket_reader_transport_change_stops_after_claim(self):
        for mode in ("stop", "role", "socket", "reader", "bot", "transport"):
            game = TempleGame()
            stopped = [False]
            def change():
                if mode == "stop":
                    stopped[0] = True
                elif mode == "role":
                    game.bot.role["rid"] += 1
                elif mode == "socket":
                    game.cli.sock = object()
                elif mode == "reader":
                    game.cli = object()
                elif mode == "bot":
                    game.bot.cli = object()
                else:
                    game.cli._transport_err = "fixture"
            game.post = change
            self.assertFalse(self.run_task(game, {"dry_run": False}, stop=lambda: stopped[0]).ok)
            self.assertEqual(game.calls[-1][0], 30901)

    def test_pre_stop_cross_day_or_send_exception_never_retries(self):
        game = TempleGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        game = TempleGame()
        now = [datetime(2026, 10, 28, 23, 59, 59, tzinfo=timezone(timedelta(hours=8)))]
        game.post = lambda: now.__setitem__(0, now[0] + timedelta(seconds=2))
        with patch("stargod_runtime.datetime", SimpleNamespace(now=lambda tz: now[0])):
            self.assertFalse(self.run_task(game, {"dry_run": False}).ok)
        self.assertEqual(game.calls[-1][0], 30901)
        game = TempleGame()
        game.on_send = lambda cmd: (_ for _ in ()).throw(OSError("fixture")) if cmd == 30901 else None
        result = self.run_task(game, {"dry_run": False})
        self.assertFalse(result.ok)
        self.assertEqual(self.writes(game), [30901])
        self.assertIsNone(result.replies[-1]["reply"])

    def test_native_export_and_package_inventories_are_portable_and_staged(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_stargod_data import build_config
        import build_exe as B
        import build_release as BR
        name = "stargod_cfg.json"
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(name).read_text(encoding="utf-8")))
        self.assertEqual(len(S.load_rules()["levels"]), 501)
        self.assertIn("stargod_runtime", B.HIDDEN)
        self.assertIn("stargod_runtime.py", BR.RUNTIME)
        self.assertIn((name, "."), B.DEV_DATAS)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        with tempfile.TemporaryDirectory() as folder, patch.object(B, "MODE", "release"):
            pairs = B._resolve_datas(str(Path(folder) / "clean"))
            source = next(Path(src) for src, _ in pairs if Path(src).name == name)
            self.assertEqual(source.read_bytes(), Path(__file__).with_name(name).read_bytes())

    def test_native_name_key_default_preview_and_saved_parameters_stay_unchanged(self):
        self.assertEqual(TR.build_tasks()["stargodup"].name, "星神殿")
        self.assertFalse(TR.build_tasks()["stargodup"].default)
        self.assertTrue(TC.defaults("stargodup")["dry_run"])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            path.write_text(json.dumps({"stargodup": {"dry_run": False, "rounds": 2}}), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                ps = TC.load_params()["stargodup"]
            self.assertFalse(ps["dry_run"])
            self.assertEqual(ps["rounds"], 2)
            self.assertEqual(path.read_bytes(), before)


class TempleGuardTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_login_rewards_session import StargodClaimGuard
        self.game, self.guard = TempleGame(), StargodClaimGuard(True, 5)

    def test_current_pending_materials_only_once_and_no_upgrade_or_old_protocol(self):
        self.guard.check(self.game.cli, 30901, b"")
        self.assertEqual(self.guard.sent, {(30901, 30)})
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 30901, b"")
        for command in (30902, 30903, 29352, 29702, 30200):
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, command, b"")

    def test_empty_pending_preview_zero_nonempty_request_and_corrupt_latest_fail(self):
        for maximum, execute, body in ((0, True, b""), (5, False, b""), (5, True, b"\0")):
            self.guard.maximum, self.guard.execute = maximum, execute
            with self.assertRaises(PermissionError):
                self.guard.check(self.game.cli, 30901, body)
        self.setUp()
        self.game.cli.frames.append((30900, dict(self.game.state, unget_item_cnt=0)))
        with self.assertRaises(PermissionError):
            self.guard.check(self.game.cli, 30901, b"")
        self.game.cli.frames.append((30900, None))
        with self.assertRaises(ValueError):
            self.guard.check(self.game.cli, 30901, b"")


class TempleMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_worker_claims_without_upgrade_and_preserves_controls(self):
        game = TempleGame()
        game.bot = self.bot
        self.bot.cli = game.cli
        self.connect_fixture()
        results = []
        before = self.window.checked_keys()
        params = deepcopy(self.window.params)
        params["stargodup"] = {"dry_run": False, "claim": True, "upgrade": False, "rounds": 1}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["stargodup"], action="run", params=params))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["stargodup"].ok)
        self.assertEqual(results[0]["stargodup"].done, 1)
        self.assertEqual(game.state["star_god_level"], 25)
        self.assertEqual(self.window.checked_keys(), before)
        self.assertFalse(self.window.worker.isRunning())
        self.assertTrue(self.window.btn_start.isEnabled())
        self.bot.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
