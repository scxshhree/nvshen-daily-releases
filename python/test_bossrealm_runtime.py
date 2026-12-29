"""Native BOSS-secret preview safety, bounded battles and typed final-state proof."""

from copy import deepcopy
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import battle_modes as BM
import bossrealm_runtime as R
import task_feature as TF
import task_runner as TR
from test_blackshop_runtime import value
from test_guildsecret_runtime import Game as BaseGame
from test_legacy_battle import Client


class Game(BaseGame):
    def __init__(self):
        super().__init__()
        self.timestamp = 1793201279
        self.state = {"day": 3, "num": 2, "buy_num": 0, "list": [
            {"id": ident, "group": ident, "boss_id": 88800 + ident, "hp": 1000,
             "max_hp": 1000, "status": 1, "endtime": 1000 if ident == 2 else 0}
            for ident in (1, 2, 3)]}
        self.saved["type"] = 0
        self.balances["lev"] = 180
        self.damage = 100

    def send(self, command, values=None, **options):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body)
        if command == 31000:
            reply = deepcopy(self.state)
        elif command == 31001:
            reply = {"code": 1, "msg": ""}
        elif command == 31004:
            target = next(row for row in self.state["list"] if row["group"] == values["id"])
            if self.update:
                target["status"] = 3
                self.balances["gold"] += 1000
                self.balances["coin"] += 1000000
            reply = {"code": 1, "msg": ""}
        elif command == 11211:
            reply = deepcopy(self.saved)
        elif command == 20030:
            reply = {"is_in_combat": 0}
        else:
            raise AssertionError("No purchases, formation saves or push sends")
        self.on_send(command)
        answer = self.overrides.get(command, reply)
        answer = answer(reply) if callable(answer) else answer
        if isinstance(answer, Exception):
            raise answer
        self.frames.append((command, deepcopy(answer)))
        return deepcopy(answer)

    def fight(self, *args, **options):
        self.battle_options.append(options)
        options["stop"]()
        if not self.settles:
            return None
        settled = dict(value(self.codec.recv["31005"]), result=2, all_dps=self.damage, combat_type=111)
        if self.update:
            self.state["num"] -= 1
            target = self.state["list"][1]
            target["hp"] = max(0, target["hp"] - self.damage)
            target["status"] = 2 if target["hp"] == 0 else 1
        self.frames.append((31005, deepcopy(settled)))
        return settled


class BossRealmTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=game), \
                patch("panel_partner.fetch_partners", return_value=[
                    {"partner_id": 1, "bid": 10001, "power": 100}]):
            return TR.build_tasks()["bossrealm"].run(
                game.bot, {"params": {"bossrealm": options}, "stop": stop, "log": lambda _: None})

    def test_preview_never_sends_the_old_challenge_probe(self):
        game = Game()
        result = self.run_task(game, {"dry_run": True})
        self.assertTrue(result.ok and result.skipped, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes(), [31000])

    def test_two_existing_attempts_count_confirmed_damage_not_a_boss_kill(self):
        game = Game()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(game.codes().count(31001), 2)
        self.assertEqual(result.replies[0]["damage"], 200)
        self.assertEqual(result.replies[0]["claims"], 0)
        self.assertTrue(all(options["combat_type"] == 111 for options in game.battle_options))
        self.assertFalse(set(game.codes()) & {31002, 31003, 31005, 11212, 20062})

    def test_kill_reward_needs_fresh_status_and_actual_income(self):
        game = Game()
        game.state["list"][1]["hp"] = 100
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(game.codes().count(31001), 1)
        self.assertEqual(game.codes().count(31004), 1)
        self.assertEqual(game.state["list"][1]["status"], 3)
        self.assertEqual(game.balances["gold"], 11000)

    def test_claim_only_and_rerun_are_idempotent(self):
        game = Game()
        game.state["list"][1].update(hp=0, status=2)
        result = self.run_task(game, {"challenge": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        game.calls.clear()
        result = self.run_task(game)
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(game.codes(), [31000])

    def test_no_attempts_or_closed_explicit_realm_do_not_probe_with_a_challenge(self):
        for option in ({}, {"realm": 1}):
            game = Game()
            if not option:
                game.state["num"] = 0
            result = self.run_task(game, option)
            self.assertTrue(result.idle, result.detail)
            self.assertEqual(game.codes(), [31000])

    def test_missing_corrupt_duplicate_or_inconsistent_state_is_failure_not_idle(self):
        for reply in (None, {}, {"_dec_err": "fixture"}):
            game = Game()
            game.overrides[31000] = reply
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(game.codes(), [31000])
        for field, change in (("num", True), ("day", 8)):
            game = Game()
            game.state[field] = change
            self.assertFalse(self.run_task(game).ok)
        game = Game()
        game.state["list"][1]["boss_id"] += 1
        self.assertFalse(self.run_task(game).ok)
        game = Game()
        game.state["list"][0] = deepcopy(game.state["list"][1])
        self.assertFalse(self.run_task(game).ok)

    def test_bad_options_fail_before_network(self):
        for options in ([], False, {"realm": True}, {"realm": 4}, {"max_fights": True},
                        {"max_fights": -1}, {"max_fights": 3}, {"dry_run": 1}, {"claim": "false"}):
            game = Game()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_unknown_or_rejected_battle_ack_is_not_repeated(self):
        for ack in (None, {}, {"code": 0, "msg": ""}):
            game = Game()
            game.overrides[31001] = ack
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.codes().count(31001), 1)
            self.assertEqual(game.battle_options, [])

    def test_unknown_settlement_or_wrong_damage_state_is_not_success(self):
        for kind in ("missing", "unchanged"):
            game = Game()
            game.settles = kind != "missing"
            game.update = kind != "unchanged"
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(game.codes().count(31001), 1)
            self.assertEqual(result.done, 0)

    def test_partial_confirmed_fight_survives_next_unknown_ack(self):
        game = Game()
        game.overrides[31001] = lambda reply: None if game.codes().count(31001) == 2 else reply
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(31001), 2)

    def test_unknown_claim_is_not_replayed_or_counted(self):
        game = Game()
        game.state["list"][1].update(hp=0, status=2)
        game.overrides[31004] = None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes().count(31004), 1)

    def test_stop_day_role_socket_or_transport_change_blocks_battle_completion(self):
        for kind in ("stop", "day", "role", "socket", "transport"):
            game, stopped = Game(), [False]

            def change(command):
                if command != 31001:
                    return
                if kind == "stop":
                    stopped[0] = True
                elif kind == "day":
                    game.timestamp += 86400
                elif kind == "role":
                    game.bot.role["rid"] += 1
                elif kind == "socket":
                    game.sock = object()
                else:
                    game._transport_err = "fixture"

            game.on_send = change
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, (kind, result.detail))
            self.assertEqual(game.codes().count(31001), 1)
            self.assertEqual(game.battle_options, [])

    def test_countdown_may_decrease_but_never_renew(self):
        game = Game()
        before = R.state(game.codec, game.state)
        after = deepcopy(before)
        after["list"][1]["endtime"] -= 5
        self.assertTrue(R.same_state(before, after, 2))
        self.assertFalse(R.same_state(before, after, 0))
        after["list"][1]["endtime"] += 6
        self.assertFalse(R.same_state(before, after, 20))

    def test_native_export_and_all_package_inventories_match(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_bossrealm_data import build_config, native_protocols
        self.assertEqual(R.load_rules(), build_config())
        game = Game()
        for side, rows in native_protocols().items():
            for code, fields in rows.items():
                self.assertEqual(getattr(game.codec, side)[code], fields)
        import build_exe as B
        import build_release as BR
        self.assertIn("bossrealm_runtime", B.HIDDEN)
        self.assertIn("bossrealm_cfg.json", BR.DATA)
        self.assertIn("bossrealm_cfg.json", BR.SPLIT_CORE_DATA)
        self.assertTrue(all("bossrealm_runtime.py" in row["files"] for row in BR._split_plan(verbose=False)))


class BossRealmPlaybackTests(unittest.TestCase):
    def test_real_playback_requires_current_type111_special_settlement_and_no_skip(self):
        client = Client(old=[
            (20027, {"combat_type": 111}), (20002, {"combat_type": 111}),
            (20004, {"combat_type": 111}), (20006, {"combat_type": 111, "result": 1}),
            (31005, {"combat_type": 25, "result": 1}),
            (31005, {"combat_type": 111, "result": 2})])
        bot = SimpleNamespace(cli=client, settle=[], log=lambda _: None)
        result = BM.Bot.fight(bot, {31005}, after=0, combat_type=111, deadline=1)
        self.assertEqual(result, {"combat_type": 111, "result": 2})
        self.assertEqual([command for command, _ in client.commands], [20001, 20019, 20005])

    def test_old_or_wrong_type_settlement_never_finishes_a_new_challenge(self):
        for after, kind in ((1, 111), (0, 25)):
            client = Client(old=[(31005, {"combat_type": kind, "result": 1})])
            client.sock = None
            bot = SimpleNamespace(cli=client, settle=[], log=lambda _: None)
            self.assertIsNone(BM.Bot.fight(bot, {31005}, after=after, combat_type=111, deadline=0.1))
            self.assertEqual(client.commands, [])


class BossRealmMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_main_preview_and_positive_native_worker_preserve_settings_and_selection(self):
        game = Game()
        game.state["list"][1]["hp"] = 100
        game.bot, self.bot.cli, self.bot.fight = self.bot, game, game.fight
        self.connect_fixture()
        before, choices = deepcopy(self.window.params), self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game), \
                patch("panel_partner.fetch_partners", return_value=[
                    {"partner_id": 1, "bid": 10001, "power": 100}]):
            for preview in (True, False):
                params = deepcopy(before)
                params["bossrealm"] = {"dry_run": preview, "max_fights": 1}
                count = len(results)
                self.assertTrue(self.window._start_worker(["bossrealm"], action="run", params=params))
                self.spin(lambda: len(results) > count)
                self.assertTrue(results[-1]["bossrealm"].ok, results[-1]["bossrealm"].detail)
                self.assertEqual(results[-1]["bossrealm"].done, 0 if preview else 2)
                if preview:
                    self.assertNotIn(31001, game.codes())
        self.assertEqual(self.window.params, before)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertFalse(self.window.worker.isRunning())

    def test_main_stop_during_initial_query_never_challenges_or_claims(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        entered, release = self.event(), self.event()
        game.on_send = lambda _: (entered.set(), release.wait(3))
        results = []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["bossrealm"], action="run", params={}))
            self.spin(entered.is_set)
            self.window.on_stop()
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[-1]["bossrealm"].ok)
        self.assertEqual(game.codes(), [31000])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
