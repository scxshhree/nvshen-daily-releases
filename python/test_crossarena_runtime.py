"""Cross-arena participation and chest authority, without real accounts or spending."""

from copy import deepcopy
import importlib.util
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import cross_arena as C
import nvshen_bot as NB
import task_feature as TF
import test_main_daily_entry as MAIN
from test_bag_snapshot_runtime import page


def teams():
    return {"type": 1, "formations": [
        {"order": n, "formation_type": 1, "hallows_id": 0, "is_hidden": 0,
         "pos_info": [{"pos": 1, "id": n}]} for n in (1, 2, 3)]}


class Session:
    def __init__(self, had=0, claimed=(), season=10, tickets=99):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.cli = SimpleNamespace(sock=object(), frames=[], pkts=[], codec=self.codec, rx=b"")
        self.bot = SimpleNamespace(cli=self.cli, role=dict(MAIN.ROLE, lev=180), close=Mock(), settle=[])
        self.bot.fight = Mock(side_effect=self.fight)
        self.had, self.claimed, self.season, self.tickets = had, list(claimed), season, tickets
        self.status, self.stopped, self.update_fight, self.update_claim = 1, False, True, True
        self.pending = False
        self.calls, self.overrides = [], {}
        self.after = lambda command: None
        self.pool = [{"idx": 1, "rid": 123, "srv_id": "robot", "name": "Fixture opponent",
                      "power": 1, "lev": 180, "sex": 0, "face": 0, "look": 0, "score": 1000,
                      "face_update_time": 0, "face_file": ""}]
        self.formation = teams()

    def fight(self, *args, **options):
        if self.pending and self.update_fight:
            self.had += 1
            self.season += 1
            self.tickets -= 3
        self.pending = False
        result = {"result": 2, "tar_name": "Fixture opponent"}
        self.bot.settle.append((25611, result))
        return result

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, deepcopy(values)))
        self.cli.pkts.append(("TX", command, deepcopy(values)))
        value = self.overrides.get(command, "normal")
        if isinstance(value, Exception):
            self.after(command)
            raise value
        if value == "normal":
            if command == 25610:
                value = {"code": self.status}
            elif command == 25600:
                value = {"rank": 0, "max_rank": 0, "score": 1000, "can_combat_num": 0,
                         "buy_combat_num": 0, "ref_time": 0, "start_time": 1,
                         "end_time": 2000000000, "is_auto": 0, "season_combat_num": self.season}
            elif command == 25607:
                value = {"had_combat_num": self.had, "num_list": [{"num": n} for n in self.claimed]}
            elif command == 25605:
                value = self.formation
            elif command == 10500:
                value = page(10500, 10103, self.tickets)
                value = self.codec.decode(command, self.codec.enc_fields(self.codec.recv[str(command)], value))
            elif command == 20060:
                value = {"combat_type": 28, "type": 0}
            elif command == 25601:
                value = {"type": 0, "f_list": self.pool}
            elif command == 25606:
                self.pending = True
                value = {"code": 1, "msg": ""}
            elif command == 25608:
                if self.update_claim:
                    self.claimed.append(values["num"])
                value = {"code": 1, "msg": ""}
            else:
                raise AssertionError(command)
        self.after(command)
        self.cli.frames.append((command, deepcopy(value)))
        return deepcopy(value)

    def run(self, **options):
        return C.run_arena(self, self.bot, stop=lambda: self.stopped, **options)

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class CrossarenaTests(unittest.TestCase):
    def setUp(self):
        target = patch("whitelist.pick_target", side_effect=lambda pool, **kwargs: (pool[0], []) if pool else (None, []))
        target.start()
        self.addCleanup(target.stop)

    def test_rules_match_client_and_not_diamond_reward_claim(self):
        rules = C.load_rules()
        self.assertEqual(rules, {"weekdays": [2, 4, 6], "ticket": 10103, "cost": 3,
                                 "skipAfter": 10, "minimumLevel": 105,
                                 "awards": {1: [[30, 100]], 3: [[30, 200]],
                                            5: [[30, 200], [10403, 1]]}})
        self.assertIn("高級芯核", TF.mk_crossarena().desc)
        self.assertNotIn("高招券", TF.mk_crossarena().desc)

    def test_five_losses_count_and_each_chest_requires_independent_claim_state(self):
        game = Session()
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 5)
        self.assertEqual(result["awards"], [1, 3, 5])
        self.assertEqual(result["after"], {"had": 5, "claimed": [1, 3, 5]})
        self.assertEqual(game.commands().count(25606), 5)
        self.assertEqual([body["num"] for cmd, body in game.calls if cmd == 25608], [1, 3, 5])
        self.assertTrue(all(options.kwargs["deadline"] == 15 * 20
                            for options in game.bot.fight.call_args_list))
        self.assertTrue(all(options.kwargs["idle_timeout"] == 20
                            for options in game.bot.fight.call_args_list))
        self.assertTrue(all(options.kwargs["max_actions"] == 15
                            for options in game.bot.fight.call_args_list))
        self.assertTrue(all(options.kwargs["combat_type"] == 28
                            for options in game.bot.fight.call_args_list))
        self.assertTrue(all(1 <= options.kwargs["battle_speed"] <= 3
                            for options in game.bot.fight.call_args_list))
        self.assertFalse(set(game.commands()) & {25604, 25609, 25613, 13401, 20008, 20062})
        game.bot.close.assert_not_called()

    def test_cumulative_target_only_fills_missing_two_not_five_more(self):
        game = Session(had=3, claimed=(1, 3))
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 2)
        self.assertEqual(result["awards"], [5])
        self.assertEqual(game.commands().count(25606), 2)

    def test_players_first_then_score_then_power(self):
        game = Session(had=4, claimed=(1, 3))
        base = game.pool[0]
        game.pool = [
            dict(base, rid=1, idx=1, score=5000),
            dict(base, rid=2, idx=2, srv_id="ns_1", score=2000, power=80),
            dict(base, rid=3, idx=3, srv_id="ns_2", score=2000, power=40),
            dict(base, rid=4, idx=4, srv_id="ns_3", score=1000, power=1),
        ]
        result = game.run(players_first=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(next(body["rid"] for cmd, body in game.calls if cmd == 25606), 3)

    def test_excluded_busy_opponent_is_not_retried(self):
        game = Session(had=4, claimed=(1, 3))
        game.pool.append(dict(game.pool[0], rid=124, idx=2))
        result = game.run(excluded={(123, "robot")})
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(next(body["rid"] for cmd, body in game.calls if cmd == 25606), 124)

    def test_five_already_played_claims_without_combat_ticket_or_formation_queries(self):
        game = Session(had=5)
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(result["awards"], [1, 3, 5])
        self.assertFalse(set(game.commands()) & {10500, 25601, 25605, 25606, 20060})

    def test_already_claimed_is_verified_idle_not_false_unopened(self):
        game = Session(had=5, claimed=(5, 3, 1))
        result = game.run()
        self.assertTrue(result["ok"] and result["idle"])
        self.assertTrue(result["open"])
        self.assertEqual(game.commands(), [25610, 25600, 25607])

    def test_closed_and_suspended_status_never_send_gameplay(self):
        for status in (0, 2):
            game = Session()
            game.status = status
            result = game.run()
            self.assertTrue(result["ok"] and result["idle"])
            self.assertFalse(result["open"])
            self.assertEqual(game.commands(), [25610])

    def test_missing_bool_unknown_and_corrupt_open_status_fail_not_closed(self):
        for value in (None, {}, {"code": True}, {"code": 3}, {"code": 1, "_trailing": 1}):
            game = Session()
            game.overrides[25610] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(game.commands(), [25610])

    def test_dry_run_never_counts_simulated_challenges_or_claims(self):
        game = Session(had=5)
        result = game.run(dry=True)
        self.assertTrue(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(result["awards"], [])
        self.assertFalse(set(game.commands()) & {25606, 25608})
        self.assertEqual(len(result["formation"]["formations"]), 3)
        game.bot.fight.assert_not_called()

    def test_invalid_goal_and_boolean_string_switch_are_rejected_before_io(self):
        for options in ({"want": 0}, {"want": 6}, {"want": True}, {"want": "5"}, {"dry": "false"}):
            game = Session()
            result = game.run(**options)
            self.assertFalse(result["ok"])
            self.assertEqual(game.commands(), [])

    def test_zero_free_counter_uses_existing_tickets_but_never_purchases(self):
        game = Session(tickets=3, had=4, claimed=(1, 3))
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 1)
        for tickets in (0, 1, 2):
            game = Session(tickets=tickets)
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertNotIn(25606, game.commands())
            self.assertNotIn(13401, game.commands())

    def test_merged_supplement_tickets_are_not_replaced_by_the_base_frame(self):
        game = Session(tickets=3, had=4, claimed=(1, 3))
        original = game.send

        def send(command, *args, **kwargs):
            value = original(command, *args, **kwargs)
            if command == 10500:
                base = dict(value, item_list=[])
                game.cli.frames[-1] = (10500, base)
                game.cli.frames.append((10504, {"item_list": deepcopy(value["item_list"])}))
            return value

        game.send = send
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fights"], result["awards"]), (1, [5]))
        self.assertEqual(game.tickets, 0)
        self.assertEqual(game.commands().count(25606), 1)
        self.assertNotIn(10504, game.commands())

    def test_dry_inventory_keeps_the_merged_supplement_without_gameplay(self):
        game = Session(tickets=432)
        original = game.send

        def send(command, *args, **kwargs):
            value = original(command, *args, **kwargs)
            if command == 10500:
                base = dict(value, item_list=[])
                game.cli.frames[-1] = (10500, game.codec.enc_fields(game.codec.recv["10500"], base))
                game.cli.frames.append((10504, game.codec.enc_fields(
                    game.codec.recv["10504"], {"item_list": value["item_list"]})))
            return value

        game.send = send
        result = game.run(dry=True)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(sum(row["quantity"] for row in result["inventory"]["item_list"]
                             if row["base_id"] == 10103), 432)
        self.assertNotIn(25606, game.commands())
        self.assertNotIn(25608, game.commands())

    def test_skip_requires_season_count_and_updates_after_normal_participation(self):
        game = Session(season=9, had=3, claimed=(1, 3))
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual([body["is_auto"] for cmd, body in game.calls if cmd == 25606], [0, 1])

    def test_unknown_send_and_ack_never_replay_or_claim_as_success(self):
        for value in (OSError("fixture"), None, {}, {"code": True, "msg": ""},
                      {"code": 256, "msg": ""}, {"code": 1}, {"code": 0, "msg": "拒绝"}):
            game = Session()
            game.overrides[25606] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.commands().count(25606), 1)
            self.assertNotIn(25608, game.commands())

    def test_accepted_challenge_without_count_increment_is_not_completed(self):
        game = Session()
        game.update_fight = False
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["accepted"], 1)
        self.assertEqual(result["fights"], 0)
        self.assertEqual(game.commands().count(25606), 1)

    def test_partial_progress_and_confirmed_chests_survive_later_failure(self):
        game = Session()
        def after(command):
            if command == 25606 and game.had == 2:
                game.overrides[25607] = None
        game.after = after
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 2)
        self.assertEqual(result["awards"], [1])
        self.assertEqual(game.commands().count(25606), 3)

    def test_claim_ack_alone_or_unknown_claim_result_is_never_counted_or_retried(self):
        for value in ("normal", None, {"code": 256, "msg": ""}, {"code": True, "msg": ""}):
            game = Session(had=5)
            game.update_claim = False
            if value != "normal":
                game.overrides[25608] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["awards"], [])
            self.assertEqual(game.commands().count(25608), 1)

    def test_corrupt_award_counters_duplicate_and_claimed_beyond_had_fail(self):
        for value in (None, {"had_combat_num": True, "num_list": []},
                      {"had_combat_num": 1, "num_list": [{"num": 3}]},
                      {"had_combat_num": 5, "num_list": [{"num": 2}]},
                      {"had_combat_num": 5, "num_list": [{"num": 1}] * 2}):
            game = Session()
            game.overrides[25607] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertNotIn(25606, game.commands())

    def test_empty_or_duplicate_teams_are_refused_without_fixing_or_saving(self):
        for value in (dict(teams(), formations=[]), dict(teams(), formations=teams()["formations"][:1]),
                      dict(teams(), type=2), dict(teams(), formations=[teams()["formations"][0]] * 2)):
            game = Session()
            game.formation = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertNotIn(25606, game.commands())
            self.assertNotIn(25604, game.commands())

    def test_partial_opponent_lists_and_duplicate_targets_never_challenge(self):
        for change in ("partial", "duplicate", "identity"):
            game = Session()
            value = {"type": 0, "f_list": deepcopy(game.pool)}
            if change == "partial":
                value["type"] = 1
            elif change == "duplicate":
                value["f_list"] *= 2
            else:
                value["f_list"][0]["rid"] = True
            game.overrides[25601] = value
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertNotIn(25606, game.commands())

    def test_busy_battle_or_blocked_opponents_stop_without_refresh(self):
        game = Session()
        game.overrides[20060] = {"combat_type": 28, "type": 1}
        self.assertFalse(game.run()["ok"])
        self.assertNotIn(25606, game.commands())
        game = Session()
        with patch("whitelist.pick_target", return_value=(None, [])):
            self.assertFalse(game.run()["ok"])
        self.assertNotIn(25606, game.commands())
        self.assertNotIn(25609, game.commands())

    def test_fresh_resume_frame_continues_current_battle_without_new_challenge(self):
        game = Session(had=4, claimed=(1, 3))
        game.pending = True
        game.overrides[20060] = {"combat_type": 28, "type": 1}
        def after(command):
            if command == 20060:
                game.cli.frames.append((20013, {"combat_type": 28}))
        game.after = after
        value = game.run()
        self.assertTrue(value["ok"], value["msg"])
        self.assertEqual(value["resumed"], 1)
        self.assertEqual(value["fights"], 0)
        self.assertNotIn(25606, game.commands())
        self.assertEqual(value["awards"], [5])

    def test_historic_or_foreign_resume_frame_cannot_continue_current_battle(self):
        for kind in ("historic", "foreign", "malformed"):
            game = Session()
            game.overrides[20060] = {"combat_type": 28, "type": 1}
            if kind == "historic":
                game.cli.frames.append((20013, {"combat_type": 28}))
            else:
                game.after = lambda cmd: game.cli.frames.append(
                    (20013, {"combat_type": 3} if kind == "foreign" else {"_dec_err": "fixture"}))
            value = game.run()
            self.assertFalse(value["ok"])
            game.bot.fight.assert_not_called()
            self.assertNotIn(25606, game.commands())

    def test_stop_or_socket_role_change_after_read_prevents_later_mutations(self):
        for change in ("stop", "socket", "role", "client", "half"):
            game = Session()
            def after(command):
                if command != 25600:
                    return
                if change == "stop":
                    game.stopped = True
                elif change == "socket":
                    game.cli.sock = object()
                elif change == "role":
                    game.bot.role["rid"] += 1
                elif change == "client":
                    game.bot.cli = object()
                else:
                    game.cli.rx = b"partial"
            game.after = after
            self.assertFalse(game.run()["ok"])
            self.assertNotIn(25606, game.commands())
            self.assertNotIn(25608, game.commands())

    def test_partial_tail_after_claim_is_completed_without_replaying_the_claim(self):
        game = Session(had=5)
        def after(command):
            if command == 25608:
                game.cli.rx = b"partial-current-frame"
        game.after = after
        def pump(**kwargs):
            game.cli.rx = b""
            return []
        game.cli.pump = Mock(side_effect=pump)
        result = game.run()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["awards"], [1, 3, 5])
        self.assertEqual(game.commands().count(25608), 3)
        self.assertEqual(game.cli.pump.call_count, 3)
        self.assertTrue(all(0 < call.kwargs["seconds"] <= .25 for call in game.cli.pump.call_args_list))

    def test_mid_second_match_disconnect_retains_first_match_and_claim_without_retry(self):
        game = Session()
        original = game.fight

        def fight(*args, **kwargs):
            if game.had == 1:
                game.cli._transport_err = "EOFError"
                game.cli._transport_err_cmd = 0
                game.cli.sock = None
                return None
            return original(*args, **kwargs)

        game.bot.fight.side_effect = fight
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual((result["accepted"], result["fights"], result["awards"]), (2, 1, [1]))
        self.assertEqual(result["after"], {"had": 1, "claimed": [1]})
        self.assertEqual(result["failure"], {"kind": "transport_error", "error": "EOFError", "command": 0})
        self.assertIn("连接失效", result["msg"])
        self.assertNotIn("已停止", result["msg"])
        self.assertEqual(game.commands().count(25606), 2)
        self.assertEqual(game.commands()[-1], 25606)

    def test_user_stop_and_changed_source_have_distinct_failure_reasons(self):
        for reason in ("stop", "socket", "role"):
            game = Session()

            def after(command):
                if command == 25600:
                    if reason == "stop":
                        game.stopped = True
                    elif reason == "socket":
                        game.cli.sock = object()
                    else:
                        game.bot.role["rid"] += 1

            game.after = after
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(result["failure"]["kind"], "stopped" if reason == "stop" else "source_changed")
            self.assertNotIn(25606, game.commands())

    def test_fragment_drain_cannot_extend_deadline_or_publish_a_partial_claim(self):
        game = Session(had=5)
        game.after = lambda command: setattr(game.cli, "rx", b"partial") if command == 25608 else None
        game.cli.pump = Mock(return_value=[])
        # Each request gets a deadline, but the incomplete claim has already
        # consumed its own six-second budget when its typed ACK is returned.
        original = game.send
        def send(command, *args, **kwargs):
            value = original(command, *args, **kwargs)
            if command == 25608:
                clock.return_value += 7
            return value
        game.send = send
        with patch.object(C.time, "monotonic", return_value=100) as clock:
            result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["awards"], [])
        self.assertEqual(game.commands().count(25608), 1)
        game.cli.pump.assert_not_called()

    def test_actual_codec_read_and_mutation_schemas_roundtrip(self):
        game = Session(had=5)
        for command in (25610, 25600, 25607, 25605, 25601, 10500):
            value = game.send(command)
            raw = game.codec.enc_fields(game.codec.recv[str(command)], value)
            self.assertEqual(game.codec.decode(command, raw), value)
        for command, value in ((25606, {"rid": 123, "srv_id": "robot", "is_auto": 1}),
                               (25608, {"num": 5})):
            raw = game.codec.enc_fields(game.codec.send[str(command)], value)
            self.assertEqual(game.codec.dec_fields(game.codec.send[str(command)], raw), (value, len(raw)))

    def test_registered_task_propagates_stop_failure_partial_evidence_and_no_team_autosave(self):
        game = Session()
        game.update_fight = False
        with patch.object(TF, "make_r", return_value=game):
            result = TF.mk_crossarena().run(game.bot, {"params": {"crossarena": {"times": 5}},
                                                     "stop": lambda: game.stopped})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(result.replies[0]["accepted"], 1)
        self.assertFalse(TF.mk_crossarena().need_team)

    def test_three_team_results_do_not_count_as_three_challenges_and_final_is_separate(self):
        game = Session(had=4, claimed=(1, 3))
        def fight(*args, **options):
            if game.bot.fight.call_count <= 3:
                result = {"combat_type": 28, "result": 2}
                game.bot.settle.append((20006, result))
                return result
            result = Session.fight(game, *args, **options)
            return result
        game.bot.fight.side_effect = fight
        value = game.run()
        self.assertTrue(value["ok"], value["msg"])
        self.assertEqual(value["fights"], 1)
        self.assertEqual(game.commands().count(25606), 1)
        self.assertEqual(game.bot.fight.call_count, 4)
        self.assertEqual([call.kwargs["deadline"] for call in game.bot.fight.call_args_list], [300, 300, 300, 20])

    def test_four_team_results_or_unbound_settlement_are_not_final_completion(self):
        for kind in ("four", "unbound", "foreign"):
            game = Session()
            def fight(*args, **options):
                result = {"combat_type": 3 if kind == "foreign" else 28, "result": 2}
                if kind != "unbound":
                    game.bot.settle.append((20006, result))
                return result
            game.bot.fight.side_effect = fight
            value = game.run()
            self.assertFalse(value["ok"])
            self.assertEqual(value["fights"], 0)
            self.assertEqual(game.commands().count(25606), 1)
            self.assertLessEqual(game.bot.fight.call_count, 4)


class CrossarenaMainTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def test_actual_main_selected_task_publishes_verified_five_and_three_chests(self):
        game = Session()
        self.bot = game.bot
        self.connect_fixture()
        self.window._check_only(["crossarena"])
        with patch.object(TF, "make_r", return_value=game):
            self.window.btn_start.click()
            self.spin(lambda: not self.window._operation_active())
        result = self.window._pending_worker_results
        self.assertIsNone(result)
        self.assertEqual(game.had, 5)
        self.assertEqual(game.claimed, [1, 3, 5])
        self.assertTrue(self.window.btn_daily.isEnabled())
        self.assertIn("跨服競技", self.window.tb_stats.item(0, 0).text())
        self.assertIn("完成", self.window.tb_stats.item(0, 1).text())

    def test_gui_stop_during_challenge_keeps_reservation_and_never_claims_or_replays(self):
        game = Session()
        self.bot = game.bot
        self.connect_fixture()
        entered, release = self.event(), self.event()
        def fight(*args, **options):
            entered.set()
            release.wait(3)
            self.assertTrue(options["stop"]())
            return None
        game.bot.fight.side_effect = fight
        self.window._check_only(["crossarena"])
        with patch.object(TF, "make_r", return_value=game):
            self.window.btn_start.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.window.btn_stop.click()
            self.assertTrue(self.window._operation_active())
            release.set()
            self.spin(lambda: not self.window._operation_active())
        self.assertEqual(game.commands().count(25606), 1)
        self.assertNotIn(25608, game.commands())
        self.assertIn("失败", self.window.tb_stats.item(0, 1).text())
        game.bot.close.assert_not_called()


class GuardTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = importlib.util.spec_from_file_location(
            "crossarena_driver", Path(__file__).parents[1] / "tools" / "run_crossarena_session.py")
        cls.driver = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.driver)

    def test_guard_default_readonly_rejects_all_mutations_purchases_and_form_saves(self):
        game = Session()
        guard = self.driver.CrossarenaGuard()
        for command in (25606, 25608, 25604, 25609, 25613, 13401, 20062):
            with self.assertRaises(PermissionError):
                guard.check(game.cli, command, b"")

    def test_transport_diagnostics_preserve_cause_without_queries_or_reconnect(self):
        game = Session()
        socket = game.cli.sock
        game.cli._transport_err = "ConnectionResetError"
        game.cli._transport_err_cmd = 20001
        game.cli.sock = None
        game.cli.rx = b"tail"
        before = list(game.calls)
        value = self.driver.transport_diagnostics(game.cli, game.bot, socket)
        self.assertEqual(value, {
            "clientSame": True, "socketSame": False, "socketPresent": False,
            "transportError": "ConnectionResetError", "transportErrorCommand": 20001,
            "pendingBytes": 4})
        self.assertEqual(game.calls, before)
        self.assertFalse(self.driver.transport_diagnostics(None, None, None)["socketSame"])

    def test_guard_reserves_unknown_challenge_and_requires_new_count_before_another(self):
        game = Session()
        for command in (25610, 25600, 25607, 25605, 25601, 10500, 20060):
            game.send(command)
        guard = self.driver.CrossarenaGuard(True)
        body = game.codec.enc_fields(game.codec.send["25606"],
                                     {"rid": 123, "srv_id": "robot", "is_auto": 1})
        guard.check(game.cli, 25606, body)
        with self.assertRaises(PermissionError):
            guard.check(game.cli, 25606, body)
        self.assertEqual(guard.fights, 1)

    def test_recovery_guard_requires_unknown_participation_before_another_challenge(self):
        game = Session()
        for command in (25610, 25600, 25607, 25605, 25601, 10500, 20060):
            game.send(command)
        guard = self.driver.CrossarenaGuard(True, minimum_had=1)
        body = game.codec.enc_fields(game.codec.send["25606"],
                                     {"rid": 123, "srv_id": "robot", "is_auto": 1})
        with self.assertRaises(PermissionError):
            guard.check(game.cli, 25606, body)
        self.assertEqual(guard.fights, 0)
        game.had = 1
        game.send(25607)
        guard.check(game.cli, 25606, body)
        self.assertEqual(guard.fights, 1)

    def test_guard_counts_only_the_latest_base_and_its_supplement(self):
        game = Session(tickets=3)
        for command in (25610, 25600, 25607, 25605, 25601, 10500, 20060):
            game.send(command)
        full = deepcopy(next(value for code, value in reversed(game.cli.frames) if code == 10500))
        game.cli.frames.extend([
            (10500, dict(full, item_list=[])),
            (10504, {"item_list": full["item_list"]}),
        ])
        guard = self.driver.CrossarenaGuard(True)
        body = game.codec.enc_fields(game.codec.send["25606"],
                                     {"rid": 123, "srv_id": "robot", "is_auto": 1})
        guard.check(game.cli, 25606, body)
        self.assertEqual(guard.fights, 1)

    def test_guard_cannot_use_old_supplements_conflicts_or_incomplete_bags(self):
        for failure in ("historic", "conflict", "partial", "latched"):
            with self.subTest(failure=failure):
                game = Session(tickets=3)
                for command in (25610, 25600, 25607, 25605, 25601, 10500, 20060):
                    game.send(command)
                full = deepcopy(next(value for code, value in reversed(game.cli.frames) if code == 10500))
                if failure == "historic":
                    game.cli.frames.extend([(10504, {"item_list": full["item_list"]}),
                                            (10500, dict(full, item_list=[]))])
                elif failure == "conflict":
                    items = deepcopy(full["item_list"])
                    items[0]["quantity"] += 1
                    game.cli.frames.append((10504, {"item_list": items}))
                elif failure == "partial":
                    game.cli.rx = b"partial"
                else:
                    game.cli._bag_query_incomplete = True
                guard = self.driver.CrossarenaGuard(True)
                body = game.codec.enc_fields(game.codec.send["25606"],
                                             {"rid": 123, "srv_id": "robot", "is_auto": 1})
                with self.assertRaises((PermissionError, ValueError)):
                    guard.check(game.cli, 25606, body)
                self.assertEqual(guard.fights, 0)


if __name__ == "__main__":
    unittest.main()
