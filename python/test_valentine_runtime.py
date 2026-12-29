"""Native holiday-boss accounting, session isolation, budgets and GUI fixtures."""

from collections import Counter
from copy import deepcopy
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import battle_modes as BM
import task_feature as TF
import task_runner as TR
import world_boss as W
from test_blackshop_runtime import value
from test_guildsecret_runtime import Game as BaseGame
from test_legacy_battle import Client


class Game(BaseGame):
    def __init__(self):
        super().__init__()
        self.state = {"id": 25, "time": 2, "buy_time": 2}
        self.entry = dict(value(self.codec.recv["16601"][0]["fields"]),
                          bid=93050, camp_id=71037, panel_type=150, remain_sec=3600,
                          title="假面舞會")
        self.catalog = {"holiday_list": [self.entry]}
        self.saved["type"] = 33
        self.bag = Counter({80268: 1})
        self.credit = True
        self.battle_type = 41
        self.rewards = [{"base_id": 80268, "num": 3}]
        self.push_assets = True

    def send(self, command, values=None, **options):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body)
        if command == 16601:
            reply = deepcopy(self.catalog)
        elif command == 28800:
            reply = deepcopy(self.state)
        elif command == 28801:
            reply = {"flag": 1, "msg": ""}
        elif command == 28803:
            if self.update:
                self.state["time"] += 1
                self.state["buy_time"] -= 1
                self.balances["gold"] -= 200
            if self.push_assets:
                self.frames.append((10302, self.asset_push()))
            reply = {"flag": 1, "msg": ""}
        elif command == 11211:
            reply = deepcopy(self.saved)
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 10500:
            reply = dict(value(self.codec.recv["10500"]), item_list=[
                dict(value(self.codec.recv["10500"][-1]["fields"]),
                     id=index + 1, base_id=bid, quantity=count)
                for index, (bid, count) in enumerate(self.bag.items())])
        else:
            raise AssertionError("No push requests, skips, retries or formation saves")
        self.on_send(command)
        answer = self.overrides.get(command, reply)
        answer = answer(reply) if callable(answer) else answer
        if isinstance(answer, Exception):
            raise answer
        self.frames.append((command, deepcopy(answer)))
        return deepcopy(answer)

    def asset_push(self):
        return dict(value(self.codec.recv["10302"]), **self.balances)

    def fight(self, *args, **options):
        self.battle_options.append(options)
        options["stop"]()
        if not self.settles:
            return None
        settled = dict(value(self.codec.recv["28802"]), all_dps=100, reward=deepcopy(self.rewards))
        self.frames.append((20002, {"combat_type": self.battle_type}))
        self.frames.append((28802, deepcopy(settled)))
        if self.update:
            self.state["time"] -= 1
        if self.credit:
            for row in self.rewards:
                field = {bid: name for name, bid in TF.ASSET_NAME2ID.items()}.get(row["base_id"])
                if field:
                    self.balances[field] = self.balances.get(field, 0) + row["num"]
                else:
                    self.bag[row["base_id"]] += row["num"]
        if self.push_assets:
            self.frames.append((10302, self.asset_push()))
        return settled


class ValentineTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.receipts = Path(directory.name)
        self.game_number = 0

    def run_task(self, game, options=None, stop=None):
        if not hasattr(game, "receipt_file"):
            self.game_number += 1
            game.receipt_file = self.receipts / f"{self.game_number}.json"
        with patch("exploration_shop.receipt_path", return_value=game.receipt_file), \
                patch.object(TF, "make_r", return_value=game), \
                patch("panel_partner.fetch_partners", return_value=[
                    {"partner_id": 1, "bid": 10001, "power": 100}]):
            return W._mk_valentine().run(game.bot, {
                "params": {"valentine": options}, "stop": stop, "log": lambda _: None})

    def test_two_attempts_use_base_id_not_camp_and_prove_rewards(self):
        game = Game()
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(result.replies[0]["damage"], 200)
        self.assertEqual(game.bag[80268], 7)
        challenges = [body for code, body in game.calls if code == 28801]
        self.assertEqual([body["id"] for body in challenges], [25, 25])
        self.assertTrue(all(body["pos_info"] == game.saved["pos_info"] for body in challenges))
        self.assertTrue(all(body == {"type": 33} for code, body in game.calls if code == 11211))
        self.assertFalse(set(game.codes()) & {28802, 28803, 11212, 20062})
        self.assertTrue(all(row["combat_type"] == 41 for row in game.battle_options))

    def test_no_catalog_entry_skips_all_state_and_battle_requests(self):
        game = Game()
        game.catalog["holiday_list"] = []
        result = self.run_task(game)
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes(), [16601])

    def test_current_agent_camp_runs_four_using_the_saved_team(self):
        game = Game()
        game.entry.update(camp_id=71038, title=W.AGENT_TITLE, cli_type=15)
        game.state["id"] = 26
        result = self.run_task(game, {"expected_title": W.AGENT_TITLE,
                                      "max_fights": 4, "allow_buy": True,
                                      "max_buy": 2, "max_diamonds": 400, "skip_after_first": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 4)
        self.assertEqual(result.replies[0]["spentDiamonds"], 400)
        self.assertEqual(game.codes().count(28803), 2)
        self.assertTrue(all(body["pos_info"] == game.saved["pos_info"]
                            for cmd, body in game.calls if cmd == 28801))
        self.assertNotIn(11212, game.codes())
        self.assertEqual([row.get("skip_world_boss", False) for row in game.battle_options],
                         [False, True, True, True])

    def test_future_supported_period_does_not_rebuy_or_repeat_used_attempts(self):
        game = Game()
        game.entry.update(camp_id=99999, title=W.AGENT_TITLE, cli_type=15)
        game.state.update(id=12345, time=0, buy_time=1)
        options = {"max_fights": 4, "allow_buy": True, "max_buy": 2, "max_diamonds": 400}
        first = self.run_task(game, options)
        second = self.run_task(game, options)
        self.assertTrue(first.ok and second.ok, (first.detail, second.detail))
        self.assertEqual((first.done, second.done), (1, 0))
        self.assertEqual(second.replies[0]["completedToday"], 4)
        self.assertEqual(game.codes().count(28801), 1)
        self.assertEqual(game.codes().count(28803), 1)

    def test_new_period_of_an_unpaid_family_never_buys_or_skips_first(self):
        game = Game()
        game.entry.update(camp_id=99999, title="女神試煉", cli_type=15)
        game.state.update(id=12345, buy_time=0)
        result = self.run_task(game, {"max_fights": 4, "allow_buy": True, "max_buy": 2,
                                      "max_diamonds": 400, "skip_after_first": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertNotIn(28803, game.codes())
        self.assertFalse(game.battle_options[0].get("skip_world_boss", False))

    def test_unknown_event_title_and_mid_run_stage_change_do_not_continue(self):
        game = Game()
        game.entry.update(camp_id=99999, title="Unknown mode", cli_type=15)
        self.assertFalse(self.run_task(game).ok)
        self.assertNotIn(28801, game.codes())
        game.entry["title"] = W.AGENT_TITLE
        game.overrides[28800] = lambda reply: (dict(reply, id=998)
                                               if game.codes().count(28800) > 1 else reply)
        self.assertFalse(self.run_task(game).ok)
        self.assertNotIn(28801, game.codes())

    def test_unknown_action_blocks_a_second_run_even_when_the_count_is_unchanged(self):
        for command in (28801, 28803):
            game = Game()
            if command == 28803:
                game.state["time"] = 0
            game.overrides[command] = None
            options = {"allow_buy": True, "max_buy": 2, "max_diamonds": 400}
            self.assertFalse(self.run_task(game, options).ok)
            self.assertFalse(self.run_task(game, options).ok)
            self.assertEqual(game.codes().count(command), 1)

    def test_default_task_options_do_not_buy(self):
        game = Game()
        game.state["time"] = 0
        result = self.run_task(game)
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(game.codes(), [16601, 28800])

    def test_preview_and_explicit_zero_do_not_count_fights_sleep_or_query_teams(self):
        for options in ({"dry_run": True}, {"max_fights": 0}):
            game = Game()
            with patch("time.sleep", side_effect=AssertionError("No fixed sleeps")):
                result = self.run_task(game, options)
            self.assertTrue(result.ok and result.skipped, result.detail)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes(), [16601, 28800])

    def test_invalid_options_fail_before_network(self):
        for options in ([], False, {"dry_run": 1}, {"max_buy": True},
                        {"max_fights": -1}, {"max_fights": 5},
                        {"max_diamonds": 401}, {"max_buy": 1},
                        {"allow_buy": "false"}):
            game = Game()
            self.assertFalse(self.run_task(game, options).ok, options)
            self.assertEqual(game.calls, [])

    def test_wrong_or_unknown_camp_base_and_bad_state_fail_without_challenge(self):
        for key, bad in (("id", 71037), ("id", True), ("time", 255), ("buy_time", 3)):
            game = Game()
            game.state[key] = bad
            self.assertFalse(self.run_task(game).ok)
            self.assertNotIn(28801, game.codes())
        game = Game()
        game.entry["camp_id"] = 999
        self.assertFalse(self.run_task(game).ok)
        game = Game()
        game.catalog["holiday_list"].append(deepcopy(game.entry))
        self.assertFalse(self.run_task(game).ok)

    def test_rejected_or_unknown_ack_is_not_a_completed_fight_or_retried(self):
        for ack in (None, {}, {"flag": 0, "msg": "busy"}, {"flag": True, "msg": ""}):
            game = Game()
            game.overrides[28801] = ack
            result = self.run_task(game)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(28801), 1)
            self.assertEqual(game.battle_options, [])

    def test_missing_or_wrong_type_settlement_or_unchanged_count_is_failure(self):
        for kind in ("missing", "other", "no-count", "no-reward"):
            game = Game()
            game.settles = kind != "missing"
            game.battle_type = 25 if kind == "other" else 41
            game.update = kind != "no-count"
            game.credit = kind != "no-reward"
            result = self.run_task(game)
            self.assertFalse(result.ok, (kind, result.detail))
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(28801), 1)
            self.assertTrue(result.replies[0]["unknownWrite"])

    def test_partial_success_is_preserved_when_the_second_fight_is_unknown(self):
        game = Game()
        game.overrides[28801] = lambda reply: reply if game.codes().count(28801) == 1 else None
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["damage"], 100)

    def test_duplicate_item_rewards_are_summed_and_currency_credit_is_verified(self):
        game = Game()
        game.rewards += [{"base_id": 80268, "num": 2}, {"base_id": 3, "num": 100}]
        result = self.run_task(game, {"max_fights": 1})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.bag[80268], 6)
        self.assertEqual(game.balances["gold"], 10100)

    def test_explicit_purchase_requires_new_count_and_fresh_asset_push(self):
        options = {"allow_buy": True, "max_buy": 2, "max_diamonds": 200, "max_fights": 4}
        game = Game()
        result = self.run_task(game, options)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 3)
        self.assertEqual(result.replies[0]["spentDiamonds"], 200)
        self.assertEqual(game.codes().count(28803), 1)
        game = Game()
        game.state["time"] = 0
        game.push_assets = False
        result = self.run_task(game, options)
        self.assertFalse(result.ok)
        self.assertEqual(game.codes().count(28803), 1)
        self.assertNotIn(28801, game.codes())

    def test_currency_credit_needs_a_new_asset_push_not_only_changed_cache(self):
        game = Game()
        game.rewards = [{"base_id": 3, "num": 100}]
        game.push_assets = False
        game.frames.append((10302, game.asset_push()))
        result = self.run_task(game)
        self.assertFalse(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(game.codes().count(28801), 1)

    def test_purchase_rejection_unknown_or_unchanged_state_is_not_replayed(self):
        for kind in ("reject", "unknown", "unchanged"):
            game = Game()
            game.state["time"] = 0
            if kind == "unchanged":
                game.update = False
            else:
                game.overrides[28803] = None if kind == "unknown" else {"flag": 0, "msg": ""}
            result = self.run_task(game, {"allow_buy": True, "max_buy": 1, "max_diamonds": 200})
            self.assertFalse(result.ok)
            self.assertEqual(result.replies[0]["buys"], 0)
            self.assertEqual(game.codes().count(28803), 1)
            self.assertNotIn(28801, game.codes())

    def test_no_purchase_when_saved_formation_is_empty(self):
        game = Game()
        game.state["time"] = 0
        game.saved["pos_info"] = []
        result = self.run_task(game, {"allow_buy": True, "max_buy": 1, "max_diamonds": 200})
        self.assertFalse(result.ok)
        self.assertNotIn(28803, game.codes())

    def test_changed_session_stop_day_and_expiry_stop_after_accepted_write(self):
        for kind in ("stop", "day", "expiry", "role", "socket", "transport"):
            game, stopped = Game(), [False]

            def change(command):
                if command != 28801:
                    return
                if kind == "stop":
                    stopped[0] = True
                elif kind == "day":
                    game.timestamp += 86400
                elif kind == "expiry":
                    game.timestamp += 3601
                elif kind == "role":
                    game.bot.role["rid"] += 1
                elif kind == "socket":
                    game.sock = object()
                else:
                    game._transport_err = "fixture"
            game.on_send = change
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, kind)
            self.assertEqual(game.codes().count(28801), 1)
            self.assertEqual(game.battle_options, [])
            self.assertTrue(result.replies[0]["unknownWrite"])

    def test_changed_catalog_and_empty_or_wrong_formation_never_challenge(self):
        for kind in ("catalog", "empty", "wrong"):
            game = Game()
            if kind == "catalog":
                def change(command):
                    if command == 10500:
                        game.entry["camp_id"] = 71036
                game.on_send = change
            elif kind == "empty":
                game.saved["pos_info"] = []
            else:
                game.saved["type"] = 0
            self.assertFalse(self.run_task(game).ok, kind)
            self.assertNotIn(28801, game.codes())

    def test_compatibility_helper_defaults_to_preview(self):
        game = Game()
        result = W.run_valentine(game)
        self.assertTrue(result["ok"] and result["skipped"], result["msg"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(game.codes(), [16601, 28800])

    def test_configuration_export_and_all_package_paths_include_rules(self):
        with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "tools")] + sys.path):
            from export_valentine_data import build_config
            self.assertEqual(W.load_rules(), build_config())
        import build_exe as B
        import build_release as BR
        self.assertIn("valentine_cfg.json", B.RELEASE_DATA_FILES)
        self.assertIn(("valentine_cfg.json", "."), B.DEV_DATAS)
        self.assertIn("valentine_cfg.json", BR.DATA)
        self.assertIn("valentine_cfg.json", BR.SPLIT_CORE_DATA)
        self.assertTrue(all("world_boss.py" in row["files"] for row in BR._split_plan(verbose=False)))


class ValentinePlaybackTests(unittest.TestCase):
    def test_original_player_acks_41_and_waits_for_push_without_20062(self):
        client = Client(old=[
            (28801, {"flag": 1, "msg": ""}), (20027, {"combat_type": 41}),
            (20002, {"combat_type": 41}), (20004, {"combat_type": 41}),
            (20006, {"combat_type": 41, "result": 1}), (28802, {"all_dps": 100})])
        client.last_request = (28801, 0)
        bot = SimpleNamespace(cli=client, settle=[], log=lambda _: None)
        result = BM.Bot.fight(bot, {28802}, after=0, combat_type=41, deadline=1)
        self.assertEqual(result, {"all_dps": 100})
        self.assertEqual([code for code, _ in client.commands], [20001, 20019, 20005])

    def test_rejected_flag_stops_playback_before_old_push(self):
        client = Client(old=[(28801, {"flag": 0, "msg": ""}), (28802, {"all_dps": 100})])
        client.last_request = (28801, 0)
        bot = SimpleNamespace(cli=client, settle=[], log=lambda _: None)
        self.assertIsNone(BM.Bot.fight(bot, {28802}, after=0, combat_type=41, deadline=1))
        self.assertEqual(client.commands, [])


class ValentineMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_main_preview_and_real_worker_keep_options_selection_and_stop_responsive(self):
        game = Game()
        game.bot, self.bot.cli, self.bot.fight = self.bot, game, game.fight
        self.connect_fixture()
        before, choices = deepcopy(self.window.params), self.window.checked_keys()
        results = []
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game), \
                patch("panel_partner.fetch_partners", return_value=[
                    {"partner_id": 1, "bid": 10001, "power": 100}]):
            for preview in (True, False):
                count = len(results)
                params = deepcopy(before)
                params["valentine"] = {"dry_run": preview, "max_fights": 1}
                self.assertTrue(self.window._start_worker(["valentine"], action="run", params=params))
                self.spin(lambda: len(results) > count)
                result = results[-1]["valentine"]
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 0 if preview else 1)
        self.assertEqual(self.window.params, before)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertFalse(self.window.worker.isRunning())

    def test_main_stop_during_initial_query_never_challenges(self):
        game = Game()
        game.bot, self.bot.cli = self.bot, game
        self.connect_fixture()
        entered, release, results = self.event(), self.event(), []
        game.on_send = lambda _: (entered.set(), release.wait(3))
        self.window.task_batch_finished.connect(lambda mode, data: results.append(data))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["valentine"], action="run", params={}))
            self.spin(entered.is_set)
            self.window.on_stop()
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[-1]["valentine"].ok)
        self.assertEqual(game.codes(), [16601])
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
