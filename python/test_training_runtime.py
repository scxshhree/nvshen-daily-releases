"""Tutorial fixtures never change real teams, partners, or game progress."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import socket
import struct
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import nvshen_bot as NB
import paths
import task_feature as TF
import training_runtime as TT


class TrainingSession:
    def __init__(self, completed=()):
        self.completed = set(completed)
        self.calls = []
        self.stop = False
        self.cancel_after = None
        self.overrides = {}
        self.advance = True
        self.result = 1
        self.cli = SimpleNamespace(
            frames=[], sock=object(), codec=None, send=self.notify,
            pump=Mock(return_value=[]))

    def notify(self, command, values, **options):
        self.calls.append((command, copy.deepcopy(values)))
        if command == self.cancel_after:
            self.stop = True

    def send(self, command, values=None, **options):
        values = values or {}
        self.notify(command, values)
        if command in self.overrides:
            reply = self.overrides[command]
            if isinstance(reply, list):
                reply = reply.pop(0)
            if isinstance(reply, Exception):
                raise reply
        elif command == 27600:
            reply = {"ids": [{"id": lid} for lid in sorted(self.completed)],
                     "flag": int(set(range(1, 8)).issubset(self.completed))}
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 27602:
            reply = {"flag": 1, "is_first": 0, "is_formation": 0, "msg": ""}
        elif command == 27601:
            reply = {"flag": 1, "msg": ""}
            if self.advance and self.result == 1:
                self.completed.add(values["id"])
            self.cli.frames.extend([
                (27601, copy.deepcopy(reply)),
                (20006, {"combat_type": 36, "result": self.result})])
            return reply
        elif command == 11211:
            reply = {"type": 1, "formation_type": 15, "hallows_id": 0,
                     "pos_info": [{"pos": 1, "id": 777777}]}
        else:
            raise AssertionError("Unexpected fixture command: " + str(command))
        self.cli.frames.append((command, copy.deepcopy(reply)))
        return copy.deepcopy(reply)

    def commands(self):
        return [command for command, _ in self.calls]


class TrainingRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None):
        params = {"fight": True, "dry_run": False, "max_fight": 1}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TF.time, "sleep"):
            return TF.mk_training().run(
                SimpleNamespace(cli=session.cli),
                {"params": {"training": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_all_completed_ids_never_become_challenge_candidates(self):
        session = TrainingSession(range(1, 9))
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands(), [27600])

    def test_empty_completed_list_starts_first_unlocked_not_zero_actions(self):
        session = TrainingSession()
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        starts = [values for command, values in session.calls if command == 27601]
        self.assertEqual(starts[0]["id"], 1)
        self.assertEqual(starts[0]["pos_info"], [{"pos": 1, "id": 96013}])
        self.assertNotIn(11211, session.commands())
        self.assertEqual(session.commands().count(27600), 2)

    def test_completed_levels_are_skipped_and_prerequisites_are_respected(self):
        session = TrainingSession([1, 2])
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        starts = [values for command, values in session.calls if command == 27601]
        self.assertEqual([row["id"] for row in starts], [3])
        self.assertEqual(starts[0]["pos_info"],
                         [{"pos": 1, "id": 96031}, {"pos": 4, "id": 96039}])

    def test_empty_or_corrupt_response_is_failure_not_idle(self):
        for reply in (None, {}, {"ids": []}, {"ids": [], "flag": True},
                      {"ids": [{"id": 1}, {"id": 1}], "flag": 0},
                      {"ids": [{"id": 99}], "flag": 0},
                      {"ids": [], "flag": 0, "_trailing": 1}):
            session = TrainingSession()
            session.overrides[27600] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(session.commands(), [27600])

    def test_disabled_and_preview_settings_never_enter_or_challenge(self):
        for options in ({"fight": False}, {"dry_run": True}):
            session = TrainingSession([1])
            with self.subTest(options=options):
                result = self.run_task(session, options)
                self.assertTrue(result.ok)
                self.assertTrue(result.skipped)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands(), [27600])

    def test_zero_budget_is_not_replaced_with_three_challenges(self):
        session = TrainingSession([1])
        result = self.run_task(session, {"max_fight": 0})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(27601, session.commands())

    def test_invalid_parameters_fail_before_network(self):
        for options in ({"max_fight": True}, {"max_fight": -1}, {"max_fight": 9},
                        {"fight": "false"}, {"dry_run": "false"}):
            session = TrainingSession([1])
            with self.subTest(options=options):
                result = self.run_task(session, options)
                self.assertFalse(result.ok)
                self.assertEqual(session.calls, [])

    def test_entry_is_required_and_bad_entry_prevents_challenge(self):
        for reply in (None, {}, {"flag": 0}, {"flag": True},
                      {"flag": 1, "is_first": 0},
                      {"flag": 1, "is_first": 0, "is_formation": 0, "_trailing": 1}):
            session = TrainingSession([1])
            session.overrides[27602] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertNotIn(27601, session.commands())

    def test_busy_or_unknown_combat_state_never_enters_tutorial(self):
        for reply in (None, {}, {"is_in_combat": True}, {"is_in_combat": 1}):
            session = TrainingSession([1])
            session.overrides[20030] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertNotIn(27602, session.commands())
                self.assertNotIn(27601, session.commands())

    def test_unknown_or_rejected_challenge_does_not_wait_or_repeat(self):
        for reply in (None, {}, {"flag": 0}, {"flag": True}, {"flag": 256},
                      {"flag": 1, "_trailing": 1}, OSError("partial send")):
            session = TrainingSession([1])
            session.overrides[27601] = reply
            with self.subTest(reply=reply), patch.object(DR, "wait_battle") as wait:
                result = self.run_task(session, {"max_fight": 8})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(27601), 1)
                wait.assert_not_called()

    def test_acceptance_without_settlement_is_not_completion(self):
        session = TrainingSession([1])
        with patch.object(DR, "wait_battle", return_value=None):
            result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(27601), 1)

    def test_win_without_independent_new_completed_id_is_not_completion(self):
        session = TrainingSession([1])
        session.advance = False
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_defeat_is_not_tutorial_completion_or_permission_to_retry(self):
        session = TrainingSession([1])
        session.result = 0
        result = self.run_task(session, {"max_fight": 8})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(27601), 1)

    def test_partial_confirmed_progress_survives_the_next_failure(self):
        session = TrainingSession()
        original = session.send

        def send(command, values=None, **options):
            if command == 27601 and values["id"] == 2:
                session.notify(command, values)
                return {"flag": 0}
            return original(command, values, **options)

        session.send = send
        result = self.run_task(session, {"max_fight": 8})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(27601), 2)

    def test_all_eight_execute_in_order_and_never_touch_player_team(self):
        session = TrainingSession()
        result = self.run_task(session, {"max_fight": 8})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 8)
        self.assertEqual([values["id"] for command, values in session.calls if command == 27601],
                         list(range(1, 9)))
        self.assertEqual(session.commands().count(27603), 1)
        self.assertTrue(all(command not in session.commands()
                            for command in (11211, 11212, 20008, 20062)))

    def test_cancellation_prevents_all_later_reads_and_mutations(self):
        for after in (None, 27600, 20030, 27602, 27601):
            session = TrainingSession([1])
            session.stop = after is None
            session.cancel_after = after
            with self.subTest(after=after):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                if after is None:
                    self.assertEqual(session.calls, [])
                else:
                    self.assertEqual(session.commands()[-1], after)

    def test_each_tip_plan_contains_only_legal_tutorial_units_and_positions(self):
        levels = TT.load_config()
        for level in levels.values():
            with self.subTest(level=level["name"]):
                allowed = set(level["partner_id"]) | {
                    unit for unit, _ in level["required_partner"]}
                planned = {slot["pos"]: slot["id"] for slot in level["plan"]["pos_info"]}
                self.assertTrue(set(planned).issubset(set(range(1, 6)) - set(level["ban_pos"])))
                self.assertTrue(set(planned.values()).issubset(allowed))
                self.assertTrue(all(planned.get(pos) == unit
                                    for unit, pos in level["required_partner"]))
        self.assertEqual(levels[7]["plan"]["formation_type"], 5)
        self.assertEqual(levels[8]["plan"]["pos_info"][2], {"pos": 3, "id": 96081})

    def test_foreign_settlement_type_cannot_confirm_training(self):
        session = TrainingSession([1])
        with patch.object(DR, "wait_battle", return_value={
                "combat_type": 11, "result": 1}):
            result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_actual_codec_socket_acceptance_coalesced_with_battle_is_consumed(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((20006, {"combat_type": 36, "result": 1}))
        session = TrainingSession()
        original_send = client.send
        commands = []

        def packet(command, values):
            body = codec.enc_fields(codec.recv[str(command)], values)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, values=None, **options):
            commands.append(command)
            original_send(command, values, **options)
            if command in (20019, 20005):
                return
            frames = packet(command, session.send(command, values, **options))
            if command == 27601:
                frames += packet(20002, {"combat_type": 36, "action_count": 1})
                frames += packet(20004, {"combat_type": 36, "action_count": 1})
                frames += packet(20006, {"combat_type": 36, "result": 1})
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            result = TF.mk_training().run(
                SimpleNamespace(cli=client),
                {"params": {"training": {"fight": True, "dry_run": False, "max_fight": 1}},
                 "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(commands, [27600, 20030, 27602, 27601, 20019, 20005, 27600])


class TrainingContractTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("training_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_readonly_guard_blocks_entry_challenge_formation_and_resource_changes(self):
        audit = self.audit()
        original, counts, blocked = Mock(), Counter(), []
        sender = audit.training_readonly_sender(original, counts, blocked)
        for command in (27601, 27602, 27603, 11211, 11212, 10406, 20008, 23901):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                sender(object(), command, b"")
        with self.assertRaises(PermissionError):
            sender(object(), 27600, b"\x00")
        sender(object(), 27600, b"")
        self.assertEqual(original.call_count, 1)

    def test_invalid_audit_scope_stops_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(training_check=True, tasks="training", inspect="", execute=True)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "訓練營"):
                audit.run(args)
            saved.assert_not_called()

    def test_generated_tutorial_rules_still_match_primary_client_sources(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "export_training_data.py"
        spec = importlib.util.spec_from_file_location("training_export_fixture", path)
        module = importlib.util.module_from_spec(spec)
        with patch.dict("sys.path_importer_cache"):
            import sys
            with patch.object(sys, "path", [str(path.parent)] + sys.path):
                spec.loader.exec_module(module)
        actual = json.loads(TT.config_path().read_text(encoding="utf-8"))
        self.assertEqual(module.build_config(), actual)

    def test_frozen_loads_only_bundled_rules_and_has_no_development_fallback(self):
        raw = TT.config_path().read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundled, external = root / "bundle", root / "app"
            bundled.mkdir()
            external.mkdir()
            (bundled / "training_camp_cfg.json").write_text(raw, encoding="utf-8")
            (external / "training_camp_cfg.json").write_text(raw, encoding="utf-8")
            with patch.object(paths, "FROZEN", True), \
                    patch.object(paths, "RES_DIR", str(bundled)), \
                    patch.object(paths, "APP_DIR", str(external)):
                self.assertEqual(len(TT.load_config()), 8)
                (bundled / "training_camp_cfg.json").unlink()
                with self.assertRaises(FileNotFoundError):
                    TT.load_config()

    def test_corrupt_rule_cannot_replace_a_fixed_partner_or_use_player_units(self):
        original = json.loads(TT.config_path().read_text(encoding="utf-8"))
        for field, value in (("id", 777777), ("pos", 6)):
            data = copy.deepcopy(original)
            data["levels"][1]["plan"]["pos_info"][1][field] = value
            with tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "bad.json"
                path.write_text(json.dumps(data), encoding="utf-8")
                with self.subTest(field=field), self.assertRaises(ValueError):
                    TT.load_config(path)

    def test_missing_rules_fail_without_sending_a_request(self):
        session = TrainingSession()
        with patch.object(TT, "load_config", side_effect=FileNotFoundError):
            result = TrainingRuntimeTests().run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_rule_json_and_runtime_are_in_all_distribution_manifests(self):
        import build_exe
        import build_release
        self.assertIn("training_runtime", build_exe.HIDDEN)
        self.assertIn("training_runtime.py", build_release.RUNTIME)
        self.assertIn("training_camp_cfg.json", build_exe.RELEASE_DATA_FILES)
        self.assertIn(("training_camp_cfg.json", "."), build_exe.DEV_DATAS)
        self.assertIn("training_camp_cfg.json", build_release.DATA)
        self.assertIn("training_camp_cfg.json", build_release.SPLIT_CORE_DATA)


if __name__ == "__main__":
    unittest.main()
