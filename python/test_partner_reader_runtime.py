"""Shared roster reads and actual gameplay planners, with local-only transports."""

import copy
import json
from pathlib import Path
import socket
import struct
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import auto_play as AP
import dispatch_runtime as DR
import gemrealm_run as G
import nvshen_bot as NB
import panel_partner as P
import query_runtime as Q
import task_feature as TF
from test_dispatch_runtime import DispatchSession
from test_gemrealm_runtime import GemSession, hole


def hero(pid, power=100, bid=None):
    return {"partner_id": pid, "bid": bid or pid + 1000, "power": power,
            "lev": 100, "star": 5, "break_lev": 0, "resonate_lev": 0,
            "resonate_break_lev": 0}


def group(rows):
    return {"sort_type": 0, "num": 1000, "buy_num": 0, "partners": rows}


class Client:
    def __init__(self, replies=None, handler=None):
        self.sock = object()
        self.frames = []
        self.sent = []
        self.pending = list(replies or [])
        self.handler = handler
        self.after_pump = lambda: None

    def send(self, command, body):
        self.sent.append((command, copy.deepcopy(body)))
        if self.handler is not None:
            values = self.handler(command, body)
            self.pending = values if isinstance(values, list) else [(command, values)]

    def pump(self, **options):
        if self.sent[-1][0] in (11000, 11025):
            if "until" in options:
                raise AssertionError("Partner groups must keep their collection window")
        values, self.pending = self.pending, []
        self.after_pump()
        return values


class PartnerReaderTests(unittest.TestCase):
    def setUp(self):
        del TF._LAST_FRAMES[:]

    def reader(self, replies, command=11025):
        client = Client([(command, value) for value in replies])
        reader = TF.RShim(client, log=lambda _: None)
        reader.MIN_GAP = 0
        return reader, client

    def query(self, reader, command=11025):
        return reader.send(command, {}, secs=.2, quiet=0)

    def test_both_commands_return_every_current_group_in_one_request(self):
        for command in (11000, 11025):
            with self.subTest(command=command):
                r, client = self.reader([group([hero(1)]), group([hero(2)])], command)
                value = self.query(r, command)
                self.assertEqual({row["partner_id"] for row in value["partners"]}, {1, 2})
                self.assertEqual(r.partner_reply_evidence,
                                 {"command": command, "frames": 2, "distinctPartners": 2})
                self.assertEqual([cmd for cmd, _ in client.sent], [command])

    def test_later_valid_update_wins_without_counting_id_twice(self):
        r, _ = self.reader([group([hero(1, 10), hero(2)]), group([hero(1, 20)])])
        result = self.query(r)
        self.assertEqual({row["partner_id"]: row["power"] for row in result["partners"]},
                         {1: 20, 2: 100})
        self.assertEqual(result["num"], 1000)

    def test_valid_empty_roster_and_missing_reply_remain_distinct(self):
        r, client = self.reader([group([])])
        self.assertEqual(self.query(r)["partners"], [])
        client.pending = []
        with patch.object(TF, "_ask", return_value=None):
            self.assertIsNone(self.query(r))
        self.assertIsNone(r.partner_reply_evidence)

    def test_bad_first_or_last_group_refuses_entire_roster_without_resend(self):
        for value in ({}, {"partners": None}, dict(group([]), _trailing=1),
                      dict(group([]), _dec_err="bad"), dict(group([]), num=True),
                      group([hero(True)]), group([hero(1, True)]),
                      group([hero(1), hero(1)])):
            for first in (False, True):
                with self.subTest(value=value, first=first):
                    replies = [value, group([hero(2)])] if first else [group([hero(2)]), value]
                    r, client = self.reader(replies)
                    with self.assertRaises(ValueError):
                        self.query(r)
                    self.assertIsNone(r.partner_reply_evidence)
                    self.assertEqual(len(client.sent), 1)

    def test_historic_client_and_thread_frames_never_augment_a_new_query(self):
        r, client = self.reader([group([hero(1)])])
        client.frames = [(11025, group([hero(99)]))]
        TF._LAST_FRAMES.append((11025, group([hero(88)])))
        self.assertEqual([row["partner_id"] for row in self.query(r)["partners"]], [1])

    def test_stale_last_frames_cannot_resurrect_a_failed_query(self):
        r, _ = self.reader([])
        TF._LAST_FRAMES.append((11025, group([hero(99)])))
        with patch.object(TF, "_ask", return_value=None):
            self.assertIsNone(self.query(r))
        self.assertIsNone(r.partner_reply_evidence)

    def test_single_result_reader_adapter_is_compatible_without_frame_diagnostics(self):
        r, _ = self.reader([])
        with patch.object(TF, "_ask", return_value={"partners": [hero(7)]}):
            self.assertEqual(self.query(r)["partners"], [hero(7)])

    def test_transport_replacement_or_failure_does_not_return_partial_roster(self):
        for kind in ("client", "socket", "error", "removed"):
            with self.subTest(kind=kind):
                r, client = self.reader([group([hero(1)])])
                bot = SimpleNamespace(cli=client)
                r.bot = bot
                def replace():
                    if kind == "client":
                        bot.cli = object()
                    elif kind == "socket":
                        client.sock = None
                    elif kind == "error":
                        client._transport_err = "fixture failure"
                    else:
                        bot.cli = None
                client.after_pump = replace
                with self.assertRaises(Q.QueryStopped):
                    self.query(r)
                self.assertIsNone(r.partner_reply_evidence)
                self.assertEqual(len(client.sent), 1)

    def test_next_independent_query_can_use_a_replaced_connection(self):
        first, old = self.reader([group([hero(1)])])
        bot = SimpleNamespace(cli=old)
        first.bot = bot
        self.assertEqual(self.query(first)["partners"], [hero(1)])
        new = Client([(11025, group([hero(2)]))])
        bot.cli = new
        self.assertEqual(self.query(first)["partners"], [hero(2)])

    def test_non_partner_requests_keep_their_previous_adapter_contract(self):
        r, _ = self.reader([])
        expected = {"code": 1}
        with patch.object(TF, "_ask", return_value=expected) as ask:
            self.assertIs(r.send(14100, {}, secs=1), expected)
        self.assertEqual(ask.call_count, 1)

    def test_simultaneous_readers_do_not_mix_thread_local_groups(self):
        barrier = threading.Barrier(2)
        results, errors = {}, []
        def query(offset):
            try:
                r, client = self.reader([group([hero(offset)]), group([hero(offset + 1)])])
                client.after_pump = lambda: barrier.wait(2)
                results[offset] = self.query(r)
            except Exception as error:
                errors.append(repr(error))
        workers = [threading.Thread(target=query, args=(offset,)) for offset in (10, 20)]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join(4)
        self.assertTrue(all(not worker.is_alive() for worker in workers))
        self.assertEqual(errors, [])
        for offset in (10, 20):
            self.assertEqual({row["partner_id"] for row in results[offset]["partners"]},
                             {offset, offset + 1})

    def test_real_codec_tcp_fragments_and_two_reply_groups_merge_once(self):
        schema = json.loads(Path("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        remote.settimeout(1)
        client = NB.GameClient(codec, "loopback-only", 0)
        client.sock = local
        r = TF.RShim(client)
        r.MIN_GAP = 0
        seen, errors = [], []
        def receive(count):
            data = b""
            while len(data) < count:
                chunk = remote.recv(count - len(data))
                if not chunk:
                    raise EOFError("fixture connection closed")
                data += chunk
            return data
        def serve():
            try:
                while not seen or seen[-1] != 11025:
                    size, = struct.unpack(">I", receive(4))
                    packet = receive(size)
                    seen.append(struct.unpack_from(">H", packet)[0])
                for pid in (1, 2):
                    body = codec.enc_fields(codec.recv["11025"], group([hero(pid)]))
                    packet = struct.pack(">IH", len(body) + 2, 11025) + body
                    remote.sendall(packet[:5])
                    time.sleep(.01)
                    remote.sendall(packet[5:])
                    time.sleep(.03)
            except Exception as error:
                errors.append(repr(error))
        worker = threading.Thread(target=serve)
        worker.start()
        try:
            result = r.send(11025, {}, secs=1, quiet=.08)
            self.assertEqual({row["partner_id"] for row in result["partners"]}, {1, 2})
            self.assertEqual(r.partner_reply_evidence["frames"], 2)
        finally:
            worker.join(2)
            client.close()
            remote.close()
        self.assertFalse(worker.is_alive())
        self.assertEqual(errors, [])
        self.assertEqual(seen, [1197, 11025])

    def test_partial_second_frame_outliving_quiet_window_is_not_a_complete_roster(self):
        for command in (11000, 11025):
            with self.subTest(command=command):
                codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
                local, remote = socket.socketpair()
                remote.settimeout(2)
                client = NB.GameClient(codec, "loopback-only", 0)
                client.sock = local
                reader = TF.RShim(client)
                reader.MIN_GAP = 0
                seen, errors = [], []
                def packet(pid):
                    body = codec.enc_fields(codec.recv[str(command)], group([hero(pid)]))
                    return struct.pack(">IH", len(body) + 2, command) + body
                def receive(count):
                    data = b""
                    while len(data) < count:
                        chunk = remote.recv(count - len(data))
                        if not chunk:
                            raise EOFError("fixture disconnected")
                        data += chunk
                    return data
                def serve():
                    try:
                        while not seen or seen[-1] != command:
                            size, = struct.unpack(">I", receive(4))
                            seen.append(struct.unpack_from(">H", receive(size))[0])
                        second = packet(2)
                        remote.sendall(packet(1) + second[:9])
                        time.sleep(.8)
                        remote.sendall(second[9:])
                    except Exception as error:
                        errors.append(repr(error))
                worker = threading.Thread(target=serve)
                worker.start()
                try:
                    result = reader.send(command, {}, secs=2, quiet=.05)
                    self.assertEqual({row["partner_id"] for row in result["partners"]}, {1, 2})
                    self.assertEqual(reader.partner_reply_evidence["frames"], 2)
                    self.assertEqual(client.rx, bytearray())
                finally:
                    worker.join(3)
                    client.close()
                    remote.close()
                self.assertEqual(errors, [])
                self.assertEqual(seen, [1197, command])

    def test_incomplete_frame_at_deadline_refuses_publish_and_next_roster_request(self):
        for command in (11000, 11025):
            with self.subTest(command=command):
                codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
                local, remote = socket.socketpair()
                client = NB.GameClient(codec, "loopback-only", 0)
                client.sock = local
                reader = TF.RShim(client)
                reader.MIN_GAP = 0
                self.addCleanup(client.close)
                self.addCleanup(remote.close)
                body = codec.enc_fields(codec.recv[str(command)], group([hero(1)]))
                packet = struct.pack(">IH", len(body) + 2, command) + body
                remote.sendall(packet + packet[:8])
                with self.assertRaisesRegex(ValueError, "完整"):
                    reader.send(command, {}, secs=.15, quiet=.01)
                self.assertIsNone(reader.partner_reply_evidence)
                sent = list(client.pkts)
                other = 11025 if command == 11000 else 11000
                with self.assertRaisesRegex(ValueError, "连接"):
                    TF.RShim(client).send(other, {}, secs=.1, quiet=0)
                self.assertEqual(client.pkts, sent)
                self.assertIs(client.sock, local)

    def test_incomplete_unrelated_frame_cannot_hide_a_remaining_roster_group(self):
        reader, client = self.reader([group([hero(1)])])
        client.rx = bytearray(struct.pack(">IH", 100, 11007) + b"partial")
        with self.assertRaisesRegex(ValueError, "完整"):
            reader.send(11025, {}, secs=.02, quiet=0)
        self.assertIsNone(reader.partner_reply_evidence)
        self.assertEqual(len(client.sent), 1)

    def test_new_connection_can_query_after_an_old_incomplete_roster(self):
        reader, old = self.reader([group([hero(1)])])
        old.rx = bytearray(struct.pack(">IH", 100, 11025))
        reader.bot = SimpleNamespace(cli=old)
        with self.assertRaises(ValueError):
            reader.send(11025, {}, secs=.01, quiet=0)
        new = Client([(11025, group([hero(2)]))])
        reader.bot.cli = new
        self.assertEqual(self.query(reader)["partners"], [hero(2)])


class PlannerReaderTests(unittest.TestCase):
    def reader(self, command, groups, handler):
        def route(cmd, body):
            if cmd == command:
                return [(cmd, copy.deepcopy(value)) for value in groups]
            return handler(cmd, body)
        client = Client(handler=route)
        reader = TF.RShim(client, log=lambda _: None)
        reader.MIN_GAP = 0
        original = TF._ask
        def immediate(client, cmd, values=None, **options):
            options["quiet"] = 0
            return original(client, cmd, values, **options)
        return reader, client, patch.object(TF, "_ask", side_effect=immediate)

    def test_gem_real_engine_builds_six_from_first_group_not_only_weak_last_group(self):
        game = GemSession(False)
        game.team["pos_info"] = []
        game.holes = [hole(rid=0, name="高級守衛", left=0)]
        first = [hero(pid, power=1000 + pid) for pid in range(101, 107)]
        def handle(command, body):
            if command in (20001, 20028, 20062):
                game.battle_send(command, body)
                return []
            return game.send(command, body)
        r, client, fast = self.reader(
            11025, [group(first), group([hero(999, 1)])], handle)
        game.cli = client
        with fast:
            result = G.run_task(r, {"dry_run": False, "do_occupy": True, "do_rob": False,
                                    "buy_rob": False, "max_buy": 0, "max_act": 1,
                                    "battle_wait": 0, "list_players": False})
        self.assertTrue(result.ok, result.detail)
        saved = [body for cmd, body in client.sent if cmd == 11212]
        self.assertEqual(len(saved), 1)
        self.assertEqual({row["id"] for row in saved[0]["pos_info"]}, set(range(101, 107)))
        self.assertEqual(r.partner_reply_evidence["distinctPartners"], 7)
        self.assertNotIn(30701, [cmd for cmd, _ in client.sent])

    def test_bad_roster_group_stops_gem_before_formation_or_challenge(self):
        game = GemSession(False)
        game.team["pos_info"] = []
        game.holes = [hole(rid=0, name="高級守衛", left=0)]
        groups = [dict(group([]), _dec_err="bad"), group([hero(999)])]
        r, client, fast = self.reader(11025, groups, game.send)
        with fast:
            result = G.run_task(r, {"dry_run": False, "do_occupy": True,
                                    "max_act": 1, "battle_wait": 0, "list_players": False})
        self.assertFalse(result.ok)
        self.assertTrue({11212, 30701, 30703}.isdisjoint(cmd for cmd, _ in client.sent))
        self.assertEqual([cmd for cmd, _ in client.sent].count(11025), 1)

    def test_dispatch_real_preview_sees_conditions_from_the_first_group(self):
        game = DispatchSession()
        r, client, fast = self.reader(
            11000, [group(game.roster[:3]), group(game.roster[3:])], game.send)
        r.assets = lambda **_: {"energy": game.energy, "gold": game.gold}
        with fast:
            result = DR.run_dispatch(r, dry=True, max_orders=1, max_rounds=0,
                                     allow_refresh=False, claim_first=False)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["planned"], 1)
        self.assertEqual(result["sent"], 0)
        self.assertEqual(r.partner_reply_evidence["distinctPartners"], 5)
        self.assertTrue({23802, 23804, 23806}.isdisjoint(cmd for cmd, _ in client.sent))

    def test_labyrinth_picker_uses_strong_first_group_with_unchanged_single_save(self):
        first = [hero(pid, 1000 + pid) for pid in range(101, 106)]
        def handle(cmd, body):
            return {"partners": []} if cmd == 20604 else {"code": 1}
        r, client, fast = self.reader(
            11000, [group(first), group([hero(999, 1)])], handle)
        with fast:
            result = AP.la_pick(r)
        self.assertTrue(result["ok"])
        saves = [body for cmd, body in client.sent if cmd == 20605]
        self.assertEqual(len(saves), 1)
        self.assertEqual({row["id"] for row in saves[0]["plist"]}, set(range(101, 106)))
        self.assertEqual([cmd for cmd, _ in client.sent].count(11000), 1)


if __name__ == "__main__":
    unittest.main()
