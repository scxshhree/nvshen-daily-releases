"""Mixed guild rewards: no real spending and no saved-account access."""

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

import task_feature as TF
import nvshen_bot as NB


ROLE = {"rid": 7, "srv_id": "fixture"}


def order(oid=1, status=3, **changes):
    return dict({"order_id": oid, "order_bid": 10201, "status": status,
                 "end_time": 900, "assign_ids": [{"partner_id": 101 + oid}]}, **changes)


def orders(*rows):
    return {"order_list": list(rows), "free_times": 0, "coin_times": 0}


def boss(**changes):
    return dict({"fid": 1, "max_id": 1, "count": 0, "buy_count": 0,
                 "buff_lev": 0, "buff_end_time": 0, "ref_time": 100,
                 "info": [], "combat_info": [], "worship": 0, "coldtime": 0}, **changes)


class RewardSession:
    def __init__(self):
        self.calls, self.overrides = [], {}
        self.info = boss()
        self.voyage = orders(order())
        self.confirm_voyage, self.confirm_buff, self.confirm_buy = True, True, True
        self.cancel_after, self.stop = None, False
        self.cli = SimpleNamespace(now=lambda: 1000, sock=object(), _transport_err=None,
                                   codec=NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8"))))
        self.bot = SimpleNamespace(cli=self.cli, role=dict(ROLE))
        self.boxes = {"result": 1, "status": 0, "end_time": 2000, "guild_war_box": []}

    def send(self, command, values=None, **options):
        self.calls.append((command, copy.deepcopy(values or {})))
        if command == self.cancel_after:
            self.stop = True
        if command in self.overrides:
            reply = self.overrides[command]
            if isinstance(reply, list):
                reply = reply.pop(0)
            if isinstance(reply, Exception):
                raise reply
        elif command == 24220:
            reply = self.boxes
        elif command == 24221:
            reply = {"result": 1}
            self.boxes["guild_war_box"][0].update(rid=7, sid="fixture", item_id=10, item_num=1)
        elif command == 21300:
            reply = self.info
        elif command == 21305:
            reply = {"code": 1}
            if self.confirm_buff:
                self.info["buff_lev"] += 1
                self.info["buff_end_time"] = 2000
        elif command == 21312:
            reply = {"code": 1, "type": 0, "count": 1,
                     "buy_count": self.info["buy_count"] + 1}
            if self.confirm_buy:
                self.info.update(count=1, buy_count=self.info["buy_count"] + 1)
        elif command == 23800:
            reply = self.voyage
        elif command == 23806:
            reply = {"flag": 1, "msg": "", "order_list": [{"order_id": row["order_id"]}
                                              for row in self.voyage["order_list"]
                                              if row["status"] == 3]}
            if self.confirm_voyage:
                self.voyage["order_list"] = [row for row in self.voyage["order_list"]
                                             if row["status"] != 3]
        else:
            raise AssertionError("Unexpected fixture command " + str(command))
        return copy.deepcopy(reply)

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class GuildboxRuntimeTests(unittest.TestCase):
    def run_task(self, session, options=None):
        ps = {"claim_war": False, "claim_voyage": True, "add_buff": False,
              "buy_count": False, "dry_run": False}
        ps.update(options or {})
        with patch.object(TF, "make_r", return_value=session):
            return TF.mk_guildbox().run(
                SimpleNamespace(role=ROLE),
                {"params": {"guildbox": ps}, "log": lambda _: None,
                 "stop": lambda: session.stop})

    def test_missing_or_malformed_required_state_is_failure(self):
        for command, reply in ((21300, None), (21300, {}), (23800, None),
                               (23800, {}), (23800, orders(order(status=True))),
                               (23800, orders(order(), order()))):
            session = RewardSession()
            session.overrides[command] = reply
            with self.subTest(command=command, reply=reply):
                self.assertFalse(self.run_task(session).ok)
                self.assertNotIn(23806, session.commands())

    def test_only_completed_orders_claimed_and_disappearance_rechecked(self):
        session = RewardSession()
        session.voyage = orders(order(1), order(2), order(3, 1))
        output = self.run_task(session)
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 2)
        self.assertEqual(session.commands().count(23806), 1)
        self.assertEqual(session.commands().count(23800), 2)
        self.assertEqual(session.voyage["order_list"], [order(3, 1)])

    def test_no_completed_orders_or_disabled_claim_sends_no_claim(self):
        for rows, options in (([], {}), ([order(status=1)], {}),
                              ([order(status=2, end_time=2000)], {}),
                              ([order()], {"claim_voyage": False})):
            session = RewardSession()
            session.voyage = orders(*rows)
            with self.subTest(rows=rows, options=options):
                output = self.run_task(session, options)
                self.assertTrue(output.ok, output.detail)
                self.assertEqual(output.done, 0)
                self.assertNotIn(23806, session.commands())

    def test_preview_is_not_a_real_completed_claim(self):
        session = RewardSession()
        output = self.run_task(session, {"dry_run": True, "add_buff": True, "buy_count": True})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertNotIn(23806, session.commands())
        self.assertNotIn(21305, session.commands())
        self.assertNotIn(21312, session.commands())

    def test_rejected_unknown_or_code_fallback_claim_never_counts_or_retries(self):
        for reply in (None, {}, {"flag": 0}, {"code": 1}, {"flag": True}, OSError()):
            session = RewardSession()
            session.overrides[23806] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
                self.assertEqual(session.commands().count(23806), 1)

    def test_claim_needs_valid_matching_ack_ids_and_fresh_disappearance(self):
        for reply in ({"flag": 1}, {"flag": 1, "order_list": []},
                      {"flag": 1, "order_list": [{"order_id": 99}]},
                      {"flag": 1, "order_list": [{"order_id": 1}, {"order_id": 1}]}):
            session = RewardSession()
            session.overrides[23806] = reply
            with self.subTest(reply=reply):
                output = self.run_task(session)
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)
        session = RewardSession()
        session.confirm_voyage = False
        self.assertFalse(self.run_task(session).ok)

    def test_partial_ack_can_confirm_subset_without_reclaiming_remaining(self):
        session = RewardSession()
        session.voyage = orders(order(1), order(2))
        session.overrides[23806] = {"flag": 1, "msg": "", "order_list": [{"order_id": 1}]}
        session.overrides[23800] = [copy.deepcopy(session.voyage), orders(order(2))]
        output = self.run_task(session)
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)
        self.assertEqual(session.commands().count(23806), 1)

    def test_invalid_options_fail_before_network(self):
        for options in ({"add_buff": 1}, {"buy_count": "false"}, {"dry_run": 0},
                        {"claim_war": "true"}, {"claim_voyage": 1}):
            session = RewardSession()
            with self.subTest(options=options):
                self.assertFalse(self.run_task(session, options).ok)
                self.assertEqual(session.calls, [])

    def test_buff_acceptance_needs_same_boss_and_level_increase(self):
        for confirm in (True, False):
            session = RewardSession()
            session.confirm_buff = confirm
            session.voyage = orders()
            with self.subTest(confirm=confirm):
                output = self.run_task(session, {"add_buff": True})
                self.assertEqual(output.ok, confirm)
                self.assertEqual(output.done, int(confirm))
                self.assertEqual(session.commands().count(21305), 1)

    def test_buy_acceptance_needs_type_zero_count_and_independent_increase(self):
        for confirm in (True, False):
            session = RewardSession()
            session.confirm_buy = confirm
            session.voyage = orders()
            with self.subTest(confirm=confirm):
                output = self.run_task(session, {"buy_count": True})
                self.assertEqual(output.ok, confirm)
                self.assertEqual(output.done, int(confirm))
                self.assertIn((21312, {"type": 0}), session.calls)

    def test_no_purchase_with_remaining_attempts(self):
        session = RewardSession()
        session.info["count"] = 1
        session.voyage = orders()
        self.assertTrue(self.run_task(session, {"buy_count": True}).ok)
        self.assertNotIn(21312, session.commands())

    def test_claimed_war_box_survives_later_missing_voyage_as_partial_failure(self):
        session = RewardSession()
        session.boxes.update(status=1, guild_war_box=[
            {"order": 1, "rid": 0, "sid": "", "item_id": 0, "item_num": 0}])
        session.overrides[23800] = None
        output = self.run_task(session, {"claim_war": True})
        self.assertFalse(output.ok)
        self.assertEqual(output.done, 1)

    def test_cancel_after_each_request_stops_following_actions(self):
        for cmd in (None, 24220, 21300, 21305, 21312, 23800, 23806):
            session = RewardSession()
            session.cancel_after = cmd
            session.stop = cmd is None
            with self.subTest(cmd=cmd):
                self.assertFalse(self.run_task(session, {"add_buff": True, "buy_count": True}).ok)
                self.assertEqual(session.commands()[-1:] if cmd else session.commands(),
                                 [cmd] if cmd else [])

    def test_same_boss_period_required_for_buff_and_purchase(self):
        for action in ("add_buff", "buy_count"):
            session = RewardSession()
            before = boss()
            after = boss(fid=2, buff_lev=1, buff_end_time=2000, count=1, buy_count=1)
            session.overrides[21300] = [before, after]
            with self.subTest(action=action):
                output = self.run_task(session, {action: True})
                self.assertFalse(output.ok)
                self.assertEqual(output.done, 0)

    def test_rejected_or_bad_buff_and_purchase_never_retries(self):
        for command, key in ((21305, "add_buff"), (21312, "buy_count")):
            for reply in (None, {}, {"code": True}, {"flag": 1}, {"code": 0}):
                session = RewardSession()
                session.overrides[command] = reply
                with self.subTest(command=command, reply=reply):
                    output = self.run_task(session, {key: True})
                    self.assertFalse(output.ok)
                    self.assertEqual(output.done, 0)
                    self.assertEqual(session.commands().count(command), 1)
                    self.assertNotIn(23806, session.commands())

    def test_real_codec_socket_claim_and_fresh_snapshot_with_stale_prior_reply(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((23806, {"flag": 1, "order_list": [{"order_id": 99}]}))
        session = RewardSession()
        original = client.send
        commands = []

        def send(command, values=None, **options):
            commands.append(command)
            original(command, values, **options)
            reply = session.send(command, values, **options)
            body = codec.enc_fields(codec.recv[str(command)], reply)
            remote.sendall(struct.pack(">IH", len(body) + 2, command) + body)

        with patch.object(client, "send", side_effect=send), patch.object(TF.RShim, "MIN_GAP", 0):
            output = TF.mk_guildbox().run(SimpleNamespace(cli=client, role=ROLE), {
                "params": {"guildbox": {"claim_war": False, "claim_voyage": True}},
                "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 1)
        self.assertEqual(commands, [24220, 21300, 23800, 23806, 23800])


class GuildboxContracts(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("guildbox_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_live_wire_guard_blocks_spending_dispatch_and_duplicate_claim(self):
        audit = self.audit()
        original, counts, blocked = Mock(), Counter(), []
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        client = SimpleNamespace(codec=NB.Codec(schema))
        send = audit.guildbox_check_sender(original, counts, blocked)
        for command in (21305, 21312, 21308, 23802, 23803, 23804, 23809,
                        11212, 20008, 20062, 10406):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                send(client, command, b"")
        for command in (24220, 21300, 23800, 23806):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                send(client, command, b"\x00")
            send(client, command, b"")
        send(client, 24221, b"\x00\x01")
        for command, body in ((23806, b""), (24221, b"\x00\x02")):
            with self.subTest(command=command), self.assertRaises(PermissionError):
                send(client, command, body)
        self.assertEqual(original.call_count, 5)

    def test_invalid_audit_scope_stops_before_account_lookup(self):
        audit = self.audit()
        args = SimpleNamespace(guildbox_check=True, execute=False, tasks="guildbox", inspect="")
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "公會寶箱"):
                audit.run(args)
            saved.assert_not_called()

    def test_dispatch_claim_shared_validation_and_real_counts(self):
        import dispatch_run as D
        for ready in (False, True):
            session = RewardSession()
            if not ready:
                session.voyage = orders()
            with self.subTest(ready=ready):
                result = D.disp_claim(session)
                self.assertTrue(result["ok"])
                self.assertEqual(result["claimed"], int(ready))
                self.assertEqual(session.commands().count(23806), int(ready))

    def test_dispatch_stops_on_unknown_reward_without_sending_orders(self):
        import dispatch_run as D
        session = RewardSession()
        session.overrides[23806] = None
        with patch.object(D, "disp_energy") as energy, \
                patch.object(D, "disp_partners") as partners:
            result = D.dispatch_run(session)
        self.assertFalse(result["ok"])
        self.assertEqual(result["sent"], 0)
        energy.assert_not_called()
        partners.assert_not_called()

    def test_dispatch_preview_does_not_count_planned_rewards(self):
        import dispatch_run as D
        session = RewardSession()
        result = D.disp_claim(session, dry=True)
        self.assertTrue(result["ok"])
        self.assertEqual(result["claimed"], 0)
        self.assertEqual(session.commands(), [23800])

    def test_manifests_names_and_default_spending_disabled(self):
        import build_exe
        import build_release
        import task_config as TC
        self.assertIn("guildbox_runtime", build_exe.HIDDEN)
        self.assertIn("guildbox_runtime.py", build_release.RUNTIME)
        options = {row["name"]: row for row in TC.TASK_PARAMS["guildbox"]["params"]}
        self.assertIn("派遣", options["claim_voyage"]["label"])
        self.assertIs(options["add_buff"]["default"], False)
        self.assertIs(options["buy_count"]["default"], False)


if __name__ == "__main__":
    unittest.main()
