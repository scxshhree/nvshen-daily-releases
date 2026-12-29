"""Guild-war fixtures do not alter actual strongholds, rewards or accounts."""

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
import task_feature as TF
import guildwar_runtime as GW
import nvshen_bot as NB


ROLE = {"rid": 7, "srv_id": "fixture"}


def box(order, rid=0, sid=""):
    return {"order": order, "rid": rid, "sid": sid, "name": "",
            "item_id": 10 if rid else 0, "item_num": 50 if rid else 0}


def result(won=1):
    return {"result": won, "timer": 10, "item_rewards": [], "all_dps": 100,
            "best_partner": 42, "bid": 10512, "lev": 200, "star": 12,
            "use_skin": 0, "target_role_name": "", "hurt_statistics": [],
            "replay_id": 123}


class WarSession:
    def __init__(self):
        self.phase = {"status": 4, "flag": 1, "start_time": 900, "end_time": 2000}
        self.seats = [
            {"pos": pos, "rid": 100 + pos, "srv_id": "enemy", "name": "",
             "hp": 3, "hp_max": 3, "power": pos * 100, "status": 0,
             "relic_def_count": 0} for pos in (1, 2)]
        self.info = {"count": 0, "result": 0, "g_id": 10, "g_sid": "enemy",
                     "defense": self.seats, "ranks": [], "gname1": "", "gname2": "",
                     "hp1": 10, "hp2": 6, "buff_lev1": 0}
        self.boxes = {"result": 1, "status": 1, "end_time": 2000,
                      "guild_war_box": [box(order) for order in range(1, 9)]}
        self.calls, self.overrides = [], {}
        self.stop, self.cancel_after = False, None
        self.confirm_box, self.confirm_battle, self.won = True, True, 1
        self.cli = SimpleNamespace(frames=[], sock=object(), codec=None,
                                   send=Mock(), now=lambda: 1000, pump=self.pump)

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
        elif command == 24204:
            reply = self.phase
        elif command == 24200:
            reply = self.info
        elif command == 24208:
            reply = {"hp": 10, "avg_power": 100, "defense": []}
        elif command == 24213:
            reply = {"ranks": []}
        elif command == 24220:
            reply = self.boxes
        elif command == 24221:
            reply = {"result": 1, "msg": ""}
            if self.confirm_box:
                selected = next(row for row in self.boxes["guild_war_box"]
                                if row["order"] == values["order"])
                selected.update(box(values["order"], ROLE["rid"], ROLE["srv_id"]))
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 24201:
            reply = next(row for row in self.seats if row["pos"] == values["pos"])
        elif command == 24202:
            reply = {"code": 1, "count": self.info["count"] + 1, "msg": ""}
            self.cli.frames.append((24202, copy.deepcopy(reply)))
            self.cli.frames.append((24203, result(self.won)))
            if self.confirm_battle:
                self.info["count"] += 1
                if self.won:
                    seat = next(row for row in self.seats if row["pos"] == values["pos"])
                    seat["hp"] -= values["hp"]
            return reply
        else:
            raise AssertionError("Unexpected fixture command: " + str(command))
        reply = copy.deepcopy(reply)
        self.cli.frames.append((command, reply))
        return reply

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class GuildwarRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None, role=ROLE):
        params = {"claim_box": False, "fight": False, "dry_run": False}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session), patch.object(TF.time, "sleep"):
            return TF.mk_guildwar().run(
                SimpleNamespace(cli=session.cli, role=role),
                {"params": {"guildwar": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_bad_phase_is_failure_not_idle(self):
        for reply in (None, {}, dict(WarSession().phase, status=True),
                      dict(WarSession().phase, flag=7),
                      dict(WarSession().phase, _trailing=1)):
            session = WarSession()
            session.overrides[24204] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertEqual(session.commands(), [24204])

    def test_invalid_parameters_and_identity_fail_without_network(self):
        for params, role in (({"fight": "false"}, ROLE), ({"claim_box": 1}, ROLE),
                             ({"dry_run": 0}, ROLE), ({"difficulty": 0}, ROLE),
                             ({"difficulty": True}, ROLE), ({"max_fight": -1}, ROLE),
                             ({}, None), ({}, {"rid": 7})):
            session = WarSession()
            with self.subTest(params=params, role=role):
                self.assertFalse(self.run_task(session, params, role).ok)
                self.assertEqual(session.calls, [])

    def test_missing_active_details_or_rewards_are_not_successful_empty(self):
        for command, reply in ((24200, None), (24200, {}),
                               (24208, None), (24213, None),
                               (24220, None), (24220, {})):
            session = WarSession()
            session.overrides[command] = reply
            with self.subTest(command=command):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(24221, session.commands())
                self.assertNotIn(24202, session.commands())

    def test_one_box_only_and_independent_ownership_confirmation(self):
        session = WarSession()
        output = self.run_task(session, {"claim_box": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(24221), 1)
        self.assertEqual(session.commands().count(24220), 2)
        self.assertEqual(output.replies[0]["claimed"], 1)

    def test_already_opened_in_late_box_slot_is_not_reopened(self):
        session = WarSession()
        session.boxes["guild_war_box"][-1] = box(8, ROLE["rid"], ROLE["srv_id"])
        output = self.run_task(session, {"claim_box": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertNotIn(24221, session.commands())

    def test_same_role_id_other_server_is_not_own_box(self):
        session = WarSession()
        session.boxes["guild_war_box"][0] = box(1, ROLE["rid"], "other")
        output = self.run_task(session, {"claim_box": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertIn((24221, {"order": 2}), session.calls)

    def test_expired_ineligible_or_empty_boxes_do_not_claim(self):
        for changes in ({"end_time": 999}, {"status": 0}, {"guild_war_box": []}):
            session = WarSession()
            session.boxes.update(changes)
            with self.subTest(changes=changes):
                output = self.run_task(session, {"claim_box": True})
                self.assertTrue(output.ok, output.detail)
                self.assertNotIn(24221, session.commands())

    def test_unknown_rejected_or_fake_code_only_claim_never_retries(self):
        for reply in (None, {}, {"result": 0}, {"code": 1}, {"result": True},
                      {"result": 1, "_trailing": 1}, OSError()):
            session = WarSession()
            session.overrides[24221] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session, {"claim_box": True, "fight": True})
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(24221), 1)
                self.assertNotIn(24202, session.commands())

    def test_box_acceptance_without_ownership_is_failure_not_another_box(self):
        session = WarSession()
        session.confirm_box = False
        output = self.run_task(session, {"claim_box": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands().count(24221), 1)

    def test_duplicate_box_ids_or_missing_owner_server_block_claim(self):
        for row in (box(1), box(9, 7, "")):
            session = WarSession()
            session.boxes["guild_war_box"].append(row)
            with self.subTest(row=row):
                self.assertFalse(self.run_task(session, {"claim_box": True}).ok)
                self.assertNotIn(24221, session.commands())

    def test_closed_or_unmatched_phase_never_queries_enemies_or_challenges(self):
        for changes in ({"status": 1, "flag": 0}, {"status": 2, "flag": 0},
                        {"status": 3}, {"status": 5}, {"flag": 0}):
            session = WarSession()
            session.phase.update(changes)
            with self.subTest(changes=changes):
                output = self.run_task(session, {"fight": True})
                self.assertTrue(output.ok, output.detail)
                self.assertNotIn(24202, session.commands())

    def test_dry_preview_never_claims_or_challenges(self):
        session = WarSession()
        output = self.run_task(session, {"fight": True, "claim_box": True, "dry_run": True})
        self.assertTrue(output.ok)
        self.assertEqual(output.done, 0)
        self.assertNotIn(24221, session.commands())
        self.assertNotIn(24202, session.commands())

    def test_zero_budget_and_used_server_limit_never_challenges(self):
        for params, count in (({"max_fight": 0}, 0), ({}, 2)):
            session = WarSession()
            session.info["count"] = count
            with self.subTest(params=params, count=count):
                output = self.run_task(session, dict(params, fight=True))
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, 0)
                self.assertNotIn(24202, session.commands())

    def test_busy_or_unknown_combat_never_starts(self):
        for reply in (None, {}, {"is_in_combat": True}, {"is_in_combat": 1}):
            session = WarSession()
            session.overrides[20030] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertNotIn(24202, session.commands())

    def test_difficulty_filters_hp_and_ignores_attacked_or_destroyed_seats(self):
        session = WarSession()
        session.seats[0].update(hp=1)
        output = self.run_task(session, {"fight": True, "difficulty": 2})
        self.assertTrue(output.ok, output.detail)
        self.assertIn((24202, {"pos": 2, "hp": 2, "flag": 0}), session.calls)
        for changes in ({"status": 1}, {"hp": 0, "status": 2}):
            session = WarSession()
            for row in session.seats:
                row.update(changes)
            with self.subTest(changes=changes):
                output = self.run_task(session, {"fight": True})
                self.assertTrue(output.ok, output.detail)
                self.assertNotIn(24202, session.commands())

    def test_accepted_battle_without_settlement_never_counts_or_retries(self):
        session = WarSession()
        with patch.object(DR, "wait_battle", return_value=None):
            output = self.run_task(session, {"fight": True, "max_fight": 2})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands().count(24202), 1)

    def test_settled_battle_requires_new_server_count(self):
        session = WarSession()
        session.confirm_battle = False
        output = self.run_task(session, {"fight": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(24202), 1)

    def test_rejected_or_unknown_battle_never_retries_or_waits(self):
        for reply in (None, {}, {"code": 0, "count": 0}, {"code": True, "count": 1},
                      {"code": 1}, {"code": 1, "count": True}):
            session = WarSession()
            session.overrides[24202] = reply
            with self.subTest(reply=reply), patch.object(DR, "wait_battle") as wait:
                output = self.run_task(session, {"fight": True, "max_fight": 2})
                self.assertFalse(output.ok)
                self.assertEqual(session.commands().count(24202), 1)
                wait.assert_not_called()

    def test_two_confirmed_battles_share_global_budget_and_refresh_target(self):
        session = WarSession()
        output = self.run_task(session, {"fight": True, "max_fight": 2, "difficulty": 3})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 2)
        self.assertEqual([values["pos"] for cmd, values in session.calls if cmd == 24202],
                         [1, 2])

    def test_settled_loss_is_not_a_win_or_permission_to_repeat(self):
        session = WarSession()
        session.won = 0
        output = self.run_task(session, {"fight": True, "max_fight": 2})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(output.replies[0]["wins"], 0)
        self.assertEqual(session.commands().count(24202), 1)

    def test_claimed_box_survives_later_battle_failure_as_partial_count(self):
        session = WarSession()
        session.overrides[24202] = None
        output = self.run_task(session, {"claim_box": True, "fight": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertEqual(output.replies[0]["claimed"], 1)

    def test_cancel_stops_after_every_read_or_mutation(self):
        for command in (None, 24204, 24200, 24208, 24213, 24220, 24221, 20030, 24201, 24202):
            session = WarSession()
            session.stop = command is None
            session.cancel_after = command
            with self.subTest(command=command):
                output = self.run_task(session, {"claim_box": True, "fight": True})
                self.assertFalse(output.ok)
                self.assertEqual(session.commands()[-1:] if command else session.commands(),
                                 [command] if command else [])

    def test_changed_period_or_reward_owner_is_not_confirmed(self):
        for change in ("period", "type", "owner", "reward"):
            session = WarSession()
            before = copy.deepcopy(session.boxes)
            after = copy.deepcopy(before)
            after["guild_war_box"][0] = box(1, ROLE["rid"], ROLE["srv_id"])
            if change == "period":
                after["end_time"] += 1
            elif change == "type":
                after["result"] = 0
            elif change == "owner":
                after["guild_war_box"][0]["sid"] = "other"
            else:
                after["guild_war_box"][0]["item_num"] = 0
            session.overrides[24220] = [before, after]
            with self.subTest(change=change):
                output = self.run_task(session, {"claim_box": True})
                self.assertFalse(output.ok, output.detail)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(24221), 1)

    def test_phase_match_count_and_target_races_block_challenge(self):
        for change in ("phase", "period", "match", "count", "target"):
            session = WarSession()
            if change in ("phase", "period"):
                phase = copy.deepcopy(session.phase)
                phase["status" if change == "phase" else "end_time"] += 1
                session.overrides[24204] = [copy.deepcopy(session.phase), phase]
            elif change in ("match", "count"):
                fresh = copy.deepcopy(session.info)
                fresh["g_id" if change == "match" else "count"] += 1
                session.overrides[24200] = [copy.deepcopy(session.info), fresh]
            else:
                session.overrides[24201] = dict(session.seats[0], rid=99)
            with self.subTest(change=change):
                output = self.run_task(session, {"fight": True})
                self.assertFalse(output.ok, output.detail)
                self.assertNotIn(24202, session.commands())

    def test_settlement_for_replaced_enemy_is_partial_not_verified_win(self):
        session = WarSession()
        fresh = copy.deepcopy(session.info)
        after = copy.deepcopy(fresh)
        after["count"] += 1
        after["defense"][0].update(hp=0, rid=999)
        session.overrides[24200] = [copy.deepcopy(fresh), fresh, after]
        output = self.run_task(session, {"fight": True})
        self.assertFalse(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(24202), 1)

    def test_real_codec_coalesced_acceptance_playback_and_dedicated_settlement(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((24203, result()))
        session = WarSession()
        original = client.send
        commands = []

        def packet(command, data):
            body = codec.enc_fields(codec.recv[str(command)], data)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, values=None, **options):
            commands.append(command)
            original(command, values, **options)
            if command in (20001, 20019, 20005):
                return
            reply = session.send(command, values, **options)
            frames = packet(command, reply)
            if command == 24202:
                frames += packet(20027, {"combat_type": 16})
                frames += packet(20002, {"combat_type": 16})
                frames += packet(20004, {"combat_type": 16})
                frames += packet(24203, result())
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), patch.object(client, "now", return_value=1000), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            output = TF.mk_guildwar().run(
                SimpleNamespace(cli=client, role=ROLE),
                {"params": {"guildwar": {"fight": True, "claim_box": False}},
                 "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(commands.count(24202), 1)
        self.assertEqual(commands[-4:], [20001, 20019, 20005, 24200])


class GuildwarSettlementTests(unittest.TestCase):
    def test_dedicated_result_only_settles_type_16_and_preserves_schema(self):
        for combat_type in (3, 11, 16, 17, 43):
            session = WarSession()
            session.cli.frames = [(24203, result())]
            output = DR.wait_battle(session.cli, 0, timeout=0.01, combat_type=combat_type)
            with self.subTest(combat_type=combat_type):
                if combat_type == 16:
                    self.assertEqual(output["_settlement_cmd"], 24203)
                    self.assertNotIn("combat_type", output)
                else:
                    self.assertIsNone(output)

    def test_malformed_dedicated_result_does_not_settle(self):
        for reply in ({}, dict(result(), result=True), dict(result(), timer=-1),
                      dict(result(), all_dps=True), dict(result(), item_rewards=None),
                      dict(result(), _trailing=1)):
            session = WarSession()
            session.cli.frames = [(24203, reply)]
            with self.subTest(reply=reply):
                self.assertIsNone(DR.wait_battle(session.cli, 0, timeout=0.01, combat_type=16))

    def test_stale_result_is_excluded_and_negative_ready_prevents_settlement(self):
        session = WarSession()
        session.cli.frames = [(24203, result())]
        self.assertIsNone(DR.wait_battle(session.cli, 1, timeout=0.01, combat_type=16))
        session.cli.frames = [(20027, {"combat_type": 16}),
                              (20001, {"code": 0}), (24203, result())]
        self.assertIsNone(DR.wait_battle(session.cli, 0, timeout=0.01, combat_type=16))
        session.cli.send.assert_called_once_with(20001, {}, sign=False)


class GuildwarContracts(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("guildwar_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_guard_blocks_combat_purchases_formation_and_repeat_claim(self):
        audit = self.audit()
        counts, blocked, original = Counter(), [], Mock()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        client = SimpleNamespace(codec=codec)
        send = audit.guildwar_check_sender(original, counts, blocked)
        for cmd in (24201, 24202, 11211, 11212, 20008, 20062, 10406, 21312):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                send(client, cmd, b"")
        for cmd in (24204, 24200, 24208, 24213, 24220):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                send(client, cmd, b"\x00")
            send(client, cmd, b"")
        for body in (b"", b"\x00\x00", b"\x00\x01\x00"):
            with self.subTest(body=body), self.assertRaises(PermissionError):
                send(client, 24221, body)
        send(client, 24221, codec.enc_fields(codec.send["24221"], {"order": 1}))
        with self.assertRaises(PermissionError):
            send(client, 24221, b"\x00\x02")
        self.assertEqual(counts[24221], 1)
        self.assertEqual(original.call_count, 6)

    def test_invalid_audit_scope_stops_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(guildwar_check=True, tasks="guildwar", inspect="", execute=False)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "公會戰"):
                audit.run(args)
            saved.assert_not_called()

    def test_shared_reward_only_and_chain_aliases_obey_one_box_contract(self):
        import modes_new as MN
        from test_chains_runtime import FakeBot
        for mode in ("shared", "chain", "mixed"):
            session = WarSession()
            with self.subTest(mode=mode):
                if mode == "shared":
                    output = GW.run_guildwar_box(session, ROLE)
                elif mode == "mixed":
                    from test_guildbox_runtime import boss, orders
                    session.cli.codec = NB.Codec(json.loads(
                        Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))
                    session.overrides.update({21300: boss(), 23800: orders()})
                    with patch.object(TF, "make_r", return_value=session):
                        output = TF.mk_guildbox().run(
                            SimpleNamespace(role=ROLE),
                            {"params": {"guildbox": {"claim_war": True, "claim_voyage": False,
                                                      "dry_run": False}}, "log": lambda _: None})
                else:
                    after = copy.deepcopy(session.boxes)
                    after["guild_war_box"][0] = box(1, 7, "fixture")
                    bot = FakeBot({24220: [session.boxes, after], 24221: [{"result": 1}]})
                    bot.role = ROLE
                    self.assertEqual(MN.guildwar_box(bot), 1)
                    self.assertEqual([cmd for cmd, _ in bot.calls], [24220, 24221, 24220])
                    continue
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, 1)
                self.assertEqual(session.commands().count(24221), 1)

    def test_shared_reward_preview_and_cancellation_never_claim(self):
        for dry, cancelled in ((True, False), (False, True)):
            session = WarSession()
            with self.subTest(dry=dry, cancelled=cancelled):
                output = GW.run_guildwar_box(session, ROLE, dry=dry, stop=lambda: cancelled)
                self.assertEqual(output.ok, not cancelled)
                self.assertEqual(output.done, 0)
                self.assertNotIn(24221, session.commands())

    def test_distribution_and_ui_budget_contract(self):
        import build_exe
        import build_release
        import task_config as TC
        self.assertIn("guildwar_runtime", build_exe.HIDDEN)
        self.assertIn("guildwar_runtime.py", build_release.RUNTIME)
        options = {row["name"]: row for row in TC.TASK_PARAMS["guildwar"]["params"]}
        self.assertEqual(options["max_fight"]["min"], 0)
        self.assertEqual(options["max_fight"]["max"], GW.CHALLENGE_LIMIT)
        self.assertIs(options["fight"]["default"], False)

    def test_coverage_requires_confirmed_box_or_settlement_not_state_read(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_feature_coverage.py"
        spec = importlib.util.spec_from_file_location("guildwar_coverage_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        self.assertFalse(module.has_action_evidence("guildwar", {
            "guildwarVerification": [{"claimed": 0, "fights": 0, "attempted": 0}]}))
        self.assertTrue(module.has_action_evidence("guildwar", {
            "guildwarVerification": [{"claimed": 1, "fights": 0}]}))
        self.assertTrue(module.has_action_evidence("guildwar", {
            "guildwarVerification": [{"claimed": 0, "fights": 1}]}))


if __name__ == "__main__":
    unittest.main()
