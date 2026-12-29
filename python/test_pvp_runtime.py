"""Native requests, independent PvP settlement and ordinary GUI integration."""

from copy import deepcopy
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import pvp_runtime as P
import task_feature as TF
import task_runner as TR
from task_registry import TaskResult, task_result_kind
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class Game(GiftSession):
    next_role = 1000

    def __init__(self):
        super().__init__()
        Game.next_role += 1
        self.bot.role["rid"] = Game.next_role
        self.clock = 1793160000
        self.cli.codec = self.codec
        self.cli.now = lambda: self.clock
        self.cli.frames = []
        self.values = {code: shop_fixture(self.codec.recv[str(code)]) for code in P.READS}
        self.values[24900].update(period=1, zone_id=1, day_combat_count=3, is_skip=1)
        self.values[24905]["state"] = 1
        self.values[24204].update(status=1, flag=0)
        self.values[24312]["code"] = 0
        self.target = shop_fixture(self.codec.recv["24901"][4]["fields"])
        self.target.update(rid=2, srv_id="other", name="Opponent")
        self.values[24901].update(day_combat_count=3, rand_list=[deepcopy(self.target)])
        self.values[24920].update(type=1, formations=[
            {"order": 1, "formation_type": 11, "hallows_id": 0,
             "pos_info": [{"pos": 1, "id": 1}]}])
        self.ack = {"code": 1, "msg": ""}
        self.settled = True
        self.decrement = False
        self.change_period = False
        self.result = 1
        self.combat_type = 23
        self.fight_options = []
        self.bot.fight = self.fight
        self.match_makes_target = False
        self.post_score = None

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        fields = self.codec.send[str(command)]
        body = self.codec.enc_fields(fields, values)
        decoded, used = self.codec.dec_fields(fields, body)
        assert decoded == values and used == len(body)
        self.on_send(command)
        if command == 24903:
            return deepcopy(self.ack)
        if command == 24902:
            if self.match_makes_target:
                self.values[24901]["rand_list"] = [deepcopy(self.target)]
                self.values[24900]["day_combat_count"] -= 1
                self.values[24901]["day_combat_count"] -= 1
            return None
        value = deepcopy(self.values[command])
        if command == 12900:
            value.update(values)
        if command in (24911, 24940):
            value["period"] = values["period"]
            if command == 24911:
                value["zone_id"] = values["zone_id"]
        self.cli.frames.append((command, deepcopy(value)))
        return value

    def fight(self, *args, **options):
        self.fight_options.append(options)
        options["stop"]()
        if not self.settled:
            return None
        value = shop_fixture(self.codec.recv["24906"])
        value.update(result=self.result, combat_type=self.combat_type, target_role_name=self.target["name"],
                     elite_lev=0, new_elite_lev=0, score=0, end_score=1, add_score=1)
        if self.decrement:
            self.values[24900]["day_combat_count"] -= 1
            self.values[24901]["day_combat_count"] -= 1
        self.values[24900]["score"] = 1 if self.post_score is None else self.post_score
        if self.change_period:
            self.values[24900]["period"] += 1
        self.cli.frames.append((24906, value))
        return value

    def overview(self, params=None, stop=None):
        return P.run_overview(self, params, lambda _: None, stop)

    def elite(self, params=None, stop=None):
        return P.run_elite(self, {"dry_run": False, "times": 1, **(params or {})}, lambda _: None, stop)

    def codes(self):
        return [command for command, _ in self.calls]


class OverviewTests(unittest.TestCase):
    def test_actual_catalog_entry_and_typed_readonly_queries_use_frontend_names(self):
        game = Game()
        with patch.object(TF, "make_r", return_value=game):
            result = TR.build_tasks()["pvp"].run(game.bot, {"log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual((result.done, task_result_kind("pvp", result)), (0, "queried"))
        self.assertEqual([row["name"] for row in result.replies[0]["modes"]],
                         ["競技場", "精英賽", "跨服天梯", "公會戰"])
        self.assertTrue(all(code in P.READS for code in game.codes()))
        self.assertNotIn(24200, game.codes())
        self.assertNotIn(24301, game.codes())

    def test_elite_rank_requests_include_native_current_period_and_zone(self):
        game = Game()
        result = game.overview({"only": ["elitematch"]})
        self.assertTrue(result.ok, result.detail)
        self.assertIn((24911, {"period": 1, "start_rank": 1, "end_rank": 10, "zone_id": 1}), game.calls)
        self.assertIn((24940, {"period": 1}), game.calls)
        self.assertIn((12900, {"type": 39, "start": 1, "num": 10, "is_cluster": 0}), game.calls)

    def test_disabled_rank_queries_and_explicit_subset_preserved(self):
        game = Game()
        result = game.overview({"only": ["arena"], "show_rank": False})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.codes(), [20200, 20201])

    def test_one_missing_read_can_recover_but_never_retries_bad_payloads_or_mutations(self):
        game = Game()
        original = game.send
        calls = [0]
        def send(command, values=None, **options):
            value = original(command, values, **options)
            if command == 20220:
                calls[0] += 1
                if calls[0] == 1:
                    return None
            return value
        game.send = send
        result = game.overview({"only": ["arena"]})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.codes().count(20220), 2)
        rows = [row for row in result.replies if row.get("cmd") == 20220]
        self.assertFalse(rows[0]["confirmed"])
        self.assertTrue(rows[1]["missingReadRetry"] and rows[1]["confirmed"])
        game = Game()
        game.values[20220] = {"rank_list": [], "_trailing": 0}
        self.assertFalse(game.overview({"only": ["arena"]}).ok)
        self.assertEqual(game.codes().count(20220), 1)

    def test_unknown_or_duplicate_modes_and_invalid_switches_fail_before_io(self):
        for params in ({"only": ["bad"]}, {"only": ["arena", "arena"]}, {"only": "arena"},
                       {"fight": 1}, {"dry_run": 1}, {"show_rank": 1}):
            game = Game()
            self.assertFalse(game.overview(params).ok)
            self.assertEqual(game.calls, [])

    def test_missing_corrupt_nested_anomaly_and_bad_types_are_not_idle_success(self):
        for value in (None, {}, {"_trailing": 0}):
            game = Game()
            game.values[20200] = value
            result = game.overview({"only": ["arena"]})
            self.assertFalse(result.ok or result.idle)
            self.assertEqual(game.codes(), [20200, 20200] if value is None else [20200])
        game = Game()
        game.values[24900]["lev_reward"] = [{"lev": 1, "flag": 0, "_extra": 0}]
        self.assertFalse(game.overview({"only": ["elitematch"]}).ok)

    def test_unknown_open_state_does_not_turn_into_closed_success(self):
        for mode, command, field in (("ladder", 24312, "code"), ("elitematch", 24905, "state")):
            game = Game()
            game.values[command][field] = 2
            self.assertFalse(game.overview({"only": [mode]}).ok)

    def test_pre_stop_role_socket_transport_and_day_changes_halt_queries(self):
        game = Game()
        self.assertFalse(game.overview(stop=lambda: True).ok)
        self.assertEqual(game.calls, [])
        for mutate in (lambda g: setattr(g.cli, "sock", object()),
                       lambda g: setattr(g.cli, "_transport_err", "closed"),
                       lambda g: g.bot.role.update(rid=8),
                       lambda g: setattr(g, "clock", g.clock + 86400)):
            game = Game()
            game.on_send = lambda command: mutate(game)
            self.assertFalse(game.overview().ok)
            self.assertEqual(game.codes(), [20200])

    def test_explicit_challenge_delegates_one_per_mode_and_keeps_partial_failure(self):
        game = Game()
        with patch.object(P, "_challenge", side_effect=[
                TaskResult(True, 1, "confirmed"), TaskResult(False, 0, "unknown")]) as run:
            result = game.overview({"fight": True, "dry_run": False, "show_rank": False})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([call.args[0] for call in run.call_args_list], ["arena", "elitematch"])
        self.assertFalse(result.replies[0]["modes"][1]["execution"]["ok"])

    def test_preview_never_calls_any_battle_engine(self):
        game = Game()
        with patch.object(P, "_challenge") as run:
            self.assertTrue(game.overview({"fight": True, "dry_run": True}).ok)
        run.assert_not_called()

    def test_rank_reply_wrong_identity_fails_and_does_not_challenge(self):
        game = Game()
        send = game.send
        def wrong(command, values=None, **options):
            value = send(command, values, **options)
            if command == 12900:
                value["type"] = 99
            return value
        with patch.object(game, "send", side_effect=wrong):
            self.assertFalse(game.overview({"only": ["arena"]}).ok)

class EliteTests(unittest.TestCase):
    def setUp(self):
        import elite_receipts
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        receipts = patch.object(elite_receipts, "RECEIPTS", Path(folder.name))
        receipts.start()
        self.addCleanup(receipts.stop)
        owned = patch("whitelist.owned_roles", return_value=({"FixtureOwner"}, {(99, "fixture")}))
        owned.start()
        self.addCleanup(owned.stop)
        picker = patch("whitelist.is_friend", return_value=(False, ""))
        picker.start()
        self.addCleanup(picker.stop)

    def test_own_role_is_allowed_even_when_on_whitelist(self):
        game = Game()
        with patch("whitelist.owned_roles", return_value=({"Opponent"}, set())), \
                patch("whitelist.is_friend", return_value=(True, "protected")):
            result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)

    def test_unknown_settlement_blocks_restart_without_matching_or_fighting(self):
        game = Game()
        game.settled = False
        self.assertFalse(game.elite().ok)
        game.calls.clear()
        self.assertFalse(game.elite().ok)
        self.assertNotIn(24902, game.codes())
        self.assertNotIn(24903, game.codes())

    def test_exact_later_log_recovers_pending_without_new_fight(self):
        game = Game()
        game.settled = False
        self.assertFalse(game.elite().ok)
        log = shop_fixture(game.codec.recv["24930"][1]["fields"])
        log.update(rid=game.bot.role["rid"], srv_id=game.bot.role["srv_id"],
                   def_rid=game.target["rid"], def_srv_id=game.target["srv_id"],
                   def_name=game.target["name"], combat_type=23, ret=1, time=game.clock)
        game.values[24930].update(type=1, arena_elite_log=[log])
        game.values[24901]["rand_list"] = []
        game.calls.clear()
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["recovered"]["def_name"], game.target["name"])
        self.assertNotIn(24902, game.codes())
        self.assertNotIn(24903, game.codes())

    def test_new_dedicated_entry_supports_explicit_preview(self):
        game = Game()
        with patch.object(TF, "make_r", return_value=game):
            result = TR.build_tasks()["elitematch"].run(game.bot, {"log": lambda _: None,
                "params": {"elitematch": {"dry_run": True}}})
        self.assertTrue(result.ok and result.skipped, result.detail)
        self.assertEqual(game.codes(), [24900, 24905, 24920])
        self.assertEqual(result.done, 0)

    def test_accepted_and_settled_plus_independent_state_counts_one(self):
        game = Game()
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(24903), 1)
        write = next(row for row in result.replies if row.get("cmd") == 24903)
        self.assertTrue(write["attempted"] and write["confirmed"])
        self.assertEqual(write["before"]["day_combat_count"], write["after"]["day_combat_count"])
        self.assertEqual(game.fight_options[0]["combat_type"], 23)
        self.assertGreater(game.fight_options[0]["after"], 0)

    def test_loss_counts_settled_participation_not_win(self):
        game = Game()
        game.result = 2
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual((result.done, result.replies[0]["wins"]), (1, 0))

    def test_king_match_uses_its_saved_type_two_and_type24_playback_and_settlement(self):
        game = Game()
        game.values[24900].update(state=3, is_king=1)
        game.values[24920]["type"] = 2
        game.combat_type = 24
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["combatType"], 24)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.fight_options[0]["combat_type"], 24)
        self.assertEqual([values for command, values in game.calls if command == 24920],
                         [{"type": 2}, {"type": 2}])
        game = Game()
        game.values[24900].update(state=3, is_king=1)
        game.values[24920]["type"] = 2
        result = game.elite()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_missing_rejected_or_code256_ack_is_failure_and_never_retried(self):
        for ack in (None, {}, {"code": 0, "msg": ""}, {"code": 256, "msg": ""}):
            game = Game()
            game.ack = ack
            result = game.elite()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(24903), 1)
            self.assertEqual(game.fight_options, [])

    def test_acceptance_without_settlement_or_exact_poststate_is_not_completion(self):
        for field, value in (("settled", False), ("decrement", True), ("change_period", True), ("post_score", 2)):
            game = Game()
            setattr(game, field, value)
            result = game.elite()
            self.assertFalse(result.ok, field)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(24903), 1)
            write = next(row for row in result.replies if row.get("cmd") == 24903)
            self.assertFalse(write["confirmed"])

    def test_empty_match_sends_once_then_requires_new_opponent_without_ack(self):
        game = Game()
        game.values[24901]["rand_list"] = []
        game.match_makes_target = True
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.codes().count(24902), 1)
        self.assertIn((24902, {"type": 1}), game.calls)
        game = Game()
        game.values[24901]["rand_list"] = []
        tick = iter(range(0, 1000, 10))
        with patch.object(P.time, "monotonic", side_effect=lambda: next(tick)):
            self.assertFalse(game.elite().ok)
        self.assertEqual(game.codes().count(24902), 1)
        self.assertNotIn(24903, game.codes())

    def test_closed_no_attempts_busy_cooldown_and_whitelist_never_spend(self):
        for setup in (lambda g: g.values[24905].update(state=0),
                      lambda g: g.values[24900].update(day_combat_count=0),
                      lambda g: g.values[20030].update(is_in_combat=1),
                      lambda g: g.values[24901].update(match_cd_time=g.clock + 60, rand_list=[])):
            game = Game()
            setup(game)
            game.elite()
            self.assertNotIn(24903, game.codes())
            self.assertNotIn(24902, game.codes())
        game = Game()
        with patch("whitelist.is_friend", return_value=(True, "protected")):
            result = game.elite()
        self.assertTrue(result.ok and result.idle)
        self.assertNotIn(24903, game.codes())

    def test_invalid_budget_buy_and_stopping_refuse_before_requests(self):
        for params in ({"times": -1}, {"times": True}, {"times": 21}, {"buy": True}, {"dry_run": 1}):
            game = Game()
            self.assertFalse(game.elite(params).ok)
            self.assertEqual(game.calls, [])
        game = Game()
        self.assertTrue(game.elite({"times": 0}).idle)
        self.assertEqual(game.calls, [])
        self.assertFalse(game.elite(stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_matching_poll_waits_for_server_without_repeating_match_request(self):
        game = Game()
        game.values[24901]["rand_list"] = []
        original = game.send
        polls = [0]
        def send(command, values=None, **options):
            if command == 24901 and (24902 in game.codes()):
                polls[0] += 1
                if polls[0] == 2:
                    game.values[24901]["rand_list"] = [deepcopy(game.target)]
                    game.values[24900]["day_combat_count"] -= 1
                    game.values[24901]["day_combat_count"] -= 1
            return original(command, values, **options)
        game.send = send
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(game.codes().count(24902), 1)
        self.assertEqual(game.codes().count(24903), 1)

    def test_existing_matching_state_is_polled_without_sending_another_match(self):
        game = Game()
        game.values[24901].update(is_match=1, rand_list=[])
        original = game.send
        count = [0]
        def send(command, values=None, **options):
            if command == 24901:
                count[0] += 1
                if count[0] == 2:
                    game.values[24901].update(is_match=0, rand_list=[deepcopy(game.target)])
            return original(command, values, **options)
        game.send = send
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertNotIn(24902, game.codes())
        self.assertEqual(game.codes().count(24903), 1)

    def test_last_reserved_match_can_finish_with_zero_remaining_matching_attempts(self):
        game = Game()
        game.values[24900]["day_combat_count"] = 0
        game.values[24901]["day_combat_count"] = 0
        self.assertTrue(game.elite().ok)
        self.assertNotIn(24902, game.codes())
        self.assertEqual(game.codes().count(24903), 1)

    def test_completed_match_is_not_challenged_again_when_opponent_update_is_delayed(self):
        game = Game()
        result = game.elite({"times": 3})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.codes().count(24903), 1)

    def test_preview_reports_unconfigured_team_without_enabling_match_or_challenge(self):
        game = Game()
        game.values[24920]["formations"] = []
        result = game.elite({"dry_run": True})
        self.assertTrue(result.ok and result.skipped)
        self.assertFalse(result.replies[0]["formationConfigured"])
        self.assertIn("游戏内布阵", result.detail)
        self.assertNotIn(24902, game.codes())

    def test_empty_duplicate_wrong_kind_and_invalid_saved_formation_never_match(self):
        for value in ({"type": 1, "formations": []},
                      {"type": 2, "formations": []},
                      {"type": 1, "formations": [
                          {"order": 1, "formation_type": 1, "hallows_id": 0,
                           "pos_info": [{"pos": 6, "id": 1}]}]}):
            game = Game()
            game.values[24920] = value
            result = game.elite()
            self.assertFalse(result.ok)
            self.assertNotIn(24902, game.codes())
            self.assertNotIn(24903, game.codes())

    def test_actual_codec_roundtrip_of_whole_settlement_and_attempt_evidence(self):
        game = Game()
        result = game.elite()
        self.assertTrue(result.ok)
        for record in result.replies[1:]:
            if record.get("reply") is not None:
                code = record["cmd"]
                data = game.codec.enc_fields(game.codec.recv[str(code)], record["reply"])
                self.assertEqual(game.codec.decode(code, data), record["reply"])

    def test_real_battle_reader_uses_new_coalesced_codec_frames_not_old_results(self):
        import battle_modes as BM
        game = Game()
        game.bot.settle, game.bot.log = [], lambda _: None
        old = shop_fixture(game.codec.recv["24906"])
        old.update(combat_type=23, target_role_name="Old", result=1)
        game.cli.frames.append((24906, game.codec.enc_fields(game.codec.recv["24906"], old)))
        game.bot.fight = lambda *args, **options: BM.Bot.fight(game.bot, *args, **options)
        game.cli.send = lambda command, values: None
        original = game.send
        def send(command, values=None, **options):
            value = original(command, values, **options)
            if command == 24903:
                settled = Game.fight(game, stop=lambda: False)
                game.cli.frames[-1] = (24906, game.codec.enc_fields(game.codec.recv["24906"], settled))
            return value
        game.send = send
        result = game.elite()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(game.bot.settle[0][1]["target_role_name"], "Opponent")

    def test_wrong_settlement_name_type_or_metadata_never_counts(self):
        for patch_value in ({"target_role_name": "Other"}, {"combat_type": 11},
                            {"_trailing": 0}, {"result": True}):
            game = Game()
            fight = game.fight
            def changed(*args, **options):
                return dict(fight(*args, **options), **patch_value)
            game.bot.fight = changed
            result = game.elite()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(24903), 1)

    def test_stop_after_accepted_challenge_and_socket_switch_do_not_replay(self):
        for field in ("stop", "socket", "day", "role"):
            game = Game()
            stopped = [False]
            def change(command):
                if command != 24903:
                    return
                if field == "stop":
                    stopped[0] = True
                elif field == "socket":
                    game.cli.sock = object()
                elif field == "day":
                    game.clock += 86400
                else:
                    game.bot.role["rid"] += 1
            game.on_send = change
            result = game.elite(stop=lambda: stopped[0])
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(game.codes().count(24903), 1)
            self.assertEqual(game.fight_options, [])

    def test_overview_delegates_bounded_existing_engines_without_purchases(self):
        game = Game()
        session = P.Session(game)
        with patch("arena_runtime.run_arena", return_value={
                "ok": True, "completed": 1, "msg": "confirmed", "idle": False}) as arena:
            self.assertEqual(P._challenge("arena", session, lambda _: None).done, 1)
        self.assertEqual(arena.call_args.kwargs["max_buy"], 0)
        self.assertEqual(arena.call_args.kwargs["target_fights"], 1)
        with patch("cross_ladder.run_ladder", return_value={
                "ok": True, "fights": 1, "msg": "confirmed", "idle": False}) as ladder:
            self.assertEqual(P._challenge("ladder", session, lambda _: None).done, 1)
        self.assertEqual(ladder.call_args.kwargs["want"], 1)
        with patch.object(P, "run_elite", return_value=TaskResult(True, 1)) as elite:
            self.assertEqual(P._challenge("elitematch", session, lambda _: None).done, 1)
        self.assertEqual(elite.call_args.args[1], {"times": 1, "dry_run": False})
        with patch("guildwar_runtime.run_guildwar", return_value=TaskResult(True, 1)) as guild:
            self.assertEqual(P._challenge("guildwar", session, lambda _: None).done, 1)
        self.assertEqual(guild.call_args.args[2], {"fight": True, "claim_box": False, "max_fight": 1})


class WireTests(unittest.TestCase):
    def setUp(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from run_pvp_session import EliteWireGuard
        self.guard_type = EliteWireGuard
        self.game = Game()
        for command in (24900, 24901, 20030, 24920):
            self.game.send(command, {"type": 1} if command == 24920 else {})
        self.guard = EliteWireGuard(True)
        self.picker = patch("whitelist.is_friend", return_value=(False, ""))
        self.picker.start()
        self.addCleanup(self.picker.stop)

    def check(self, command, values=None):
        body = self.game.codec.enc_fields(self.game.codec.send[str(command)], values or {})
        self.guard.check(self.game.cli, command, body)

    def test_readonly_guard_refuses_real_challenge_and_all_writes(self):
        self.guard = self.guard_type(False)
        for command, values in ((24903, {}), (24902, {"type": 1}), (24904, {}),
                                (24915, {"lev": 1}), (20062, {})):
            with self.assertRaises(PermissionError):
                self.check(command, values)

    def test_one_attempt_reserved_before_io_and_socket_change_cannot_replay(self):
        self.check(24903)
        self.assertEqual(self.guard.sent, {24903})
        with self.assertRaises(PermissionError):
            self.check(24903)
        self.game.cli.sock = object()
        with self.assertRaises(PermissionError):
            self.check(24903)

    def test_no_attempt_busy_protected_and_nonempty_match_are_refused(self):
        for code, updates in ((24900, {"day_combat_count": 0}),
                              (20030, {"is_in_combat": 1})):
            self.game.send(code)
            self.game.cli.frames[-1][1].update(updates)
            with self.assertRaises(PermissionError):
                self.check(24903)
            self.setUp_fresh()
        with patch("whitelist.is_friend", return_value=(True, "protected")):
            with self.assertRaises(PermissionError):
                self.check(24903)
        with self.assertRaises(PermissionError):
            self.check(24902, {"type": 1})

    def setUp_fresh(self):
        self.game = Game()
        for command in (24900, 24901, 20030, 24920):
            self.game.send(command, {"type": 1} if command == 24920 else {})
        self.guard = self.guard_type(True)

    def test_battle_response_needs_unique_new_matching_native_frame(self):
        with self.assertRaises(PermissionError):
            self.check(20001)
        self.check(24903)
        ready = shop_fixture(self.game.codec.recv["20027"])
        ready["combat_type"] = 11
        self.game.cli.frames.append((20027, ready))
        with self.assertRaises(PermissionError):
            self.check(20001)
        ready["combat_type"] = 23
        self.check(20001)
        with self.assertRaises(PermissionError):
            self.check(20001)

    def test_driver_accepts_healthy_clients_without_optional_transport_error_attribute(self):
        from run_pvp_session import same_session
        game = Game()
        del game.cli._transport_err
        role, socket = deepcopy(game.bot.role), game.cli.sock
        self.assertTrue(same_session(game.bot, game.cli, socket, role))
        game.cli.sock = object()
        self.assertFalse(same_session(game.bot, game.cli, socket, role))


class PvpGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_window_worker_preserves_settings_and_reports_only_queries(self):
        self.connect_fixture()
        game = Game()
        selected, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        options = deepcopy(settings)
        options["pvp"] = {"fight": False}
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["pvp"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["pvp"].ok)
        self.assertIn("查询 1", self.window.lb_info.text())
        self.assertEqual(self.window.tb_stats.item(0, 1).text(), "已查询")
        self.assertEqual(self.window.checked_keys(), selected)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())
        self.assertFalse(self.window.worker.isRunning())


if __name__ == "__main__":
    unittest.main()
