"""Honor-temple fixtures do not change actual seats, titles or game accounts."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import socket
import struct
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import nvshen_bot as NB
import primus_runtime as PR
import task_feature as TF


ROLE = {"rid": 42, "srv_id": "fixture"}


def result(pos=4):
    return {"pos": pos, "num1": 0, "num2": 1,
            "target_role_name": "", "hurt_statistics": []}


class TempleSession:
    def __init__(self, owned=None):
        self.seats = [
            {"pos": pos, "num": 0, "status": 0, "rid": 0, "srv_id": "",
             "name": "", "lev": 0}
            for pos in range(1, 7)]
        if owned:
            self.seats[owned - 1].update(ROLE, name="fixture")
        self.state = {"num": 0, "time": 0}
        self.rank = 45
        self.calls = []
        self.stop = False
        self.cancel_after = None
        self.overrides = {}
        self.change_seat = True
        self.generic_result = None
        self.cli = SimpleNamespace(frames=[], sock=object(),
                                   send=Mock(), codec=None, pump=self.pump)

    def pump(self, **options):
        self.cli.sock = None
        return []

    def send(self, command, values=None, **options):
        values = values or {}
        self.calls.append((command, copy.deepcopy(values)))
        if command == self.cancel_after:
            self.stop = True
        if command in self.overrides:
            reply = self.overrides[command]
            if isinstance(reply, list):
                reply = reply.pop(0)
            if isinstance(reply, Exception):
                raise reply
        elif command == 20700:
            reply = self.state
        elif command == 20701:
            reply = {"list": self.seats}
        elif command == 20200:
            reply = {"rank": self.rank}
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 20702:
            reply = {"code": 1, "msg": ""}
            if self.change_seat:
                for row in self.seats:
                    if row["rid"] == ROLE["rid"] and row["srv_id"] == ROLE["srv_id"]:
                        row.update(rid=0, srv_id="", name="")
                self.seats[values["pos"] - 1].update(ROLE, name="fixture", num=1)
            self.cli.frames.append((20702, copy.deepcopy(reply)))
            if self.generic_result is None:
                self.cli.frames.append((20705, result(values["pos"])))
            else:
                self.cli.frames.append((20006, {
                    "combat_type": 17, "result": self.generic_result}))
            return reply
        else:
            raise AssertionError("Unexpected fixture command: " + str(command))
        reply = copy.deepcopy(reply)
        self.cli.frames.append((command, reply))
        return reply

    def commands(self):
        return [command for command, _ in self.calls]


class PrimusRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None, role=ROLE):
        params = {"fight": True, "dry_run": False}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TF.time, "sleep"):
            return TF.mk_primus().run(
                SimpleNamespace(cli=session.cli, role=role),
                {"params": {"primus": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_corrupt_state_is_not_successful_idle(self):
        for reply in (None, {}, {"num": True, "time": 0},
                      {"num": 0, "time": 0, "_trailing": 1}):
            session = TempleSession()
            session.overrides[20700] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertEqual(session.commands(), [20700])

    def test_missing_partial_duplicate_or_corrupt_seats_prevent_challenge(self):
        valid = TempleSession().seats
        for reply in (None, {}, {"list": [valid[0]]},
                      {"list": valid[:-1] + [valid[0]]},
                      {"list": valid, "_dec_err": "bad"}):
            session = TempleSession()
            session.state["num"] = 1
            session.overrides[20701] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertNotIn(20702, session.commands())

    def test_own_seat_is_identified_by_role_and_server_not_status(self):
        session = TempleSession(owned=4)
        session.state["num"] = 1
        output = self.run_task(session)
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertNotIn(20702, session.commands())

    def test_same_role_id_on_another_server_is_not_treated_as_own(self):
        session = TempleSession()
        session.seats[3].update(rid=42, srv_id="other", name="other")
        output = self.run_task(session, {"target_pos": 4})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(20702), 1)

    def test_zero_opaque_counter_is_not_invented_as_zero_remaining_attempts(self):
        session = TempleSession()
        output = self.run_task(session)
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual([values for command, values in session.calls if command == 20702],
                         [{"pos": 4, "num": 1}])

    def test_arena_rank_zero_or_outside_threshold_never_challenges(self):
        for rank in (0, 51, 100):
            session = TempleSession()
            session.state["num"] = 1
            session.rank = rank
            with self.subTest(rank=rank):
                output = self.run_task(session)
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, 0)
                self.assertNotIn(20702, session.commands())

    def test_unknown_rank_never_guesses_eligibility(self):
        for reply in (None, {}, {"rank": True}, {"rank": -1}):
            session = TempleSession()
            session.state["num"] = 1
            session.overrides[20200] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(20702, session.commands())

    def test_replacing_owned_seat_requires_both_explicit_position_and_permission(self):
        for options in ({}, {"target_pos": 5}, {"allow_replace": True}):
            session = TempleSession(owned=4)
            session.state["num"] = 1
            with self.subTest(options=options):
                output = self.run_task(session, options)
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, 0)
                self.assertNotIn(20702, session.commands())
        session = TempleSession(owned=4)
        output = self.run_task(session, {"target_pos": 5, "allow_replace": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual([values for cmd, values in session.calls if cmd == 20702],
                         [{"pos": 5, "num": 1}])

    def test_explicit_own_position_is_never_challenged(self):
        session = TempleSession(owned=4)
        output = self.run_task(session, {"target_pos": 4, "allow_replace": True})
        self.assertTrue(output.ok)
        self.assertNotIn(20702, session.commands())

    def test_disabled_and_preview_parameters_never_challenge(self):
        for options in ({"fight": False}, {"dry_run": True}):
            session = TempleSession()
            session.state["num"] = 1
            with self.subTest(options=options):
                output = self.run_task(session, options)
                self.assertTrue(output.ok)
                self.assertEqual(output.done, 0)
                self.assertNotIn(20702, session.commands())

    def test_invalid_options_or_unknown_identity_fail_before_network(self):
        for options, role in (({"fight": "false"}, ROLE), ({"target_pos": True}, ROLE),
                              ({"target_pos": 7}, ROLE), ({"allow_replace": 1}, ROLE),
                              ({}, None), ({}, {"rid": 42})):
            session = TempleSession()
            with self.subTest(options=options, role=role):
                self.assertFalse(self.run_task(session, options, role).ok)
                self.assertEqual(session.calls, [])

    def test_unknown_or_busy_combat_state_cannot_start(self):
        for reply in (None, {}, {"is_in_combat": True}, {"is_in_combat": 1}):
            session = TempleSession()
            session.state["num"] = 1
            session.overrides[20030] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(20702, session.commands())

    def test_unknown_or_rejected_acceptance_never_waits_or_retries(self):
        for reply in (None, {}, {"code": 0}, {"code": True}, {"code": 256},
                      {"code": 1, "_trailing": 1}, OSError("partial send")):
            session = TempleSession()
            session.state["num"] = 1
            session.overrides[20702] = reply
            with self.subTest(reply=reply), patch.object(DR, "wait_battle") as wait:
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(20702), 1)
                wait.assert_not_called()

    def test_acceptance_without_settlement_is_not_completion(self):
        session = TempleSession()
        session.state["num"] = 1
        with patch.object(DR, "wait_battle", return_value=None):
            output = self.run_task(session)
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands().count(20702), 1)

    def test_dedicated_result_without_confirmed_ownership_is_partial_failure(self):
        session = TempleSession()
        session.change_seat = False
        output = self.run_task(session)
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(20702), 1)

    def test_settled_loss_is_one_finished_battle_not_a_win_or_a_retry(self):
        session = TempleSession()
        session.generic_result = 0
        session.change_seat = False
        output = self.run_task(session)
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertFalse(output.replies[0]["won"])
        self.assertEqual(session.commands().count(20702), 1)

    def test_cancellation_stops_every_subsequent_request(self):
        for after in (None, 20700, 20701, 20200, 20030, 20702):
            session = TempleSession()
            session.state["num"] = 1
            session.stop = after is None
            session.cancel_after = after
            with self.subTest(after=after):
                self.assertFalse(self.run_task(session).ok)
                self.assertEqual(session.commands()[-1:] if after else session.commands(),
                                 [after] if after else [])

    def test_seat_changes_before_challenge_fail_without_a_mutation(self):
        for change in ("target", "owned"):
            session = TempleSession()
            first = copy.deepcopy(session.seats)
            fresh = copy.deepcopy(first)
            if change == "target":
                fresh[3]["num"] += 1
            else:
                fresh[4].update(ROLE)
            session.overrides[20701] = [{"list": first}, {"list": fresh}]
            with self.subTest(change=change):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(20702, session.commands())

    def test_explicit_target_obeys_its_own_rank_threshold(self):
        for pos, limit in PR.RANK_LIMITS.items():
            for rank, count in ((limit, 1), (limit + 1, 0)):
                session = TempleSession()
                session.rank = rank
                with self.subTest(pos=pos, rank=rank):
                    output = self.run_task(session, {"target_pos": pos})
                    self.assertTrue(output.ok, output.detail)
                    self.assertEqual(output.done, count)
                    self.assertEqual(session.commands().count(20702), count)

    def test_generic_win_still_requires_new_ownership(self):
        session = TempleSession()
        session.generic_result = 1
        session.change_seat = False
        output = self.run_task(session)
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertIsNone(output.replies[0]["won"])

    def test_real_codec_socket_coalesced_result_old_and_foreign_seats(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((20705, result()))
        session = TempleSession()
        original = client.send
        commands = []

        def packet(command, data):
            body = codec.enc_fields(codec.recv[str(command)], data)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, data=None, **options):
            commands.append(command)
            original(command, data, **options)
            if command in (20001, 20019, 20005):
                return
            reply = session.send(command, data, **options)
            frames = packet(command, reply)
            if command == 20702:
                frames += packet(20705, result(5))
                frames += packet(20027, {"combat_type": 17})
                frames += packet(20002, {"combat_type": 17})
                frames += packet(20004, {"combat_type": 17})
                frames += packet(20705, result(4))
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            output = TF.mk_primus().run(
                SimpleNamespace(cli=client, role=ROLE),
                {"params": {"primus": {"fight": True, "dry_run": False}},
                 "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertTrue(output.replies[0]["won"])
        self.assertEqual(commands, [20700, 20701, 20200, 20030, 20701, 20702,
                                    20001, 20019, 20005, 20701])


class TempleSettlementTests(unittest.TestCase):
    def wait(self, frames, combat_type=17):
        session = TempleSession()
        session.cli.frames = frames
        output = DR.wait_battle(session.cli, 0, timeout=0.1, combat_type=combat_type)
        return output, session

    def test_dedicated_result_is_accepted_only_for_temple_and_not_fabricated_as_win(self):
        output, _ = self.wait([(20705, result())])
        self.assertIsNotNone(output)
        self.assertEqual(output["_settlement_cmd"], 20705)
        self.assertNotIn("result", output)
        self.assertNotIn("combat_type", output)
        for combat_type in (3, 11, 36):
            with self.subTest(combat_type=combat_type):
                output, _ = self.wait([(20705, result())], combat_type)
                self.assertIsNone(output)

    def test_malformed_dedicated_result_is_never_completion(self):
        for reply in ({}, dict(result(), pos=True), dict(result(), num1=-1),
                      dict(result(), num2=True), dict(result(), _trailing=1)):
            with self.subTest(reply=reply):
                output, _ = self.wait([(20705, reply)])
                self.assertIsNone(output)

    def test_foreign_position_does_not_refresh_idle_timeout(self):
        session = TempleSession()
        session.cli.frames = [(20705, result(5))]
        with patch.object(DR.time, "monotonic", side_effect=[0, 0.01, 0.3]):
            output = DR.wait_battle(
                session.cli, 0, timeout=1, combat_type=17, idle_timeout=0.2,
                settlement_filter=lambda cmd, data: data["pos"] == 4)
        self.assertIsNone(output)
        self.assertIsNotNone(session.cli.sock)

    def test_old_dedicated_result_cannot_settle_a_new_attempt(self):
        session = TempleSession()
        session.cli.frames = [(20705, result())]
        output = DR.wait_battle(session.cli, 1, timeout=0.01, combat_type=17)
        self.assertIsNone(output)

    def test_negative_ready_reply_prevents_later_dedicated_result(self):
        output, session = self.wait([
            (20027, {"combat_type": 17}), (20001, {"code": 0}),
            (20705, result())])
        self.assertIsNone(output)
        session.cli.send.assert_called_once_with(20001, {}, sign=False)


class TempleContractTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("primus_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_live_readonly_guard_blocks_every_mutating_command(self):
        audit = self.audit()
        counts, blocked, original = Counter(), [], Mock()
        send = audit.primus_readonly_sender(original, counts, blocked)
        for cmd in (20702, 20703, 20706, 11211, 11212, 20008, 20062, 10406, 20207):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                send(object(), cmd, b"")
        for cmd in (20700, 20701, 20200):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                send(object(), cmd, b"\x00")
            send(object(), cmd, b"")
        self.assertEqual(original.call_count, 3)
        self.assertEqual(counts, Counter({20700: 1, 20701: 1, 20200: 1}))

    def test_invalid_audit_scope_stops_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(primus_check=True, tasks="primus", inspect="", execute=True)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "名人堂"):
                audit.run(args)
            saved.assert_not_called()

    def test_rank_rules_match_both_primary_and_hotfix_client(self):
        import re
        root = Path(__file__).resolve().parents[1]
        for folder in ("src_lua", "hotfix_lua"):
            raw = (root / folder / "config" / "primus_data.lua").read_text(encoding="utf-8")
            values = re.findall(r'pos=(\d+), name="([^"]+)".*?arena_rank=(\d+)', raw)
            self.assertEqual({int(pos): int(rank) for pos, _, rank in values}, PR.RANK_LIMITS)
            self.assertEqual({int(pos): name for pos, name, _ in values}, PR.SEAT_NAMES)

    def test_all_panels_use_frontend_name_and_replacement_is_default_off(self):
        import panel_daily_dungeon as PD
        import panel_weekly as PW
        import task_config as TC
        self.assertEqual(next(row["name"] for row in PD.DAILY_DUNGEON_SPECS
                              if row["key"] == "primus"), "名人堂")
        self.assertEqual(next(row["name"] for row in PW.WEEKLY_SPECS
                              if row["key"] == "primus"), "名人堂")
        self.assertIn("名人堂", TC.TASK_PARAMS["primus"]["title"])
        defaults = {row["name"]: row.get("default")
                    for row in TC.TASK_PARAMS["primus"]["params"]}
        self.assertIs(defaults["fight"], False)
        self.assertIs(defaults["allow_replace"], False)
        self.assertEqual(defaults["target_pos"], 0)

    def test_distribution_manifests_include_shared_runtime(self):
        import build_exe
        import build_release
        self.assertIn("primus_runtime", build_exe.HIDDEN)
        self.assertIn("primus_runtime.py", build_release.RUNTIME)

    def test_capture_parser_preserves_direction_and_rejects_guessed_alignment(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "inspect_primus_capture.py"
        spec = importlib.util.spec_from_file_location("primus_capture_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        tx = struct.pack(">IH", 2, 20701)
        rx = struct.pack(">IH", 7, 20700) + b"\x00\x00\x00\x00\x00"
        text = ("Node 0: 127.0.0.1:10000\nNode 1: 127.0.0.2:9411\n"
                + tx.hex() + "\n\t" + rx.hex() + "\n")
        self.assertEqual(module.follow_output(text, 9411), [("TX", tx), ("RX", rx)])
        self.assertEqual(module.frames(rx), ([(20700, rx[6:])], 0))
        self.assertEqual(module.frames(rx[:-1]), ([], len(rx) - 1))
        with self.assertRaises(ValueError):
            module.frames(b"\xff" + rx)


if __name__ == "__main__":
    unittest.main()
