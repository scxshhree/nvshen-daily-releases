"""Offline regressions. No real login, account import, or resource consumption."""

import json
import socket
import struct
import threading
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
import ast

import daily_runtime as DR
import daily_fixes as DF
import fast_runner as FR
import nvshen_bot as NB
import task_feature as TF
import task_runner as TR
from task_registry import Task, TaskResult


class RuntimeTests(unittest.TestCase):
    def setUp(self):
        del TF._TRANSPORT_ERRORS[:]
        del TF._ENCODE_ERRORS[:]
        del TF._LAST_FRAMES[:]

    def test_failed_result_is_not_hidden_by_idle(self):
        self.assertEqual(TaskResult(False, idle=True).status_text, "失败")

    def test_generic_task_does_not_hide_failed_mutations(self):
        task = TR._mk_simple("synthetic", "synthetic", "test", 14100,
                             lambda d: [(14101, {}, "claim")], "test")
        with patch.object(TR, "state", return_value={"status": 0}), \
                patch.object(TR, "ask", return_value={"code": 0, "msg": "denied"}), \
                patch.object(TR.time, "sleep"):
            result = task.run(SimpleNamespace(cli=object()), {"log": lambda s: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(result.status_text, "失败")

    def test_generic_task_does_not_run_planner_on_invalid_probe(self):
        planned = []
        task = TR._mk_simple("synthetic", "synthetic", "test", 14100,
                             lambda d: planned.append(True) or [], "test")
        with patch.object(TR, "state", return_value={"_dec_err": "truncated"}):
            result = task.run(SimpleNamespace(cli=object()), {})
        self.assertFalse(result.ok)
        self.assertEqual(planned, [])

    def test_generic_task_keeps_partial_failures_and_completed_actions(self):
        task = TR._mk_simple("synthetic", "synthetic", "test", 14100,
                             lambda d: [(14101, {}, "first"), (14101, {}, "second")],
                             "test")
        with patch.object(TR, "state", return_value={"status": 0}), \
                patch.object(TR, "ask", side_effect=[{"code": 1}, None]), \
                patch.object(TR.time, "sleep"):
            result = task.run(SimpleNamespace(cli=object()), {"log": lambda s: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(len(result.replies), 2)

    def test_generic_task_already_claimed_is_idle_not_a_new_action(self):
        task = TR._mk_simple("synthetic", "synthetic", "test", 14100,
                             lambda d: [(14101, {}, "claim")], "test")
        with patch.object(TR, "state", return_value={"status": 0}), \
                patch.object(TR, "ask", return_value={"code": 0, "msg": "已領取"}), \
                patch.object(TR.time, "sleep"):
            result = task.run(SimpleNamespace(cli=object()), {"log": lambda s: None})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)

    def test_decode_error_is_not_a_generic_success_verdict(self):
        self.assertNotEqual(TR.verdict_of({"_dec_err": "truncated"}), "OK")

    def test_generic_task_cancel_keeps_unexecuted_actions_unsent(self):
        task = TR._mk_simple("synthetic", "synthetic", "test", 14100,
                             lambda d: [(14101, {}, "claim")], "test")
        with patch.object(TR, "state", return_value={"status": 0}), \
                patch.object(TR, "ask") as ask:
            result = task.run(SimpleNamespace(cli=object()), {"stop": lambda: True})
        self.assertFalse(result.ok)
        ask.assert_not_called()

    def test_runner_single_reply_stops_on_typed_reply_not_notice(self):
        class Client:
            def send(self, *args):
                pass

            def pump(self, **options):
                self.options = options
                return [(12741, {"msg": "notice"}), (14100, {"status": 1})]

        client = Client()
        self.assertEqual(TR.ask(client, 14100), {"status": 1})
        self.assertTrue(client.options["until"](14100))
        self.assertFalse(client.options["until"](12741))

    def test_runner_multi_reply_keeps_collection_window(self):
        class Client:
            def send(self, *args):
                pass

            def pump(self, **options):
                self.options = options
                return [(11000, {"partners": [1]}), (11000, {"partners": [2]})]

        client = Client()
        self.assertEqual(TR.ask(client, 11000), {"partners": [2]})
        self.assertNotIn("until", client.options)

    def test_runner_refuses_to_execute_when_reconnect_failed(self):
        runner = TR.Runner(object(), params={}, log=lambda s: None)
        ran = []
        task = Task("test", "test", "test",
                    lambda *a: ran.append(True))
        with patch.object(runner, "ensure_alive", return_value=False):
            result = runner.run_task(task)
        self.assertFalse(result.ok)
        self.assertEqual(ran, [])
        self.assertFalse(runner.stop_flag)

    def test_diagnostics_and_frames_are_worker_local(self):
        barrier = threading.Barrier(2)
        results = {}

        def worker(key):
            TF._TRANSPORT_ERRORS.append((key, "failure"))
            TF._LAST_FRAMES.append((key, {}))
            barrier.wait()
            results[key] = (list(TF._TRANSPORT_ERRORS), TF.last_frames())
            if key == 1:
                del TF._TRANSPORT_ERRORS[:]
            barrier.wait()
            results[(key, "after")] = list(TF._TRANSPORT_ERRORS)

        threads = [threading.Thread(target=worker, args=(i,)) for i in (1, 2)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(2)
            self.assertFalse(thread.is_alive())
        self.assertEqual(results[1], ([(1, "failure")], [(1, {})]))
        self.assertEqual(results[2], ([(2, "failure")], [(2, {})]))
        self.assertEqual(results[(2, "after")], [(2, "failure")])
        self.assertTrue(TF.transport_ok())

    def test_pump_decodes_buffered_coalesced_frames_without_new_network_data(self):
        class Codec:
            def decode(self, cmd, body):
                return {"value": body[0]}

        client = NB.GameClient(Codec(), "unused", 0)
        a, b = socket.socketpair()
        client.sock = a
        try:
            client.rx.extend(struct.pack(">IHB", 3, 14100, 1)
                             + struct.pack(">IHB", 3, 10302, 2))
            replies = client.pump(seconds=0.1, until=lambda c: c == 14100)
            self.assertEqual([c for c, _ in replies], [14100, 10302])
            self.assertEqual(len(client.frames), 2)
            self.assertEqual(client.rx, bytearray())
        finally:
            client.close()
            b.close()

    def test_single_reply_finishes_without_extra_quiet_window(self):
        class Client:
            def send(self, cmd, vals):
                pass

            def pump(self, **options):
                self.options = options
                return [(12741, {"msg": "獲得獎勵"}), (10406, {"flag": 1, "id": 90000})]

        client = Client()
        start = time.monotonic()
        reply = TF._ask(client, 10406, {"id": 90000}, secs=1)
        self.assertLess(time.monotonic() - start, 0.3)
        self.assertEqual(reply["flag"], 1)
        self.assertFalse(client.options["until"](12741))
        self.assertTrue(client.options["until"](10406))
        self.assertEqual([cmd for cmd, _ in TF.last_frames()], [12741, 10406])

    def test_send_does_not_consume_signature_on_encoding_failure(self):
        class Codec:
            def body(self, *args):
                raise ValueError("bad input")

        client = NB.GameClient(Codec(), "unused", 0)
        with self.assertRaises(ValueError):
            client.send(14100, {})
        self.assertEqual(client.idx, 0)

    def test_signature_and_command_stay_paired_with_concurrent_senders(self):
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)

        class Socket:
            def __init__(self):
                self.packets = []

            def sendall(self, packet):
                self.packets.append(packet)
                time.sleep(0.001)

        client = NB.GameClient(codec, "unused", 0)
        client.sock = Socket()
        workers = [threading.Thread(target=client.send, args=(14100, {}))
                   for _ in range(16)]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join(2)
            self.assertFalse(worker.is_alive())
        packets = client.sock.packets
        self.assertEqual(len(packets), 32)
        for i in range(16):
            self.assertEqual(struct.unpack_from(">H", packets[2*i], 4)[0], 1197)
            self.assertEqual(struct.unpack_from(">H", packets[2*i+1], 4)[0], 14100)
            sign, _ = codec.dec_fields(schema["send"]["1197"], packets[2*i][6:])
            self.assertEqual(sign["idx"], i + 1)

    def test_real_codec_selfcheck_still_available(self):
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        self.assertEqual(codec.decode(10406, codec.enc_fields(
            schema["recv"]["10406"],
            {"flag": 1, "msg": "", "id": 90000}))["id"], 90000)


class SpecificationTests(unittest.TestCase):
    def run_spec(self, steps, replies, stop=None):
        spec = {"key": "synthetic", "steps": steps}
        with patch.object(TF, "_ask", side_effect=replies), \
                patch.object(TF.time, "sleep"):
            return TF.run_spec(SimpleNamespace(cli=object()), {
                "log": lambda s: None, "stop": stop or (lambda: False)}, spec)

    def test_missing_reply_is_not_idle_success(self):
        result = self.run_spec([{"cmd": 13018}], [None])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertFalse(result.idle)

    def test_rejected_operation_is_not_idle_success(self):
        result = self.run_spec([{"cmd": 13018}], [{"code": 0, "msg": "denied"}])
        self.assertFalse(result.ok)

    def test_corrupt_query_does_not_count_as_action(self):
        result = self.run_spec([{"cmd": 13017, "read_only": True}],
                               [{"_dec_err": "truncated"}])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_successful_query_is_not_reported_as_completed_action(self):
        result = self.run_spec([{"cmd": 13017, "read_only": True}],
                               [{"hook_time": 0}])
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertTrue(result.idle)

    def test_partial_failure_remains_failure_with_actual_action_count(self):
        result = self.run_spec([{"cmd": 13018}, {"cmd": 14101}],
                               [{"code": 1}, None])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_explicit_zero_repeat_does_not_send_once(self):
        result = self.run_spec([{"cmd": 13018, "repeat": 0}], [])
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)

    def test_condition_error_does_not_default_to_mutation(self):
        def condition(ctx):
            raise ValueError("synthetic")
        result = self.run_spec([{"cmd": 13018, "skip_if": condition}], [])
        self.assertFalse(result.ok)

    def test_cancel_does_not_send_a_step(self):
        result = self.run_spec([{"cmd": 13018}], [], stop=lambda: True)
        self.assertFalse(result.ok)


class DailyTests(unittest.TestCase):
    def test_legacy_submission_alias_keeps_unconfirmed_state_failed(self):
        session = self.fixture(missing_reply=True)
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_dailytask().run(object(), {"log": lambda s: None})
        self.assertFalse(result.ok)
        self.assertNotIn(20301, [cmd for cmd, _ in session.calls])

    def test_legacy_chest_alias_does_not_submit_or_wait_for_asset_push(self):
        session = self.fixture()
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_actbox().run(object(), {"log": lambda s: None})
        self.assertTrue(result.ok)
        self.assertNotIn(10406, [cmd for cmd, _ in session.calls])
        self.assertNotIn(10300, [cmd for cmd, _ in session.calls])

    def test_default_daily_flow_keeps_guild_race_manual(self):
        self.assertNotIn("guildrace", DR.DAILY_FLOW)
        self.assertIn("guildboss", DR.DAILY_FLOW)

    def fixture(self, missing_reply=False):
        class Session:
            def __init__(self):
                self.calls = []
                self.finish = {90000: 1, 90001: 1, 90007: 0}
                self.boxes = []

            def send(self, cmd, args=None, **kwargs):
                args = args or {}
                self.calls.append((cmd, args))
                if cmd == 10400:
                    return {"quest_list": [
                        {"id": qid, "finish": finish, "progress": [{"value": 4, "target_val": 5}]}
                        for qid, finish in self.finish.items()]}
                if cmd == 10406:
                    if missing_reply:
                        return None
                    self.finish[args["id"]] = 2
                    return {"flag": 1, "id": args["id"]}
                if cmd == 20300:
                    return {"activity_box": [{"activity": x} for x in self.boxes]}
                if cmd == 20301:
                    tier = args["activity"]
                    if tier == 25:
                        self.boxes.append(tier)
                        return {"code": 1, "activity": tier}
                    return {"code": 0, "activity": tier, "msg": "活躍度不足"}
                raise AssertionError(f"unexpected command {cmd}")
        return Session()

    def test_finalize_uses_server_state_and_only_real_chest_tiers(self):
        session = self.fixture()
        outcome = DR.finish_daily(session)
        self.assertTrue(outcome["result"].ok)
        self.assertEqual(outcome["chests"], [25])
        self.assertEqual([q["id"] for q in outcome["pending"]], [90007])
        self.assertEqual([a["activity"] for c, a in session.calls if c == 20301], [25, 50, 75, 100])
        self.assertFalse(any(c == 10300 for c, _ in session.calls))

    def test_unconfirmed_submissions_are_not_replayed_or_reported_done(self):
        session = self.fixture(missing_reply=True)
        outcome = DR.finish_daily(session)
        self.assertFalse(outcome["result"].ok)
        self.assertEqual(len([1 for c, _ in session.calls if c == 10406]), 2)
        self.assertEqual(len(outcome["errors"]), 2)

    def test_stop_does_not_send_mutations(self):
        session = self.fixture()
        outcome = DR.finish_daily(session, stop=lambda: True)
        self.assertTrue(outcome["cancelled"])
        self.assertFalse(any(c in (10406, 20301) for c, _ in session.calls))

    def test_missing_daily_data_is_not_success(self):
        class Session:
            def send(self, *args, **kwargs):
                return {}
        with self.assertRaises(RuntimeError):
            DR.finish_daily(Session())


class BatchTests(unittest.TestCase):
    def run_batch(self, result, keys=("test",), stop=None):
        cli = SimpleNamespace(sock=object())
        role = {"srv_id": "ns_414", "name": "Synthetic", "rid": 1}
        bot = SimpleNamespace(cli=cli, close=lambda: None)
        login = SimpleNamespace(fetch_roles=lambda srv: [role],
                                connect=lambda role: bot)
        task = Task("test", "test", "test", lambda *a: result)
        with patch("offline_login3.OfflineLogin", return_value=login), \
                patch.object(TR, "build_tasks", return_value={"test": task}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True), \
                patch.object(FR, "pre_claim_idle", return_value={"ok": True}):
            return FR.run_account("synthetic", "not-a-real-password", "gjx",
                                  "ns_414", list(keys), params={},
                                  stop_evt=stop)

    def test_failed_task_prevents_batch_success(self):
        report = self.run_batch(TaskResult(False, 0, "no reply"))
        self.assertFalse(report["ok"])
        self.assertIn("test", report["err"])
        self.assertFalse(report["task_results"][0]["ok"])

    def test_unknown_task_prevents_batch_success(self):
        report = self.run_batch(TaskResult(True, 1), keys=("missing",))
        self.assertFalse(report["ok"])
        self.assertEqual(report["task_results"][0]["detail"], "无此任务")

    def test_confirmed_idle_is_success_not_an_action(self):
        report = self.run_batch(TaskResult(True, 0, "already claimed", idle=True))
        self.assertTrue(report["ok"])
        self.assertEqual(report["task_results"][0]["done"], 0)
        self.assertGreaterEqual(report["task_results"][0]["seconds"], 0)

    def test_empty_batch_does_not_create_zero_worker_pool(self):
        self.assertEqual(FR.run_all([], [], log=lambda s: None)["ok_n"], 0)


class ResourceGuardTests(unittest.TestCase):
    def test_holiday_does_not_invent_free_quick_combat_uses(self):
        from test_quick_battle_runtime import QuickGame
        game = QuickGame()
        game.state.update(is_holiday=1, fast_combat_p_num=2, fast_combat_w_num=3)
        report = DF.fast_combat(game, max_buy_gold=99999)
        self.assertTrue(report["ok"])
        self.assertTrue(report["idle"])
        self.assertEqual(report["done"], 0)
        self.assertEqual([c for c, _ in game.calls], [13006, 10500])

    def test_tower_zero_purchase_budget_is_preserved(self):
        from test_tower_runtime import TowerGame, TowerRegressionTests
        fixture = TowerRegressionTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        game = TowerGame(count=0)
        report = DF.tower_sweep(game, max_buy=0)
        self.assertTrue(report["idle"])
        self.assertEqual(report["bought"], 0)
        self.assertNotIn(11321, [cmd for cmd, _ in game.calls])

    def test_tower_does_not_buy_a_second_daily_purchase(self):
        from test_tower_runtime import TowerGame, TowerRegressionTests
        fixture = TowerRegressionTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        game = TowerGame(count=0, bought=1)
        report = DF.tower_sweep(game, max_buy=1)
        self.assertTrue(report["idle"])
        self.assertEqual(report["bought"], 0)
        self.assertFalse({11321, 11324} & {cmd for cmd, _ in game.calls})

    def test_friend_limit_refusal_is_not_counted_as_success(self):
        class Session:
            def send(self, cmd, args=None, **kwargs):
                if cmd == 13300:
                    return {"present_count": 1, "draw_count": 0,
                            "friend_list": [{"rid": 1, "srv_id": "ns_414",
                                             "is_present": 0, "is_draw": 0}]}
                if cmd == 13317:
                    return {"code": 0, "msg": "今天贈送友情點已達到上限", "list": []}
                raise AssertionError(f"unexpected command {cmd}")
        with patch.object(TF, "make_r", return_value=Session()), \
                patch.object(TF.time, "sleep", return_value=None):
            result = TF.mk_friendenergy().run(None, {
                "params": {"friendenergy": {"agree": False}}, "log": lambda s: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)


class BattleTests(unittest.TestCase):
    def timed_client(self, commands):
        clock = {"now": 0.0}

        class Client:
            sock = object()

            def __init__(self):
                self.frames = []

            def send(self, *args, **kwargs):
                pass

            def pump(self, **kwargs):
                clock["now"] += 10
                cmd = commands.pop(0) if commands else 1199
                self.frames.append((cmd, {"combat_type": 11, "result": 1}))

        return Client(), clock

    def test_long_battle_can_continue_while_real_progress_arrives(self):
        client, clock = self.timed_client([20002, 20004, 20002, 20004, 20006])
        with patch.object(DR.time, "monotonic", side_effect=lambda: clock["now"]):
            result = DR.wait_battle(client, 0, timeout=90, idle_timeout=20,
                                    combat_type=11)
        self.assertIsNotNone(result)
        self.assertGreater(clock["now"], 30)

    def test_heartbeats_do_not_extend_battle_idle_deadline(self):
        client, clock = self.timed_client([])
        with patch.object(DR.time, "monotonic", side_effect=lambda: clock["now"]):
            result = DR.wait_battle(client, 0, timeout=180, idle_timeout=20,
                                    combat_type=11)
        self.assertIsNone(result)
        self.assertLessEqual(clock["now"], 20)

    def test_progress_does_not_remove_overall_battle_deadline(self):
        client, clock = self.timed_client([20002] * 20)
        with patch.object(DR.time, "monotonic", side_effect=lambda: clock["now"]):
            result = DR.wait_battle(client, 0, timeout=30, idle_timeout=20,
                                    combat_type=11)
        self.assertIsNone(result)
        self.assertEqual(clock["now"], 30)

    def test_legacy_battle_path_uses_shared_acknowledgements(self):
        import battle_modes as BM

        class Client:
            def __init__(self):
                self.commands = []
                self.frames = []
                self.sock = None

            def send(self, cmd, args):
                self.commands.append(cmd)

            def pump(self, **kwargs):
                return []

        client = Client()
        client.frames = [(cmd, {"combat_type": 11})
                         for cmd in (20027, 20002, 20004, 20020, 20013)] + [
                             (20006, {"combat_type": 11, "result": 1})]
        client.last_request = (23901, 0)
        bot = BM.Bot(None, {}, log=lambda s: None)
        bot.cli = client
        self.assertEqual(bot.fight({20006}, deadline=1)["result"], 1)
        self.assertEqual(client.commands, [20001, 20019, 20005, 20001, 20028])
        self.assertIs(BM.ACK, DR.BATTLE_ACKS)

    def test_legacy_close_does_not_exit_and_forfeit_battle(self):
        import battle_modes as BM
        closed = []
        bot = BM.Bot(None, {})
        bot.cli = SimpleNamespace(close=lambda: closed.append(True))
        bot.close()
        self.assertEqual(closed, [True])

    def test_legacy_timeout_does_not_probe_or_exit_an_unrelated_battle(self):
        import battle_modes as BM
        clock = iter(range(0, 200, 10))
        commands = []
        bot = BM.Bot(None, {}, log=lambda s: None)
        bot.cli = SimpleNamespace(
            pump=lambda **k: [(20000, {"combat_type": 9})],
            send=lambda cmd, *a: commands.append(cmd))
        bot.ask = lambda *a, **k: self.fail("timeout must not probe type 11")
        with patch.object(BM.time, "time", side_effect=lambda: next(clock)):
            self.assertIsNone(bot.fight({20006}, deadline=60))
        self.assertEqual(commands, [])

    def test_ack_playback_and_require_settlement_without_skipping(self):
        class Client:
            sock = object()

            def __init__(self):
                self.frames = [(20000, {}), (20027, {}), (20002, {}), (20004, {}),
                               (20006, {"result": 1, "combat_type": 28})]
                self.commands = []

            def send(self, cmd, values, **kwargs):
                self.commands.append(cmd)

        client = Client()
        settlement = DR.wait_battle(client, 0, timeout=1)
        self.assertEqual(settlement["result"], 1)
        self.assertEqual(client.commands, [20001, 20019, 20005])
        self.assertNotIn(20062, client.commands)

    def test_next_wave_waits_for_ready_instead_of_skill_ack(self):
        class Client:
            sock = None
            frames = [(20020, {"combat_type": 11}),
                      (20006, {"result": 1, "combat_type": 11})]

            def __init__(self):
                self.commands = []

            def send(self, cmd, values, **kwargs):
                self.commands.append(cmd)

        client = Client()
        self.assertIsNotNone(DR.wait_battle(client, 0, combat_type=11))
        self.assertEqual(client.commands, [20001])

    def test_existing_battle_uses_reconnection_ready_ack(self):
        class Client:
            sock = None
            frames = [(20013, {"combat_type": 11}),
                      (20006, {"result": 1, "combat_type": 11})]

            def __init__(self):
                self.commands = []

            def send(self, cmd, values, **kwargs):
                self.commands.append(cmd)

        client = Client()
        self.assertIsNotNone(DR.wait_battle(client, 0, combat_type=11))
        self.assertEqual(client.commands, [20028])

    def test_map_announcement_does_not_prematurely_acknowledge_ready(self):
        class Client:
            sock = None
            frames = [(20000, {"combat_type": 11}),
                      (20006, {"result": 1, "combat_type": 11})]

            def send(self, *args, **kwargs):
                raise AssertionError("map announcement is not ready")

        self.assertIsNotNone(DR.wait_battle(Client(), 0, combat_type=11))

    def test_cancel_does_not_abandon_or_acknowledge_battle(self):
        class Client:
            frames = [(20027, {"combat_type": 11})]

            def send(self, *args, **kwargs):
                raise AssertionError("cancel must not send battle commands")

        self.assertIsNone(DR.wait_battle(Client(), 0, stop=lambda: True))

    def test_real_codec_battle_handshake_and_next_wave_over_socket(self):
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        client = NB.GameClient(codec, "loopback", 0)
        a, b = socket.socketpair()
        client.sock = a
        b.settimeout(2)
        commands, errors = [], []

        def receive_exact(length):
            data = b""
            while len(data) < length:
                part = b.recv(length - len(data))
                if not part:
                    raise EOFError("client closed before acknowledgement")
                data += part
            return data

        def server():
            try:
                sequence = [(20000, None), (20027, 20001), (20002, 20019),
                            (20004, 20005), (20020, 20001), (20002, 20019),
                            (20004, 20005), (20006, None)]
                for command, expected in sequence:
                    body = codec.enc_fields(schema["recv"][str(command)],
                                            {"combat_type": 11, "result": 1})
                    b.sendall(struct.pack(">IH", len(body) + 2, command) + body)
                    if expected is not None:
                        size = struct.unpack(">I", receive_exact(4))[0]
                        packet = receive_exact(size)
                        actual = struct.unpack_from(">H", packet)[0]
                        commands.append(actual)
                        if actual != expected:
                            raise AssertionError((command, expected, actual))
            except BaseException as error:
                errors.append(error)
            finally:
                b.close()

        thread = threading.Thread(target=server)
        thread.start()
        try:
            result = DR.wait_battle(client, 0, timeout=3, combat_type=11)
            self.assertIsNotNone(result)
            self.assertEqual(result["result"], 1)
        finally:
            client.close()
            thread.join(3)
        self.assertFalse(thread.is_alive())
        self.assertEqual(errors, [])
        self.assertEqual(commands, [20001, 20019, 20005, 20001, 20019, 20005])

    def test_settlement_from_previous_battle_is_not_reused(self):
        class Client:
            sock = None
            frames = [(20006, {"result": 1})]

        self.assertIsNone(DR.wait_battle(Client(), 1, timeout=1))

    def test_corrupted_settlement_is_not_confirmed(self):
        class Client:
            sock = None
            frames = [(20006, {"_dec_err": "truncated"})]
        self.assertIsNone(DR.wait_battle(Client(), 0, timeout=1))

    def test_settlement_for_a_different_battle_type_is_not_reused(self):
        class Client:
            sock = None
            frames = [(20006, {"result": 1, "combat_type": 11})]
        self.assertIsNone(DR.wait_battle(Client(), 0, timeout=1, combat_type=9))


class FundTests(unittest.TestCase):
    def run_fund(self, initial, unknown_reply=False, no_state_change=False, dry=False):
        import task_feature as TF
        from test_fund_rewards import FundSession
        session = FundSession(initial)
        session.update = not no_state_change
        if unknown_reply:
            session.override = lambda cmd, vals, reply: None if cmd == 24702 else reply
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_fund().run(session.bot, {
                "log": lambda s: None, "params": {"fund": {"dry_run": dry}}})
        return result, session.calls

    def test_only_claimable_funds_are_mutated_and_rechecked(self):
        result, calls = self.run_fund({101: 1, 102: 0, 103: 2, 104: 3})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual([args for cmd, args in calls if cmd == 24702], [{"id": 101}])
        self.assertEqual(sum(cmd == 24701 and args["id"] == 101
                             for cmd, args in calls), 2)

    def test_queries_are_not_completed_fund_claims(self):
        result, calls = self.run_fund({101: 0, 102: 2})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertTrue(result.idle)
        self.assertNotIn(24702, [cmd for cmd, _ in calls])

    def test_unknown_claim_response_is_not_replayed(self):
        result, calls = self.run_fund({101: 1}, unknown_reply=True)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(sum(cmd == 24702 for cmd, _ in calls), 1)

    def test_accepted_claim_requires_independent_state_confirmation(self):
        result, calls = self.run_fund({101: 1}, no_state_change=True)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(sum(cmd == 24702 for cmd, _ in calls), 1)

    def test_dry_run_never_claims(self):
        result, calls = self.run_fund({101: 1}, dry=True)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertNotIn(24702, [cmd for cmd, _ in calls])

    def test_corrupted_list_is_not_idle_success(self):
        import task_feature as TF
        from test_fund_rewards import FundSession
        session = FundSession()
        session.override = lambda *args: {"_dec_err": "truncated"}
        with patch.object(TF, "make_r", return_value=session):
            result = TR._mk_fund().run(session.bot, {})
        self.assertFalse(result.ok)


class RecruitTests(unittest.TestCase):
    def session(self, unknown=False):
        class Session:
            calls = None

            def __init__(self):
                self.calls = []

            def send(self, cmd, args=None, **kwargs):
                self.calls.append((cmd, args))
                if cmd == 23200:
                    return {"recruit_list": [
                        {"group_id": gid, "draw_list": [
                            {"times": 1, "kv_list": [{"key": 4, "val": 1}]}]}
                        for gid in (100, 300)]}
                if unknown:
                    return None
                return {"group_id": args["group_id"], "times": 1,
                        "partner_bids": [{"partner_bid": 10101}]}
        return Session()

    def run_recruit(self, session):
        with patch.object(TF, "make_r", return_value=session), \
                patch("draw_guard.ensure_slots", return_value={"ok": True}):
            return TR._mk_recruit().run(SimpleNamespace(cli=object()), {
                "params": {"recruit": {"high_times": 1, "normal_times": 2}},
                "log": lambda s: None})

    def test_free_high_and_normal_draws_precede_one_normal_coupon(self):
        session = self.session()
        result = self.run_recruit(session)
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 3)
        draws = [(args["group_id"], args["recruit_type"])
                 for cmd, args in session.calls if cmd == 23201]
        self.assertEqual(draws, [(300, 1), (100, 1), (100, 4)])

    def test_unknown_draw_is_not_replayed_as_a_different_type(self):
        session = self.session(unknown=True)
        result = self.run_recruit(session)
        self.assertFalse(result.ok)
        self.assertEqual(len([c for c, _ in session.calls if c == 23201]), 1)


class EndlessSafetyTests(unittest.TestCase):
    def test_battle_speed_respects_config_unlocks_and_requested_limit(self):
        import battle_info
        import endless_trail2 as ET
        rows = {
            str(speed): {"speed": str(speed), "limit_lev": str(level),
                         "limit_vip_lev": str(vip)}
            for speed, level, vip in ((1, 1, 0), (2, 1, 0), (3, 50, 99))}
        with patch.object(battle_info, "combat_speed", return_value=rows):
            self.assertEqual(ET.unlocked_battle_speed({"lev": 49}), 2)
            self.assertEqual(ET.unlocked_battle_speed({"lev": 50}), 3)
            self.assertEqual(ET.unlocked_battle_speed({"vip_lev": 99}), 3)
            self.assertEqual(ET.unlocked_battle_speed({"lev": 100}, 1), 1)

    def test_missing_speed_config_does_not_assume_speed_unlocked(self):
        import battle_info
        import endless_trail2 as ET
        with patch.object(battle_info, "combat_speed", return_value={}):
            self.assertEqual(ET.unlocked_battle_speed({"lev": 100}), 1)

    def test_dry_resume_never_sends_or_waits_for_battle(self):
        import endless_trail2 as ET
        session = SimpleNamespace(send=lambda *a, **k: self.fail("unexpected query"))
        with patch.object(ET, "wait_endless_battle") as wait:
            result = ET.run_endless(session, resume_only=True, dry=True)
        self.assertEqual(result["fights"], 0)
        self.assertTrue(result["results"][0]["dry"])
        wait.assert_not_called()

    def playback(self, frames, **options):
        import endless_trail2 as ET

        class Client:
            sock = None

            def __init__(self):
                self.frames = frames
                self.commands = []

            def send(self, cmd, args, **kwargs):
                self.commands.append((cmd, args))

        client = Client()
        result = ET.wait_endless_battle(client, 0, **options)
        return client.commands, result

    def test_speed_request_is_once_after_round_start_and_not_retried_on_rejection(self):
        commands, result = self.playback([
            (20027, {"combat_type": 11}),
            (20002, {"combat_type": 11}),
            (20022, {"code": 0}),
            (20004, {"combat_type": 11}),
            (20002, {"combat_type": 11}),
            (20006, {"combat_type": 11, "result": 1})], battle_speed=3)
        self.assertIsNotNone(result)
        self.assertEqual([cmd for cmd, _ in commands],
                         [20001, 20022, 20019, 20005, 20019])
        self.assertEqual([args for cmd, args in commands if cmd == 20022],
                         [{"speed": 3}])

    def test_playback_selects_later_buff_rounds_once_each(self):
        choice = lambda n: (23910, {"round": n, "is_select": 1,
                                    "list": [{"buff_id": 301}, {"buff_id": 202}]})
        commands, result = self.playback([
            choice(397), choice(397), (23911, {"code": 1}), choice(397),
            (20013, {"combat_type": 11}), choice(402), (23911, {"code": 1}),
            (20006, {"combat_type": 11, "result": 1})])
        self.assertIsNotNone(result)
        self.assertEqual(commands, [(23911, {"buff_id": 301}), (20028, {}),
                                    (23911, {"buff_id": 301})])
        self.assertNotIn(20008, [cmd for cmd, _ in commands])

    def test_playback_does_not_change_buff_after_rejection(self):
        commands, result = self.playback([
            (23910, {"round": 397, "is_select": 1, "list": [{"buff_id": 301}]}),
            (23911, {"code": 0}),
            (23910, {"round": 402, "is_select": 1, "list": [{"buff_id": 202}]}),
            (20006, {"combat_type": 11, "result": 1})])
        self.assertIsNone(result)
        self.assertEqual(commands, [(23911, {"buff_id": 301})])

    def test_next_buff_is_not_sent_before_previous_choice_confirmation(self):
        commands, result = self.playback([
            (23910, {"round": 397, "is_select": 1, "list": [{"buff_id": 301}]}),
            (23910, {"round": 402, "is_select": 1, "list": [{"buff_id": 202}]}),
            (20006, {"combat_type": 11, "result": 1})])
        self.assertIsNone(result)
        self.assertEqual(commands, [(23911, {"buff_id": 301})])

    def test_resume_only_does_not_start_or_exit_an_encounter(self):
        import endless_trail2 as ET

        class Session:
            cli = SimpleNamespace(frames=[])

            def __init__(self):
                self.calls = []

            def send(self, cmd, args, **kwargs):
                self.calls.append((cmd, args))
                return {"combat_type": 11, "type": 1}

        session = Session()
        with patch.object(ET, "endless_fight") as challenge, \
                patch.object(DR, "wait_battle",
                             return_value={"combat_type": 11, "result": 1}) as wait, \
                patch.object(ET.time, "sleep"):
            result = ET.run_endless(session, resume_only=True)
        self.assertEqual(result["fights"], 1)
        self.assertEqual(session.calls, [(20060, {"combat_type": 11})])
        challenge.assert_not_called()
        wait.assert_called_once()

    def test_resume_only_with_idle_state_does_not_start_an_encounter(self):
        import endless_trail2 as ET
        session = SimpleNamespace(cli=SimpleNamespace(frames=[]),
                                  send=lambda *a, **k: {"combat_type": 11, "type": 0})
        with patch.object(ET, "endless_fight") as challenge, \
                patch.object(DR, "wait_battle") as wait:
            result = ET.run_endless(session, resume_only=True)
        self.assertEqual(result["fights"], 0)
        challenge.assert_not_called()
        wait.assert_not_called()

    def run_challenge(self, reply=None, unknown_buff=False, corrupt_buff=False):
        import endless_trail2 as ET
        import probe_dispatch as PD

        class Client:
            def __init__(self):
                self.challenges = []
                self.values = []

            def send(self, cmd, values):
                self.challenges.append(cmd)
                self.values.append(values)

            def pump(self, **kwargs):
                if reply is None:
                    raise OSError("synthetic unknown result")
                return [(23901, reply)]

        class Session:
            _bot = SimpleNamespace(role={"rid": 1, "srv_id": "synthetic"})

            def __init__(self):
                self.cli = Client()
                self.calls = []

            def send(self, cmd, args, **kwargs):
                self.calls.append(cmd)
                if cmd == 11211:
                    return {"type": 36, "formation_type": 5, "hallows_id": 77,
                            "pos_info": [{"pos": 3, "id": 2}]}
                if cmd == 23910:
                    return {"round": 1, "is_select": 1,
                            "list": [{"buff_id": 301}, {"buff_id": 202}]}
                if cmd == 23911 and unknown_buff:
                    return None
                if cmd == 23911 and corrupt_buff:
                    return {"code": 1, "_dec_err": "synthetic truncation"}
                raise AssertionError(cmd)

        session = Session()
        with patch.object(ET, "ask", return_value={"select_type": 3}), \
                patch.object(ET, "load_camps", return_value={101: 3}), \
                patch.object(PD.Dispatch, "__init__", return_value=None), \
                patch.object(PD.Dispatch, "partners", return_value={
                    2: {"partner_id": 2, "bid": 101, "power": 100}}), \
                patch.object(ET.time, "sleep"):
            result = ET.endless_fight(session)
        return session, result

    def test_unknown_challenge_is_not_replayed_as_another_type(self):
        session, result = self.run_challenge()
        self.assertFalse(result["ok"])
        self.assertTrue(result["unconfirmed"])
        self.assertEqual(session.cli.challenges, [23901])

    def test_corrupt_challenge_success_code_is_not_accepted_or_replayed(self):
        session, result = self.run_challenge(
            {"code": 1, "_dec_err": "synthetic truncation"})
        self.assertFalse(result["ok"])
        self.assertTrue(result["unconfirmed"])
        self.assertEqual(session.cli.challenges, [23901])
        self.assertNotIn(23911, session.calls)

    def test_saved_formation_positions_and_hallows_reach_actual_request(self):
        session, result = self.run_challenge({"code": 0, "msg": "denied"})
        values = session.cli.values[0]
        self.assertEqual(values["formation_type"], 5)
        self.assertEqual(values["hallows_id"], 77)
        self.assertEqual(values["pos_info"], [
            {"pos": 3, "id": 2, "owner_id": 1, "owner_srv_id": "synthetic"}])

    def test_active_battle_refusal_is_not_replayed_as_another_type(self):
        session, result = self.run_challenge({"code": 0, "msg": "相關類型戰鬥正在進行中"})
        self.assertFalse(result["ok"])
        self.assertEqual(session.cli.challenges, [23901])

    def test_closed_current_type_does_not_probe_other_challenge_types(self):
        session, result = self.run_challenge({"code": 0, "msg": "當前不可挑戰此類型"})
        self.assertFalse(result["ok"])
        self.assertEqual(session.cli.challenges, [23901])
        self.assertEqual(session.calls, [11211])
        self.assertEqual(session.cli.values[0]["type"], 3)

    def test_unknown_buff_selection_is_not_replayed_with_another_buff(self):
        session, result = self.run_challenge({"code": 1}, unknown_buff=True)
        self.assertFalse(result["ok"])
        self.assertTrue(result["unconfirmed"])
        self.assertEqual(session.calls.count(23911), 1)

    def test_corrupt_buff_success_code_is_not_accepted_or_replayed(self):
        session, result = self.run_challenge({"code": 1}, corrupt_buff=True)
        self.assertFalse(result["ok"])
        self.assertTrue(result["unconfirmed"])
        self.assertEqual(session.calls.count(23911), 1)


class PersistenceAndBuildTests(unittest.TestCase):
    def test_close_uses_the_current_connection_after_recovery(self):
        from offline_login3 import OfflineLogin
        old = SimpleNamespace(close=lambda: None, now=lambda: 1793376000)
        closed = []
        current = SimpleNamespace(close=lambda: closed.append(True))
        login = OfflineLogin.__new__(OfflineLogin)
        login._pending_cli = old
        login.enter = lambda *args: True
        login._codec = lambda: None
        login.log = lambda s: None
        login.uid, login.code, login.cfg = "synthetic", "synthetic", {}
        login.account, login.ch = "synthetic-account", SimpleNamespace(id="gjx")
        bot = login.connect({"rid": 1, "srv_id": "ns_414"})
        bot.cli = current
        bot.close()
        self.assertEqual(closed, [True])

    def test_dev_resource_manifest_has_only_two_part_entries(self):
        tree = ast.parse(Path("build_exe.py").read_text(encoding="utf-8"))
        entries = next(ast.literal_eval(node.value) for node in tree.body
                       if isinstance(node, ast.Assign)
                       and any(isinstance(target, ast.Name) and target.id == "DEV_DATAS"
                               for target in node.targets))
        self.assertTrue(entries)
        self.assertTrue(all(isinstance(entry, tuple) and len(entry) == 2
                            for entry in entries))


class DailyFlowTests(unittest.TestCase):
    def snapshot(self):
        return {qid: {"name": info[0], "finish": 2, "progress": []}
                for qid, info in TF.QUEST_ACT.items()}

    def outcome(self, snapshot):
        return {"result": TaskResult(True, 0, "verified", idle=True),
                "after": snapshot, "pending": [], "errors": []}

    def test_nested_daily_task_receives_composed_stop_with_user_cancellation(self):
        snapshot = self.snapshot()
        callbacks = []
        cancellation = {"stop": False}
        stopped = lambda: cancellation["stop"]
        task = Task("alpha", "alpha", "test",
                    lambda bot, ctx: (callbacks.append(ctx.get("stop"))
                                      or TaskResult(True, 0, idle=True)))
        with patch.object(TF, "make_r", return_value=object()), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=self.outcome(snapshot)), \
                patch.object(TR, "build_tasks", return_value={"alpha": task}), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(object(), keys=["alpha"], stop=stopped,
                                       log=lambda s: None)
        self.assertTrue(result.ok)
        self.assertEqual(len(callbacks), 1)
        self.assertFalse(callbacks[0]())
        cancellation["stop"] = True
        self.assertTrue(callbacks[0]())

    def test_verified_objective_is_not_repeated_and_other_tasks_still_run(self):
        snapshot = self.snapshot()
        ran = []
        catalog = {
            key: Task(key, key, "test",
                      lambda *args, key=key: (ran.append(key) or TaskResult(True, 1)))
            for key in ("tower", "alpha")}
        with patch.object(TF, "make_r", return_value=object()), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=self.outcome(snapshot)), \
                patch.object(TR, "build_tasks", return_value=catalog), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(object(), keys=["tower", "alpha"],
                                       log=lambda s: None)
        self.assertTrue(result.ok)
        self.assertEqual(ran, ["alpha"])

    def test_partial_daily_list_is_not_a_whole_flow_pass(self):
        snapshot = {90000: {"name": "日常登錄", "finish": 2}}
        with patch.object(TF, "make_r", return_value=object()), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=self.outcome(snapshot)), \
                patch.object(TR, "build_tasks", return_value={}):
            result = DR.run_daily_flow(object(), keys=[], log=lambda s: None)
        self.assertFalse(result.ok)
        self.assertIn("未确认整套完成", result.detail)

    def test_completed_date_activity_still_checks_free_quota_and_reports_actual_result(self):
        snapshot = self.snapshot()
        snapshot[90025] = {"name": "酒店約會", "finish": 1}
        events = []
        catalog = {key: Task(key, key, "test", lambda *args: TaskResult(True, 1, "confirmed"))
                   for key in ("date", "alpha")}
        with patch.object(TF, "make_r", return_value=object()), \
                patch.object(DR, "daily_snapshot", return_value=snapshot), \
                patch.object(DR, "finish_daily", return_value=self.outcome(snapshot)), \
                patch.object(TR, "build_tasks", return_value=catalog), \
                patch.object(TR.Runner, "ensure_alive", return_value=True):
            result = DR.run_daily_flow(object(), keys=["date", "alpha"], on_progress=events.append)
        self.assertTrue(result.ok)
        self.assertEqual([(event["key"], event["state"]) for event in events],
                         [("date", "running"), ("date", "ok"), ("alpha", "running"), ("alpha", "ok")])
        self.assertEqual([record["key"] for record in result.replies if "key" in record], ["date", "alpha"])

    def test_active_factory_uses_the_registered_flow_not_the_legacy_code(self):
        expected = TaskResult(True, 0, "new flow")
        with patch.object(DR, "run_daily_flow", return_value=expected) as run:
            result = TF.mk_actchain().run(object(), {"params": {}, "log": lambda s: None})
        self.assertIs(result, expected)
        run.assert_called_once()


if __name__ == "__main__":
    unittest.main()
