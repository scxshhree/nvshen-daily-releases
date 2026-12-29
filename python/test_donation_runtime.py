"""Donation fixtures without saved accounts, login, or resource spending."""

import copy
from collections import Counter
import importlib.util
import json
from pathlib import Path
import re
import socket
import struct
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import daily_fixes as DF
import fast_runner as FR
import nvshen_bot as NB
import task_feature as TF


class DonationSession:
    def __init__(self, donated=False, claimed=(), experience=0):
        self.state = {
            "donate_list": [{"type": 1, "num": int(donated)}],
            "boxes": [{"box_id": bid} for bid in claimed],
            "donate_exp": experience, "day_send_num": 0, "day_recv_num": 0,
        }
        self.calls = []
        self.overrides = {}
        self.apply_donation = True
        self.apply_claim = True
        self.stopped = False
        self.cancel_after = None

    def send(self, command, values=None, **options):
        self.calls.append((command, values or {}))
        if command == self.cancel_after:
            self.stopped = True
        if command in self.overrides:
            reply = self.overrides[command]
            if isinstance(reply, list):
                reply = reply.pop(0)
            if isinstance(reply, Exception):
                raise reply
            return copy.deepcopy(reply)
        if command == 13518:
            return {"gid": 1, "name": "fixture"}
        if command == 13523:
            return copy.deepcopy(self.state)
        if command == 13524:
            if self.apply_donation:
                self.state["donate_list"][0]["num"] += 1
            return {"code": 1, "msg": ""}
        if command == 13574:
            if self.apply_claim:
                self.state["boxes"].append({"box_id": values["box_id"]})
            return {"code": 1, "msg": "", "box_id": values["box_id"]}
        raise AssertionError("Unexpected command: " + str(command))

    def commands(self):
        return [command for command, _ in self.calls]


class DonationRuntimeTests(unittest.TestCase):
    def run_task(self, session, params=None):
        options = {"do_donate": True, "claim": True, "dry_run": False}
        options.update(params or {})
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TF.time, "sleep"):
            return TF.mk_donate().run(
                SimpleNamespace(cli=object()),
                {"params": {"donate": options}, "log": lambda _: None,
                 "stop": lambda: session.stopped})

    def test_claimed_boxes_are_not_claimed_again(self):
        session = DonationSession(donated=True, claimed=(1, 2), experience=3000)
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertNotIn(13524, session.commands())
        self.assertEqual([values for cmd, values in session.calls if cmd == 13574],
                         [{"box_id": 3}])
        self.assertEqual(session.commands().count(13523), 2)

    def test_eligible_unclaimed_boxes_are_actually_collected(self):
        session = DonationSession(donated=True, experience=2000)
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual([values["box_id"] for cmd, values in session.calls if cmd == 13574],
                         [1, 2])

    def test_single_gold_donation_requires_fresh_state_confirmation(self):
        session = DonationSession()
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual([values for cmd, values in session.calls if cmd == 13524],
                         [{"type": 1}])
        self.assertEqual(session.commands().count(13523), 2)

    def test_already_donated_is_verified_idle_not_another_spend(self):
        for dtype in (1, 2, 3):
            session = DonationSession(donated=True)
            session.state["donate_list"][0]["type"] = dtype
            result = self.run_task(session)
            with self.subTest(dtype=dtype):
                self.assertTrue(result.ok, result.detail)
                self.assertTrue(result.idle)
                self.assertEqual(result.done, 0)
                self.assertNotIn(13524, session.commands())

    def test_missing_or_corrupt_state_never_acts(self):
        for reply in (None, {}, {"_dec_err": "bad"}, {"donate_list": []},
                      dict(DonationSession().state, _trailing=1),
                      dict(DonationSession().state, donate_exp=True),
                      dict(DonationSession().state, boxes=[{"box_id": 99}]),
                      dict(DonationSession().state, donate_list=[{"type": 1, "num": -1}]),
                      dict(DonationSession().state, boxes=[{"box_id": 1}, {"box_id": 1}])):
            session = DonationSession()
            session.overrides[13523] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertFalse(result.idle)
                self.assertNotIn(13524, session.commands())
                self.assertNotIn(13574, session.commands())

    def test_missing_guild_info_is_not_idle_but_explicit_no_guild_is(self):
        for reply, expected in ((None, False), ({}, False), ({"gid": True}, False),
                                ({"gid": 0}, True)):
            session = DonationSession()
            session.overrides[13518] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertEqual(result.ok, expected)
                self.assertEqual(session.commands(), [13518])

    def test_rejected_or_unknown_donation_never_claims_or_replays(self):
        for reply in (None, {}, {"code": 0}, {"code": True}, {"code": 256},
                      {"code": 1, "_trailing": 1}, OSError("partial send")):
            session = DonationSession(experience=3000)
            session.overrides[13524] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(13524), 1)
                self.assertNotIn(13574, session.commands())

    def test_accepted_but_unchanged_donation_is_not_success(self):
        session = DonationSession()
        session.apply_donation = False
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(13524), 1)

    def test_claim_requires_matching_identity_and_fresh_claimed_set(self):
        for reply in (None, {"code": 0, "box_id": 1},
                      {"code": True, "box_id": 1}, {"code": 1, "box_id": 2},
                      {"code": 1, "box_id": 1, "_trailing": 1}):
            session = DonationSession(donated=True, experience=3000)
            session.overrides[13574] = reply
            with self.subTest(reply=reply):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(13574), 1)
        session = DonationSession(donated=True, experience=3000)
        session.apply_claim = False
        self.assertFalse(self.run_task(session).ok)
        self.assertEqual(session.commands().count(13574), 1)

    def test_partial_confirmed_actions_survive_later_failure(self):
        session = DonationSession(donated=True, experience=3000)
        real_send = session.send

        def send(command, values=None, **options):
            if command == 13574 and values["box_id"] == 2:
                session.calls.append((command, values))
                return {"code": 0, "box_id": 2}
            return real_send(command, values, **options)

        session.send = send
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(13574), 2)

    def test_preview_reads_without_mutation(self):
        session = DonationSession(experience=3000)
        result = self.run_task(session, {"dry_run": True})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands(), [13518, 13523])

    def test_explicit_empty_types_and_disabled_actions_are_not_defaults(self):
        for options in ({"types": [], "claim": False},
                        {"do_donate": False, "claim": False}):
            session = DonationSession()
            with self.subTest(options=options):
                result = self.run_task(session, options)
                self.assertTrue(result.ok)
                self.assertEqual(result.done, 0)
                self.assertNotIn(13524, session.commands())

    def test_paid_and_invalid_types_are_rejected_before_queries(self):
        for types in ([2], [3], [1, 2], [1, 1], [True], "1", None):
            session = DonationSession()
            with self.subTest(types=types):
                result = self.run_task(session, {"types": types})
                self.assertFalse(result.ok)
                self.assertEqual(session.commands(), [])

    def test_cancellation_prevents_every_subsequent_command(self):
        for after in (None, 13518, 13523, 13524, 13574):
            session = DonationSession(experience=1000)
            session.stopped = after is None
            session.cancel_after = after
            with self.subTest(after=after):
                result = self.run_task(session)
                self.assertFalse(result.ok)
                if after is None:
                    self.assertEqual(session.commands(), [])
                else:
                    self.assertEqual(session.commands()[-1], after)

    def test_fast_alias_does_not_turn_verified_idle_into_one_action(self):
        session = DonationSession(donated=True)
        bot = SimpleNamespace(cli=object(), log=Mock())
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_guilddonate", bot, {})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(13524, session.commands())

    def test_compatibility_helper_uses_same_verification(self):
        session = DonationSession()
        session.apply_donation = False
        result = DF.guild_donate(session)
        self.assertFalse(result["ok"])
        self.assertEqual(session.commands().count(13524), 1)

    def test_cancel_after_a_confirmed_donation_retains_one(self):
        session = DonationSession(experience=1000)
        session.cancel_after = 13574
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands()[-1], 13574)

    def test_invalid_switch_is_not_interpreted_as_permission_to_spend(self):
        for key in ("do_donate", "claim", "dry_run"):
            session = DonationSession()
            with self.subTest(key=key):
                result = self.run_task(session, {key: "false"})
                self.assertFalse(result.ok)
                self.assertEqual(session.calls, [])

    def test_fast_alias_uses_saved_disabling_preview_and_stop(self):
        for options in ({"do_donate": False, "claim": False},
                        {"do_donate": True, "dry_run": True}):
            session = DonationSession(experience=3000)
            with patch.object(TF, "make_r", return_value=session):
                result = FR._run_fx_result("fx_guilddonate", None, {"donate": options})
            self.assertTrue(result.ok)
            self.assertEqual(result.done, 0)
            self.assertNotIn(13524, session.commands())
            self.assertNotIn(13574, session.commands())
        session = DonationSession()
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_guilddonate", None, {}, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_independent_donation_recheck_failure_does_not_report_one(self):
        session = DonationSession()
        session.overrides[13523] = [copy.deepcopy(session.state), None]
        result = self.run_task(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(13524), 1)

    def test_donation_can_unlock_a_box_using_the_new_not_old_experience(self):
        session = DonationSession(experience=900)
        original = session.send

        def send(command, values=None, **options):
            reply = original(command, values, **options)
            if command == 13524:
                session.state["donate_exp"] = 1000
            return reply

        session.send = send
        result = self.run_task(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(session.commands().count(13524), 1)
        self.assertEqual(session.commands().count(13574), 1)

    def test_actual_codec_socket_flow_rechecks_donation_and_box(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        session = DonationSession(experience=1000)
        original_send = client.send

        def send(command, values=None, **options):
            original_send(command, values, **options)
            reply = session.send(command, values, **options)
            if command == 13518:
                reply = {field["name"]: ("" if field["type"] == "string" else 0)
                         for field in schema["recv"]["13518"]}
                reply["gid"] = 1
            payload = codec.enc_fields(schema["recv"][str(command)], reply)
            remote.sendall(struct.pack(">IH", len(payload) + 2, command) + payload)

        with patch.object(client, "send", side_effect=send), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            result = TF.mk_donate().run(
                SimpleNamespace(cli=client),
                {"params": {"donate": {"do_donate": True, "claim": True}},
                 "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(session.commands(), [13518, 13523, 13524, 13523, 13574, 13523])
        self.assertTrue(all(command in TF._SINGLE_REPLY_COMMANDS
                            for command in session.commands()))


class DonationContractTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("donation_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_wire_guard_refuses_paid_duplicate_and_unrelated_operations(self):
        audit = self.audit()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        original, counts, blocked = Mock(), Counter(), []
        sender = audit.donation_check_sender(original, counts, blocked)
        client = SimpleNamespace(codec=codec)

        def packet(command, values):
            return codec.enc_fields(codec.send[str(command)], values)

        for command, values in ((13524, {"type": 2}), (13524, {"type": 3}),
                                (13574, {"box_id": 4})):
            with self.subTest(command=command, values=values), self.assertRaises(PermissionError):
                sender(client, command, packet(command, values))
        sender(client, 13524, packet(13524, {"type": 1}))
        with self.assertRaises(PermissionError):
            sender(client, 13524, packet(13524, {"type": 1}))
        for bid in (1, 2, 3):
            body = packet(13574, {"box_id": bid})
            sender(client, 13574, body)
            with self.assertRaises(PermissionError):
                sender(client, 13574, body)
        for command in (10406, 20301, 11080, 23901, 20008, 20062):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                sender(client, command, b"")
        for body in (b"", b"\x01\x00"):
            with self.subTest(body=body), self.assertRaises(PermissionError):
                sender(client, 13574, body)
        self.assertEqual(original.call_count, 4)
        self.assertEqual(counts[13524], 1)
        self.assertEqual(counts[13574], 3)

    def test_invalid_audit_scope_is_rejected_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(donation_check=True, tasks="donate", inspect="",
                               execute=False)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "公會捐獻"):
                audit.run(args)
            saved.assert_not_called()

    def test_thresholds_match_the_actual_client_table(self):
        from donation_runtime import BOX_THRESHOLDS
        path = Path(__file__).resolve().parents[1] / "src_lua/config/guild_data.lua"
        text = path.read_text(encoding="utf-8")
        body = text.split("Config.GuildData.data_donate_box = {", 1)[1].split(
            "Config.GuildData.data_donate_box_fun", 1)[0]
        actual = {int(key): int(value) for key, value in re.findall(
            r"\[(\d+)\]\s*=\s*\{box_val=(\d+)", body)}
        self.assertEqual(BOX_THRESHOLDS, actual)

    def test_new_runtime_is_packaged_in_both_manifests(self):
        import build_exe
        import build_release
        self.assertIn("donation_runtime", build_exe.HIDDEN)
        self.assertIn("donation_runtime.py", build_release.RUNTIME)


if __name__ == "__main__":
    unittest.main()
