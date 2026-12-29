"""Trial-realm fixtures never spend real attempts or change saved teams."""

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
import nvshen_bot as NB


def state(**changes):
    value = {"round": 1, "difficulty": 1, "order": 1, "order_type": 1,
             "round_combat": 0, "round_boss": 0, "count": 2, "buy_count": 0,
             "endtime": 2000, "hp_per": 100000, "status": 0}
    return dict(value, **changes)


def formation(**changes):
    return dict({"type": 21, "formation_type": 1, "hallows_id": 0,
                 "pos_info": [{"pos": 1, "id": 101}, {"pos": 2, "id": 102}]},
                **changes)


class RealmSession:
    def __init__(self):
        self.info = state()
        self.team = formation()
        self.calls, self.overrides = [], {}
        self.confirm_claim, self.confirm_battle = True, True
        self.won, self.cancel_after, self.stop = 1, None, False
        self.cli = SimpleNamespace(frames=[], sock=object(), send=Mock(),
                                   now=lambda: 1000, pump=self.pump)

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
        elif command == 25410:
            reply = self.info
        elif command == 25414:
            reply = {"p_list": []}
        elif command == 25412:
            reply = {"code": 1, "msg": ""}
            if self.confirm_claim:
                self.info["status"] = 2
        elif command == 25413:
            reply = {"code": 1, "msg": ""}
            self.cli.frames.extend([(25413, reply), (20006, {"combat_type": 29,
                                                           "result": self.won})])
            if self.confirm_battle:
                self.info["count"] -= 1
                self.info["round_combat"] += 1
                if self.won:
                    self.info["order"] += 1
                    self.info["round_boss"] += 1
                else:
                    self.info["hp_per"] -= 10000
        elif command == 20030:
            reply = {"is_in_combat": 0}
        elif command == 11211:
            reply = self.team
        else:
            raise AssertionError("Unexpected fixture command " + str(command))
        reply = copy.deepcopy(reply)
        self.cli.frames.append((command, reply))
        return reply

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class RealmRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None):
        params = {"fight": False, "claim": False, "dry_run": False}
        params.update(options or {})
        with patch.object(TF, "make_r", return_value=session):
            return TF.mk_trial().run(
                SimpleNamespace(cli=session.cli),
                {"params": {"trial": params}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_malformed_state_is_failure_not_closed_activity(self):
        for reply in (None, {}, state(count=True), state(hp_per=100001),
                      state(status=3), state(_trailing=1)):
            session = RealmSession()
            session.overrides[25410] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertFalse(output.idle)
                self.assertEqual(session.commands(), [25410])

    def test_bad_options_fail_before_network(self):
        for options in ({"fight": 1}, {"claim": "false"}, {"dry_run": 0},
                        {"wait_seconds": True}, {"wait_seconds": 0}):
            session = RealmSession()
            with self.subTest(options=options):
                self.assertFalse(self.run_task(session, options).ok)
                self.assertEqual(session.calls, [])

    def test_expired_period_sends_no_claim_or_challenge(self):
        session = RealmSession()
        session.info.update(endtime=1000, status=0)
        output = self.run_task(session, {"claim": True, "fight": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands(), [25410])

    def test_ready_reward_after_countdown_is_still_claimed_like_client_button(self):
        session = RealmSession()
        session.info.update(endtime=999, status=1)
        output = self.run_task(session, {"claim": True, "fight": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands(), [25410, 25412, 25410])

    def test_disabled_fight_and_preview_never_mutate(self):
        for options in ({"fight": False}, {"fight": True, "dry_run": True}):
            session = RealmSession()
            session.info["status"] = 1
            with self.subTest(options=options):
                output = self.run_task(session, dict(options, claim=True, dry_run=True))
                self.assertTrue(output.ok, output.detail)
                self.assertNotIn(25412, session.commands())
                self.assertNotIn(25413, session.commands())
                self.assertEqual(output.done, 0)

    def test_only_ready_box_is_claimed_and_rechecked(self):
        for status in (0, 1, 2):
            session = RealmSession()
            session.info["status"] = status
            with self.subTest(status=status):
                output = self.run_task(session, {"claim": True})
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, int(status == 1))
                self.assertEqual(session.commands().count(25412), int(status == 1))
                if status == 1:
                    self.assertEqual(session.commands().count(25410), 2)

    def test_unknown_rejected_claim_never_falls_back_or_challenges(self):
        for reply in (None, {}, {"flag": 1}, {"code": True}, {"code": 0}, OSError()):
            session = RealmSession()
            session.info["status"] = 1
            session.overrides[25412] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session, {"claim": True, "fight": True})
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(25412), 1)
                self.assertNotIn(25413, session.commands())

    def test_claim_needs_same_period_and_new_claimed_state(self):
        for change in ("unchanged", "period", "difficulty", "round", "order"):
            session = RealmSession()
            session.info["status"] = 1
            before = copy.deepcopy(session.info)
            after = dict(before, status=2)
            if change == "unchanged":
                after["status"] = 1
            else:
                after[{"period": "endtime"}.get(change, change)] += 1
            session.overrides[25410] = [before, after]
            with self.subTest(change=change):
                output = self.run_task(session, {"claim": True})
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(25412), 1)

    def test_zero_attempts_or_completed_period_do_not_challenge_or_buy(self):
        for changes in ({"count": 0}, {"status": 1}, {"status": 2},
                        {"order": 16, "hp_per": 0}):
            session = RealmSession()
            session.info.update(changes)
            with self.subTest(changes=changes):
                output = self.run_task(session, {"fight": True})
                self.assertTrue(output.ok, output.detail)
                self.assertNotIn(25413, session.commands())
                self.assertNotIn(25411, session.commands())

    def test_missing_or_invalid_used_partner_state_blocks_challenge(self):
        for reply in (None, {}, {"p_list": [{"id": 101, "count": True}]},
                      {"p_list": [{"id": 101, "count": 1}, {"id": 101, "count": 2}]}):
            session = RealmSession()
            session.overrides[25414] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertNotIn(25413, session.commands())

    def test_wrong_or_missing_saved_formation_never_borrows_another_team(self):
        for team in (None, {}, formation(type=1), formation(formation_type=0),
                     formation(pos_info=[]), formation(formation_type=11),
                     formation(pos_info=[{"pos": 1, "id": 101}, {"pos": 2, "id": 101}])):
            session = RealmSession()
            session.team = team
            with self.subTest(team=team):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertNotIn(25413, session.commands())
                self.assertNotIn(11212, session.commands())

    def test_busy_or_unknown_combat_blocks_challenge(self):
        for reply in (None, {}, {"is_in_combat": True}, {"is_in_combat": 1}):
            session = RealmSession()
            session.overrides[20030] = reply
            with self.subTest(reply=reply):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertNotIn(25413, session.commands())

    def test_changed_count_target_or_period_before_challenge_stops(self):
        for key in ("count", "order", "endtime", "difficulty", "round", "hp_per"):
            session = RealmSession()
            fresh = copy.deepcopy(session.info)
            fresh[key] -= 1
            session.overrides[25410] = [copy.deepcopy(session.info), fresh]
            with self.subTest(key=key):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertNotIn(25413, session.commands())

    def test_acceptance_without_settlement_is_not_completion_or_retry(self):
        session = RealmSession()
        with patch.object(DR, "wait_battle", return_value=None):
            output = self.run_task(session, {"fight": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands().count(25413), 1)

    def test_unknown_rejected_challenge_is_not_retried(self):
        for reply in (None, {}, {"flag": 1}, {"code": True}, {"code": 0}):
            session = RealmSession()
            session.overrides[25413] = reply
            with self.subTest(reply=reply), patch.object(DR, "wait_battle") as wait:
                output = self.run_task(session, {"fight": True})
                self.assertFalse(output.ok)
                self.assertEqual(session.commands().count(25413), 1)
                wait.assert_not_called()

    def test_one_settled_win_requires_new_count_and_stage(self):
        session = RealmSession()
        output = self.run_task(session, {"fight": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertIn((11211, {"type": 21}), session.calls)
        self.assertEqual(session.commands().count(25413), 1)
        self.assertNotIn(11212, session.commands())

    def test_settled_loss_counts_once_preserves_partial_hp_and_never_retries(self):
        session = RealmSession()
        session.won = 0
        output = self.run_task(session, {"fight": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.info["order"], 1)
        self.assertEqual(session.commands().count(25413), 1)

    def test_settlement_without_independent_progress_is_partial_failure(self):
        session = RealmSession()
        session.confirm_battle = False
        output = self.run_task(session, {"fight": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(25413), 1)

    def test_other_combat_result_cannot_settle_this_attempt(self):
        session = RealmSession()
        with patch.object(DR, "wait_battle", return_value={"combat_type": 3, "result": 1}):
            output = self.run_task(session, {"fight": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)

    def test_cancellation_stops_every_following_read_or_mutation(self):
        for cmd in (None, 25410, 25414, 20030, 11211, 25413):
            session = RealmSession()
            session.stop = cmd is None
            session.cancel_after = cmd
            with self.subTest(cmd=cmd):
                self.assertFalse(self.run_task(session, {"fight": True}).ok)
                self.assertEqual(session.commands()[-1:] if cmd else session.commands(),
                                 [cmd] if cmd else [])

    def test_real_codec_coalesced_acceptance_playback_ignores_stale_settlement(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((20006, {"combat_type": 29, "result": 1}))
        session = RealmSession()
        original = client.send
        commands = []

        def packet(command, reply):
            body = codec.enc_fields(codec.recv[str(command)], reply)
            return struct.pack(">IH", len(body) + 2, command) + body

        def send(command, values=None, **options):
            commands.append(command)
            original(command, values, **options)
            if command in (20001, 20019, 20005):
                return
            reply = session.send(command, values, **options)
            frames = packet(command, reply)
            if command == 25413:
                frames += packet(20006, {"combat_type": 3, "result": 1})
                frames += packet(20027, {"combat_type": 29})
                frames += packet(20002, {"combat_type": 29})
                frames += packet(20004, {"combat_type": 29})
                frames += packet(20006, {"combat_type": 29, "result": 1})
            remote.sendall(frames)

        with patch.object(client, "send", side_effect=send), patch.object(client, "now", return_value=1000), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            output = TF.mk_trial().run(
                SimpleNamespace(cli=client),
                {"params": {"trial": {"fight": True, "claim": False}}, "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(commands.count(25413), 1)
        self.assertEqual(commands[-4:], [20001, 20019, 20005, 25410])

    def test_false_or_cross_period_battle_progress_is_partial_failure(self):
        for key in ("endtime", "round", "difficulty", "count", "buy_count",
                    "round_combat", "round_boss", "order"):
            session = RealmSession()
            before = copy.deepcopy(session.info)
            after = state(count=1, round_combat=1, round_boss=1, order=2)
            after[key] += 1
            session.overrides[25410] = [copy.deepcopy(before), before, after]
            with self.subTest(key=key):
                output = self.run_task(session, {"fight": True})
                self.assertFalse(output.ok, output.detail)
                self.assertEqual(output.done, 1)
                self.assertEqual(session.commands().count(25413), 1)

    def test_claim_cancellation_before_recheck_is_not_confirmed(self):
        session = RealmSession()
        session.info["status"] = 1
        session.cancel_after = 25412
        output = self.run_task(session, {"claim": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands(), [25410, 25412])

    def test_disabled_fight_does_not_query_or_modify_formation(self):
        session = RealmSession()
        output = self.run_task(session)
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.commands(), [25410])


class RealmContracts(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("realm_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_live_guard_blocks_battle_purchase_formation_and_second_claim(self):
        audit = self.audit()
        original, counts, blocked = Mock(), Counter(), []
        send = audit.realm_check_sender(original, counts, blocked)
        for command in (25411, 25413, 25414, 11211, 11212, 20008, 20062, 10406):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                send(object(), command, b"")
        for command in (25410, 25412):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                send(object(), command, b"\x00")
        send(object(), 25410, b"")
        send(object(), 25412, b"")
        with self.assertRaises(PermissionError):
            send(object(), 25412, b"")
        self.assertEqual(original.call_count, 2)
        self.assertEqual(counts, Counter({25410: 1, 25412: 1}))

    def test_invalid_live_scope_stops_before_credentials(self):
        audit = self.audit()
        args = SimpleNamespace(realm_check=True, tasks="trial", inspect="", execute=False)
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "試煉之境"):
                audit.run(args)
            saved.assert_not_called()

    def test_legacy_cli_forwards_context_and_keeps_fight_disabled(self):
        import battle_modes as BM
        import task_config as TC
        import task_registry as R
        import task_runner as TR
        bot = SimpleNamespace(log=Mock())
        result = R.TaskResult(True, 0, "fixture")
        task = SimpleNamespace(run=Mock(return_value=result))
        saved = {"trial": {"fight": False, "claim": True, "dry_run": False}}
        with patch.object(TR, "build_tasks", return_value={"trial": task}), \
                patch.object(TC, "load_params", return_value=saved):
            self.assertIs(BM.cmd_trial(bot), result)
            self.assertIs(task.run.call_args.args[1]["params"], saved)
            ctx = {"params": {"trial": {"fight": False}}, "stop": lambda: True}
            self.assertIs(BM.cmd_trial(bot, ctx), result)
            self.assertIs(task.run.call_args.args[1], ctx)

    def test_distribution_and_saved_default_contract(self):
        import build_exe
        import build_release
        import task_config as TC
        self.assertIn("limitexercise_runtime", build_exe.HIDDEN)
        self.assertIn("limitexercise_runtime.py", build_release.RUNTIME)
        options = {row["name"]: row["default"] for row in TC.TASK_PARAMS["trial"]["params"]}
        self.assertIs(options["fight"], False)
        self.assertIs(options["claim"], True)

    def test_formation_and_hp_contract_match_primary_client(self):
        import re
        import limitexercise_runtime as LE
        root = Path(__file__).resolve().parents[1]
        raw = (root / "src_lua/game/partner/partner_const.lua").read_text(encoding="utf-8")
        self.assertEqual(int(re.search(r"LimitExercise\s*=\s*(\d+)", raw)[1]), LE.FORMATION_TYPE)
        raw = (root / "src_lua/game/limitexercise/view/limitexercise_change_window.lua").read_text(encoding="utf-8")
        self.assertIn("cur_hp*0.001", raw)
        raw = (root / "src_lua/config/combat_type_data.lua").read_text(encoding="utf-8")
        self.assertRegex(raw, r'\[29\].*?max_partner_num=5')

    def test_coverage_requires_real_reward_or_settlement_not_state(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_feature_coverage.py"
        spec = importlib.util.spec_from_file_location("realm_coverage_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        self.assertFalse(module.has_action_evidence("trial", {
            "realmVerification": [{"claimed": 0, "settled": 0}]}))
        self.assertTrue(module.has_action_evidence("trial", {
            "realmVerification": [{"claimed": 1, "settled": 0}]}))
        self.assertTrue(module.has_action_evidence("trial", {
            "realmVerification": [{"claimed": 0, "settled": 1}]}))


if __name__ == "__main__":
    unittest.main()
