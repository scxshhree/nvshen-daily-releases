"""Equipment synthesis fixtures never consume actual account resources."""

from copy import deepcopy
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

import daily_fixes as DF
import fast_runner as FR
import nvshen_bot as NB
import paths
import task_feature as TF


def recipes():
    groups, rows = [], {}
    for group in range(1, 5):
        low = 40002 + group * 100
        chain = []
        for offset in (0, 1):
            row = {"id": low + offset, "type": group, "mat_bid": low + offset - 1,
                   "mat_num": 3, "coin_bid": 1, "coin": 1056 * (offset + 1),
                   "next_id": low + 1 if offset == 0 else 0}
            rows[row["id"]] = row
            chain.append(row)
        groups.append({"no": group, "type": group,
                       "ids": [row["id"] for row in chain], "rows": chain})
    return {"groups": groups, "by_id": rows}


class EquipmentSession:
    def __init__(self):
        self.calls = []
        self.cli = SimpleNamespace(frames=[], codec=None)
        self.daily_finish = 0
        self.daily_reply = None
        self.preview_overrides = {}
        self.compose_reply = {"result": 1}
        self.change_inventory = True
        self.advance_daily = True
        self.composed = False
        self.on_send = lambda cmd: None
        self.inventory = {bid: 10 for bid in (40101, 40201, 40301, 40401)}
        self.inventory.update({bid: 10 for bid in recipes()["by_id"]})
        self.bag_override = None
        self.default_preview = None

    def assets(self, **options):
        return {"gold": 1000, "coin": 100000}

    def send(self, cmd, values=None, **options):
        values = values or {}
        self.calls.append((cmd, deepcopy(values)))
        self.on_send(cmd)
        if cmd == 10400:
            if self.daily_reply is not None:
                return self.daily_reply
            finish = 1 if self.composed and self.advance_daily else self.daily_finish
            return {"quest_list": [{"id": 90024, "finish": finish, "progress": []}]}
        if cmd == 10501:
            reply = self.bag_override if self.bag_override is not None else {
                "item_list": [{"id": bid + 100000, "base_id": bid, "quantity": amount}
                              for bid, amount in sorted(self.inventory.items())]}
            reply = deepcopy(reply)
            self.cli.frames.append((cmd, reply))
            return reply
        if cmd == 11079:
            bid = values["base_id"]
            return deepcopy(self.preview_overrides.get(bid, self.default_preview or {
                "type": 0, "coin": 1056, "list": [{"bid": bid, "num": 1}]}))
        if cmd == 11080:
            self.composed = True
            if self.change_inventory and self.compose_reply.get("result") == 1:
                bid = values["base_id"]
                self.inventory[bid] = self.inventory.get(bid, 0) + 1
                self.inventory[bid - 1] -= 3
            return self.compose_reply
        if cmd == 10406:
            return {"flag": 1, "id": 90024}
        raise AssertionError(f"unexpected fixture protocol {cmd}")

    def commands(self):
        return [cmd for cmd, _ in self.calls]


class EquipmentRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.table = patch.object(TF, "eqm_compose_table", side_effect=lambda *a, **k: recipes())
        self.table.start()
        self.addCleanup(self.table.stop)
        self.sleep = patch.object(TF.time, "sleep")
        self.sleep.start()
        self.addCleanup(self.sleep.stop)

    def registered(self, session, options=None, stop=None):
        with patch.object(TF, "make_r", return_value=session):
            return TF.mk_equipmake().run(None, {
                "params": {"equipmake": {"dry_run": False, **(options or {})}},
                "stop": stop, "log": lambda _: None})

    def test_registered_unknown_compose_is_not_success_and_never_replayed(self):
        session = EquipmentSession()
        session.compose_reply = {}
        result = self.registered(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(11080), 1)

    def test_registered_does_not_fall_back_to_high_tiers_when_lows_are_unavailable(self):
        session = EquipmentSession()
        for bid in (40102, 40202, 40302, 40402):
            session.preview_overrides[bid] = {"type": 3, "coin": 0, "list": []}
        result = self.registered(session)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertNotIn(11080, session.commands())
        self.assertTrue(all(data["base_id"] in (40102, 40202, 40302, 40402)
                            for cmd, data in session.calls if cmd == 11079))

    def test_missing_preview_type_or_foreign_product_never_composes(self):
        for reply in ({"coin": 1056, "list": [{"bid": 40102, "num": 1}]},
                      {"type": 0, "coin": 1056, "list": [{"bid": 49999, "num": 1}]}):
            with self.subTest(reply=reply):
                session = EquipmentSession()
                session.preview_overrides[40102] = reply
                result = self.registered(session)
                self.assertFalse(result.ok)
                self.assertNotIn(11080, session.commands())

    def test_cancel_before_daily_query_sends_nothing(self):
        session = EquipmentSession()
        result = self.registered(session, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_cancel_after_preview_never_composes(self):
        session = EquipmentSession()
        stopped = {"value": False}
        session.on_send = lambda cmd: stopped.update(value=cmd == 11079)
        result = self.registered(session, stop=lambda: stopped["value"])
        self.assertFalse(result.ok)
        self.assertNotIn(11080, session.commands())

    def test_one_confirmed_item_is_not_inflated_by_daily_submission(self):
        session = EquipmentSession()
        result = self.registered(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(11080), 1)
        self.assertNotIn(10406, session.commands())
        self.assertEqual([body for cmd, body in session.calls if cmd == 11080],
                         [{"base_id": 40102, "num": 1}])
        self.assertEqual(session.commands().count(10501), 2)

    def test_typed_success_without_actual_item_delta_is_unconfirmed(self):
        session = EquipmentSession()
        session.change_inventory = False
        result = self.registered(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(11080), 1)

    def test_already_ready_or_submitted_daily_does_not_consume_another_item(self):
        for finish in (1, 2):
            with self.subTest(finish=finish):
                session = EquipmentSession()
                session.daily_finish = finish
                result = self.registered(session)
                self.assertTrue(result.ok)
                self.assertTrue(result.idle)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands(), [10400])

    def test_preview_is_successful_but_never_composes_or_submits(self):
        session = EquipmentSession()
        result = self.registered(session, {"dry_run": True})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertNotIn(11080, session.commands())
        self.assertNotIn(11081, session.commands())
        self.assertNotIn(10406, session.commands())

    def test_high_tier_or_bulk_options_fail_closed(self):
        for options in ({"base_id": 40103}, {"one_key": True}, {"num": 2}, {"times": 2}):
            with self.subTest(options=options):
                session = EquipmentSession()
                result = self.registered(session, options)
                self.assertFalse(result.ok)
                self.assertNotIn(11080, session.commands())
                self.assertNotIn(11081, session.commands())

    def test_fast_alias_preserves_saved_preview_and_cancellation(self):
        session = EquipmentSession()
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_equip", None, {
                "equipmake": {"dry_run": True}}, stop=lambda: True)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_fast_alias_and_registered_use_the_same_single_item_verification(self):
        session = EquipmentSession()
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_equip", None, {
                "equipmake": {"dry_run": False}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(10501), 2)
        self.assertNotIn(10406, session.commands())

    def test_invalid_result_never_succeeds_or_tries_another_item(self):
        for reply in ({"result": 0}, {"result": True}, {"result": 2},
                      {"result": 1, "_trailing": 1}, {"result": 1, "_dec_err": "bad"}):
            with self.subTest(reply=reply):
                session = EquipmentSession()
                session.compose_reply = reply
                result = self.registered(session)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(session.commands().count(11080), 1)

    def test_missing_or_invalid_daily_cannot_launch_or_claim_idle(self):
        for reply in ({}, {"quest_list": []},
                      {"quest_list": [{"id": 90024, "finish": True}]},
                      {"quest_list": [{"id": 90024, "finish": 0}], "_trailing": 1}):
            with self.subTest(reply=reply):
                session = EquipmentSession()
                session.daily_reply = reply
                result = self.registered(session)
                self.assertFalse(result.ok)
                self.assertNotIn(11080, session.commands())

    def test_item_confirmation_is_retained_when_daily_remains_incomplete(self):
        session = EquipmentSession()
        session.advance_daily = False
        result = self.registered(session)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(session.commands().count(11080), 1)

    def test_zero_count_or_rounds_is_preserved_without_queries(self):
        for options in ({"num": 0}, {"times": 0}):
            with self.subTest(options=options):
                session = EquipmentSession()
                result = self.registered(session, options)
                self.assertTrue(result.ok)
                self.assertEqual(session.calls, [])

    def test_empty_bag_is_confirmed_idle_not_permission_to_try_high_tiers(self):
        session = EquipmentSession()
        session.inventory = {}
        result = self.registered(session)
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertNotIn(11079, session.commands())
        self.assertNotIn(11080, session.commands())

    def test_corrupt_bag_never_becomes_empty_success(self):
        for bag in ({}, {"item_list": [], "_trailing": 1},
                    {"item_list": [{"id": 1, "base_id": 40101, "quantity": True}]}):
            with self.subTest(bag=bag):
                session = EquipmentSession()
                session.bag_override = bag
                result = self.registered(session)
                self.assertFalse(result.ok)
                self.assertNotIn(11080, session.commands())

    def test_preview_unknown_state_fee_or_empty_wrong_product_never_mutates(self):
        for reply in (
                {"type": True, "coin": 1056, "list": [{"bid": 40102, "num": 1}]},
                {"type": 0, "list": [{"bid": 40102, "num": 1}]},
                {"type": 0, "coin": 1057, "list": [{"bid": 40102, "num": 1}]},
                {"type": 0, "coin": 1056, "list": [{"bid": 40102, "num": True}]},
                {"type": 0, "coin": 1056, "list": [{"bid": 40102, "num": 1}],
                 "_trailing": 1}):
            with self.subTest(reply=reply):
                session = EquipmentSession()
                session.preview_overrides[40102] = reply
                result = self.registered(session)
                self.assertFalse(result.ok)
                self.assertNotIn(11080, session.commands())
                self.assertEqual(session.commands().count(11079), 1)

    def test_fresh_multi_page_bag_merges_unique_instances_without_double_count(self):
        session = EquipmentSession()
        original = session.send

        def send(cmd, values=None, **options):
            reply = original(cmd, values, **options)
            if cmd == 10501:
                rows = reply["item_list"]
                pages = [{"item_list": rows[:4]}, {"item_list": rows[4:]}]
                session.cli.frames[-1:] = [(cmd, pages[0]), (cmd, pages[1]), (cmd, pages[1])]
                return pages[1]
            return reply

        session.send = send
        result = self.registered(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)

    def test_conflicting_inventory_pages_stop_without_synthesis(self):
        session = EquipmentSession()
        original = session.send

        def send(cmd, values=None, **options):
            reply = original(cmd, values, **options)
            if cmd == 10501:
                changed = deepcopy(reply)
                changed["item_list"][0]["quantity"] += 1
                session.cli.frames.append((cmd, changed))
            return reply

        session.send = send
        result = self.registered(session)
        self.assertFalse(result.ok)
        self.assertNotIn(11080, session.commands())

    def test_stop_after_compose_does_not_replay_or_claim_unverified_item(self):
        session = EquipmentSession()
        stopped = {"value": False}
        session.on_send = lambda cmd: stopped.update(value=cmd == 11080)
        result = self.registered(session, stop=lambda: stopped["value"])
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(session.commands().count(11080), 1)
        self.assertNotIn(10406, session.commands())

    def test_legacy_helper_uses_same_single_item_verification(self):
        session = EquipmentSession()
        result = DF.equip_compose(session)
        self.assertTrue(result["ok"])
        self.assertEqual(result["made"], 1)
        self.assertEqual(session.commands().count(10501), 2)
        self.assertNotIn(10406, session.commands())

    def test_legacy_helper_rejects_high_tier_or_disabled_single_item_policy(self):
        for options in ({"ids": [40103]}, {"only_one": False}):
            with self.subTest(options=options):
                session = EquipmentSession()
                result = DF.equip_compose(session, **options)
                self.assertFalse(result["ok"])
                self.assertEqual(session.calls, [])

    def test_legacy_empty_list_or_zero_budget_does_not_use_defaults(self):
        for options in ({"ids": []}, {"ids": ()}, {"max_rounds": 0}):
            with self.subTest(options=options):
                session = EquipmentSession()
                result = DF.equip_compose(session, **options)
                self.assertTrue(result["ok"])
                self.assertEqual(session.calls, [])

    def test_empty_configuration_does_not_fall_back_to_hardcoded_high_items(self):
        session = EquipmentSession()
        with patch.object(TF, "eqm_compose_table", return_value={"groups": [], "by_id": {}}):
            result = self.registered(session)
        self.assertFalse(result.ok)
        self.assertEqual(session.calls, [])

    def test_fast_entry_without_settings_keeps_gui_default_preview(self):
        session = EquipmentSession()
        with patch.object(TF, "make_r", return_value=session):
            result = FR._run_fx_result("fx_equip", None, {})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertNotIn(11080, session.commands())

    def test_preview_never_synthesizes_even_if_daily_was_already_complete(self):
        session = EquipmentSession()
        session.daily_finish = 2
        result = self.registered(session, {"dry_run": True})
        self.assertTrue(result.ok)
        self.assertNotIn(11080, session.commands())
        self.assertNotIn(10406, session.commands())

    def test_actual_codec_and_socket_single_item_result_is_rechecked(self):
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        local, remote = socket.socketpair()
        client = NB.GameClient(codec, "fixture-only", 0)
        client.sock = local
        self.addCleanup(remote.close)
        self.addCleanup(client.close)
        fixture = EquipmentSession()
        original_send, original_ask = client.send, TF._ask

        def send(cmd, values=None, **options):
            original_send(cmd, values, **options)
            reply = fixture.send(cmd, values)
            body = codec.enc_fields(codec.recv[str(cmd)], reply)
            remote.sendall(struct.pack(">IH", len(body) + 2, cmd) + body)

        client.send = send
        session = TF.RShim(client)
        with patch.object(TF, "make_r", return_value=session), \
                patch.object(TF.RShim, "MIN_GAP", 0), \
                patch.object(TF, "_ask", side_effect=lambda cli, cmd, vals, **opts:
                             original_ask(cli, cmd, vals, secs=0.05, quiet=0)):
            result = self.registered(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        commands = [cmd for direction, cmd, _ in client.pkts if direction == "TX"]
        self.assertEqual(commands.count(11080), 1)
        self.assertEqual(commands.count(10501), 2)
        self.assertNotIn(11081, commands)
        self.assertNotIn(10406, commands)

    def test_batch_preview_total_is_not_mistaken_for_single_item_cost(self):
        session = EquipmentSession()
        session.inventory[40101] = 12
        session.preview_overrides[40102] = {
            "type": 0, "coin": 4224, "list": [{"bid": 40102, "num": 4}]}
        result = self.registered(session, {"dry_run": True})
        self.assertTrue(result.ok, result.detail)
        plan = result.replies[0]["plan"]
        self.assertEqual(plan["num"], 1)
        self.assertEqual(plan["configured_single_coin"], 1056)
        self.assertEqual(plan["preview_coin"], 4224)
        self.assertEqual(plan["preview_quantity"], 4)
        self.assertNotIn(11080, session.commands())

    def test_batch_preview_never_changes_single_item_mutation_quantity(self):
        session = EquipmentSession()
        session.inventory[40101] = 12
        session.preview_overrides[40102] = {
            "type": 0, "coin": 4224, "list": [{"bid": 40102, "num": 4}]}
        result = self.registered(session)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual([values for cmd, values in session.calls if cmd == 11080],
                         [{"base_id": 40102, "num": 1}])


class EquipmentConfigAndGuardTests(unittest.TestCase):
    def audit(self):
        path = Path(__file__).resolve().parents[1] / "tools" / "python_daily_audit.py"
        spec = importlib.util.spec_from_file_location("equipment_audit_fixture", path)
        result = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(result)
        return result

    def test_preview_wire_guard_blocks_all_mutations_and_high_tier_reads(self):
        audit = self.audit()
        schema = json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8"))
        codec = NB.Codec(schema)
        original, counts, blocked = Mock(), Counter(), []
        sender = audit.equipment_preview_sender(original, counts, blocked)
        client = SimpleNamespace(codec=codec)
        sender(client, 11079, codec.enc_fields(codec.send["11079"],
                                              {"base_id": 40102, "num": 1}))
        for cmd in (11080, 11081, 10406, 20301, 23901, 20008):
            with self.subTest(cmd=cmd), self.assertRaises(PermissionError):
                sender(client, cmd, b"")
        for values in ({"base_id": 40103, "num": 1}, {"base_id": 40102, "num": 0},
                       {"base_id": 40102, "num": 2}):
            with self.subTest(values=values), self.assertRaises(PermissionError):
                sender(client, 11079, codec.enc_fields(codec.send["11079"], values))
        self.assertEqual(original.call_count, 1)
        self.assertEqual(counts[11079], 1)

    def test_frozen_equipment_parser_uses_only_its_bundled_config(self):
        canonical = Path(TF.eqm_compose_table()["path"])
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundled = root / "bundle" / "src_lua" / "config" / "partner_eqm_data.lua"
            bundled.parent.mkdir(parents=True)
            bundled.write_bytes(canonical.read_bytes())
            with patch.object(paths, "FROZEN", True), \
                    patch.object(paths, "APP_DIR", str(root / "app")), \
                    patch.object(paths, "RES_DIR", str(root / "bundle")), \
                    patch.dict(paths.os.environ, {}, clear=True):
                config = TF.eqm_compose_table()
                self.assertEqual(Path(config["path"]), bundled)
                self.assertEqual(len(config["by_id"]), 64)
                bundled.unlink()
                self.assertEqual(TF.eqm_compose_table()["by_id"], {})

    def test_actual_config_roots_are_exactly_the_four_lowest_products(self):
        from equipment_runtime import lowest_recipes
        config = TF.eqm_compose_table()
        self.assertEqual(len(config["by_id"]), 64)
        self.assertEqual(len(config["groups"]), 4)
        self.assertEqual([row["id"] for row in lowest_recipes(config)],
                         [40102, 40202, 40302, 40402])

    def test_runtime_is_in_both_packaging_manifests(self):
        import build_exe
        import build_release
        self.assertIn("equipment_runtime", build_exe.HIDDEN)
        self.assertIn("equipment_runtime.py", build_release.RUNTIME)

    def test_legacy_success_predicate_does_not_accept_missing_or_bool_result(self):
        for reply in ({}, {"msg": ""}, {"result": True}, {"result": 2},
                      {"result": 1, "_trailing": 1}):
            with self.subTest(reply=reply):
                self.assertFalse(TF._compose_ok(reply))
        self.assertTrue(TF._compose_ok({"result": 1}))


if __name__ == "__main__":
    unittest.main()
