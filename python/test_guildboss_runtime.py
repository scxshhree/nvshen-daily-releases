"""Guild-boss cancellation, native formation identity and confirmed progress."""

from copy import deepcopy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import daily_fixes as DF
import daily_runtime as DR
import guildboss_runtime as G
import nvshen_bot as NB
import panel_partner as PP
import task_feature as TF
import task_runner as TR


class GuildSession:
    def __init__(self):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.value, self.dps = 0, 100
        self.stop, self.advance = False, True
        self.overrides, self.calls = {}, []
        self.after_send = lambda command: None
        self.cli = SimpleNamespace(sock=object(), frames=[], codec=self.codec,
                                   send=self.notify, pump=self.pump)
        self.bot = SimpleNamespace(cli=self.cli, role={"rid": 42, "srv_id": "fixture"})
        self.base = self.typed(21300, {
            "fid": 92, "max_id": 91, "count": 3, "buy_count": 0,
            "info": [{"boss_id": 9301, "hp": 100}],
            "combat_info": [{"boss_id": 9301, "dps": self.dps}]})
        self.form = self.typed(11211, {
            "type": 4, "formation_type": 15, "hallows_id": 7,
            "pos_info": [{"pos": pos, "id": 100 + pos} for pos in range(1, 7)]})
        self.heroes = [{"partner_id": 100 + pos, "bid": 200 + pos, "power": 100 - pos}
                       for pos in range(1, 8)]
        self.idle = 0

    def typed(self, command, value):
        return self.codec.decode(command, self.codec.enc_fields(
            self.codec.recv[str(command)], value))

    def append(self, command, value):
        value = self.typed(command, value)
        self.cli.frames.append((command, deepcopy(value)))
        return value

    def notify(self, command, values=None, **options):
        self.calls.append((command, deepcopy(values or {})))
        self.after_send(command)
        if command in (20001, 20028):
            self.append(command, {"code": 1, "msg": ""})
            self.append(20002, {"combat_type": 9})
        elif command == 20019:
            self.append(20004, {"combat_type": 9})
        elif command == 20005:
            if self.advance:
                self.value += 1
            self.dps = 99
            self.append(20006, {"combat_type": 9, "result": 0})

    def pump(self, **options):
        return []

    def send(self, command, values=None, **options):
        self.notify(command, values)
        if command in self.overrides:
            value = self.overrides[command]
            if isinstance(value, list):
                value = value.pop(0)
            if isinstance(value, Exception):
                raise value
            self.cli.frames.append((command, deepcopy(value)))
            return deepcopy(value)
        if command == 10400:
            value = {"quest_list": [{
                "id": 90013, "finish": 1 if self.value == 3 else 0,
                "progress": [{"id": 1, "finish": int(self.value == 3),
                              "value": self.value, "target_val": 3}]}]}
        elif command == 21300:
            value = deepcopy(self.base)
            value["combat_info"][0]["dps"] = self.dps
        elif command == 20030:
            value = {"is_in_combat": self.idle}
        elif command == 11211:
            value = self.form
        elif command == 21308:
            self.base["count"] -= 1
            self.append(20027, {"combat_type": 9})
            value = {"code": 1, "msg": ""}
        elif command == 21317:
            if self.base["count"]:
                self.base["count"] -= 1
            else:
                self.base["buy_count"] += 1
            if self.advance:
                self.value += 1
            value = {"code": 1, "msg": "", "do_count": 1}
        else:
            raise AssertionError(command)
        return self.append(command, value)

    def commands(self):
        return [command for command, _ in self.calls]


class GuildBossTests(unittest.TestCase):
    def setUp(self):
        self.session = GuildSession()
        self.partners = patch.object(PP, "fetch_partners", side_effect=lambda *_: self.session.heroes)
        self.partners.start()
        self.addCleanup(self.partners.stop)

    def run_task(self, **options):
        return G.run_guildboss(self.session, stop=lambda: self.session.stop, **options)

    def test_already_met_daily_never_queries_formation_or_consumes_anything(self):
        self.session.value = 3
        result = self.run_task()
        self.assertTrue(result["ok"])
        self.assertTrue(result["idle"])
        self.assertEqual(self.session.commands(), [10400])

    def test_real_submitted_daily_empty_progress_is_valid_idle(self):
        path = Path(__file__).resolve().parents[1] / (
            "reports/python-guildboss-main14-completed-gui-20261028.json")
        report = json.loads(path.read_text(encoding="utf-8"))
        captured = next(row["reply"] for row in report["result"]["evidence"]
                        if row.get("cmd") == 10400)
        row = next(row for row in captured["quest_list"] if row["id"] == 90013)
        self.assertEqual(row["finish"], 2)
        self.assertEqual(row["progress"], [])
        self.session.overrides[10400] = captured
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idle"])
        self.assertEqual(self.session.commands(), [10400])

    def test_three_sweeps_require_three_independent_daily_advances(self):
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["swept"], 3)
        self.assertEqual(result["after"]["progress"][0]["value"], 3)
        self.assertEqual(self.session.commands().count(21317), 3)
        self.assertNotIn(21308, self.session.commands())
        self.assertNotIn(21312, self.session.commands())

    def test_zero_free_count_never_sends_sweep_that_would_purchase_inline(self):
        self.session.base["count"] = 0
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["idle"])
        self.assertEqual(result["swept"], 0)
        self.assertNotIn(21317, self.session.commands())
        self.assertEqual(self.session.base["buy_count"], 0)

    def test_two_native_free_attempts_do_not_buy_a_third_for_daily_completion(self):
        for damage in (0, 100):
            self.session = GuildSession()
            self.session.base["count"] = 2
            self.session.dps = damage
            result = self.run_task()
            self.assertTrue(result["ok"], result["msg"])
            self.assertEqual(result["fought"] + result["swept"], 2)
            self.assertEqual(self.session.base["count"], 0)
            self.assertEqual(self.session.base["buy_count"], 0)
            self.assertEqual(result["after"]["progress"][0]["value"], 2)
            self.assertEqual(self.session.commands().count(21308)
                             + self.session.commands().count(21317), 2)

    def test_unexpected_purchase_or_bad_count_after_free_action_stops_next_write(self):
        for kind in ("purchase", "count"):
            self.session = GuildSession()
            def change(command):
                if command == 21317:
                    if kind == "purchase":
                        self.session.base["buy_count"] += 1
                    else:
                        self.session.base["count"] += 2
            self.session.after_send = change
            result = self.run_task()
            self.assertFalse(result["ok"], result["msg"])
            self.assertEqual(self.session.commands().count(21317), 1)

    def test_original_client_uses_same_sweep_packet_for_free_and_inline_purchase(self):
        root = Path(__file__).resolve().parents[1]
        text = (root / "src_lua/game/guildboss/view/guildboss_main_window.lua").read_text(
            encoding="utf-8")
        start = text.index("function GuildBossMainWindow:requestMopupMonster()")
        end = text.index("\nend", start)
        body = text[start:end]
        self.assertIn("if base_info.count > 0 then", body)
        self.assertIn("buy_next_num = base_info.buy_count + 1", body)
        self.assertEqual(body.count("controller:requestMopupMonster("), 2)

    def test_first_battle_keeps_native_guild_saved_six_and_hallows(self):
        self.session.dps = 0
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fought"], result["swept"]), (1, 2))
        saved = next(values for command, values in self.session.calls if command == 11211)
        self.assertEqual(saved, {"type": 4})
        challenge = next(values for command, values in self.session.calls if command == 21308)
        self.assertEqual(challenge["formation_type"], 15)
        self.assertEqual(challenge["hallows_id"], 7)
        self.assertEqual(challenge["pos_info"], self.session.form["pos_info"])
        self.assertNotIn(11212, self.session.commands())
        self.assertNotIn(20062, self.session.commands())

    def test_empty_guild_squad_only_uses_temporary_legal_six(self):
        self.session.dps = 0
        self.session.form["pos_info"] = []
        result = self.run_task(want=1)
        self.assertTrue(result["ok"], result["msg"])
        values = next(values for command, values in self.session.calls if command == 21308)
        self.assertEqual(values["formation_type"], 11)
        self.assertEqual(len(values["pos_info"]), 6)
        self.assertEqual(values["hallows_id"], 7)
        self.assertNotIn(11212, self.session.commands())

    def test_saved_legacy_formation_id_uses_six_slots_without_changing_wire_or_squad(self):
        self.session.dps = 0
        self.session.form["formation_type"] = 1
        self.session.form["pos_info"] = [
            {"pos": pos, "id": 100 + pos} for pos in (1, 2, 3, 5, 6)]
        saved = deepcopy(self.session.form)
        result = self.run_task(want=1)
        self.assertTrue(result["ok"], result["msg"])
        values = next(values for code, values in self.session.calls if code == 21308)
        self.assertEqual(values["formation_type"], 1)
        self.assertEqual(values["pos_info"], saved["pos_info"])
        self.assertEqual(self.session.form, saved)
        self.assertNotIn(11212, self.session.commands())

    def test_legacy_six_slot_layout_keeps_ownership_and_duplicate_guards(self):
        for changes in (
                {"pos_info": [{"pos": 7, "id": 101}]},
                {"pos_info": [{"pos": 6, "id": 999}]},
                {"pos_info": [{"pos": 1, "id": 101}, {"pos": 6, "id": 101}]},
                {"formation_type": 7}, {"formation_type": 99}):
            self.session = GuildSession()
            self.session.dps = 0
            self.session.form.update({"formation_type": 1, **changes})
            result = self.run_task()
            self.assertFalse(result["ok"], result["msg"])
            self.assertNotIn(21308, self.session.commands())
        self.session = GuildSession()
        self.session.dps = 0
        self.session.form["formation_type"] = 1
        self.session.heroes[-2]["bid"] = self.session.heroes[0]["bid"]
        result = self.run_task()
        self.assertFalse(result["ok"], result["msg"])
        self.assertNotIn(21308, self.session.commands())

    def test_native_six_slot_layout_does_not_rewrite_saved_formation_type(self):
        path = Path(__file__).resolve().parents[1] / (
            "hotfix_lua/game/hero/view/form/form_go_fight_panel.lua")
        text = path.read_text(encoding="utf-8")
        self.assertRegex(text, r"function FormGoFightPanel:check6team\(\)\s+return true")
        start = text.index("function FormGoFightPanel:initFormInfo(data)")
        end = text.index("\nend", start)
        body = text[start:end]
        self.assertIn("team_index = data.formation_type + 10", body)
        self.assertIn("Config.FormationData.data_form6_data[team_index]", body)
        self.assertIn("self.formation_type = data.formation_type", body)

    def test_partial_daily_unlocks_new_boss_without_damage_record(self):
        self.session.value, self.session.dps = 1, 0
        result = self.run_task()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fought"], result["swept"]), (1, 1))
        self.assertEqual(self.session.commands().count(21308), 1)

    def test_two_completed_actions_can_unlock_new_chapter_with_one_free_fight(self):
        self.session.value, self.session.dps = 2, 0
        result = self.run_task(want=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual((result["fought"], result["swept"]), (1, 0))
        self.assertNotIn(21317, self.session.commands())

    def test_zero_budget_and_pre_stop_never_query(self):
        self.assertTrue(self.run_task(want=0)["idle"])
        self.assertEqual(self.session.calls, [])
        self.session.stop = True
        self.assertFalse(self.run_task()["ok"])
        self.assertEqual(self.session.calls, [])

    def test_dry_preview_never_reads_roster_or_writes(self):
        result = self.run_task(dry=True)
        self.assertTrue(result["ok"])
        self.assertEqual(self.session.commands(), [10400, 21300])
        self.assertEqual(result["attempted"], 0)

    def test_bad_parameters_never_query_or_purchase(self):
        for options in ({"want": True}, {"want": -1}, {"want": 21}, {"dry": "false"},
                        {"buy_limit": 2}, {"buy_limit": True}):
            with self.subTest(options=options):
                self.assertFalse(self.run_task(**options)["ok"])
                self.assertEqual(self.session.calls, [])

    def test_unknown_malformed_or_refused_sweep_is_never_retried(self):
        for value in (None, {}, {"code": True}, self.session.typed(21317, {"code": 0}),
                      dict(self.session.typed(21317, {"code": 1, "do_count": 1}), _trailing=1)):
            self.session = GuildSession()
            self.session.overrides[21317] = value
            with self.subTest(value=value):
                result = self.run_task()
                self.assertFalse(result["ok"])
                self.assertEqual(result["swept"], 0)
                self.assertEqual(self.session.commands().count(21317), 1)
                self.assertNotIn(21308, self.session.commands())

    def test_accepted_sweep_without_new_progress_is_not_credited(self):
        self.session.advance = False
        result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertEqual(result["swept"], 0)
        self.assertEqual(self.session.commands().count(21317), 1)

    def test_partial_success_is_kept_when_later_sweep_reply_is_unknown(self):
        original = self.session.send
        def send(command, *args, **kwargs):
            if command == 21317 and self.session.value == 1:
                self.session.overrides[21317] = None
            return original(command, *args, **kwargs)
        self.session.send = send
        result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertEqual(result["swept"], 1)
        self.assertEqual(result["after"]["progress"][0]["value"], 1)
        self.assertEqual(self.session.commands().count(21317), 2)

    def test_stop_or_socket_role_transport_change_after_send_prevents_next_operation(self):
        for change in (
                lambda s: setattr(s, "stop", True),
                lambda s: setattr(s.cli, "sock", object()),
                lambda s: s.bot.role.update(rid=99),
                lambda s: setattr(s.cli, "_transport_err", "fixture")):
            self.session = GuildSession()
            self.session.after_send = lambda command: change(self.session) if command == 21317 else None
            with self.subTest(change=change):
                result = self.run_task()
                self.assertFalse(result["ok"])
                self.assertEqual(result["swept"], 0)
                self.assertEqual(self.session.commands().count(21317), 1)

    def test_stop_while_busy_prevents_challenge_sweep_and_busy_sleep(self):
        self.session.idle = 1
        self.session.cli.pump = lambda **_: setattr(self.session, "stop", True)
        result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertNotIn(21308, self.session.commands())
        self.assertNotIn(21317, self.session.commands())

    def test_rejected_or_unknown_challenge_never_waits_or_sweeps(self):
        for value in (None, {}, self.session.typed(21308, {"code": 0})):
            self.session = GuildSession()
            self.session.dps = 0
            self.session.overrides[21308] = value
            with patch.object(DR, "wait_battle") as wait:
                result = self.run_task()
            self.assertFalse(result["ok"])
            self.assertEqual(self.session.commands().count(21308), 1)
            self.assertNotIn(21317, self.session.commands())
            wait.assert_not_called()

    def test_missing_current_battle_or_ready_ack_is_not_completed(self):
        self.session.dps = 0
        with patch.object(DR, "wait_battle", return_value={"combat_type": 9, "result": 0}):
            result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fought"], 0)
        self.assertNotIn(21317, self.session.commands())

    def test_real_playback_without_ready_ack_is_not_credited(self):
        self.session.dps = 0
        original = self.session.cli.send
        def send(command, *args, **kwargs):
            original(command, *args, **kwargs)
            if command == 20001:
                self.session.cli.frames[:] = [
                    row for row in self.session.cli.frames if row[0] != 20001]
        self.session.cli.send = send
        result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fought"], 0)
        self.assertNotIn(21317, self.session.commands())

    def test_battle_wait_receives_pinned_stop_and_idle_deadline(self):
        self.session.dps = 0
        def wait(*args, **options):
            self.assertEqual(options["idle_timeout"], 20)
            self.session.stop = True
            options["stop"]()
        with patch.object(DR, "wait_battle", side_effect=wait):
            result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertEqual(self.session.commands().count(21308), 1)
        self.assertNotIn(21317, self.session.commands())

    def test_wrong_native_formation_or_invalid_sixth_slot_never_falls_back(self):
        for changes in ({"type": 7}, {"pos_info": [{"pos": 7, "id": 101}]},
                        {"pos_info": [{"pos": 1, "id": 101}, {"pos": 2, "id": 101}]}):
            self.session = GuildSession()
            self.session.dps = 0
            self.session.form.update(changes)
            result = self.run_task()
            self.assertFalse(result["ok"])
            self.assertNotIn(21308, self.session.commands())

    def test_registered_task_and_public_compatibility_share_engine(self):
        with patch.object(TF, "make_r", return_value=self.session):
            result = TR._mk_guildboss().run(self.session.bot, {
                "log": lambda _: None, "stop": lambda: self.session.stop,
                "params": {"guildboss": {"want": 1, "buy_limit": 0}}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertTrue(result.replies)
        self.session = GuildSession()
        self.session.value = 3
        self.assertTrue(DF.guild_boss(self.session)["idle"])

    def test_native_guild_formation_and_captured_base_info_are_schema_valid(self):
        root = Path(__file__).resolve().parents[1]
        text = (root / "src_lua/game/partner/partner_const.lua").read_text(encoding="utf-8")
        self.assertRegex(text, r"GuildDun_AD\s*=\s*4")
        captured = json.loads((root / "device/real_frames.json").read_text(encoding="utf-8"))
        values = [bytes.fromhex(raw) for code, raw in captured["s2c"] if code == 21300]
        self.assertTrue(values)
        from query_runtime import validate_fields
        for raw in values:
            value = self.session.codec.decode(21300, raw)
            validate_fields(self.session.codec.recv["21300"], value)
            self.assertEqual(self.session.codec.enc_fields(
                self.session.codec.recv["21300"], value), raw)

    def test_signed_daily_progress_id_uses_existing_full_typed_validator(self):
        original = self.session.send
        def send(command, *args, **kwargs):
            value = original(command, *args, **kwargs)
            if command == 10400:
                value["quest_list"][0]["progress"][0]["id"] = -1
            return value
        self.session.send = send
        self.assertTrue(self.run_task(want=1)["ok"])

    def test_query_unknown_daily_duplicate_boss_or_foreign_chapter_prevents_write(self):
        for command, value in (
                (10400, None), (21300, None),
                (21300, dict(self.session.base, info=[{"boss_id": 9301, "hp": 1}] * 2))):
            self.session = GuildSession()
            self.session.overrides[command] = value
            result = self.run_task()
            self.assertFalse(result["ok"])
            self.assertNotIn(21317, self.session.commands())
        self.session = GuildSession()
        original = self.session.send
        count = 0
        def send(command, *args, **kwargs):
            nonlocal count
            if command == 21300:
                count += 1
                if count == 2:
                    self.session.base["fid"] += 1
            return original(command, *args, **kwargs)
        self.session.send = send
        self.assertFalse(self.run_task()["ok"])
        self.assertNotIn(21317, self.session.commands())

    def test_busy_state_queries_are_bounded_and_cancellable_without_mutation(self):
        self.session.idle = 1
        ticks = iter([0, 0, 0, 1, 21])
        with patch.object(G.time, "monotonic", side_effect=lambda: next(ticks)):
            result = self.run_task()
        self.assertFalse(result["ok"])
        self.assertIn("20秒", result["msg"])
        self.assertNotIn(21308, self.session.commands())
        self.assertNotIn(21317, self.session.commands())

    def test_zero_or_multiple_sweep_count_is_not_credited(self):
        for count in (0, 2):
            self.session = GuildSession()
            self.session.overrides[21317] = self.session.typed(
                21317, {"code": 1, "do_count": count})
            result = self.run_task()
            self.assertFalse(result["ok"])
            self.assertEqual(result["swept"], 0)
            self.assertEqual(self.session.commands().count(21317), 1)

    def test_one_reply_operations_stop_on_target_but_state_pushes_keep_collection(self):
        class Client:
            def __init__(self):
                self.options = []
            def send(self, command, values):
                self.command = command
            def pump(self, **options):
                self.options.append(options)
                return [(12741, {"msg": "fixture"}), (self.command, {"fixture": 1})]
        commands = (21317, 23802, 23804, 23805, 23806, 24810, 24812)
        for command in commands:
            client = Client()
            with self.subTest(command=command):
                self.assertEqual(TF._ask(client, command, secs=.05), {"fixture": 1})
                self.assertEqual(len(client.options), 1)
                self.assertTrue(client.options[0]["until"](command))
                self.assertFalse(client.options[0]["until"](12741))
                self.assertEqual([code for code, _ in TF.last_frames()], [12741, command])
        self.assertFalse({21300, 23800, 11000, 11025, 21308} & TF._SINGLE_REPLY_COMMANDS)

    def test_runtime_packaging_lists_include_normal_engine(self):
        import build_exe
        import build_release
        self.assertIn("guildboss_runtime", build_exe.HIDDEN)
        self.assertIn("guildboss_runtime.py", build_release.RUNTIME)


if __name__ == "__main__":
    unittest.main()
