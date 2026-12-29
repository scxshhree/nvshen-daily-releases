"""Native guild-secret cycle, stage rewards and one-shot battle guards."""

from copy import deepcopy
import importlib.util
import json
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import guildsecret_runtime as G
import nvshen_bot as N
import task_feature as T
import task_runner as TR
from test_blackshop_runtime import value


class Game:
    def __init__(self):
        self.codec = N.Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))
        self.cli, self.sock, self.frames = self, object(), []
        self.bot = SimpleNamespace(cli=self, role={"rid": 1, "srv_id": "fixture", "name": "Fixture"}, fight=self.fight)
        self.timestamp = 1793181600
        self.state = dict(value(self.codec.recv["26800"]), bid=91001, count=2, last_buy_time=2,
                          hp=1000, max_hp=1000, end_time=self.timestamp + 3600,
                          count_time=self.timestamp - 100, boss_list=[{"boss_id": 91001}],
                          dps=100, is_reward=1)
        self.balances = {"lev": 100, "activity": 120, "gold": 10000, "red_gold": 0, "coin": 10000,
                         "guild": 100, "brave_symbol": 10}
        self.vitality = 2000
        self.calls, self.overrides = [], {}
        self.on_send, self.update, self.settles = lambda _: None, True, True
        self.battle_options = []
        self.rules = G.load_rules()
        self.saved = {"type": 27, "formation_type": 11, "hallows_id": 0, "pos_info": [{"pos": 1, "id": 1}]}
        self.post = 1

    def now(self):
        return self.timestamp

    def assets(self, **options):
        return deepcopy(self.balances)

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        body = self.codec.enc_fields(self.codec.send[str(command)], values)
        decoded, used = self.codec.dec_fields(self.codec.send[str(command)], body)
        assert decoded == values and used == len(body)
        if command == 26800:
            reply = deepcopy(self.state)
        elif command == 26810:
            reply = {"vitality": self.vitality}
        elif command == 26801:
            if self.update:
                self.state.update(bid=values["boss_id"], hp=1000, max_hp=1000,
                                  end_time=self.timestamp + 86400, count_time=self.timestamp,
                                  count=2, dps=0, is_reward=0, progress_reward=[])
                self.vitality -= 1500
            reply = {"flag": 1, "msg": ""}
        elif command == 26804:
            if self.update:
                self.state["progress_reward"].append({"order": values["number"]})
                award = next(row for row in self.rules["bosses"][str(values["boss_id"])]["rewards"]
                             if row["number"] == values["number"])
                for bid, amount in award["reward"]:
                    self.balances["guild" if bid == 10 else "brave_symbol"] += amount
            reply = {"flag": 1, "msg": "", "number": values["number"]}
        elif command in (26802, 26805):
            if command == 26805 and self.update:
                self.state["count"] -= 1
                self.state["hp"] = max(0, self.state["hp"] - 100)
                self.state["is_reward"] = 1
            reply = {"flag": 1, "msg": ""}
            if command == 26802:
                reply["combat_type"] = 34
        elif command == 11211:
            reply = deepcopy(self.saved)
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 13518:
            reply = dict(value(self.codec.recv["13518"]), gid=1, lev=1, vitality=self.vitality)
        elif command == 13519:
            reply = {"members": [dict(value(self.codec.recv["13519"][0]["fields"]),
                                      rid=1, srv_id="fixture", post=self.post)]}
        else:
            raise AssertionError(command)
        self.on_send(command)
        answer = self.overrides.get(command, reply)
        if callable(answer):
            answer = answer(reply)
        if isinstance(answer, Exception):
            raise answer
        answer = deepcopy(answer)
        self.frames.append((command, answer))
        return answer

    def fight(self, *args, **options):
        self.battle_options.append(options)
        options["stop"]()
        if not self.settles:
            return None
        settled = dict(value(self.codec.recv["26809"]), result=1)
        if self.update:
            self.state["count"] -= 1
            self.state["hp"] = max(0, self.state["hp"] - 100)
            self.state.update(dps=100, is_reward=1)
        self.frames.append((26809, deepcopy(settled)))
        return settled

    def codes(self):
        return [command for command, _ in self.calls]


class GuildSecretTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None):
        with patch("panel_partner.fetch_partners", return_value=[
                {"partner_id": 1, "bid": 10001, "power": 100}]):
            return G.run_guildsecret(game, {"dry_run": False, **(options or {})}, lambda _: None, stop)

    def test_export_matches_all_native_bosses_and_stage_rewards(self):
        path = Path(__file__).resolve().parents[1] / "tools/export_guildsecret_data.py"
        with patch.object(sys, "path", [str(path.parent)] + sys.path):
            spec = importlib.util.spec_from_file_location("guildsecret_export_fixture", path)
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            self.assertEqual(module.build_config(), G.load_rules())

    def test_phase_uses_bid_active_time_and_native_twentyfour_hour_cooldown(self):
        game = Game()
        self.assertEqual(G.phase(game.state, game.rules, game.timestamp), "active")
        game.state["end_time"] = game.timestamp
        self.assertEqual(G.phase(game.state, game.rules, game.timestamp), "cooldown")
        self.assertEqual(G.phase(game.state, game.rules, game.timestamp + 86400), "ready")
        game.state["bid"] = 0
        self.assertEqual(G.phase(game.state, game.rules, game.timestamp), "ready")

    def test_preview_never_starts_challenges_sweeps_or_claims(self):
        game = Game()
        game.state["hp"] = 0
        result = self.run_task(game, {"dry_run": True, "start": True, "challenge": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes(), [26800])
        self.assertEqual(set(result.replies[0]["eligibleAwards"]), {1, 2, 3})

    def test_missing_or_bad_state_is_failure_not_closed_or_idle(self):
        for payload in (None, {}, {"count": 2}, {"_trailing": 0}):
            game = Game()
            game.overrides[26800] = payload
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertFalse(result.idle)
            self.assertEqual(game.codes(), [26800])

    def test_malformed_semantics_and_duplicate_ids_never_mutate(self):
        for change in (
            {"count": 5}, {"count": True}, {"hp": 1001}, {"is_reward": 2},
            {"bid": 999}, {"max_hp": 0}, {"end_time": 0},
            {"progress_reward": [{"order": 1}, {"order": 1}]},
            {"progress_reward": [{"order": 4}]},
            {"boss_list": [{"boss_id": 91001}, {"boss_id": 91001}]},
            {"boss_list": [{"boss_id": 999}]},
            {"bid": 0}, {"_dec_err": False},
        ):
            game = Game()
            game.state.update(change)
            result = self.run_task(game, {"challenge": True})
            self.assertFalse(result.ok, change)
            self.assertEqual(game.codes(), [26800])

    def test_bad_options_fail_before_io(self):
        for options in ({"max_actions": True}, {"max_actions": -1}, {"max_actions": 5},
                        {"boss_id": 123}, {"start": "true"}, {"pursue": 1}, {"claim": "yes"}):
            game = Game()
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.calls, [])

    def test_cooldown_is_confirmed_idle_without_broken_start_or_empty_challenge(self):
        game = Game()
        game.state.update(end_time=game.timestamp - 60, hp=0, is_reward=0, dps=0)
        result = self.run_task(game, {"start": True, "challenge": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(game.codes(), [26800])
        self.assertIn("冷却", result.detail)

    def test_ready_start_requires_explicit_target_and_shared_spend_confirmation(self):
        for options in ({"start": True}, {"start": True, "boss_id": 91001},
                        {"start": True, "allow_guild_spend": True}):
            game = Game()
            game.state.update(end_time=game.timestamp - 86400, hp=0, is_reward=0)
            result = self.run_task(game, options)
            self.assertFalse(result.ok)
            self.assertEqual(game.codes(), [26800])
            self.assertTrue(result.replies[0]["pending"])

    def start_options(self):
        return {"start": True, "boss_id": 91001, "allow_guild_spend": True}

    def ready(self):
        game = Game()
        game.state.update(bid=0, max_hp=0, hp=0, end_time=0, dps=0, is_reward=0)
        return game

    def test_start_sends_selected_boss_once_and_verifies_cycle_and_shared_vitality(self):
        game = self.ready()
        result = self.run_task(game, self.start_options())
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual([values for command, values in game.calls if command == 26801], [{"boss_id": 91001}])
        self.assertEqual(game.vitality, 500)

    def test_start_wrong_permissions_insufficient_vitality_or_not_selectable_never_writes(self):
        for kind in ("member", "vitality", "not-selectable"):
            game = self.ready()
            if kind == "member":
                game.post = 3
            elif kind == "vitality":
                game.vitality = 1499
            else:
                game.state["boss_list"] = [{"boss_id": 92001}]
            result = self.run_task(game, self.start_options())
            self.assertFalse(result.ok)
            self.assertNotIn(26801, game.codes())

    def test_unknown_rejected_or_unconfirmed_start_never_retried(self):
        for ack in (None, {"flag": 0, "msg": "no"}, {"flag": True, "msg": ""}, OSError("fixture")):
            game = self.ready()
            game.overrides[26801] = ack
            result = self.run_task(game, self.start_options())
            self.assertFalse(result.ok)
            self.assertEqual(game.codes().count(26801), 1)
        game = self.ready()
        game.update = False
        self.assertFalse(self.run_task(game, self.start_options()).ok)
        self.assertEqual(game.codes().count(26801), 1)

    def test_three_stage_rewards_require_participation_and_exact_native_thresholds(self):
        game = Game()
        game.state["hp"] = 0
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(game.balances["brave_symbol"], 24)
        self.assertEqual(game.balances["guild"], 700)
        self.assertEqual(game.codes().count(26804), 3)
        self.assertEqual(set(row["order"] for row in game.state["progress_reward"]), {1, 2, 3})

    def test_full_hp_unparticipated_or_already_claimed_rewards_never_claim(self):
        for change in ({"hp": 1000}, {"hp": 0, "is_reward": 0},
                       {"hp": 0, "progress_reward": [{"order": 1}, {"order": 2}, {"order": 3}]}):
            game = Game()
            game.state.update(change)
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 0)
            self.assertNotIn(26804, game.codes())

    def test_exact_sixty_percent_boundary_unlocks_only_the_correct_stage(self):
        for hp, expected in ((601, 0), (600, 1), (300, 2), (0, 3)):
            game = Game()
            game.state["hp"] = hp
            result = self.run_task(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, expected)

    def test_unknown_or_wrong_number_claim_stops_without_duplicate(self):
        for ack in (None, {"flag": 0, "msg": "no", "number": 1},
                    {"flag": 1, "msg": "", "number": 99}, OSError("fixture")):
            game = Game()
            game.state["hp"] = 0
            game.overrides[26804] = ack
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(26804), 1)

    def test_claim_ack_without_state_and_income_is_not_completion(self):
        game = Game()
        game.state["hp"], game.update = 0, False
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes().count(26804), 1)

    def test_claimed_partial_result_preserved_if_next_stage_reply_missing(self):
        game = Game()
        game.state["hp"] = 0
        game.overrides[26804] = lambda reply: reply if reply["number"] == 1 else None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(26804), 2)

    def test_existing_damage_uses_sweep_with_existing_count_only(self):
        game = Game()
        result = self.run_task(game, {"challenge": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["sweeps"], 2)
        self.assertEqual(game.state["count"], 0)
        self.assertNotIn(26802, game.codes())
        self.assertNotIn(26803, game.codes())

    def test_one_new_battle_uses_correct_saved_formation_and_fresh_settlement(self):
        game = Game()
        game.state["dps"] = 0
        result = self.run_task(game, {"challenge": True, "max_actions": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["fights"], 1)
        sent = [values for command, values in game.calls if command == 26802][0]
        self.assertEqual(sent, dict(boss_id=91001, formation_type=11, hallows_id=0, pos_info=[{"pos": 1, "id": 1}]))
        self.assertEqual(game.battle_options[0]["combat_type"], 34)
        self.assertEqual(game.battle_options[0]["idle_timeout"], 20)
        self.assertNotIn(11212, game.codes())

    def test_new_battle_then_second_use_prefers_sweep(self):
        game = Game()
        game.state["dps"] = 0
        result = self.run_task(game, {"challenge": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["fights"], 1)
        self.assertEqual(result.replies[0]["sweeps"], 1)

    def test_missing_or_wrong_formation_never_submits_empty_party(self):
        for change in ({"type": 4}, {"pos_info": []}, {"formation_type": 99}):
            game = Game()
            game.state["dps"] = 0
            game.saved.update(change)
            result = self.run_task(game, {"challenge": True})
            self.assertFalse(result.ok)
            self.assertNotIn(26802, game.codes())

    def test_missing_or_wrong_combat_ack_and_missing_settlement_never_rechallenge(self):
        for ack in (None, {"flag": 1, "msg": "", "combat_type": 23},
                    {"flag": 0, "msg": "no", "combat_type": 34}):
            game = Game()
            game.state["dps"] = 0
            game.overrides[26802] = ack
            result = self.run_task(game, {"challenge": True})
            self.assertFalse(result.ok)
            self.assertEqual(game.codes().count(26802), 1)
            self.assertEqual(result.replies[0]["fights"], 0)
        game = Game()
        game.state["dps"], game.settles = 0, False
        result = self.run_task(game, {"challenge": True})
        self.assertFalse(result.ok)
        self.assertEqual(game.codes().count(26802), 1)

    def test_ack_without_count_decrement_cannot_confirm_sweep(self):
        game = Game()
        game.update = False
        result = self.run_task(game, {"challenge": True})
        self.assertFalse(result.ok)
        self.assertEqual(game.codes().count(26805), 1)

    def test_killed_boss_does_not_burn_attempts_unless_explicit_pursue(self):
        game = Game()
        game.state["hp"] = 0
        result = self.run_task(game, {"claim": False, "challenge": True})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(26805, game.codes())
        result = self.run_task(game, {"claim": False, "challenge": True, "pursue": True, "max_actions": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["sweeps"], 1)

    def test_wrong_target_busy_or_zero_attempts_never_mutate(self):
        game = Game()
        result = self.run_task(game, {"challenge": True, "boss_id": 92001})
        self.assertFalse(result.ok)
        self.assertNotIn(26805, game.codes())
        game = Game()
        game.overrides[20030] = {"is_in_combat": 1}
        self.assertFalse(self.run_task(game, {"challenge": True}).ok)
        self.assertNotIn(26805, game.codes())
        game = Game()
        game.state["count"] = 0
        self.assertTrue(self.run_task(game, {"challenge": True}).ok)
        self.assertNotIn(26803, game.codes())

    def test_stop_socket_role_transport_or_day_change_prevents_followup(self):
        for kind in ("stop", "socket", "role", "transport", "day"):
            game = Game()
            stopped = [False]
            def sent(command):
                if kind == "stop":
                    stopped[0] = True
                elif kind == "socket":
                    game.sock = object()
                elif kind == "role":
                    game.bot.role["rid"] = 2
                elif kind == "transport":
                    game._transport_err = "fixture"
                else:
                    game.timestamp += 86400
            game.on_send = sent
            result = self.run_task(game, {"challenge": True}, lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(game.codes(), [26800])

    def test_registered_factory_and_default_remain_unchanged(self):
        game = Game()
        with patch.object(T, "make_r", return_value=game):
            task = TR.build_tasks()["guildsecret"]
            result = task.run(game.bot, {"params": {"guildsecret": {"dry_run": True}}, "log": lambda _: None})
        self.assertEqual(task.name, "公會秘境")
        self.assertFalse(task.default)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)

    def test_formation_must_use_owned_partners_not_only_valid_positions(self):
        game = Game()
        game.state["dps"] = 0
        game.saved["pos_info"][0]["id"] = 999
        result = self.run_task(game, {"challenge": True})
        self.assertFalse(result.ok)
        self.assertNotIn(26802, game.codes())

    def test_sweep_missing_ack_and_changed_cycle_never_retry(self):
        for kind in ("missing", "cycle"):
            game = Game()
            if kind == "missing":
                game.overrides[26805] = None
            else:
                game.on_send = lambda command: game.state.update(count_time=game.timestamp) if command == 26805 else None
            result = self.run_task(game, {"challenge": True})
            self.assertFalse(result.ok)
            self.assertEqual(game.codes().count(26805), 1)
            self.assertEqual(result.replies[0]["sweeps"], 0)

    def test_stop_before_start_sends_nothing(self):
        game = Game()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_zero_reward_marker_does_not_unlock_any_stage_despite_dead_boss(self):
        game = Game()
        game.state.update(hp=0, is_reward=0)
        result = self.run_task(game, {"challenge": True})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(26804, game.codes())

    def test_all_release_and_split_config_inventories_contain_native_guildsecret_rules(self):
        import build_exe as B
        import build_release as R
        self.assertIn("guildsecret_runtime", B.HIDDEN)
        self.assertIn("guildsecret_runtime.py", R.RUNTIME)
        self.assertIn("guildsecret_cfg.json", R.DATA)
        self.assertIn("guildsecret_cfg.json", R.SPLIT_CORE_DATA)
        self.assertTrue(all("guildsecret_runtime.py" in row["files"] for row in R._split_plan(verbose=False)))


class GuildSecretMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_ordinary_gui_cooldown_is_idle_not_successful_battle_and_preserves_settings(self):
        game = Game()
        game.state.update(end_time=game.timestamp - 1, hp=0, is_reward=0)
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        before, choices = deepcopy(self.window.params), self.window.checked_keys()
        params = deepcopy(before)
        params["guildsecret"] = {"start": True, "challenge": True, "dry_run": False}
        results = []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(T, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["guildsecret"], action="run", params=params))
            self.spin(lambda: bool(results))
        result = results[0]["guildsecret"]
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes(), [26800])
        self.assertEqual(self.window.params, before)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertFalse(self.window.worker.isRunning())

    def test_gui_stop_during_state_query_does_not_start_or_challenge(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        entered, release = self.event(), self.event()
        def sent(command):
            entered.set()
            release.wait(4)
        game.on_send = sent
        results = []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        params = deepcopy(self.window.params)
        params["guildsecret"] = {"challenge": True, "dry_run": False}
        with patch.object(T, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["guildsecret"], action="run", params=params))
            self.spin(entered.is_set)
            self.window.on_stop()
            self.assertFalse(self.window.btn_start.isEnabled())
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[0]["guildsecret"].ok)
        self.assertEqual(game.codes(), [26800])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
