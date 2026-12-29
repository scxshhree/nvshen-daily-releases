"""Arena regression fixtures use local frame history, never game accounts."""

import json
import importlib.util
from collections import Counter
from pathlib import Path
import socket
import struct
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

import battle_modes as BM
import daily_fixes as DF
import fast_runner as FR
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR


class ArenaSession:
    def __init__(self, *, settlements=(1,), acknowledgement=None, free=10,
                 tickets=0, had=1, daily_finish=0, daily_value=0):
        self.calls = []
        self.settlements = list(settlements)
        self.acknowledgement = {"code": 1} if acknowledgement is None else acknowledgement
        self.free = free
        self.tickets = tickets
        self.had = had
        self.daily_finish = daily_finish
        self.daily_value = daily_value
        self.festival_finish = 2
        self.in_combat = 0
        self.buy_count = 0
        self.cli = SimpleNamespace(frames=[], sock=None, codec=None, now=lambda: 0)
        self.bot = BM.Bot(None, {}, log=lambda _: None)
        self.bot.cli = self.cli
        self._bot = self.bot
        self.on_send = None

    def assets(self, **options):
        return {"gold": 1000}

    def send(self, command, values=None, **options):
        self.calls.append((command, values or {}))
        if self.on_send is not None:
            self.on_send(command)
        if command == 10400:
            return {"quest_list": [{
                "id": 90005, "finish": self.daily_finish,
                "progress": [{"value": self.daily_value, "target_val": 3}],
            }]}
        if command == 20208:
            return {"had_combat_num": self.had}
        if command == 20200:
            return {"can_combat_num": self.free, "buy_combat_num": self.buy_count,
                    "ref_time": 0}
        if command == 20030:
            return {"is_in_combat": self.in_combat}
        if command == 10500:
            reply = {"volume": 999, "open_times": 0,
                     "item_list": [{"id": 8, "base_id": 10103, "quantity": self.tickets}]}
            self.cli.frames.append((command, reply))
            return reply
        if command == 20201:
            return {"f_list": [
                {"rid": 42, "srv_id": "fixture", "power": 10, "name": "fixture"},
                {"rid": 43, "srv_id": "fixture", "power": 20, "name": "fixture2"},
            ]}
        if command == 20203:
            self.cli.frames.append((command, self.acknowledgement))
            result = self.settlements.pop(0) if self.settlements else None
            if result is not None:
                data = {"result": result} if type(result) is int else result
                self.cli.frames.append((20210, data))
                self.had += 1
                if self.free > 0:
                    self.free -= 1
                elif self.tickets > 0:
                    self.tickets -= 1
                self.daily_value += 1
                if self.daily_value >= 3:
                    self.daily_finish = 1
            return self.acknowledgement
        if command == 20207:
            self.free += 1
            self.buy_count += 1
            return {"code": 1}
        if command == 20206:
            return {"code": 1}
        if command == 24810:
            return {"quest_list": [{"id": 13793, "finish": self.festival_finish,
                                    "progress": [{"value": 5, "target_val": 5}]}]}
        if command == 24812:
            return {"code": 1}
        raise AssertionError(f"Unexpected fixture command {command}")

    def commands(self):
        return [command for command, _ in self.calls]


class ArenaRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.sleep = patch.object(DF.time, "sleep", return_value=None)
        self.sleep.start()
        self.addCleanup(self.sleep.stop)
        self.real_sleep = patch.object(DF, "_REAL_SLEEP", return_value=None)
        self.real_sleep.start()
        self.addCleanup(self.real_sleep.stop)

    def test_preview_never_claims_buys_refreshes_or_challenges(self):
        session = ArenaSession(free=0)
        session.festival_finish = 1
        result = DF.arena_win5(session, dry=True)
        self.assertTrue(result["ok"])
        self.assertFalse({24812, 20207, 20206, 20203} & set(session.commands()))
        self.assertEqual(result["wins"], 0)

    def test_old_festival_claim_does_not_suppress_new_daily_arena(self):
        session = ArenaSession()
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_arena2().run(session.bot, {
                "params": {"arena": {"times": 1}}, "log": lambda _: None})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertIn(20203, session.commands())
        self.assertNotIn(24810, session.commands())
        self.assertNotIn(24812, session.commands())

    def test_acceptance_without_settlement_is_not_a_win_or_completion(self):
        session = ArenaSession(settlements=(None, 1))
        result = DF.arena_win5(session, target_wins=1, max_fights=2)
        self.assertFalse(result["ok"])
        self.assertEqual(result["wins"], 0)
        self.assertEqual(session.commands().count(20203), 1)

    def test_registered_target_is_not_repeated_by_outer_rounds(self):
        session = ArenaSession(settlements=(1, 1, 1))
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_arena2().run(session.bot, {
                "params": {"arena": {"times": 1, "max_buy": 0}}, "log": lambda _: None})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(20203), 1)

    def test_already_completed_daily_is_successful_idle_without_mutations(self):
        session = ArenaSession(daily_finish=2, daily_value=3)
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_arena2().run(session.bot, {"log": lambda _: None})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands(), [10400])

    def test_stop_before_start_sends_nothing(self):
        session = ArenaSession()
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_arena2().run(session.bot, {
                "stop": lambda: True, "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(session.commands(), [])

    def test_fast_alias_preserves_zero_budget_and_counts_battles_not_rewards(self):
        session = ArenaSession(free=0, tickets=1)
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_fest", session.bot, {
                "arena": {"times": 1, "max_buy": 0}})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertIn(10500, session.commands())
        self.assertNotIn(20207, session.commands())
        self.assertNotIn(24812, session.commands())

    def test_refresh_is_not_a_retryable_read(self):
        self.assertNotIn(20206, BM.RETRYABLE_QUERIES)

    def test_server_supplied_robot_with_empty_server_can_be_challenged(self):
        session = ArenaSession()
        original = session.send
        def send(command, values=None, **options):
            result = original(command, values, **options)
            if command == 20201:
                result["f_list"] = [{"rid": 1, "srv_id": "", "power": 14751, "name": "Robot"}]
            return result
        session.send = send
        result = DF.arena_win5(session, target_wins=1, max_fights=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["completed"], 1)
        challenge = next(values for cmd, values in session.calls if cmd == 20203)
        self.assertEqual(challenge["rid"], 1)
        self.assertEqual(challenge["srv_id"], "")

    def test_robot_support_does_not_accept_missing_server_or_zero_id(self):
        for identity in ({"rid": 0, "srv_id": ""}, {"rid": 1}, {"rid": True, "srv_id": ""}):
            session = ArenaSession()
            original = session.send
            def send(command, values=None, **options):
                result = original(command, values, **options)
                if command == 20201:
                    result["f_list"] = [{**identity, "power": 1}]
                return result
            session.send = send
            with self.subTest(identity=identity):
                result = DF.arena_win5(session, target_wins=1, max_fights=1)
                self.assertFalse(result["ok"])
                self.assertNotIn(20203, session.commands())

    def test_unknown_or_corrupt_challenge_stops_without_next_opponent(self):
        for reply in ({}, {"code": 0}, {"code": True}, {"code": 1, "_trailing": 1}):
            with self.subTest(reply=reply):
                session = ArenaSession(acknowledgement=reply, settlements=(None, 1))
                result = DF.arena_win5(session, target_wins=2)
                self.assertFalse(result["ok"])
                self.assertEqual(result["completed"], 0)
                self.assertEqual(session.commands().count(20203), 1)

    def test_missing_or_invalid_history_stops_before_challenge(self):
        for had in (None, True, -1, "1"):
            with self.subTest(had=had):
                session = ArenaSession(had=had)
                result = DF.arena_win5(session, target_wins=1)
                self.assertFalse(result["ok"])
                self.assertNotIn(20203, session.commands())

    def test_first_fight_skip_flag_comes_from_history_not_acceptance(self):
        for had, expected in ((0, 0), (1, 1)):
            with self.subTest(had=had):
                session = ArenaSession(had=had)
                result = DF.arena_win5(session, target_wins=1)
                self.assertTrue(result["ok"])
                payload = next(data for command, data in session.calls if command == 20203)
                self.assertEqual(payload["is_auto"], expected)

    def test_explicit_no_skip_is_preserved(self):
        session = ArenaSession(had=100)
        result = DF.arena_win5(session, target_wins=1, allow_skip=False)
        self.assertTrue(result["ok"])
        self.assertEqual(next(data["is_auto"] for command, data in session.calls
                              if command == 20203), 0)

    def test_losses_are_completed_battles_but_not_wins(self):
        session = ArenaSession(settlements=(0, 1))
        result = DF.arena_win5(session, target_fights=1)
        self.assertTrue(result["ok"])
        self.assertEqual(result["completed"], 1)
        self.assertEqual(result["wins"], 0)
        self.assertEqual(session.commands().count(20203), 1)

    def test_win_target_can_continue_after_a_confirmed_loss(self):
        session = ArenaSession(settlements=(0, 1))
        result = DF.arena_win5(session, target_wins=1, max_fights=2)
        self.assertTrue(result["ok"])
        self.assertEqual(result["completed"], 2)
        self.assertEqual(result["wins"], 1)

    def test_malformed_settlement_does_not_complete_or_start_another(self):
        for settlement in ({}, {"result": True}, {"result": 1, "_trailing": 1}):
            with self.subTest(settlement=settlement):
                session = ArenaSession(settlements=(settlement, 1))
                result = DF.arena_win5(session, target_wins=2)
                self.assertFalse(result["ok"])
                self.assertEqual(result["completed"], 0)
                self.assertEqual(session.commands().count(20203), 1)

    def test_no_tickets_and_zero_budget_never_probes_by_challenging(self):
        session = ArenaSession(free=0)
        result = DF.arena_win5(session, max_buy=0)
        self.assertTrue(result["ok"])
        self.assertTrue(result["idle"])
        self.assertNotIn(20207, session.commands())
        self.assertNotIn(20203, session.commands())

    def test_purchase_budget_is_global_and_verified(self):
        session = ArenaSession(free=0, settlements=(1, 1))
        result = DF.arena_win5(session, target_wins=2, max_buy=1)
        self.assertFalse(result["ok"])
        self.assertEqual(result["bought"], 1)
        self.assertEqual(result["completed"], 1)
        self.assertEqual(session.commands().count(20207), 1)
        self.assertEqual(session.commands().count(20203), 1)

    def test_unconfirmed_purchase_is_not_repeated_or_used(self):
        session = ArenaSession(free=0)
        original = session.send
        session.send = lambda cmd, *args, **kwargs: (
            {"code": 1} if cmd == 20207 else original(cmd, *args, **kwargs))
        result = DF.arena_win5(session, max_buy=2)
        self.assertFalse(result["ok"])
        self.assertEqual(result["bought"], 1)
        self.assertNotIn(20203, session.commands())

    def test_stop_after_opponent_query_prevents_challenge(self):
        session = ArenaSession()
        stopped = {"value": False}
        session.on_send = lambda cmd: stopped.update(value=cmd == 20201)
        result = DF.arena_win5(session, stop=lambda: stopped["value"])
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, session.commands())

    def test_stop_after_acceptance_never_waits_or_starts_another(self):
        session = ArenaSession(settlements=(1, 1))
        stopped = {"value": False}
        session.on_send = lambda cmd: stopped.update(value=cmd == 20203)
        result = DF.arena_win5(session, stop=lambda: stopped["value"])
        self.assertFalse(result["ok"])
        self.assertEqual(result["completed"], 0)
        self.assertEqual(session.commands().count(20203), 1)

    def test_daily_completion_after_loss_stops_and_is_independently_read(self):
        session = ArenaSession(settlements=(0, 1), daily_value=2)
        result = DF.arena_win5(session, daily_only=True)
        self.assertTrue(result["ok"])
        self.assertEqual(result["completed"], 1)
        self.assertEqual(result["wins"], 0)
        self.assertEqual(result["after"]["finish"], 1)
        self.assertEqual(session.commands().count(10400), 2)
        self.assertEqual(session.commands().count(20203), 1)

    def test_zero_targets_and_limits_are_not_replaced_with_defaults(self):
        for options in ({"times": 0}, {"max_fights": 0}, {"target_wins": 0}):
            with self.subTest(options=options):
                session = ArenaSession()
                with patch.object(TF, "make_r", return_value=session):
                    result = TR._mk_arena2().run(session.bot, {
                        "params": {"arena": options}, "log": lambda _: None})
                self.assertTrue(result.ok)
                self.assertNotIn(20203, session.commands())

    def test_requested_opponent_strategy_is_used(self):
        for strategy, rid in (("weakest", 42), ("highest", 43), ("first", 42)):
            with self.subTest(strategy=strategy):
                session = ArenaSession()
                result = DF.arena_win5(session, target_wins=1, pick=strategy)
                self.assertTrue(result["ok"])
                self.assertEqual(next(data["rid"] for command, data in session.calls
                                      if command == 20203), rid)

    def test_active_or_unknown_battle_preflight_never_challenges(self):
        for state in (1, True, None):
            with self.subTest(state=state):
                session = ArenaSession()
                session.in_combat = state
                result = DF.arena_win5(session, target_wins=1)
                self.assertFalse(result["ok"])
                self.assertNotIn(20203, session.commands())

    def test_missing_daily_snapshot_fails_closed(self):
        session = ArenaSession()
        original = session.send
        session.send = lambda command, *args, **kwargs: (
            {} if command == 10400 else original(command, *args, **kwargs))
        result = DF.arena_win5(session, target_wins=1)
        self.assertFalse(result["ok"])
        self.assertNotIn(20203, session.commands())

    def test_fast_alias_cancellation_reaches_same_executor(self):
        session = ArenaSession()
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_fest", session.bot, {},
                                      stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(session.commands(), [])

    def test_ticket_pages_use_base_id_and_unique_instance_quantities(self):
        session = ArenaSession(free=0)
        original = session.send

        def send(command, *args, **kwargs):
            if command != 10500:
                return original(command, *args, **kwargs)
            session.calls.append((command, {}))
            pages = [
                {"volume": 999, "open_times": 0,
                 "item_list": [{"id": 1, "base_id": 99, "quantity": 10}]},
                {"item_list": [{"id": 2, "base_id": 10103, "quantity": 1}]},
                {"item_list": [{"id": 2, "base_id": 10103, "quantity": 1}]},
            ]
            frames = [(10500 if index == 0 else 10504, page) for index, page in enumerate(pages)]
            session.cli.frames.extend(frames)
            from query_runtime import merge_bag_reply
            return merge_bag_reply(10500, frames)

        session.send = send
        result = DF.arena_win5(session, target_wins=1)
        self.assertTrue(result["ok"])
        self.assertEqual(result["completed"], 1)
        self.assertNotIn(20207, session.commands())

    def test_corrupt_or_conflicting_ticket_pages_never_buy_or_challenge(self):
        for pages in (
                [{"_trailing": 1, "item_list": []}],
                [{"item_list": [{"id": 1, "base_id": 10103, "quantity": True}]}],
                [{"item_list": [{"id": 1, "base_id": 10103, "quantity": 2}]},
                 {"item_list": [{"id": 1, "base_id": 10103, "quantity": 1}]}]):
            with self.subTest(pages=pages):
                session = ArenaSession(free=0)
                original = session.send

                def send(command, *args, **kwargs):
                    if command == 10500:
                        frames = [(10500, dict(volume=999, open_times=0, **pages[0]))]
                        frames.extend((10504, page) for page in pages[1:])
                        session.cli.frames.extend(frames)
                        from query_runtime import merge_bag_reply
                        return merge_bag_reply(10500, frames)
                    return original(command, *args, **kwargs)

                session.send = send
                result = DF.arena_win5(session, max_buy=1)
                self.assertFalse(result["ok"])
                self.assertNotIn(20207, session.commands())
                self.assertNotIn(20203, session.commands())

    def test_registered_challenge_consumes_actual_coalesced_codec_frames(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(remote.close)
        self.addCleanup(client.close)
        session = ArenaSession()
        session.cli = client
        session.bot.cli = client
        original = session.send

        def send(command, values=None, **options):
            if command != 20203:
                return original(command, values, **options)
            session.calls.append((command, values))
            return TF._ask(client, command, values, secs=0.05, quiet=0)

        session.send = send
        packets = []
        for command, values in (
                (20203, {"code": 1}), (20027, {"combat_type": 2}),
                (20002, {"combat_type": 2}), (20004, {"combat_type": 2}),
                (20210, {"result": 1})):
            body = codec.enc_fields(codec.recv[str(command)], values)
            packets.append(struct.pack(">IH", len(body) + 2, command) + body)
        remote.sendall(b"".join(packets))
        result = DF.arena_win5(session, target_wins=1)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["wins"], 1)
        self.assertEqual(result["completed"], 1)
        self.assertEqual([command for direction, command, _ in client.pkts
                          if direction == "TX"],
                         [1197, 20203, 20001, 20019, 20005])

    def test_confirmed_battles_prefer_new_opponents_and_refresh_once_if_exhausted(self):
        session = ArenaSession(settlements=(1, 1, 1))
        result = DF.arena_win5(session, target_wins=3)
        self.assertTrue(result["ok"])
        self.assertEqual([data["rid"] for command, data in session.calls if command == 20203],
                         [42, 43, 42])
        self.assertEqual(result["refreshed"], 1)
        self.assertEqual(session.commands().count(20206), 1)

    def test_unknown_refresh_stops_without_repeating_it_or_challenging(self):
        session = ArenaSession(settlements=(1, 1, 1))
        original = session.send
        attempts = []

        def send(command, *args, **kwargs):
            if command == 20206:
                attempts.append(command)
                return {}
            return original(command, *args, **kwargs)

        session.send = send
        result = DF.arena_win5(session, target_wins=3)
        self.assertFalse(result["ok"])
        self.assertEqual(result["completed"], 2)
        self.assertEqual(attempts, [20206])
        self.assertEqual(session.commands().count(20203), 2)

    def test_live_single_arena_guard_blocks_purchase_reward_exit_and_second_challenge(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("arena_audit_fixture", path)
        audit = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(audit)
        original = Mock()
        counts, blocked = Counter(), []
        sender = audit.arena_once_sender(original, counts, blocked)
        sender(None, 20203, b"fixture")
        for command in (20203, 20207, 24812, 20206, 20008, 20062, 13004, 65000):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                sender(None, command, b"fixture")
        self.assertEqual(counts[20203], 1)
        original.assert_called_once_with(None, 20203, b"fixture")
        self.assertEqual(len(blocked), 8)

    def test_single_arena_guard_counts_partial_send_as_used_not_retryable(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("arena_audit_partial_fixture", path)
        audit = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(audit)
        original = Mock(side_effect=OSError("fixture partial send"))
        counts = Counter()
        sender = audit.arena_once_sender(original, counts, [])
        with self.assertRaises(OSError):
            sender(None, 20203, b"fixture")
        with self.assertRaises(PermissionError):
            sender(None, 20203, b"fixture")
        self.assertEqual(original.call_count, 1)

    def test_new_runtime_is_in_both_packaging_manifests(self):
        import build_exe
        import build_release
        self.assertIn("arena_runtime", build_exe.HIDDEN)
        self.assertIn("arena_runtime.py", build_release.RUNTIME)

    def test_coverage_does_not_count_acceptance_or_foreign_settlement_as_arena_play(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_feature_coverage.py"
        spec = importlib.util.spec_from_file_location("arena_coverage_fixture", path)
        coverage = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(coverage)
        observation = {"commands": [{"direction": "TX", "command": 20203, "count": 1}]}
        self.assertFalse(coverage.has_action_evidence("arena", observation))
        observation["battleTrace"] = [
            {"direction": "RX", "command": 20006, "combat_type": 11, "result": 1}]
        self.assertFalse(coverage.has_action_evidence("arena", observation))
        observation["battleTrace"] = [
            {"direction": "RX", "command": 20006, "combat_type": 2, "result": 1}]
        self.assertTrue(coverage.has_action_evidence("arena", observation))


if __name__ == "__main__":
    unittest.main()
