"""Practice-tower fixtures never log into accounts or consume real attempts."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import socket
import struct
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import nvshen_bot as NB
import paths
import practise_runtime as PR
import task_feature as TF


def settlement(floor=2, won=1):
    return {"flag": won, "all_dps": 100, "best_partner": 42, "bid": 10512,
            "lev": 200, "star": 12, "use_skin": 0, "target_role_name": "",
            "hurt_statistics": [], "reward": [], "last_anew_times": 15,
            "number": floor}


class TowerSession:
    def __init__(self):
        self.info = {"flag": 1, "id": 1, "time": 4, "last_buy_time": 4,
                     "radio": 100, "last_unixtime": 2000, "practise_role_rank": [],
                     "role_rank": 1, "is_recombat": 0}
        self.form = {"type": 39, "formation_type": 1,
                     "pos_info": [{"pos": 1, "id": 42}], "hallows_id": 7}
        self.cli = SimpleNamespace(frames=[], sock=object(), codec=None,
                                   send=Mock(), now=lambda: 1000, pump=self.pump)
        self.calls = []
        self.overrides = {}
        self.stop = False
        self.cancel_after = None
        self.won = 1
        self.confirm = True
        self.generic = False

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
        elif command == 29100:
            reply = self.info
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 11211:
            reply = self.form
        elif command == 29104:
            reply = {"flag": 1, "msg": ""}
            self.info["time"] += 1
            self.info["last_buy_time"] -= 1
        elif command == 29101:
            reply = {"flag": 1, "msg": ""}
            self.cli.frames.append((29101, copy.deepcopy(reply)))
            if self.generic:
                self.cli.frames.append((20006, {"combat_type": 43, "result": self.won}))
            else:
                self.cli.frames.append((29102, settlement(values["id"], self.won)))
            if self.confirm:
                self.info["time"] -= int(self.info["is_recombat"] == 0)
                if self.won:
                    self.info["id"] = values["id"]
                else:
                    self.info["radio"] = 80
            return reply
        else:
            raise AssertionError("Unexpected fixture command: " + str(command))
        reply = copy.deepcopy(reply)
        self.cli.frames.append((command, reply))
        return reply

    def commands(self):
        return [command for command, _ in self.calls]


class PractiseRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None):
        params = {"fight": True, "dry_run": False, "buy_count": False}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session):
            return TF.mk_practise().run(
                SimpleNamespace(cli=session.cli),
                {"params": {"practise": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_corrupt_state_is_failure_not_successful_idle(self):
        for reply in (None, {}, {"id": 0}, dict(TowerSession().info, time=True),
                      dict(TowerSession().info, _trailing=1)):
            session = TowerSession()
            session.overrides[29100] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertEqual(session.commands(), [29100])

    def test_next_uncleared_floor_uses_dedicated_saved_formation_39(self):
        session = TowerSession()
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertIn((11211, {"type": 39}), session.calls)
        self.assertEqual([values for cmd, values in session.calls if cmd == 29101],
                         [{"id": 2, "formation_type": 1,
                           "pos_info": [{"pos": 1, "id": 42}], "hallows_id": 7}])
        self.assertEqual(session.commands().count(29101), 1)
        self.assertNotIn(29103, session.commands())

    def test_initial_zero_clears_challenges_floor_one(self):
        session = TowerSession()
        session.info["id"] = 0
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(next(values["id"] for cmd, values in session.calls
                              if cmd == 29101), 1)

    def test_expired_finished_or_no_free_attempts_never_challenge(self):
        for values in ({"last_unixtime": 999}, {"id": 40}, {"time": 0}):
            session = TowerSession()
            session.info.update(values)
            with self.subTest(values=values):
                result = self.run_task(session)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual(result.done, 0)
                self.assertNotIn(29101, session.commands())
                self.assertNotIn(29104, session.commands())

    def test_disabled_or_preview_never_buys_queries_formation_or_challenges(self):
        for values in ({"fight": False}, {"dry_run": True}):
            session = TowerSession()
            with self.subTest(values=values):
                result = self.run_task(session, values)
                self.assertTrue(result.ok)
                self.assertEqual(session.commands(), [29100])

    def test_invalid_options_fail_before_network(self):
        for values in ({"fight": "false"}, {"buy_count": 1}, {"dry_run": 0},
                       {"wait_seconds": 0}, {"wait_seconds": True}):
            session = TowerSession()
            with self.subTest(values=values):
                self.assertFalse(self.run_task(session, values).ok)
                self.assertEqual(session.calls, [])

    def test_unknown_or_busy_combat_state_never_spends(self):
        for reply in (None, {}, {"is_in_combat": True}, {"is_in_combat": 1}):
            session = TowerSession()
            session.overrides[20030] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(29101, session.commands())
                self.assertNotIn(29104, session.commands())

    def test_missing_wrong_type_or_corrupt_formation_never_guesses(self):
        original = TowerSession().form
        for reply in (None, {}, dict(original, type=17),
                      dict(original, formation_type=0), dict(original, pos_info=[]),
                      dict(original, pos_info=[{"pos": 1, "id": 42}] * 2),
                      dict(original, hallows_id=True),
                      dict(original, pos_info=[{"pos": 1, "id": 0}]),
                      dict(original, pos_info=[{"pos": True, "id": 42}])):
            session = TowerSession()
            session.overrides[11211] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(29101, session.commands())

    def test_rejected_or_unknown_acceptance_never_waits_retries_or_buys(self):
        for reply in (None, {}, {"flag": 0}, {"code": 1}, {"flag": True},
                      {"flag": 256}, {"flag": 1, "_trailing": 1}, OSError()):
            session = TowerSession()
            session.overrides[29101] = reply
            with self.subTest(reply=reply), patch.object(DR, "wait_battle") as wait:
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(29101), 1)
                self.assertNotIn(29103, session.commands())
                wait.assert_not_called()

    def test_acceptance_alone_does_not_count_as_finished(self):
        session = TowerSession()
        with patch.object(DR, "wait_battle", return_value=None):
            result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_settled_loss_counts_one_fight_but_not_a_floor_clear(self):
        session = TowerSession()
        session.won = 0
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertFalse(result.replies[0]["won"])
        self.assertEqual(session.commands().count(29101), 1)

    def test_result_without_new_state_is_partial_failure_not_replay_permission(self):
        session = TowerSession()
        session.confirm = False
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(29101), 1)

    def test_buying_only_when_enabled_and_free_attempts_exhausted(self):
        session = TowerSession()
        result = self.run_task(session, {"buy_count": True})
        self.assertTrue(result.ok, result.detail)
        self.assertNotIn(29104, session.commands())
        session = TowerSession()
        session.info["time"] = 0
        result = self.run_task(session, {"buy_count": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(session.commands().count(29104), 1)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["bought"], 1)

    def test_purchase_requires_independent_state_confirmation_and_never_retries(self):
        for reply in (None, {"flag": 0}, {"flag": True}, {"flag": 1}):
            session = TowerSession()
            session.info["time"] = 0
            session.overrides[29104] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session, {"buy_count": True})
                self.assertFalse(result.ok)
                self.assertEqual(session.commands().count(29104), 1)
                self.assertNotIn(29101, session.commands())

    def test_no_purchase_when_saved_budget_is_empty(self):
        session = TowerSession()
        session.info.update(time=0, last_buy_time=0)
        result = self.run_task(session, {"buy_count": True})
        self.assertTrue(result.ok)
        self.assertNotIn(29104, session.commands())
        self.assertNotIn(29101, session.commands())

    def test_existing_recombat_permission_does_not_buy_or_reset(self):
        session = TowerSession()
        session.info.update(time=0, is_recombat=1)
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertNotIn(29104, session.commands())
        self.assertNotIn(29103, session.commands())

    def test_cancellation_stops_all_subsequent_requests(self):
        for command in (None, 29100, 20030, 11211, 29101):
            session = TowerSession()
            session.stop = command is None
            session.cancel_after = command
            with self.subTest(command=command):
                self.assertFalse(self.run_task(session).ok)
                self.assertEqual(session.commands()[-1:] if command else session.commands(),
                                 [command] if command else [])

    def test_generic_result_requires_same_independent_state_evidence(self):
        session = TowerSession()
        session.generic = True
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertTrue(result.replies[0]["won"])

    def test_changed_state_before_purchase_cannot_consume_an_attempt(self):
        session = TowerSession()
        old = copy.deepcopy(session.info)
        new = dict(old, id=old["id"] + 1)
        session.overrides[29100] = [old, new]
        result = self.run_task(session, {"buy_count": True})
        self.assertFalse(result.ok)
        self.assertNotIn(29101, session.commands())
        self.assertNotIn(29104, session.commands())

    def test_cancel_after_purchase_never_challenges_or_counts_bought(self):
        session = TowerSession()
        session.info["time"] = 0
        session.cancel_after = 29104
        result = self.run_task(session, {"buy_count": True})
        self.assertFalse(result.ok)
        self.assertNotIn(29101, session.commands())
        self.assertEqual(result.replies[0]["bought"], 0)
        self.assertEqual(session.commands()[-1], 29104)

    def test_real_codec_socket_consumes_coalesced_result_but_not_old_or_other_floor(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        client.now = lambda: 1000
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((29102, settlement()))
        session = TowerSession()
        original, commands = client.send, []

        def packet(command, values):
            body = codec.enc_fields(codec.recv[str(command)], values)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, values=None, **options):
            commands.append(command)
            original(command, values, **options)
            if command in (20001, 20019, 20005):
                return
            reply = session.send(command, values, **options)
            frames = packet(command, reply)
            if command == 29101:
                frames += packet(29102, settlement(3))
                frames += packet(20027, {"combat_type": 43})
                frames += packet(20002, {"combat_type": 43})
                frames += packet(20004, {"combat_type": 43})
                frames += packet(29102, settlement(2))
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            output = TF.mk_practise().run(
                SimpleNamespace(cli=client),
                {"params": {"practise": {"fight": True, "dry_run": False}},
                 "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(commands, [29100, 20030, 11211, 29100, 29101,
                                    20001, 20019, 20005, 29100])


class PractiseSettlementTests(unittest.TestCase):
    def test_dedicated_result_only_settles_type_43_without_fabricated_result(self):
        for combat_type in (3, 11, 17, 36, 43):
            session = TowerSession()
            session.cli.frames = [(29102, settlement())]
            result = DR.wait_battle(session.cli, 0, timeout=0.01, combat_type=combat_type)
            with self.subTest(combat_type=combat_type):
                if combat_type == 43:
                    self.assertEqual(result["_settlement_cmd"], 29102)
                    self.assertNotIn("result", result)
                    self.assertNotIn("combat_type", result)
                else:
                    self.assertIsNone(result)

    def test_bad_dedicated_result_never_settles(self):
        for reply in ({}, dict(settlement(), flag=True), dict(settlement(), all_dps=-1),
                      dict(settlement(), number=0), dict(settlement(), number=True),
                      dict(settlement(), reward=None), dict(settlement(), _trailing=1)):
            session = TowerSession()
            session.cli.frames = [(29102, reply)]
            with self.subTest(reply=reply):
                self.assertIsNone(DR.wait_battle(
                    session.cli, 0, timeout=0.01, combat_type=43))

    def test_foreign_floor_does_not_reset_idle_timeout(self):
        session = TowerSession()
        session.cli.frames = [(29102, settlement(3))]
        with patch.object(DR.time, "monotonic", side_effect=[0, 0.01, 0.3]):
            output = DR.wait_battle(
                session.cli, 0, timeout=1, combat_type=43, idle_timeout=0.2,
                settlement_filter=lambda cmd, data: data["number"] == 2)
        self.assertIsNone(output)
        self.assertIsNotNone(session.cli.sock)

    def test_negative_ready_reply_cannot_be_overridden_by_dedicated_result(self):
        session = TowerSession()
        session.cli.frames = [(20027, {"combat_type": 43}),
                              (20001, {"code": 0}), (29102, settlement())]
        output = DR.wait_battle(session.cli, 0, timeout=0.01, combat_type=43)
        self.assertIsNone(output)
        session.cli.send.assert_called_once_with(20001, {}, sign=False)


class PractiseContractTests(unittest.TestCase):
    def module(self, filename):
        path = Path(__file__).resolve().parents[1] / "tools" / filename
        spec = importlib.util.spec_from_file_location("practise_fixture_" + path.stem, path)
        module = importlib.util.module_from_spec(spec)
        with patch.object(sys, "path", [str(path.parent)] + sys.path):
            spec.loader.exec_module(module)
        return module

    def test_rules_match_primary_client_source_and_form_type_is_39(self):
        exporter = self.module("export_practise_data.py")
        self.assertEqual(PR.load_rules(), exporter.build_config())
        text = (Path(__file__).resolve().parents[1] / "src_lua/game/partner/partner_const.lua"
                ).read_text(encoding="utf-8")
        self.assertIn("PractiseTower = 39,", text)
        self.assertEqual(PR.FORMATION_TYPE, 39)

    def test_frozen_rules_cannot_fall_back_to_external_files(self):
        raw = PR.config_path().read_bytes()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundle, app = root / "bundle", root / "app"
            bundle.mkdir()
            app.mkdir()
            (app / "practise_tower_cfg.json").write_bytes(raw)
            with patch.object(paths, "RES_DIR", str(bundle)), \
                    patch.object(paths, "APP_DIR", str(app)), \
                    patch.object(paths, "FROZEN", True):
                with self.assertRaises(FileNotFoundError):
                    PR.load_rules()
                (bundle / "practise_tower_cfg.json").write_bytes(raw)
                self.assertEqual(len(PR.load_rules()["floors"]), 40)

    def test_missing_rules_sends_no_game_request(self):
        session = TowerSession()
        with patch.object(PR, "load_rules", side_effect=FileNotFoundError):
            result = PractiseRuntimeTests().run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_all_package_manifests_include_rules_and_runtime(self):
        import build_exe
        import build_release
        self.assertIn("practise_runtime", build_exe.HIDDEN)
        self.assertIn("practise_runtime.py", build_release.RUNTIME)
        self.assertIn(("practise_tower_cfg.json", "."), build_exe.DEV_DATAS)
        self.assertIn("practise_tower_cfg.json", build_exe.RELEASE_DATA_FILES)
        self.assertIn("practise_tower_cfg.json", build_release.DATA)
        self.assertIn("practise_tower_cfg.json", build_release.SPLIT_CORE_DATA)

    def test_legacy_cli_delegates_once_with_original_params_and_stop(self):
        import battle_modes
        bot = SimpleNamespace(log=Mock())
        context = {"params": {"practise": {"fight": False}}, "stop": lambda: True}
        output = SimpleNamespace(status_text="fixture", detail="fixture")
        run = Mock(return_value=output)
        with patch.object(TF, "mk_practise", return_value=SimpleNamespace(run=run)):
            self.assertIs(battle_modes.cmd_practise(bot, context), output)
        run.assert_called_once_with(bot, context)

    def test_readonly_audit_guard_blocks_buy_challenge_reset_formation_and_exit(self):
        audit = self.module("python_daily_audit.py")
        counts, blocked, original = Counter(), [], Mock()
        send = audit.practise_readonly_sender(original, counts, blocked)
        for cmd in (29101, 29102, 29103, 29104, 29107, 11211, 11212,
                    10406, 20008, 20062):
            with self.subTest(command=cmd), self.assertRaises(PermissionError):
                send(object(), cmd, b"")
        with self.assertRaises(PermissionError):
            send(object(), 29100, b"\x00")
        send(object(), 29100, b"")
        original.assert_called_once_with(unittest.mock.ANY, 29100, b"")
        self.assertEqual(counts[29100], 1)

    def test_invalid_audit_scope_never_looks_up_accounts(self):
        audit = self.module("python_daily_audit.py")
        args = SimpleNamespace(practise_check=True, tasks="practise", inspect="", execute=True)
        with patch.object(audit, "saved_account") as account:
            with self.assertRaisesRegex(RuntimeError, "試煉之塔"):
                audit.run(args)
            account.assert_not_called()


if __name__ == "__main__":
    unittest.main()
