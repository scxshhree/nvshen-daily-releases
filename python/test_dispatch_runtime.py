"""Dispatch fixtures cover real state contracts without saved-account access."""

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

import dispatch_run as D
import dispatch_runtime as R
import nvshen_bot as NB


def order(oid=1, bid=10205, status=1, ids=()):
    return {"order_id": oid, "order_bid": bid, "status": status, "end_time": 2000,
            "assign_ids": [{"partner_id": pid} for pid in ids]}


def partner(pid, star=4, camp=1, power=100):
    return {"partner_id": pid, "bid": 100 + camp, "star": star, "camp_type": camp,
            "power": power, "lev": 100}


class DispatchSession:
    def __init__(self):
        self.orders = [order()]
        self.free, self.coin, self.energy, self.tickets, self.gold = 0, 0, 20000, 0, 1000
        self.roster = [partner(1), partner(2, camp=3), partner(3, camp=2),
                       partner(4, camp=4), partner(5, camp=5)]
        self.calls, self.overrides = [], {}
        self.confirm_send, self.confirm_refresh = True, True
        self.refresh_bid = 10205
        self.stop, self.cancel_after = False, None
        self.cli = SimpleNamespace(now=lambda: 1000, sock=object(), _transport_err=None,
                                   codec=NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8"))))
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 7, "srv_id": "fixture"})
        self.cli.frames = [(10301, {"rid": 7, "srv_id": "fixture", "vip_lev": 0})]
        self.frame = None

    def assets(self, **kwargs):
        return {"energy": self.energy, "gold": self.gold}

    def send(self, command, values=None, **kwargs):
        values = values or {}
        self.calls.append((command, copy.deepcopy(values)))
        if command == self.cancel_after:
            self.stop = True
        if command in self.overrides:
            result = self.overrides[command]
            if isinstance(result, list):
                result = result.pop(0)
            if isinstance(result, Exception):
                raise result
        elif command == 23800:
            result = {"order_list": self.orders, "free_times": self.free, "coin_times": self.coin}
        elif command == 23805:
            result = {"flag": 0}
        elif command == 11000:
            result = {"partners": self.roster}
        elif command == 10500:
            result = {"item_list": [{"base_id": 10002, "quantity": self.tickets}]} if self.tickets else {"item_list": []}
        elif command == 23802:
            result = {"flag": 1, "msg": ""}
            if self.confirm_send:
                row = next(row for row in self.orders if row["order_id"] == values["order_id"])
                row.update(status=2, assign_ids=values["assign_ids"])
                self.energy -= 2000
        elif command == 23804:
            result = {"flag": 1, "msg": ""}
            if self.confirm_refresh:
                if self.free < 2:
                    self.free += 1
                elif self.tickets:
                    self.tickets -= 1
                else:
                    self.coin += 1
                    self.gold -= 30
                self.orders = [order(2, bid=self.refresh_bid)]
        else:
            raise AssertionError("Unexpected fixture command " + str(command))
        return copy.deepcopy(result)

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class DispatchRuntimeTests(unittest.TestCase):
    def run_flow(self, session, **options):
        with patch.object(D.time, "sleep"):
            return D.dispatch_run(session, max_orders=options.pop("max_orders", 1),
                                  allow_refresh=options.pop("allow_refresh", False), **options)

    def test_gold_archive_is_not_a_diamond_order(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10401)]
        output = self.run_flow(session)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 0)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(14001, R.DIAMOND_IDS)
        self.assertNotIn(14001, D.DIAMOND_IDS)

    def test_same_hero_can_satisfy_star_and_camp_without_losing_other_camp(self):
        roster = [partner(1, star=5, camp=2), partner(2, camp=3)]
        pmap = {102: {"camp": 2}, 103: {"camp": 3}}
        selected = D.pick_by_condition(roster, [104, 201, 202], 2, pmap=pmap)
        self.assertEqual(set(selected), {1, 2})

    def test_missing_required_camp_returns_no_invalid_fallback_team(self):
        roster = [partner(1), partner(2), partner(3)]
        self.assertEqual(D.pick_by_condition(roster, [102, 202], 3,
                                            pmap={101: {"camp": 1}}), [])

    def test_unknown_condition_is_not_silently_satisfied(self):
        with self.assertRaises(ValueError):
            D.pick_by_condition([partner(1)], [999], 1)

    def test_duplicate_or_busy_partner_is_never_selected(self):
        roster = [partner(1), partner(1), partner(2, camp=3), partner(3, camp=2)]
        ids = D.pick_by_condition(roster, [102, 200, 202], 3, used={3},
                                 pmap={101: {"camp": 1}, 103: {"camp": 3}, 102: {"camp": 2}})
        self.assertEqual(ids, [])

    def test_send_requires_independent_state_not_flag_alone(self):
        session = DispatchSession()
        session.confirm_send = False
        output = self.run_flow(session)
        self.assertFalse(output["ok"])
        self.assertEqual(output["sent"], 0)
        self.assertEqual(session.commands().count(23802), 1)
        self.assertNotIn(23804, session.commands())

    def test_unknown_or_rejected_send_never_retries_or_refreshes(self):
        for reply in (None, {}, {"flag": 0}, {"flag": True}, {"code": 1}, OSError()):
            session = DispatchSession()
            session.overrides[23802] = reply
            with self.subTest(reply=reply):
                output = self.run_flow(session, max_rounds=3, allow_refresh=True)
                self.assertFalse(output["ok"])
                self.assertEqual(output["sent"], 0)
                self.assertEqual(session.commands().count(23802), 1)
                self.assertNotIn(23804, session.commands())

    def test_dry_preview_never_counts_real_send_refresh_or_claim(self):
        session = DispatchSession()
        output = self.run_flow(session, dry=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 0)
        self.assertEqual(output["refreshed"], 0)
        self.assertEqual(output["claimed"], 0)
        self.assertEqual(output["planned"], 1)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23806, session.commands())

    def test_zero_send_budget_does_not_fetch_roster_or_mutate(self):
        session = DispatchSession()
        output = self.run_flow(session, max_orders=0)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 0)
        self.assertEqual(session.calls, [])

    def test_one_validated_send_uses_fresh_order_and_correct_partners(self):
        session = DispatchSession()
        output = self.run_flow(session)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)
        self.assertGreaterEqual(session.commands().count(23800), 3)
        self.assertEqual(session.commands().count(23802), 1)
        assigned = next(values["assign_ids"] for cmd, values in session.calls if cmd == 23802)
        self.assertEqual(len(assigned), 3)
        self.assertEqual(len({row["partner_id"] for row in assigned}), 3)

    def test_unavailable_priority_order_does_not_hide_feasible_lower_order(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10501), order(2, bid=10205)]
        output = self.run_flow(session, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)
        sent = [values["order_id"] for cmd, values in session.calls if cmd == 23802]
        self.assertEqual(sent, [2])
        self.assertNotIn(23804, session.commands())
        self.assertEqual(session.orders[0]["status"], 1)

    def test_unavailable_first_order_can_fall_through_to_red_non_diamond(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10408), order(2, bid=10502)]
        session.roster = [partner(1, star=6, camp=1), partner(2, camp=2),
                          partner(3, camp=4), partner(4, camp=5)]
        output = self.run_flow(session, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)
        sent = [values["order_id"] for cmd, values in session.calls if cmd == 23802]
        self.assertEqual(sent, [2])
        self.assertNotIn(23804, session.commands())

    def test_all_matching_orders_unavailable_are_preserved_without_refresh(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10501), order(2, bid=10408)]
        output = self.run_flow(session, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertTrue(output["idle"])
        self.assertEqual(output["sent"], 0)
        self.assertEqual(session.commands().count(11000), 1)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())
        self.assertIn("伙伴", output["msg"])

    def test_preview_falls_through_but_never_reuses_its_planned_partners(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10501), order(2, bid=10205), order(3, bid=10205)]
        output = self.run_flow(session, dry=True, max_orders=2, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["planned"], 1)
        self.assertEqual(output["sent"], 0)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())

    def test_feasible_orders_keep_priority_and_do_not_reuse_busy_partners(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10310), order(2, bid=10205)]
        output = self.run_flow(session, max_orders=2, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)
        sent = [values["order_id"] for cmd, values in session.calls if cmd == 23802]
        self.assertEqual(sent, [1])
        self.assertNotIn(23804, session.commands())

    def test_other_order_becoming_busy_invalidates_planning_snapshot(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10501), order(2, bid=10205)]
        before = copy.deepcopy({"order_list": session.orders, "free_times": 0, "coin_times": 0})
        after = copy.deepcopy(before)
        after["order_list"][0].update(status=2, assign_ids=[{"partner_id": 1}])
        session.overrides[23800] = [before, after]
        output = self.run_flow(session, claim_first=False, allow_refresh=True)
        self.assertFalse(output["ok"])
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())

    def test_cancellation_during_feasible_planning_prevents_send(self):
        session = DispatchSession()
        session.orders = [order(1, bid=10501), order(2, bid=10205)]
        original = R.pick_team
        def choose(*args, **options):
            result = original(*args, **options)
            session.stop = True
            return result
        with patch.object(R, "pick_team", side_effect=choose):
            output = self.run_flow(session, allow_refresh=True, stop=lambda: session.stop)
        self.assertFalse(output["ok"])
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())

    def test_connection_change_during_planning_prevents_send(self):
        session = DispatchSession()
        original = R.pick_team
        def choose(*args, **options):
            result = original(*args, **options)
            session.cli = SimpleNamespace(now=lambda: 1000, frames=[])
            return result
        with patch.object(R, "pick_team", side_effect=choose):
            output = self.run_flow(session, allow_refresh=True)
        self.assertFalse(output["ok"])
        self.assertNotIn(23802, session.commands())

    def test_connection_change_during_confirmation_is_not_a_success(self):
        session = DispatchSession()
        original = session.send
        def send(command, values=None, **options):
            result = original(command, values, **options)
            if command == 23800 and 23802 in session.commands():
                session.cli = SimpleNamespace(now=lambda: 1000, frames=[])
            return result
        session.send = send
        output = self.run_flow(session)
        self.assertFalse(output["ok"])
        self.assertEqual(output["sent"], 0)
        self.assertEqual(session.commands().count(23802), 1)

    def test_missing_order_snapshot_is_failure_not_empty_success(self):
        for reply in (None, {}, {"order_list": []}):
            session = DispatchSession()
            session.overrides[23800] = reply
            with self.subTest(reply=reply):
                output = self.run_flow(session)
                self.assertFalse(output["ok"])
                self.assertNotIn(23802, session.commands())
                self.assertNotIn(23804, session.commands())

    def test_no_matching_orders_is_valid_idle_without_roster_wait(self):
        session = DispatchSession()
        session.orders = [order(bid=10402)]
        output = self.run_flow(session)
        self.assertTrue(output["ok"], output["msg"])
        self.assertTrue(output["idle"])
        self.assertEqual(output["sent"], 0)
        self.assertNotIn(11000, session.commands())

    def test_red_non_diamond_allowed_but_gold_and_green_rejected(self):
        for bid, sent in ((10502, 1), (10402, 0), (10101, 0)):
            session = DispatchSession()
            session.orders = [order(bid=bid)]
            session.roster[0]["star"] = 6
            with self.subTest(bid=bid):
                output = self.run_flow(session)
                self.assertTrue(output["ok"], output["msg"])
                self.assertEqual(output["sent"], sent)

    def test_roster_missing_is_failure_not_retry_loop(self):
        session = DispatchSession()
        session.overrides[11000] = None
        output = self.run_flow(session)
        self.assertFalse(output["ok"])
        self.assertEqual(session.commands().count(11000), 1)
        self.assertNotIn(23802, session.commands())

    def test_insufficient_energy_prevents_send_or_refresh(self):
        session = DispatchSession()
        session.energy = 100
        output = self.run_flow(session, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 0)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())

    def test_free_refresh_uses_authoritative_used_count_and_then_sends(self):
        session = DispatchSession()
        session.orders = [order(bid=10402)]
        output = self.run_flow(session, allow_refresh=True, max_rounds=1)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["refreshed"], 1)
        self.assertEqual(output["sent"], 1)
        self.assertEqual(session.commands().count(23804), 1)

    def test_refresh_requires_latest_same_role_vip_push(self):
        invalid = [[], [(10301, {})],
                   [(10301, {"rid": 8, "srv_id": "fixture", "vip_lev": 0})],
                   [(10301, {"rid": 7, "srv_id": "other", "vip_lev": 0})],
                   [(10301, {"rid": 7, "srv_id": "fixture", "vip_lev": True})],
                   [(10301, {"rid": 7, "srv_id": "fixture", "vip_lev": 0, "_trailing": 1})]]
        for frames in invalid:
            session = DispatchSession()
            session.orders = [order(bid=10402)]
            session.cli.frames = frames
            with self.subTest(frames=frames):
                output = self.run_flow(session, allow_refresh=True, max_rounds=1)
                self.assertFalse(output["ok"])
                self.assertNotIn(23804, session.commands())

    def test_latest_bad_role_push_cannot_fall_back_to_old_good_vip(self):
        session = DispatchSession()
        session.orders = [order(bid=10402)]
        session.cli.frames.append((10301, {"rid": 8, "srv_id": "fixture", "vip_lev": 0}))
        output = self.run_flow(session, allow_refresh=True, max_rounds=1)
        self.assertFalse(output["ok"])
        self.assertNotIn(23804, session.commands())

    def test_raw_role_packet_is_decoded_with_actual_schema(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        session = DispatchSession()
        session.cli.codec = NB.Codec(schema)
        body = session.cli.codec.enc_fields(schema["recv"]["10301"],
                                           {"rid": 7, "srv_id": "fixture", "vip_lev": 3})
        session.cli.frames = [(10301, body)]
        self.assertEqual(R.role_vip(session), 3)
        session.cli.frames.append((10301, body + b"bad"))
        with self.assertRaises(ValueError):
            R.role_vip(session)

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/export_role_protocol.py").is_file(), "需要原始开发工作区：tools/export_role_protocol.py")
    def test_role_schema_matches_preserved_hot_update(self):
        import sys
        tools = Path(__file__).resolve().parents[1] / "tools"
        with patch.object(sys, "path", [str(tools)] + sys.path):
            from export_role_protocol import role_fields
            expected = role_fields()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        self.assertEqual(schema["recv"]["10301"], expected)

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "bot/protos.json").is_file(), "需要原始开发工作区：bot/protos.json")
    def test_historical_real_role_packet_round_trips_with_hot_schema(self):
        root = Path(__file__).resolve().parents[1]
        schema = json.loads((root / "bot/protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        captured = json.loads((root / "device/real_frames.json").read_text(encoding="utf-8"))
        bodies = [bytes.fromhex(body) for command, body in captured["s2c"] if command == 10301]
        self.assertTrue(bodies)
        for body in bodies:
            decoded = codec.decode(10301, body)
            self.assertNotIn("_trailing", decoded)
            self.assertNotIn("_dec_err", decoded)
            self.assertEqual(codec.enc_fields(codec.recv["10301"], decoded), body)

    def test_new_connection_cannot_reuse_old_role_push(self):
        session = DispatchSession()
        self.assertEqual(R.role_vip(session), 0)
        session.cli = SimpleNamespace(frames=[])
        with self.assertRaises(ValueError):
            R.role_vip(session)

    def test_refresh_acceptance_without_new_counter_stops(self):
        session = DispatchSession()
        session.orders = [order(bid=10402)]
        session.confirm_refresh = False
        output = self.run_flow(session, allow_refresh=True, max_rounds=2)
        self.assertFalse(output["ok"])
        self.assertEqual(output["refreshed"], 0)
        self.assertEqual(session.commands().count(23804), 1)

    def test_ticket_refresh_does_not_claim_free_or_diamond_spend(self):
        session = DispatchSession()
        session.free, session.tickets = 2, 1
        session.orders = [order(bid=10402)]
        output = self.run_flow(session, allow_refresh=True, max_rounds=1)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["refreshed"], 1)
        self.assertEqual(output["gold"], 0)
        self.assertEqual(session.tickets, 0)
        self.assertEqual(session.commands().count(23804), 1)

    def test_stop_on_coin_or_no_budget_prevents_paid_refresh(self):
        for options in ({"stop_on_coin": True}, {"max_rounds": 0}):
            session = DispatchSession()
            session.free = 2
            session.orders = [order(bid=10402)]
            with self.subTest(options=options):
                output = self.run_flow(session, allow_refresh=True, **options)
                self.assertTrue(output["ok"], output["msg"])
                self.assertNotIn(23804, session.commands())

    def test_explicit_paid_refresh_is_bounded_and_confirmed(self):
        session = DispatchSession()
        session.free = 2
        session.orders = [order(bid=10402)]
        output = self.run_flow(session, allow_refresh=True, max_rounds=1, stop_on_coin=False)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["refreshed"], 1)
        self.assertEqual(output["gold"], 30)
        self.assertEqual(session.gold, 970)

    def test_refresh_never_overwrites_executing_or_unclaimed_completed_order(self):
        session = DispatchSession()
        session.orders = [order(bid=10402), order(4, status=2, ids=(3, 4, 5))]
        output = self.run_flow(session, allow_refresh=True, max_rounds=1)
        self.assertFalse(output["ok"])
        self.assertEqual(session.commands().count(23804), 1)
        self.assertNotIn(23802, session.commands())

    def test_no_satisfying_team_does_not_refresh_away_an_eligible_order(self):
        session = DispatchSession()
        session.roster = [partner(1), partner(2), partner(3)]
        output = self.run_flow(session, allow_refresh=True)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 0)
        self.assertNotIn(23802, session.commands())
        self.assertNotIn(23804, session.commands())

    def test_whitelist_and_blacklist_never_relax_to_fill_daily_quota(self):
        for options in ({"want_ids": "10402"}, {"block_ids": "10205"}):
            session = DispatchSession()
            with self.subTest(options=options):
                output = self.run_flow(session, **options)
                self.assertTrue(output["ok"], output["msg"])
                self.assertNotIn(23802, session.commands())

    def test_wrong_assignments_or_changed_target_after_acceptance_is_failure(self):
        for after in (order(status=2, ids=(9, 10, 11)), order(bid=10501, status=2, ids=(1, 2, 3)),
                      order(status=1), order(status=2, ids=(1, 2, 3)) | {"end_time": 999}):
            session = DispatchSession()
            before = {"order_list": [order()], "free_times": 0, "coin_times": 0}
            final = dict(before, order_list=[after])
            session.overrides[23800] = [copy.deepcopy(before), copy.deepcopy(before), final]
            with self.subTest(after=after):
                output = self.run_flow(session)
                self.assertFalse(output["ok"])
                self.assertEqual(output["sent"], 0)
                self.assertEqual(session.commands().count(23802), 1)

    def test_second_send_failure_preserves_first_confirmed_order(self):
        session = DispatchSession()
        session.orders = [order(1), order(2)]
        session.roster.extend([partner(6, camp=3), partner(7), partner(8, camp=2)])
        real_send = session.send
        count = 0

        def send(command, values=None, **options):
            nonlocal count
            if command == 23802:
                count += 1
                if count == 2:
                    session.calls.append((command, values))
                    return None
            return real_send(command, values, **options)

        with patch.object(session, "send", side_effect=send):
            output = self.run_flow(session, max_orders=2)
        self.assertFalse(output["ok"])
        self.assertEqual(output["sent"], 1)
        self.assertEqual(count, 2)
        self.assertNotIn(23804, session.commands())

    def test_bad_options_and_cancellation_stop_without_mutations(self):
        for options in ({"dry": 1}, {"max_orders": True}, {"max_rounds": -1},
                        {"allow_refresh": 1}, {"want_ids": "bad"},
                        {"auto_speedup": True}, {"stop": lambda: True}):
            session = DispatchSession()
            with self.subTest(options=options):
                output = self.run_flow(session, **options)
                self.assertFalse(output["ok"])
                self.assertEqual(session.calls, [])

    def test_cancel_after_each_query_or_send_stops_following_requests(self):
        for command in (23800, 23805, 11000, 23802):
            session = DispatchSession()
            session.cancel_after = command
            with self.subTest(command=command):
                output = self.run_flow(session, stop=lambda: session.stop)
                self.assertFalse(output["ok"])
                self.assertEqual(output["sent"], 0)
                self.assertEqual(session.commands()[-1], command)

    def test_discount_activity_uses_configured_cost_not_hardcoded_2000(self):
        session = DispatchSession()
        session.energy = 1800
        session.overrides[23805] = {"flag": 1}
        output = self.run_flow(session)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)

    def test_real_codec_socket_send_confirmation_ignores_stale_reply(self):
        self.socket_send_confirmation()

    def test_real_codec_socket_skips_unavailable_order_and_confirms_actual_send(self):
        self.socket_send_confirmation(fallthrough=True)

    def socket_send_confirmation(self, fallthrough=False):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(client.close)
        self.addCleanup(remote.close)
        client.frames.append((23802, {"flag": 1}))
        session = DispatchSession()
        if fallthrough:
            session.orders = [order(1, bid=10501), order(2, bid=10205)]
        camps = R.load_rules()["partners"]
        for row in session.roster:
            row["bid"] = next(int(bid) for bid, camp in camps.items() if camp == row["camp_type"])
        original = client.send
        commands = []

        def send(command, values=None, **options):
            commands.append(command)
            original(command, values, **options)
            reply = session.send(command, values, **options)
            body = codec.enc_fields(codec.recv[str(command)], reply)
            remote.sendall(struct.pack(">IH", len(body) + 2, command) + body)

        import task_feature as TF
        adapter = TF.make_r(SimpleNamespace(cli=client), lambda _: None)
        with patch.object(client, "send", side_effect=send), patch.object(client, "now", return_value=1000), \
                patch.object(adapter, "assets", side_effect=session.assets), \
                patch.object(TF.RShim, "MIN_GAP", 0):
            output = R.run_dispatch(adapter, max_orders=1, claim_first=False, allow_refresh=False)
        self.assertTrue(output["ok"], output["msg"])
        self.assertEqual(output["sent"], 1)
        self.assertEqual(commands.count(23802), 1)
        self.assertEqual(commands[-1], 23800)
        if fallthrough:
            self.assertEqual([values["order_id"] for cmd, values in session.calls if cmd == 23802], [2])


class DispatchContractTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("dispatch_audit_fixture", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/export_dispatch_data.py").is_file(), "需要原始开发工作区：tools/export_dispatch_data.py")
    def test_exported_rules_match_actual_client_and_frozen_manifests(self):
        import build_exe
        import build_release
        import sys
        tools = Path(__file__).resolve().parents[1] / "tools"
        with patch.object(sys, "path", [str(tools)] + sys.path):
            from export_dispatch_data import build_config
            exported = json.loads(json.dumps(build_config()))
        self.assertEqual(R.load_rules(), exported)
        self.assertIn("dispatch_runtime", build_exe.HIDDEN)
        self.assertIn("dispatch_runtime.py", build_release.RUNTIME)
        self.assertIn("dispatch_cfg.json", build_exe.RELEASE_DATA_FILES)
        self.assertIn(("dispatch_cfg.json", "."), build_exe.DEV_DATAS)
        self.assertIn("dispatch_cfg.json", build_release.DATA)
        self.assertIn("dispatch_cfg.json", build_release.SPLIT_CORE_DATA)

    def test_missing_bundle_rules_do_not_fall_back_to_external_source(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory, patch.object(R.paths, "RES_DIR", directory):
            with self.assertRaises(FileNotFoundError):
                R.load_rules()

    def test_registered_task_preserves_zero_budget_and_stop_callback(self):
        import task_feature as TF
        session = DispatchSession()
        with patch.object(TF, "make_r", return_value=session), \
                patch("daily_fixes.claim_idle") as idle:
            output = D._mk_dispatch2().run(SimpleNamespace(), {
                "params": {"dispatch": {"max_orders": 0}}, "log": lambda _: None})
        self.assertTrue(output.ok, output.detail)
        self.assertEqual(output.done, 0)
        self.assertEqual(session.calls, [])
        idle.assert_not_called()

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py").is_file(), "需要原始开发工作区：tools/python_daily_audit.py")
    def test_guard_blocks_refresh_speedup_replay_and_fourth_dispatch(self):
        audit = self.audit()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        original, counts, blocked = Mock(), Counter(), []
        client = SimpleNamespace(codec=codec)
        send = audit.dispatch_check_sender(original, counts, blocked)
        for cmd in (23803, 23804, 13004, 10406, 11212, 20008, 20062):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                send(client, cmd, b"")
        for oid in (1, 2, 3):
            send(client, 23802, codec.enc_fields(codec.send["23802"], {
                "order_id": oid, "assign_ids": [{"partner_id": oid}]}))
        for oid in (1, 4):
            with self.subTest(oid=oid), self.assertRaises(PermissionError):
                send(client, 23802, codec.enc_fields(codec.send["23802"], {
                    "order_id": oid, "assign_ids": [{"partner_id": oid}]}))
        self.assertEqual(counts[23802], 3)
        self.assertEqual(original.call_count, 3)

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/python_daily_audit.py").is_file(), "需要原始开发工作区：tools/python_daily_audit.py")
    def test_invalid_audit_scope_fails_before_credentials(self):
        audit = self.audit()
        args = SimpleNamespace(dispatch_check=True, execute=False, tasks="dispatch", inspect="")
        with patch.object(audit, "saved_account") as saved:
            with self.assertRaisesRegex(RuntimeError, "派遣"):
                audit.run(args)
            saved.assert_not_called()

    def test_skip_path_removes_roster_request_and_redundant_order_queries(self):
        old, new = DispatchSession(), DispatchSession()
        old.orders, new.orders = [order(bid=10402)], [order(bid=10402)]
        with patch.object(D.time, "sleep"):
            legacy = D._legacy_dispatch_run(old, max_orders=1, allow_refresh=False)
            current = R.run_dispatch(new, max_orders=1, allow_refresh=False)
        self.assertEqual(legacy["sent"], current["sent"])
        self.assertTrue(current["ok"], current["msg"])
        self.assertEqual(new.commands(), [23800])
        self.assertIn(11000, old.commands())
        self.assertGreater(old.commands().count(23800), 1)

    def test_partner_preference_and_shared_requirement_count(self):
        rules = R.load_rules()
        roster = [partner(1, power=5), partner(2, power=10),
                  partner(3, camp=3, power=1), partner(4, camp=3, power=100)]
        self.assertEqual(set(R.pick_team(roster, [102, 200, 202], 2, rules=rules)),
                         {1, 3})
        self.assertEqual(set(R.pick_team(roster, [102, 200, 202], 2, rules=rules,
                                        prefer="power_desc")), {2, 4})

    def test_schema_options_match_enforced_rules_without_mutating_saved_json(self):
        import task_config as TC
        schema = TC.TASK_PARAMS["dispatch"]
        self.assertNotIn("红/金", schema["desc"])
        options = {row["name"]: row for row in schema["params"]}
        self.assertEqual(options["max_orders"]["min"], 0)
        self.assertEqual(options["refresh_max"]["min"], 0)
        self.assertIn(("default", "默认奖励规则"), options["pick_mode"]["options"])


if __name__ == "__main__":
    unittest.main()
