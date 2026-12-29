"""Trial preparation, cancellation and typed replies without game accounts."""

from collections import Counter
import importlib.util
import json
from pathlib import Path
import socket
import struct
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

import endless_trail2 as ET
import nvshen_bot as NB
import task_feature as TF


class TrialSession:
    def __init__(self, reply=None):
        self.calls = []
        self.state = {"combat_type": 11, "type": 0}
        self.daily = {"quest_list": [{"id": 90018, "finish": 0, "progress": []}]}
        self.form = {"type": 36, "formation_type": 1, "hallows_id": 7,
                     "pos_info": [{"pos": 1, "id": 42}]}
        self.info = {"select_type": 3}
        self.reply = {"code": 1} if reply is None else reply
        self.buff_reply = {"code": 1}
        self.buff_state = {"round": 1, "is_select": 1,
                           "list": [{"buff_id": 301}, {"buff_id": 202}]}
        self.on_send = lambda command: None
        self.cli = self
        self.frames = []
        self.sock = None
        self._bot = SimpleNamespace(role={"rid": 1, "srv_id": "fixture"})

    def send(self, command, values=None, **options):
        self.calls.append((command, values or {}))
        self.on_send(command)
        if command == 20060:
            return self.state
        if command == 10400:
            return self.daily
        if command == 23900:
            return self.info
        if command == 11211:
            return self.form
        if command == 23901:
            return None
        if command == 23910:
            return self.buff_state
        if command == 23911:
            return self.buff_reply
        raise AssertionError(f"unexpected fixture protocol {command}")

    def pump(self, **options):
        rows = [(23901, self.reply)]
        self.frames.extend(rows)
        return rows

    def commands(self):
        return [command for command, _ in self.calls]


class TrialRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.sleep = patch.object(ET.time, "sleep")
        self.sleep.start()
        self.addCleanup(self.sleep.stop)

    def test_direct_pre_cancel_sends_nothing(self):
        session = TrialSession()
        result = ET.endless_fight(session, stop=lambda: True)
        self.assertFalse(result["ok"])
        self.assertEqual(session.calls, [])

    def test_cancel_after_saved_formation_never_challenges(self):
        session = TrialSession()
        stopped = {"value": False}
        session.on_send = lambda command: stopped.update(value=command == 11211)
        result = ET.endless_fight(session, select_buff=False,
                                  stop=lambda: stopped["value"])
        self.assertFalse(result["ok"])
        self.assertNotIn(23901, session.commands())

    def test_cancel_after_acceptance_never_requests_or_picks_buff(self):
        session = TrialSession()
        stopped = {"value": False}
        session.on_send = lambda command: stopped.update(value=command == 23901)
        result = ET.endless_fight(session, stop=lambda: stopped["value"])
        self.assertFalse(result["ok"])
        self.assertNotIn(23910, session.commands())
        self.assertNotIn(23911, session.commands())

    def test_trailing_boolean_or_out_of_range_ack_never_opens_buff_selection(self):
        for reply in ({"code": 1, "_trailing": 1}, {"code": True}, {"code": 256}):
            with self.subTest(reply=reply):
                session = TrialSession(reply)
                result = ET.endless_fight(session)
                self.assertFalse(result["ok"])
                self.assertEqual(session.commands().count(23901), 1)
                self.assertNotIn(23910, session.commands())

    def test_refused_buff_is_not_retried_as_another_choice(self):
        session = TrialSession()
        session.buff_reply = {"code": 0}
        result = ET.endless_fight(session)
        self.assertFalse(result["ok"])
        self.assertEqual(session.commands().count(23911), 1)

    def test_no_pending_buff_never_sends_a_choice(self):
        session = TrialSession()
        session.buff_state["is_select"] = 0
        result = ET.endless_fight(session)
        self.assertTrue(result["ok"])
        self.assertNotIn(23911, session.commands())

    def test_bad_saved_formation_never_falls_back_to_other_partners(self):
        for field in ("_trailing", "_dec_err"):
            with self.subTest(field=field):
                session = TrialSession()
                session.form[field] = 1
                result = ET.endless_fight(session, select_buff=False)
                self.assertFalse(result["ok"])
                self.assertNotIn(23901, session.commands())

    def test_invalid_or_foreign_saved_identity_never_challenges(self):
        for changed in ({"type": 37}, {"formation_type": True},
                        {"hallows_id": True}, {"pos_info": [{"pos": True, "id": 42}]},
                        {"pos_info": [{"pos": 1, "id": True}]}):
            with self.subTest(changed=changed):
                session = TrialSession()
                session.form.update(changed)
                result = ET.endless_fight(session, select_buff=False)
                self.assertFalse(result["ok"])
                self.assertNotIn(23901, session.commands())

    def test_saved_six_person_formation_keeps_all_six_ids_and_hallows(self):
        session = TrialSession()
        session.form.update(formation_type=15,
                            pos_info=[{"pos": pos, "id": pos + 100} for pos in range(1, 7)])
        result = ET.endless_fight(session, select_buff=False)
        self.assertTrue(result["ok"])
        sent = next(values for command, values in session.calls if command == 23901)
        self.assertEqual(sent["formation_type"], 15)
        self.assertEqual(sent["hallows_id"], 7)
        self.assertEqual([(row["pos"], row["id"]) for row in sent["pos_info"]],
                         [(pos, pos + 100) for pos in range(1, 7)])
        self.assertNotIn(11000, session.commands())

    def test_saved_team_is_not_truncated_by_smaller_legacy_want(self):
        session = TrialSession()
        session.form["pos_info"] = [{"pos": pos, "id": pos + 10} for pos in range(1, 5)]
        result = ET.endless_fight(session, want=1, select_buff=False)
        self.assertTrue(result["ok"])
        self.assertEqual(len(result["team"]), 4)

    def test_invalid_sixth_saved_entry_is_not_hidden_by_truncation(self):
        for bad in ({"pos": 6, "id": 101}, {"pos": 5, "id": 106},
                    {"pos": 7, "id": 106}, {"pos": 6, "id": True}):
            with self.subTest(bad=bad):
                session = TrialSession()
                session.form.update(formation_type=15, pos_info=[
                    {"pos": pos, "id": pos + 100} for pos in range(1, 6)] + [bad])
                result = ET.endless_fight(session, select_buff=False)
                self.assertFalse(result["ok"])
                self.assertNotIn(23901, session.commands())

    def test_unknown_formation_or_excess_capacity_never_challenges(self):
        for formation, slots in ((99, 5), (1, 6), (15, 7)):
            with self.subTest(formation=formation):
                session = TrialSession()
                session.form.update(formation_type=formation, pos_info=[
                    {"pos": pos, "id": pos + 100} for pos in range(1, slots + 1)])
                result = ET.endless_fight(session, select_buff=False)
                self.assertFalse(result["ok"])
                self.assertNotIn(23901, session.commands())

    def test_empty_saved_squad_never_selects_other_partners(self):
        session = TrialSession()
        session.form.update(formation_type=15, pos_info=[])
        result = ET.endless_fight(session, select_buff=False)
        self.assertFalse(result["ok"])
        self.assertIn("尚未保存", result["msg"])
        self.assertNotIn(23901, session.commands())
        self.assertNotIn(11000, session.commands())

    def test_closed_or_unknown_preflight_never_starts_another_battle(self):
        for status in ({}, {"combat_type": 11, "type": 1},
                       {"combat_type": 3, "type": 0},
                       {"combat_type": 11, "type": False},
                       {"combat_type": 11, "type": 0, "_trailing": 1}):
            with self.subTest(status=status):
                session = TrialSession()
                session.state = status
                with patch.object(ET, "endless_fight") as challenge:
                    result = ET.run_endless(session)
                self.assertEqual(result["fights"], 0)
                challenge.assert_not_called()
                self.assertEqual(session.commands(), [20060])

    def test_corrupt_resume_never_waits_or_starts_battle(self):
        session = TrialSession()
        session.state = {"combat_type": 11, "type": 1, "_trailing": 1}
        with patch.object(ET, "wait_endless_battle") as wait:
            result = ET.run_endless(session, resume_only=True)
        wait.assert_not_called()
        self.assertEqual(result["fights"], 0)
        self.assertEqual(session.commands(), [20060])

    def test_registered_stop_before_daily_read_sends_nothing(self):
        session = TrialSession()
        with patch.object(TF, "make_r", return_value=session):
            result = ET._mk_endless2().run(session._bot, {
                "params": {}, "stop": lambda: True, "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_daily_participation_verifies_daily_without_tracking_battle(self):
        session = TrialSession()
        session.on_send = lambda cmd: session.daily["quest_list"][0].update(
            finish=1 if cmd == 23911 else session.daily["quest_list"][0]["finish"])
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(ET, "run_endless") as full, \
                patch.object(ET, "wait_endless_battle") as wait:
            result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands(),
                         [10400, 20060, 23900, 11211, 23901, 23910, 23911, 10400])
        self.assertTrue(result.replies[0]["dailyParticipation"])
        self.assertTrue(result.replies[0]["confirmed"])
        self.assertFalse(result.replies[0]["settlementTracked"])
        full.assert_not_called()
        wait.assert_not_called()

    def test_daily_already_ready_or_submitted_never_starts_or_resumes(self):
        for finish in (1, 2):
            session = TrialSession()
            session.daily["quest_list"][0]["finish"] = finish
            with self.subTest(finish=finish), patch.object(TF, "make_r", return_value=session):
                result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
            self.assertTrue(result.ok)
            self.assertTrue(result.idle)
            self.assertEqual(session.commands(), [10400])

    def test_daily_acceptance_alone_is_not_verified_participation(self):
        session = TrialSession()
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(ET, "run_endless") as full:
            result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(23901), 1)
        self.assertEqual(session.commands().count(10400), 2)
        self.assertFalse(result.replies[0]["confirmed"])
        full.assert_not_called()

    def test_daily_existing_server_battle_is_not_restarted_or_acknowledged(self):
        session = TrialSession()
        session.state["type"] = 1
        with patch.object(TF, "make_r", return_value=session):
            result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(session.commands(), [10400, 20060])

    def test_daily_invalid_state_or_unknown_ack_never_waits_or_retries(self):
        for state, reply in (({}, {"code": 1}),
                             ({"combat_type": 11, "type": 0}, {"code": 0}),
                             ({"combat_type": 11, "type": 0}, {"code": True})):
            session = TrialSession(reply)
            session.state = state
            with self.subTest(state=state, reply=reply), \
                    patch.object(TF, "make_r", return_value=session), \
                    patch.object(ET, "wait_endless_battle") as wait:
                result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
            self.assertFalse(result.ok)
            self.assertLessEqual(session.commands().count(23901), 1)
            wait.assert_not_called()

    def test_daily_malformed_options_fail_before_any_query(self):
        for values in ({"daily_only": "false"}, {"dry_run": "false"},
                       {"resume_only": "false"}):
            session = TrialSession()
            with self.subTest(values=values), patch.object(TF, "make_r", return_value=session):
                result = ET._mk_endless2().run(session._bot, {
                    "params": {"endless2": values}, "log": lambda _: None})
            self.assertFalse(result.ok)
            self.assertEqual(session.calls, [])

    def test_daily_corrupt_post_state_is_not_confirmed_or_retried(self):
        session = TrialSession()
        def sent(command):
            if command == 23911:
                session.daily["_trailing"] = 1
        session.on_send = sent
        result = ET.daily_participation(session)
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["accepted"])
        self.assertFalse(result.replies[0]["confirmed"])
        self.assertEqual(session.commands().count(23901), 1)
        self.assertEqual(session.commands().count(10400), 2)

    def test_daily_cancel_or_connection_switch_stops_nested_preparation(self):
        for replace in (False, True):
            session = TrialSession()
            stopped = {"value": False}
            def sent(command):
                if command == 11211:
                    if replace:
                        session.cli = object()
                    else:
                        stopped["value"] = True
            session.on_send = sent
            result = ET.daily_participation(session, stop=lambda: stopped["value"])
            self.assertFalse(result.ok)
            self.assertEqual(session.commands(), [10400, 20060, 23900, 11211])

    def test_missing_or_corrupt_daily_never_dispatches_trial(self):
        for reply in ({"quest_list": []},
                      {"quest_list": [{"id": 90018, "finish": True}]},
                      {"quest_list": [{"id": 90018, "finish": 0}], "_trailing": 1}):
            with self.subTest(reply=reply):
                session = TrialSession()
                session.daily = reply
                with patch.object(TF, "make_r", return_value=session), \
                        patch.object(ET, "run_endless") as run:
                    result = ET._mk_endless2().run(session._bot, {"log": lambda _: None})
                self.assertFalse(result.ok)
                run.assert_not_called()

    def test_dry_preparation_is_successful_preview_without_challenge(self):
        session = TrialSession()
        result = ET.endless_fight(session, dry=True)
        self.assertTrue(result["ok"])
        self.assertTrue(result["dry"])
        self.assertNotIn(23901, session.commands())

    def test_zero_rounds_do_not_start_one_round(self):
        session = TrialSession()
        result = ET.run_endless(session, rounds=0)
        self.assertEqual(result["fights"], 0)
        self.assertEqual(session.calls, [])

    def test_bad_dry_preparation_is_not_registered_success(self):
        session = TrialSession()
        session.form["_trailing"] = 1
        with patch.object(TF, "make_r", return_value=session):
            result = ET._mk_endless2().run(session._bot, {
                "params": {"endless2": {"dry_run": True}}, "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertFalse(result.skipped)
        self.assertNotIn(23901, session.commands())

    def test_valid_dry_preparation_does_not_wait_for_or_acknowledge_battle(self):
        session = TrialSession()
        with patch.object(ET, "wait_endless_battle") as wait:
            result = ET.run_endless(session, dry=True)
        self.assertTrue(result["results"][0]["ok"])
        self.assertTrue(result["results"][0]["dry"])
        self.assertEqual(result["fights"], 0)
        wait.assert_not_called()
        self.assertFalse({23901, 23911, 20001} & set(session.commands()))

    def test_buff_corrupt_or_boolean_verdict_does_not_become_accepted(self):
        for reply in ({}, {"code": True}, {"code": 256}, {"code": 1, "_trailing": 1}):
            with self.subTest(reply=reply):
                session = TrialSession()
                session.buff_reply = reply
                result = ET.endless_fight(session)
                self.assertFalse(result["ok"])
                self.assertEqual(session.commands().count(23911), 1)

    def test_cancel_after_buff_query_never_picks(self):
        session = TrialSession()
        stopped = {"value": False}
        session.on_send = lambda cmd: stopped.update(value=cmd == 23910)
        result = ET.endless_fight(session, stop=lambda: stopped["value"])
        self.assertFalse(result["ok"])
        self.assertNotIn(23911, session.commands())

    def test_saved_role_identity_is_required_before_challenge(self):
        for role in ({}, {"rid": True, "srv_id": "fixture"},
                     {"rid": 1, "srv_id": ""}):
            with self.subTest(role=role):
                session = TrialSession()
                session._bot.role = role
                result = ET.endless_fight(session, select_buff=False)
                self.assertFalse(result["ok"])
                self.assertNotIn(23901, session.commands())

    def test_bool_current_type_is_not_a_valid_open_trial(self):
        session = TrialSession()
        session.info["select_type"] = True
        result = ET.endless_fight(session, select_buff=False)
        self.assertFalse(result["ok"])
        self.assertEqual(session.commands(), [23900])

    def test_corrupt_current_type_is_not_a_valid_open_trial(self):
        session = TrialSession()
        session.info["_trailing"] = 1
        result = ET.endless_fight(session, select_buff=False)
        self.assertFalse(result["ok"])
        self.assertEqual(session.commands(), [23900])

    def test_rejected_buff_push_is_not_allowed_to_reach_buffered_settlement(self):
        for code in (True, 256, 0):
            with self.subTest(code=code):
                session = TrialSession()
                session.frames = [
                    (23910, session.buff_state), (23911, {"code": code}),
                    (20006, {"combat_type": 11, "result": 1})]
                self.assertIsNone(ET.wait_endless_battle(session, 0))
                self.assertEqual(session.commands(), [23911])

    def test_invalid_pushed_buff_round_or_option_never_sends_choice(self):
        for changed in ({"round": True}, {"list": None},
                        {"list": [{"buff_id": True}]}, {"is_select": True},
                        {"list": [{"buff_id": 301}, {"buff_id": 0}]}):
            with self.subTest(changed=changed):
                session = TrialSession()
                state = dict(session.buff_state, **changed)
                session.frames = [(23910, state), (20006, {"combat_type": 11, "result": 1})]
                self.assertIsNone(ET.wait_endless_battle(session, 0))
                self.assertEqual(session.calls, [])

    def test_trial_wire_guard_blocks_skip_exit_claim_and_second_challenge(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("trial_audit_fixture", path)
        audit = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(audit)
        counts, blocked = Counter(), []
        original = Mock()
        sender = audit.trial_once_sender(original, counts, blocked)
        sender(None, 23901, b"fixture")
        sender(None, 23911, b"fixture")
        for cmd in (23901, 23904, 20008, 20009, 20062, 13004, 20207, 65000):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                sender(None, cmd, b"fixture")
        self.assertEqual(original.call_count, 2)
        self.assertEqual(counts[23901], 1)
        self.assertEqual(len(blocked), 8)

    def test_registered_empty_formation_can_use_both_permitted_light_and_dark_camps(self):
        import probe_dispatch as PD
        session = TrialSession()
        session.info["select_type"] = 4
        session.form.update(type=37, pos_info=[])
        partners = {n: {"partner_id": n, "bid": n + 100, "power": n * 10,
                        "camp": 4 if n % 2 else 5}
                    for n in (1, 2, 3, 4, 5)}
        with patch.object(PD.Dispatch, "__init__", return_value=None), \
                patch.object(PD.Dispatch, "partners", return_value=partners), \
                patch.object(ET, "load_camps", side_effect=AssertionError("camp provided")):
            result = ET.endless_fight(session, select_buff=False)
        self.assertTrue(result["ok"])
        request = next(data for cmd, data in session.calls if cmd == 23901)
        self.assertEqual(request["type"], 4)
        self.assertEqual([row["id"] for row in request["pos_info"]], [5, 4, 3, 2, 1])

    def test_real_codec_registered_trial_consumes_buffered_buffs_and_settlement(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(remote.close)
        self.addCleanup(client.close)
        session = TrialSession()
        session.cli = client
        original_send = client.send

        def send(command, values=None, **options):
            original_send(command, values, **options)
            if command == 23901:
                packets = []
                for cmd, data in (
                        (23901, {"code": 1}),
                        (23910, session.buff_state), (23911, {"code": 1}),
                        (20027, {"combat_type": 11}), (20002, {"combat_type": 11}),
                        (20004, {"combat_type": 11}), (20006, {"combat_type": 11, "result": 1})):
                    body = codec.enc_fields(codec.recv[str(cmd)], data)
                    packets.append(struct.pack(">IH", len(body) + 2, cmd) + body)
                remote.sendall(b"".join(packets))

        client.send = send
        with patch.object(TF, "make_r", return_value=session):
            result = ET._mk_endless2().run(session._bot, {
                "params": {"endless2": {"daily_only": False, "wait_seconds": 1}},
                "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for direction, cmd, _ in client.pkts if direction == "TX"],
                         [1197, 23901, 1197, 23911, 20001, 20022, 20019, 20005])

    def test_explicit_long_multiwave_wait_is_not_silently_capped_at_ten_minutes(self):
        session = TrialSession()
        session.state["type"] = 1
        with patch.object(ET, "wait_endless_battle", return_value={
                "combat_type": 11, "result": 0}) as wait:
            result = ET.run_endless(session, resume_only=True, wait_seconds=3600)
        self.assertEqual(result["fights"], 1)
        self.assertEqual(wait.call_args.kwargs["timeout"], 3600)
        self.assertEqual(session.commands(), [20060])

    def test_long_wait_has_finite_ceiling_and_preserves_short_explicit_limit(self):
        for requested, expected in ((180, 180), (7201, 7200)):
            with self.subTest(requested=requested):
                session = TrialSession()
                session.state["type"] = 1
                with patch.object(ET, "wait_endless_battle", return_value={
                        "combat_type": 11, "result": 1}) as wait:
                    ET.run_endless(session, resume_only=True, wait_seconds=requested)
                self.assertEqual(wait.call_args.kwargs["timeout"], expected)


if __name__ == "__main__":
    unittest.main()
