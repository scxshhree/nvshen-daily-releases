"""Existing-attempt ladder execution, without accounts or live gameplay."""

from copy import deepcopy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import battle_modes as BM
import cross_ladder as C
import nvshen_bot as NB
import task_feature as TF


class Session:
    def __init__(self, count=2):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.cli = SimpleNamespace(sock=object(), frames=[], pkts=[], codec=self.codec, rx=b"")
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 7, "srv_id": "fixture", "name": "Main"},
                                   settle=[], close=Mock())
        self.bot.fight = Mock(side_effect=self.fight)
        self.status, self.count, self.rank, self.buys, self.cycle = 1, count, 800, 0, 2000000000
        self.stopped, self.confirm, self.verdict = False, True, 1
        self.pending = None
        self.calls, self.overrides = [], {}
        self.after = lambda command: None
        self.pool = [dict(rid=8, srv_id="robot", name="Opponent", rank=500, idx=1, power=1)]

    def typed(self, command, value):
        if isinstance(value, dict) and not any(str(key).startswith("_") for key in value):
            return self.codec.decode(
                command, self.codec.enc_fields(self.codec.recv[str(command)], value))
        return deepcopy(value)

    def fight(self, *args, **options):
        if not self.confirm:
            return None
        if self.verdict == 1:
            self.rank = self.pending["rank"]
        self.count -= 1
        result = self.typed(24307, {
            "result": self.verdict, "rid": self.pending["rid"],
            "srv_id": self.pending["srv_id"], "def_name": self.pending["name"],
            "atk_rank": self.rank})
        self.cli.frames.append((24307, result))
        self.bot.settle.append((24307, result))
        return result

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        self.cli.pkts.append(("TX", command, deepcopy(values)))
        if command in self.overrides:
            value = self.overrides[command]
            if isinstance(value, Exception):
                self.after(command)
                raise value
            value = value() if callable(value) else deepcopy(value)
        elif command == 24312:
            value = {"code": self.status}
        elif command == 24300:
            value = {"rank": self.rank, "best_rank": self.rank, "can_combat_num": self.count,
                     "buy_combat_num": self.buys, "ref_time": 0, "combat_time": self.cycle}
        elif command == 24301:
            value = {"type": 0, "f_list": deepcopy(self.pool)}
        elif command == 20060:
            value = {"combat_type": 18, "type": 0}
        elif command == 24303:
            self.pending = next(row for row in self.pool if
                                (row["rid"], row["srv_id"]) == (values["rid"], values["srv_id"]))
            value = {"code": 1, "msg": ""}
        else:
            raise AssertionError("Unexpected operation " + str(command))
        self.cli.frames.append((command, deepcopy(value)))
        self.after(command)
        return deepcopy(value)

    def run(self, **kwargs):
        return C.run_ladder(self, self.bot, stop=lambda: self.stopped, **kwargs)

    def commands(self):
        return [command for command, _ in self.calls]


class LadderTests(unittest.TestCase):
    def setUp(self):
        picker = patch("whitelist.is_friend", return_value=(False, ""))
        picker.start()
        self.addCleanup(picker.stop)
        owned = patch("whitelist.owned_roles", return_value=({"FixtureOwner"}, {(99, "fixture")}))
        owned.start()
        self.addCleanup(owned.stop)

    def test_closed_is_authoritative_without_any_gameplay(self):
        game = Session()
        game.status = 0
        result = game.run()
        self.assertTrue(result["ok"] and result["idle"])
        self.assertFalse(result["open"])
        self.assertEqual(game.commands(), [24312])

    def test_bad_open_reply_is_failure_not_unopened_success(self):
        for value in (None, {}, {"code": True}, {"code": 2}, {"code": 1, "_trailing": 1}):
            with self.subTest(value=value):
                game = Session()
                game.overrides[24312] = value
                self.assertFalse(game.run()["ok"])
                self.assertEqual(game.commands(), [24312])

    def test_dry_run_uses_two_reads_and_never_selects_opponent(self):
        game = Session()
        result = game.run(dry=True)
        self.assertTrue(result["ok"] and result["idle"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(game.commands(), [24312, 24300])
        game.bot.fight.assert_not_called()

    def test_invalid_options_and_missing_identity_send_nothing(self):
        for options in ({"want": 0}, {"want": 21}, {"want": True},
                        {"want": "2"}, {"dry": "false"}):
            game = Session()
            self.assertFalse(game.run(**options)["ok"])
            self.assertEqual(game.calls, [])
        game = Session()
        game.bot.role["rid"] = True
        self.assertFalse(game.run()["ok"])
        self.assertEqual(game.calls, [])

    def test_empty_existing_attempts_never_buys_refreshes_or_claims(self):
        game = Session(count=0)
        result = game.run()
        self.assertTrue(result["ok"] and result["idle"])
        self.assertEqual(game.commands(), [24312, 24300])
        self.assertEqual(result["bought"], 0)

    def test_only_existing_attempts_are_consumed_with_independent_readback(self):
        game = Session()
        game.pool.append(dict(game.pool[0], rid=9, idx=2, name="Next", rank=400, power=2))
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fights"], result["wins"], result["losses"]), (2, 2, 0))
        self.assertEqual(game.commands().count(24303), 2)
        self.assertEqual(result["after"]["can_combat_num"], 0)
        self.assertFalse(set(game.commands()) & {24304, 24305, 24306, 24315, 11212, 20008, 20062})
        game.bot.close.assert_not_called()

    def test_low_power_higher_rank_first_and_do_not_repeat(self):
        game = Session(count=3)
        game.pool = [dict(rid=8, srv_id="robot", name="Weak", rank=600, idx=1, power=10),
                     dict(rid=9, srv_id="robot", name="Strong", rank=300, idx=2, power=80),
                     dict(rid=10, srv_id="robot", name="Next", rank=400, idx=3, power=20),
                     dict(rid=11, srv_id="fixture", name="Own", rank=200, idx=4, power=1)]
        with patch("whitelist.owned_roles", return_value=({"Own"}, set())):
            result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual([body["rid"] for cmd, body in game.calls if cmd == 24303], [8, 10, 9])

    def test_do_not_attack_own_even_when_optional_whitelist_disabled(self):
        game = Session()
        with patch("whitelist.owned_roles", return_value=({"Opponent"}, set())):
            result = game.run()
        self.assertTrue(result["idle"])
        self.assertNotIn(24303, game.commands())

    def test_rank_first_outranks_lower_power(self):
        game = Session()
        game.pool = [
            dict(rid=8, srv_id="robot", name="Weak", rank=600, idx=1, power=1),
            dict(rid=9, srv_id="robot", name="Higher", rank=300, idx=2, power=80),
        ]
        result = game.run(want=1, rank_first=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(next(body["rid"] for cmd, body in game.calls if cmd == 24303), 9)

    def test_players_first_then_rank_then_power(self):
        game = Session()
        game.pool = [
            dict(rid=8, srv_id="robot", name="Robot", rank=1, idx=1, power=1),
            dict(rid=9, srv_id="ns_1", name="Strong", rank=300, idx=2, power=80),
            dict(rid=10, srv_id="ns_2", name="Weak", rank=300, idx=3, power=40),
            dict(rid=11, srv_id="ns_3", name="Lower", rank=600, idx=4, power=1),
        ]
        result = game.run(want=1, rank_first=True, players_first=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(next(body["rid"] for cmd, body in game.calls if cmd == 24303), 10)

    def test_result_must_match_role_identity_as_well_as_name(self):
        game = Session()
        original = game.fight
        def wrong_identity(*args, **kwargs):
            result = original(*args, **kwargs)
            result["rid"] += 1
            return result
        game.bot.fight = wrong_identity
        result = game.run(want=1)
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(game.commands().count(24303), 1)

    def test_loss_counts_as_participation_not_a_win(self):
        game = Session()
        game.verdict = 2
        result = game.run(want=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fights"], result["wins"], result["losses"]), (1, 0, 1))

    def test_explicit_busy_can_choose_another_target_without_counting_rejection(self):
        game = Session(count=1)
        game.pool.append(dict(game.pool[0], rid=9, idx=2, name="Available", power=2))
        def ack():
            target = game.calls[-1][1]["rid"]
            if target == 8:
                return {"code": 0, "msg": "當前玩家正在被挑戰，請稍後嘗試"}
            game.pending = game.pool[1]
            return {"code": 1, "msg": ""}
        game.overrides[24303] = ack
        result = game.run(retry_busy=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["accepted"], result["fights"]), (1, 1))
        self.assertEqual([p["rid"] for cmd, p in game.calls if cmd == 24303], [8, 9])

    def test_whitelist_applies_before_rank_selection(self):
        game = Session()
        game.pool.append(dict(game.pool[0], rid=9, idx=2, name="Protected", rank=1))
        with patch("whitelist.is_friend", side_effect=lambda **kw: (kw["name"] == "Protected", "Fixture")):
            result = game.run(want=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(next(body["rid"] for cmd, body in game.calls if cmd == 24303), 8)
        self.assertEqual(result["skipped"][0]["name"], "Protected")

    def test_all_protected_or_empty_opponents_do_not_refresh_or_fight(self):
        for empty in (False, True):
            game = Session()
            if empty:
                game.pool.clear()
            with patch("whitelist.is_friend", return_value=(True, "Fixture")):
                result = game.run()
            self.assertTrue(result["ok"] and result["idle"])
            self.assertFalse(set(game.commands()) & {24303, 24304, 24305, 24306})

    def test_partial_duplicate_or_malformed_opponent_list_never_challenges(self):
        row = Session().pool[0]
        for value in (None, {"type": 1, "f_list": [row]}, {"type": 0, "f_list": [row, row]},
                      {"type": 0, "f_list": [dict(row, rank=True)]},
                      {"type": 0, "f_list": [dict(row, srv_id="")]}):
            game = Session()
            game.overrides[24301] = value
            self.assertFalse(game.run()["ok"])
            self.assertNotIn(24303, game.commands())

    def test_identical_opponent_in_distinct_slots_is_considered_once(self):
        game = Session()
        game.pool.append(dict(game.pool[0], idx=2))
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 1)
        self.assertEqual(game.commands().count(24303), 1)

    def test_conflicting_duplicate_identity_is_not_merged(self):
        game = Session()
        game.pool.append(dict(game.pool[0], idx=2, rank=400))
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertNotIn(24303, game.commands())

    def test_clear_attempts_allows_lower_rank_when_no_better_target(self):
        game = Session(count=1)
        game.rank = 10
        result = game.run(clear_attempts=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 1)

    def test_rejected_missing_unknown_ack_never_replays_or_counts_success(self):
        for value in (None, {"code": 0, "msg": "Busy"}, {"code": True, "msg": ""},
                      {"code": 256, "msg": ""}, {"code": 1, "_dec_err": "bad"}):
            game = Session()
            game.overrides[24303] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.commands().count(24303), 1)
            game.bot.fight.assert_not_called()

    def test_acceptance_alone_and_wrong_settlement_do_not_count_a_match(self):
        for mode in ("missing", "wrong-command", "wrong-name", "bad-result"):
            game = Session()
            if mode == "missing":
                game.confirm = False
            else:
                original = game.fight

                def fight(*args, **kwargs):
                    result = original(*args, **kwargs)
                    if mode == "wrong-command":
                        game.bot.settle[-1] = (20006, result)
                    elif mode == "wrong-name":
                        result["def_name"] = "Foreign"
                    else:
                        result["result"] = True
                    return result

                game.bot.fight.side_effect = fight
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.commands().count(24303), 1)

    def test_changed_count_rank_purchase_or_cycle_after_settlement_refuses_next_fight(self):
        for mode in ("count", "rank", "purchase", "cycle"):
            game = Session()
            original = game.fight

            def fight(*args, **kwargs):
                result = original(*args, **kwargs)
                if mode == "count":
                    game.count += 1
                elif mode == "rank":
                    game.rank += 1
                elif mode == "purchase":
                    game.buys += 1
                else:
                    game.cycle += 1
                return result

            game.bot.fight.side_effect = fight
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.commands().count(24303), 1)

    def test_stop_after_each_request_never_sends_next_command(self):
        expected = [24312, 24300, 24301, 24312, 24300, 20060, 24303]
        for index in range(len(expected)):
            game = Session()
            game.after = lambda command: setattr(game, "stopped", len(game.calls) == index + 1)
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(game.commands(), expected[:index + 1])
            game.bot.fight.assert_not_called()

    def test_source_or_role_switch_stops_before_mutation(self):
        for field in ("socket", "client", "role", "transport"):
            game = Session()

            def changed(command):
                if command == 24301:
                    if field == "socket":
                        game.cli.sock = object()
                    elif field == "client":
                        game.bot.cli = object()
                    elif field == "role":
                        game.bot.role["name"] = "Other"
                    else:
                        game.cli._transport_err = "Fixture error"

            game.after = changed
            self.assertFalse(game.run()["ok"])
            self.assertNotIn(24303, game.commands())

    def test_current_busy_battle_is_not_restarted_resumed_or_exited(self):
        game = Session()
        game.overrides[20060] = {"combat_type": 18, "type": 1}
        self.assertFalse(game.run()["ok"])
        self.assertNotIn(24303, game.commands())
        game.bot.fight.assert_not_called()

    def test_partial_confirmed_count_survives_later_failure(self):
        game = Session()
        game.after = lambda command: game.overrides.update({24301: None}) if command == 24300 and game.count == 1 else None
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 1)
        self.assertEqual(game.commands().count(24303), 1)

    def test_registered_task_keeps_failure_partial_count_and_actual_evidence(self):
        game = Session()
        game.after = lambda command: game.overrides.update({24301: None}) if command == 24300 and game.count == 1 else None
        with patch.object(TF, "make_r", return_value=game):
            result = TF.mk_crossladder().run(game.bot, {"stop": lambda: False})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertTrue(any(row.get("cmd") == 24307 and row.get("confirmed") for row in result.replies))

    def test_real_codec_buffered_settlement_uses_existing_battle_reader(self):
        game = Session(count=1)
        game.bot.log = Mock()
        game.bot.fight = lambda *a, **kw: BM.Bot.fight(game.bot, *a, **kw)
        original = game.send

        def send(command, values=None, **options):
            result = original(command, values, **options)
            if command == 24303:
                game.rank, game.count = 500, 0
                settled = game.typed(24307, {"result": 2, "rid": 8, "srv_id": "robot",
                                             "def_name": "Opponent", "atk_rank": 500})
                wire = game.codec.enc_fields(game.codec.recv["24307"], settled)
                game.cli.frames.append((24307, wire))
            return result

        game.send = send
        result = game.run(want=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fights"], result["wins"], result["losses"]), (1, 0, 1))

    def test_fragmented_ack_drains_inside_original_deadline_without_replay(self):
        game = Session(count=1)
        original = game.send

        def send(command, values=None, **options):
            result = original(command, values, **options)
            if command == 24303:
                game.cli.frames.pop()
                game.cli.rx = b"fragment"
                return None
            return result

        def pump(**options):
            game.cli.rx = b""
            value = game.typed(24303, {"code": 1, "msg": ""})
            wire = game.codec.enc_fields(game.codec.recv["24303"], value)
            game.cli.frames.append((24303, wire))
            return [(24303, wire)]

        game.send, game.cli.pump = send, Mock(side_effect=pump)
        result = game.run(want=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(game.commands().count(24303), 1)
        self.assertEqual(result["fights"], 1)
        self.assertLessEqual(game.cli.pump.call_args.kwargs["seconds"], .25)

    def test_fragment_deadline_expiration_does_not_wait_or_repeat_challenge(self):
        game = Session()
        tick = [0]
        game.after = lambda command: setattr(game.cli, "rx", b"partial") if command == 24303 else None
        game.cli.pump = Mock(side_effect=lambda **options: tick.__setitem__(0, 8))
        with patch.object(C.time, "monotonic", side_effect=lambda: tick[0]):
            result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(game.commands().count(24303), 1)
        game.bot.fight.assert_not_called()

    def test_pre_cancel_and_stop_during_playback_never_read_after_or_repeat(self):
        game = Session()
        game.stopped = True
        self.assertFalse(game.run()["ok"])
        self.assertEqual(game.calls, [])
        game = Session()

        def fight(*args, **kwargs):
            game.stopped = True
            self.assertTrue(kwargs["stop"]())
            return None

        game.bot.fight.side_effect = fight
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(game.commands()[-1], 24303)
        self.assertEqual(game.commands().count(24303), 1)

    def test_registered_pre_cancel_and_malformed_settings_cannot_be_idle_success(self):
        for context in ({"stop": lambda: True},
                        {"params": {"crossladder": {"times": 0}}},
                        {"params": {"crossladder": {"dry_run": "false"}}}):
            game = Session()
            with patch.object(TF, "make_r", return_value=game):
                result = TF.mk_crossladder().run(game.bot, dict(context, log=Mock()))
            self.assertFalse(result.ok)
            self.assertFalse(result.idle)
            self.assertEqual(game.calls, [])


if __name__ == "__main__":
    unittest.main()
