"""Local real-engine state transitions; no live mining, abandonment or spending."""

import copy
import hashlib
import json
import os
from pathlib import Path
from types import SimpleNamespace
import time
import unittest
from unittest.mock import patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets
import gemrealm_run as G
import license_guard as LG
import nvshen_bot as NB
import panel_daily_dungeon as D
import task_config as TC
import task_feature as TF
import task_runner as TR
from task_registry import TaskResult


def hole(page=1, hid=1, name="FixtureTarget", rid=99, left=1000):
    return {"page_id": page, "hole_id": hid, "name": name, "rid": rid, "left_time": left,
            "power": 10, "occupy_begin_time": 123 if rid else 0, "lookid": 0,
            "lev": 1, "face_id": 0, "multi_val": 1, "privilege": 0,
            "partner_list": [], "sprite_lev": 0, "sprites": [], "income": []}


class GemSession:
    def __init__(self, occupied=True, count=1):
        self.cli = SimpleNamespace(frames=[], sock=object(), send=self.battle_send,
                                   pump=lambda **_: None)
        self.calls, self.logs = [], []
        self.current = dict.fromkeys(G.STATE_FIELDS, 0)
        self.current.update(rob_free_cnt=count, occupy_page_id=5 if occupied else 0,
                            occupy_hole_id=16 if occupied else 0)
        self.holes = [hole()]
        self.team = {"type": 30, "formation_type": 15, "hallows_id": 7,
                     "pos_info": [{"pos": i, "id": i + 10} for i in range(1, 7)]}
        self.missing, self.reject, self.bad_count, self.wrong_own = False, False, False, False
        self.log_win, self.log_name, self.drop_buy = 1, "FixtureTarget", False
        self.changed, self.stopped = False, False
        self.stop_command = None

    def battle_send(self, command, values):
        self.calls.append((command, copy.deepcopy(values)))
        self.cli.frames.append((command, {"code": 1}))
        if command in (20001, 20028):
            self.cli.frames.append((20002, {"combat_type": 30}))
        elif command == 20062:
            self.cli.frames.append((20006, {"combat_type": 30, "result": 1}))
        else:
            raise AssertionError("Unexpected battle command " + str(command))

    def send(self, command, values=None, **_):
        values = values or {}
        self.calls.append((command, copy.deepcopy(values)))
        if command == self.stop_command:
            self.stopped = True
        if command == 30704:
            return copy.deepcopy(self.current)
        if command == 30700:
            return {"page_id": values["page_id"],
                    "hole_List": [copy.deepcopy(row) for row in self.holes
                                  if row["page_id"] == values["page_id"]]}
        if command == 30706:
            value = next(row for row in self.holes if
                         (row["page_id"], row["hole_id"]) == (values["page_id"], values["hole_id"]))
            result = copy.deepcopy(value)
            if self.changed and sum(cmd == 30706 for cmd, _ in self.calls) >= 2:
                result["rid"] += 1
            return result
        if command == 20030:
            return {"is_in_combat": 0}
        if command == 11211:
            return copy.deepcopy(self.team)
        if command == 11025:
            return {"partners": [{"partner_id": i + 10, "bid": i + 100, "power": i,
                                  "star": 5, "lev": 100} for i in range(1, 7)]}
        if command == 11212:
            self.team = copy.deepcopy(values)
            return {"code": 1, "msg": "Saved", "type": 30}
        if command == 30705:
            return {"log_list": copy.deepcopy(self.logs)}
        if command == 30701:
            self.current["rob_cnt"] += 1
            self.current["rob_buy_cnt"] += 1
            return None if self.drop_buy else {
                "code": 1, "msg": "Purchased", "rob_cnt": self.current["rob_cnt"],
                "buy_rob_cnt": self.current["rob_buy_cnt"]}
        if command == 30702:
            self.current["occupy_page_id"] = self.current["occupy_hole_id"] = 0
            return {"code": 1, "msg": "Released"}
        if command == 30703:
            self.cli.frames.append((20027, {"combat_type": 30}))
            if not self.bad_count:
                field = "rob_free_cnt" if self.current["rob_free_cnt"] else "rob_cnt"
                self.current[field] -= 1
            if values["rob_type"] == 2:
                self.current["occupy_page_id"] = values["page_id"]
                self.current["occupy_hole_id"] = 2 if self.wrong_own else values["hole_id"]
            else:
                self.logs.append({"name": self.log_name, "type": 1, "ret": self.log_win,
                                  "replay_id": len(self.logs) + 100, "time": 10, "loss": []})
            if self.missing:
                return None
            return {"code": 0 if self.reject else 1, "msg": "Fixture"}
        raise AssertionError("Unexpected command " + str(command))


class GemRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.r = GemSession()
        self.ps = {"dry_run": False, "do_rob": True, "do_occupy": False, "buy_rob": False,
                   "max_act": 1, "battle_wait": 0, "list_players": False}

    def run_gem(self, **updates):
        ps = dict(self.ps, **updates)
        return G.run_task(self.r, ps, stop=lambda: self.r.stopped)

    def sent(self, command):
        return [values for cmd, values in self.r.calls if cmd == command]

    def test_rob_requires_new_win_log_exact_counter_and_idle(self):
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["robs"], 1)
        self.assertEqual(len(self.sent(30703)), 1)
        self.assertTrue(next(row for row in result.replies if row.get("cmd") == 30703)["confirmed"])
        self.assertEqual(self.sent(11212), [])

    def test_occupation_confirms_exact_target_not_any_owned_hole(self):
        self.r = GemSession(False)
        self.r.holes = [hole(rid=0, name="高級守衛", left=0)]
        result = self.run_gem(do_occupy=True, do_rob=False)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["occupied"], 1)
        self.assertEqual(self.sent(30703)[0]["rob_type"], 2)
        self.r = GemSession(False)
        self.r.holes = [hole(rid=0, name="高級守衛", left=0)]
        self.r.wrong_own = True
        self.assertFalse(self.run_gem(do_occupy=True).ok)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_code_one_without_matching_log_or_counter_is_not_success(self):
        for field, value in (("bad_count", True), ("log_name", "Other"), ("log_win", 0)):
            with self.subTest(field=field):
                self.r = GemSession()
                setattr(self.r, field, value)
                result = self.run_gem()
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(self.sent(30703)), 1)

    def test_lost_or_rejected_challenge_never_replays_or_buys(self):
        for key in ("missing", "reject"):
            with self.subTest(key=key):
                self.r = GemSession()
                setattr(self.r, key, True)
                self.r.holes.append(hole(hid=2, name="Other", rid=100))
                result = self.run_gem(max_act=3)
                self.assertFalse(result.ok)
                self.assertEqual(len(self.sent(30703)), 1)
                self.assertEqual(self.sent(30701), [])

    def test_zero_actions_preview_and_disabled_actions_never_mutate(self):
        for updates in ({"max_act": 0}, {"dry_run": True}, {"do_rob": False}):
            with self.subTest(updates=updates):
                self.r = GemSession()
                result = self.run_gem(**updates)
                self.assertTrue(result.ok, result.detail)
                self.assertFalse(any(cmd in (11212, 30701, 30702, 30703) for cmd, _ in self.r.calls))

    def test_no_buy_without_both_opt_in_and_positive_budget(self):
        for updates in ({}, {"buy_rob": True, "max_buy": 0}, {"buy_rob": False, "max_buy": 4}):
            with self.subTest(updates=updates):
                self.r = GemSession(count=0)
                result = self.run_gem(**updates)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(self.sent(30701), [])
                self.assertEqual(self.sent(30703), [])

    def test_authorized_purchase_confirmed_once_then_one_challenge(self):
        self.r = GemSession(count=0)
        result = self.run_gem(buy_rob=True, max_buy=1)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["bought"], 1)
        self.assertEqual(len(self.sent(30701)), 1)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_unknown_purchase_ack_is_recorded_never_retried_or_followed_by_fight(self):
        self.r = GemSession(count=0)
        self.r.drop_buy = True
        result = self.run_gem(buy_rob=True, max_buy=4)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.sent(30701)), 1)
        self.assertEqual(self.sent(30703), [])
        self.assertFalse(next(row for row in result.replies if row.get("cmd") == 30701)["confirmed"])

    def test_preflight_refusal_does_not_mark_purchase_as_sent(self):
        self.r = GemSession(count=0)
        original = self.r.send

        def preflight(command, *args, **kwargs):
            if command == 30701:
                raise G.PurchaseNotSent("blocked by preflight")
            return original(command, *args, **kwargs)

        self.r.send = preflight
        result = self.run_gem(buy_rob=True, max_buy=1)
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30701) + self.sent(30702) + self.sent(30703), [])
        self.assertEqual(next(row for row in result.replies if row.get("cmd") == 30701),
                         {"cmd": 30701, "attempted": False, "confirmed": False, "notSent": True})

    def test_game_daily_buy_limit_also_prevents_purchase(self):
        self.r = GemSession(count=0)
        self.r.current["rob_buy_cnt"] = 4
        result = self.run_gem(buy_rob=True, max_buy=4)
        self.assertTrue(result.ok)
        self.assertEqual(self.sent(30701), [])

    def test_missing_target_never_buys_abandons_or_attacks_other_people(self):
        result = self.run_gem(target_name="Absent", assassinate=True, buy_rob=True, max_buy=4)
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertFalse(any(cmd in (30701, 30702, 30703) for cmd, _ in self.r.calls))

    def test_target_rid_requires_detail_not_missing_page_rid(self):
        result = self.run_gem(target_rid=99)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)

    def test_scan_exhaustion_is_not_proof_target_absent(self):
        result = self.run_gem(target_rid=99, scan_max=0)
        self.assertFalse(result.ok)
        self.assertIn("扫描预算", result.detail)
        self.assertEqual(self.sent(30703), [])

    def test_cutoff_not_reached_keeps_own_hole(self):
        self.r.holes[0]["left_time"] = 7 * 3600
        result = self.run_gem(target_name="FixtureTarget", assassinate=True, do_occupy=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(30702), [])
        self.assertEqual(self.sent(30703), [])

    def test_cutoff_reached_abandons_once_then_occupies_target(self):
        result = self.run_gem(target_name="FixtureTarget", assassinate=True, do_occupy=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["abandoned"], 1)
        self.assertEqual(len(self.sent(30702)), 1)
        self.assertEqual(self.sent(30703)[0]["rob_type"], 2)

    def test_changed_target_refuses_before_abandon_or_purchase(self):
        self.r.changed = True
        result = self.run_gem(target_name="FixtureTarget", assassinate=True)
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30702), [])
        self.assertEqual(self.sent(30701), [])
        self.assertEqual(self.sent(30703), [])

    def test_six_person_saved_formation_is_not_truncated_or_overwritten(self):
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.r.team["pos_info"]), 6)
        self.assertEqual(self.sent(11212), [])
        self.r = GemSession()
        self.r.team["pos_info"][-1]["pos"] = True
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30703), [])

    def test_malformed_formation_never_buys(self):
        self.r = GemSession(count=0)
        self.r.team["pos_info"] = None
        result = self.run_gem(buy_rob=True, max_buy=1)
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30701), [])

    def test_empty_six_person_team_autofill_is_saved_and_verified_once(self):
        self.r.team["pos_info"] = []
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(11212)), 1)
        self.assertEqual(len(self.sent(11212)[0]["pos_info"]), 6)
        self.assertEqual(self.sent(11212)[0]["hallows_id"], 7)

    def test_autofill_unknown_save_ack_never_repeats_or_challenges(self):
        self.r.team["pos_info"] = []
        original = self.r.send
        def send(command, values=None, **kwargs):
            value = original(command, values, **kwargs)
            return None if command == 11212 else value
        self.r.send = send
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(len(self.sent(11212)), 1)
        self.assertEqual(self.sent(30703), [])

    def test_autofill_server_reordered_rows_are_verified_by_position(self):
        self.r.team["pos_info"] = []
        original = self.r.send
        def send(command, values=None, **kwargs):
            result = original(command, values, **kwargs)
            if command == 11212:
                self.r.team["pos_info"].reverse()
            return result
        self.r.send = send
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(11212)), 1)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_stop_during_settlement_wait_preserves_unconfirmed_without_next_send(self):
        self.r.log_name = "Unrelated"
        def stop(_):
            self.r.stopped = True
        with patch.object(G.time, "sleep", side_effect=stop):
            result = self.run_gem(battle_wait=3, max_act=3)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_connection_replacement_after_query_refuses_next_send(self):
        original = self.r.send
        def send(command, values=None, **kwargs):
            result = original(command, values, **kwargs)
            self.r.cli = object()
            return result
        self.r.send = send
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(len(self.r.calls), 1)

    def test_cancel_before_send_and_after_mutation_do_not_repeat(self):
        self.r.stopped = True
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(self.r.calls, [])
        self.r = GemSession()
        self.r.stop_command = 30703
        result = self.run_gem(max_act=3)
        self.assertFalse(result.ok)
        self.assertEqual(len(self.sent(30703)), 1)
        self.assertEqual(result.done, 0)

    def test_boolean_trailing_missing_and_duplicate_state_fail_closed(self):
        for changes in ({"rob_cnt": True}, {"occupy_page_id": 1, "occupy_hole_id": 0},
                        {"_trailing": 1}, {"_dec_err": "bad"}):
            with self.subTest(changes=changes):
                self.r = GemSession()
                self.r.current.update(changes)
                result = self.run_gem()
                self.assertFalse(result.ok)
                self.assertEqual(len(self.r.calls), 1)
        self.r = GemSession()
        self.r.holes.append(copy.deepcopy(self.r.holes[0]))
        result = self.run_gem()
        self.assertFalse(result.ok)

    def test_invalid_options_do_not_send_even_a_query(self):
        for changes in ({"dry_run": 1}, {"buy_rob": "false"}, {"max_act": True},
                        {"max_buy": -1}, {"max_robs": True}, {"cutoff_hours": float("nan")},
                        {"tiers": "unknown"}, {"assassinate": True}):
            with self.subTest(changes=changes):
                self.r = GemSession()
                result = self.run_gem(**changes)
                self.assertFalse(result.ok)
                self.assertEqual(self.r.calls, [])

    def test_params_not_mutated_and_all_five_rooms_scanned_once(self):
        original = copy.deepcopy(self.ps)
        result = self.run_gem()
        self.assertTrue(result.ok)
        self.assertEqual(self.ps, original)
        self.assertEqual(self.sent(30700), [{"page_id": i} for i in range(1, 6)])

    def test_real_codec_roundtrip_state_pages_details_and_receipts(self):
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        original = self.r.send
        def send(command, values=None, **kwargs):
            value = original(command, values, **kwargs)
            return codec.decode(command, codec.enc_fields(codec.recv[str(command)], value))
        self.r.send = send
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)

    def test_registered_task_returns_failure_once_without_fallback(self):
        with patch.object(TF, "make_r", return_value=self.r), patch.object(
                G, "run_task", side_effect=OSError("Fixture")) as run:
            with self.assertRaises(OSError):
                TF.mk_gemrealm().run(object(), {"params": {"gemrealm": self.ps}})
        self.assertEqual(run.call_count, 1)
        self.assertEqual(self.r.calls, [])


class GemBattleTests(unittest.TestCase):
    def setUp(self):
        self.r = GemSession(False)
        self.r.holes = [hole(rid=0, name="高級守衛", left=0)]
        self.ps = {"dry_run": False, "do_occupy": True, "do_rob": False,
                   "max_act": 3, "battle_wait": 0, "list_players": False}

    def run_gem(self):
        return G.run_task(self.r, self.ps, stop=lambda: self.r.stopped)

    def challenges(self):
        return [cmd for cmd, _ in self.r.calls if cmd == 30703]

    def test_ready_then_round_skip_then_settlement_before_independent_state(self):
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        commands = [cmd for cmd, _ in self.r.calls]
        start = commands.index(30703)
        self.assertEqual(commands[start:start + 5], [30703, 20001, 20062, 30704, 20030])
        record = next(row for row in result.replies if row.get("cmd") == 30703)
        self.assertEqual(record["settlement"]["result"], 1)
        self.assertEqual([row["command"] for row in record["battleTrace"]],
                         [20027, 20001, 20002, 20062, 20006])

    def test_old_matching_win_never_settles_new_accepted_challenge(self):
        self.r.cli.frames.append((20006, {"combat_type": 30, "result": 1}))
        self.r.cli.send = lambda *_: None
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.challenges()), 1)

    def test_foreign_round_never_triggers_skip(self):
        client = self.r.cli
        client.frames = [(20027, {"combat_type": 30}), (20001, {"code": 1}),
                         (20002, {"combat_type": 25}), (20006, {"combat_type": 25, "result": 1})]
        sent = []
        client.send = lambda cmd, _: sent.append(cmd)
        with self.assertRaises(RuntimeError):
            G.finish_battle(client, 0, lambda: None, timeout=0)
        self.assertEqual(sent, [20001])

    def test_rejected_ready_or_skip_stops_before_buffered_win(self):
        for rejected in (20001, 20062):
            with self.subTest(command=rejected):
                self.setUp()
                original = self.r.battle_send
                def send(command, values):
                    original(command, values)
                    if command == rejected:
                        index = -2
                        self.r.cli.frames[index] = (command, {"code": 0})
                self.r.cli.send = send
                result = self.run_gem()
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(len(self.challenges()), 1)

    def test_missing_ready_ack_does_not_credit_even_a_matching_win(self):
        self.r.cli.send = lambda *_: self.r.cli.frames.append(
            (20006, {"combat_type": 30, "result": 1}))
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.challenges()), 1)

    def test_duplicate_init_is_not_reacknowledged(self):
        self.r.cli.send = lambda *_: self.r.cli.frames.append((20027, {"combat_type": 30}))
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(len(self.challenges()), 1)

    def test_loss_does_not_credit_occupation_or_repeat(self):
        original = self.r.battle_send
        def send(command, values):
            original(command, values)
            if command == 20062:
                self.r.cli.frames[-1][1]["result"] = 2
        self.r.cli.send = send
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.challenges()), 1)

    def test_boolean_or_trailing_settlement_is_not_success(self):
        for update in ({"result": True}, {"_trailing": 1}):
            with self.subTest(update=update):
                self.setUp()
                original = self.r.battle_send
                def send(command, values):
                    original(command, values)
                    if command == 20062:
                        self.r.cli.frames[-1][1].update(update)
                self.r.cli.send = send
                result = self.run_gem()
                self.assertFalse(result.ok)
                self.assertEqual(len(self.challenges()), 1)

    def test_socket_replacement_or_transport_error_after_ready_stops(self):
        for key, value in (("sock", object()), ("_transport_err", "FixtureEOF")):
            with self.subTest(key=key):
                self.setUp()
                original = self.r.battle_send
                def send(command, values):
                    original(command, values)
                    setattr(self.r.cli, key, value)
                self.r.cli.send = send
                result = self.run_gem()
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertNotIn(20062, [cmd for cmd, _ in self.r.calls])
                self.assertEqual(len(self.challenges()), 1)

    def test_stop_after_ready_does_not_skip_or_replay(self):
        original = self.r.battle_send
        def send(command, values):
            original(command, values)
            self.r.stopped = True
        self.r.cli.send = send
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertNotIn(20062, [cmd for cmd, _ in self.r.calls])
        self.assertEqual(len(self.challenges()), 1)

    def test_reconnect_initialization_uses_reconnect_ready_once(self):
        original = self.r.send
        def send(command, values=None, **kwargs):
            result = original(command, values, **kwargs)
            if command == 30703:
                self.r.cli.frames[-1] = (20013, {"combat_type": 30})
            return result
        self.r.send = send
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        commands = [cmd for cmd, _ in self.r.calls]
        self.assertEqual(commands.count(20028), 1)
        self.assertNotIn(20001, commands)

    def test_real_captured_frames_roundtrip_through_actual_registered_engine(self):
        source = Path(__file__).resolve().parents[1] / (
            "reports/python-pre-reset-gem-yanyan-repair-20261027-2340/summary.json")
        self.assertEqual(hashlib.sha256(source.read_bytes()).hexdigest(),
                         "80a35d132b8832d3c9da9694523c4cd3e2baf07f316a6dd5456e6d71c864488b")
        trace = json.loads(source.read_text(encoding="utf-8"))["roles"][0]["gemBattleTrace"]
        codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        wire = [(row["command"], codec.enc_fields(codec.recv[str(row["command"])], row["data"]))
                for row in trace]
        self.assertEqual([cmd for cmd, _ in wire], [20027, 20001, 20002, 20062, 20006])
        client = self.r.cli
        client.codec = codec
        original = self.r.send
        def send(command, values=None, **kwargs):
            value = original(command, values, **kwargs)
            if command == 30703:
                client.frames[-1] = wire[0]
            return value
        def battle_send(command, values):
            self.r.calls.append((command, copy.deepcopy(values)))
            client.frames.extend(wire[1:3] if command == 20001 else wire[3:])
        self.r.send, client.send = send, battle_send
        with patch.object(TF, "make_r", return_value=self.r):
            result = TF.mk_gemrealm().run(object(), {"params": {"gemrealm": self.ps}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(len(self.challenges()), 1)


class GemButtonTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def setUp(self):
        self.r = GemSession()
        self.saved = {"gemrealm": {"max_act": 0, "max_buy": 0, "buy_rob": False,
                                  "list_players": False, "battle_wait": 0}}
        self.patches = [
            patch.object(D.DailyDungeonPanel, "_load_accounts"),
            patch.object(TC, "load_params", return_value=self.saved),
            patch.object(TF, "make_r", return_value=self.r),
            patch.object(TR.Runner, "ensure_alive", return_value=True),
            patch.object(LG, "check", return_value=(True, "pass", "Fixture")),
        ]
        for item in self.patches:
            item.start()
        self.panel = D.DailyDungeonPanel(bot_getter=lambda: object())
        self.addCleanup(self.cleanup)

    def cleanup(self):
        self.panel.stop()
        if self.panel._worker is not None:
            self.panel._worker.wait(5000)
        self.app.processEvents()
        self.panel.close()
        self.panel.deleteLater()
        self.app.processEvents()
        for item in reversed(self.patches):
            item.stop()

    def spin(self):
        deadline = time.monotonic() + 5
        while self.panel.has_active_work() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.assertFalse(self.panel.has_active_work())
        self.app.processEvents()

    def test_actual_special_button_uses_runner_and_keeps_saved_zero_limits(self):
        original = copy.deepcopy(self.saved)
        with patch.object(QtWidgets.QInputDialog, "getText", side_effect=[
                ("FixtureTarget", True), ("7", True)]):
            self.panel.btn_gem_assassinate.click()
            self.assertTrue(self.panel.has_active_work())
            self.spin()
        self.assertEqual(self.saved, original)
        result = self.panel._last_manual_results[0][1]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertFalse(any(cmd in (30701, 30702, 30703) for cmd, _ in self.r.calls))

    def test_normal_authorization_denial_prevents_engine_queries(self):
        with patch.object(TR.Runner, "run_task", return_value=TaskResult(False, 0, "Authorization refused")):
            with patch.object(QtWidgets.QInputDialog, "getText", return_value=("", True)):
                self.panel.btn_gem_assassinate.click()
                self.spin()
        self.assertEqual(self.r.calls, [])
        self.assertFalse(self.panel._last_manual_results[0][1].ok)

    def test_cancelled_dialog_does_not_start_worker(self):
        with patch.object(QtWidgets.QInputDialog, "getText", return_value=("", False)):
            self.panel.btn_gem_assassinate.click()
        self.assertIsNone(self.panel._worker)
        self.assertEqual(self.r.calls, [])

    def test_invalid_cutoff_does_not_silently_default_and_start(self):
        with patch.object(QtWidgets.QInputDialog, "getText", side_effect=[
                ("FixtureTarget", True), ("not-a-number", True)]):
            self.panel.btn_gem_assassinate.click()
        self.assertIsNone(self.panel._worker)
        self.assertEqual(self.r.calls, [])


if __name__ == "__main__":
    unittest.main()
