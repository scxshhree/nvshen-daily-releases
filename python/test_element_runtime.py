"""Actual temple engine with typed Codec transport and native camp constraints."""

import copy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import element_runtime as E
import element_temple as ET
import nvshen_bot as NB
import panel_partner as PP
import task_feature as TF
from test_planes_runtime import blank


class ElementFixture:
    def __init__(self):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.cli, self.sock, self.frames, self.calls = self, object(), [], []
        self.close = Mock()
        self.stopped, self.win, self.in_combat = False, 1, 0
        self.on_send = lambda *_: None
        self.reject = self.unknown = None
        self.bad_progress, self.bad_count = False, False
        self.drop_ready = False
        self.current = dict(day=3, num=10, buy_num=0, pr_buy_num=0, refresh_time=0,
                            list=[dict(type=2, group=3, boss_id=0, endtime=2000000000)] + [
                                dict(type=kind, group=group, boss_id=0, endtime=0)
                                for kind, group in ((1, 1), (3, 5), (4, 7), (5, 9))])
        self.saved = dict(type=13, formation_type=15, pos_info=[], hallows_id=5)
        self.heroes = [dict(partner_id=i, bid=100+i, camp=1 if i <= 6 else 4,
                            power=1000+i, star=10, lev=100) for i in range(1, 13)]
        self.pending_command = None

    def now(self):
        return 1999990000

    def pump(self, **_):
        return []

    def frame(self, command, **values):
        value = dict(blank(self.codec.recv[str(command)]), **values)
        raw = self.codec.enc_fields(self.codec.recv[str(command)], value)
        self.frames.append((command, raw))
        return value

    def send(self, command, body=None, **_):
        body = body or {}
        self.calls.append((command, copy.deepcopy(body)))
        self.on_send(command, body)
        value = blank(self.codec.recv[str(command)])
        if command == 25000:
            value.update(copy.deepcopy(self.current))
        elif command == 11211:
            value.update(copy.deepcopy(self.saved))
            value["type"] = body["type"]
        elif command == 20030:
            value["is_in_combat"] = self.in_combat
        elif command == 25003:
            self.current["num"] += 1
            self.current["buy_num"] += 1
            value["code"] = 1
        elif command in (25001, 25002):
            value["code"] = 1
            self.pending_command = command
            if command == 25001:
                self.frame(20027, combat_type=25)
            elif not self.bad_count:
                self.current["num"] -= 1
        elif command in (20001, 20028):
            if not self.drop_ready:
                self.frame(command, code=1)
            self.frame(20002, combat_type=25)
            return None
        elif command in (20062, 20005):
            if command == 20062:
                self.frame(20062, code=1)
            if self.win == 1:
                if not self.bad_count:
                    self.current["num"] -= 1
                if not self.bad_progress:
                    self.current["list"][0]["boss_id"] += 1
            self.frame(20006, combat_type=25, result=self.win)
            return None
        elif command == 20019:
            self.frame(20004, combat_type=25)
            return None
        else:
            raise AssertionError(command)
        if command == self.reject:
            value.update(code=0, msg="Fixture rejection")
        if command == self.unknown:
            return None
        raw = self.codec.enc_fields(self.codec.recv[str(command)], value)
        self.frames.append((command, raw))
        return self.codec.decode(command, raw)


class ElementTests(unittest.TestCase):
    def setUp(self):
        self.f = ElementFixture()
        self.partner_patch = patch.object(PP, "fetch_partners", side_effect=lambda *_, **kw: copy.deepcopy(self.f.heroes))
        self.partner_patch.start()
        self.addCleanup(self.partner_patch.stop)

    def run_element(self, **ps):
        return E.run_task(self.f, ps, stop=lambda: self.f.stopped)

    def sent(self, cmd):
        return [body for command, body in self.f.calls if command == cmd]

    def test_ten_real_codec_battles_confirm_progress_count_six_slot_and_saved_hallows(self):
        result = self.run_element()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 10)
        self.assertEqual(self.f.current["num"], 0)
        self.assertEqual(self.f.current["list"][0]["boss_id"], 10)
        self.assertEqual([row["boss_id"] for row in self.sent(25001)], list(range(1, 11)))
        for body in self.sent(25001):
            self.assertEqual(body["formation_type"], 15)
            self.assertEqual(body["hallows_id"], 5)
            self.assertEqual(len(body["pos_info"]), 6)
        self.assertEqual(len(self.sent(20062)), 10)
        self.assertFalse(set(cmd for cmd, _ in self.f.calls) & {11212, 25002, 25003})
        self.assertTrue(all(row["confirmed"] for row in result.replies[1:]))

    def test_real_registered_and_legacy_factory_share_failure_without_fallback(self):
        self.f.reject = 25001
        with patch.object(TF, "make_r", return_value=self.f):
            result = TF.mk_element().run(object(), {"params": {"element": {}}})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.sent(25001)), 1)
        self.assertEqual(self.sent(25002), [])

    def test_dry_and_zero_budget_never_fetch_heroes_or_mutate(self):
        for options in ({"dry_run": True}, {"max_fight": 0}, {"max_challenge": 0},
                        {"challenge": False}):
            with self.subTest(options=options):
                self.f = ElementFixture()
                result = self.run_element(**options)
                self.assertTrue(result.ok, result.detail)
                self.assertEqual([cmd for cmd, _ in self.f.calls], [25000])

    def test_zero_available_is_idle_and_no_purchase_by_default(self):
        self.f.current["num"] = 0
        result = self.run_element()
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(self.sent(25003), [])

    def test_boolean_unknown_missing_and_trailing_state_refuse(self):
        original = self.f.send
        for change in ({"num": True}, {"day": 0}, {"_trailing": 1}, {"list": None}):
            with self.subTest(change=change):
                self.f = ElementFixture()
                original = self.f.send
                def send(command, body=None, **kw):
                    value = original(command, body, **kw)
                    if command == 25000:
                        value.update(change)
                    return value
                self.f.send = send
                result = self.run_element()
                self.assertFalse(result.ok)
                self.assertEqual(self.sent(25001), [])

    def test_duplicate_types_and_unknown_groups_refuse(self):
        for duplicate in (True, False):
            self.f = ElementFixture()
            if duplicate:
                self.f.current["list"].append(copy.deepcopy(self.f.current["list"][0]))
            else:
                self.f.current["list"][0]["group"] = 7
            self.assertFalse(self.run_element().ok)
            self.assertEqual(self.sent(25001), [])

    def test_expired_or_wrong_day_or_closed_requested_temple_never_falls_back(self):
        for options, update in (({}, {"endtime": 1}), ({"temple": 4}, {}), ({}, {})):
            self.f = ElementFixture()
            self.f.current["list"][0].update(update)
            if not options and not update:
                self.f.current["day"] = 2
            result = self.run_element(**options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.sent(25001), [])

    def test_team_deduplicates_species_within_requirement_then_fills_strongest(self):
        heroes = self.f.heroes + [dict(self.f.heroes[0], partner_id=99, power=9999)]
        selected = E.select_team(heroes, [[1, 4]])
        self.assertEqual(len({row["bid"] for row in selected}), 6)
        self.assertEqual(len(selected), 6)
        self.assertEqual(sum(row["camp"] == 1 for row in selected), 4)
        self.assertIn(99, [row["partner_id"] for row in selected])

    def test_missing_camp_requirement_never_fills_with_wrong_camp(self):
        self.f.heroes = [hero for hero in self.f.heroes if hero["camp"] != 1]
        result = self.run_element()
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(25001), [])

    def test_five_slot_saved_formation_only_changes_temporary_challenge_not_saved_team(self):
        self.f.saved["formation_type"] = 1
        result = self.run_element(max_fight=1)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(25001)[0]["formation_type"], 11)
        self.assertEqual(self.f.saved["formation_type"], 1)
        self.assertEqual(self.sent(11212), [])

    def test_loss_stops_and_never_sweeps_prior_progress(self):
        self.f.current["list"][0]["boss_id"] = 10
        self.f.win = 2
        result = self.run_element(sweep=True)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.sent(25001)), 1)
        self.assertEqual(self.sent(25002), [])
        self.assertTrue(result.replies[0]["modeResult"]["actualLoss"])

    def test_partial_confirmed_wins_survive_later_failure(self):
        def later(command, body):
            if command == 25001 and body["boss_id"] == 3:
                self.f.win = 2
        self.f.on_send = later
        result = self.run_element()
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual(self.f.current["num"], 8)
        self.assertEqual(len(self.sent(25001)), 3)

    def test_accepted_but_bad_stage_or_count_never_credit_or_repeat(self):
        for field in ("bad_progress", "bad_count"):
            self.f = ElementFixture()
            setattr(self.f, field, True)
            result = self.run_element()
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.sent(25001)), 1)

    def test_rejected_or_unknown_write_never_wait_or_retry(self):
        for key in ("reject", "unknown"):
            self.f = ElementFixture()
            setattr(self.f, key, 25001)
            result = self.run_element()
            self.assertFalse(result.ok)
            self.assertEqual(self.sent(20001), [])
            self.assertEqual(len(self.sent(25001)), 1)
            self.assertFalse(result.replies[-1]["confirmed"])

    def test_stop_after_each_query_or_write_never_continues(self):
        for target in (25000, 11211, 20030, 25001, 20001, 20062):
            self.f = ElementFixture()
            self.f.on_send = lambda cmd, _: setattr(self.f, "stopped", cmd == target)
            result = self.run_element()
            self.assertFalse(result.ok)
            self.assertEqual(self.f.calls[-1][0], target)
            self.f.close.assert_not_called()

    def test_socket_change_and_transport_error_stop_without_followup(self):
        for key, value in (("sock", object()), ("_transport_err", "FixtureEOF")):
            self.f = ElementFixture()
            self.f.on_send = lambda cmd, _: setattr(self.f, key, value) if cmd == 25001 else None
            result = self.run_element()
            self.assertFalse(result.ok)
            self.assertEqual(self.sent(20001), [])
            self.assertEqual(len(self.sent(25001)), 1)

    def test_busy_preflight_never_starts_battle(self):
        self.f.in_combat = 1
        self.assertFalse(self.run_element().ok)
        self.assertEqual(self.sent(25001), [])

    def test_sweep_requires_tenth_clear_and_counts_exact_decrement(self):
        for cleared in (9, 10):
            self.f = ElementFixture()
            self.f.current["list"][0]["boss_id"] = cleared
            result = self.run_element(challenge=False, sweep=True, max_sweep=2)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 0 if cleared == 9 else 2)
            self.assertEqual(len(self.sent(25002)), result.done)
            self.assertEqual(self.sent(25001), [])

    def test_purchase_requires_both_optin_and_positive_budget(self):
        for options in ({"buy_count": True}, {"buy_limit": 1}):
            self.f = ElementFixture()
            self.f.current["num"] = 0
            result = self.run_element(**options)
            self.assertTrue(result.ok)
            self.assertEqual(self.sent(25003), [])
        self.f = ElementFixture()
        self.f.current["num"] = 0
        result = self.run_element(buy_count=True, buy_limit=1, max_fight=1)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(len(self.sent(25003)), 1)
        self.assertEqual(result.replies[0]["modeResult"]["bought"], 1)

    def test_all_invalid_options_fail_before_query(self):
        for options in ({"dry_run": 1}, {"max_fight": True}, {"temple": 6},
                        {"buy_limit": 9}, {"max_sweep": -1}, {"skip_animation": "false"}):
            self.f = ElementFixture()
            self.assertFalse(self.run_element(**options).ok)
            self.assertEqual(self.f.calls, [])

    def test_no_skip_drives_normal_playback_not_forced_skip(self):
        result = self.run_element(max_fight=1, skip_animation=False)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.sent(20062), [])
        self.assertEqual(len(self.sent(20019)), 1)
        self.assertEqual(len(self.sent(20005)), 1)

    def test_old_and_foreign_result_cannot_replace_missing_current_result(self):
        self.f.frame(20006, combat_type=25, result=1)
        self.f.drop_ready = True
        result = self.run_element(max_fight=1)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.sent(25001)), 1)

    def test_export_matches_native_table_and_all_twenty_groups(self):
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_element_data import build_config
        self.assertEqual(E.load_rules(), json.loads(json.dumps(build_config())))
        self.assertEqual(sum(len(rows) for rows in E.load_rules()["groups"].values()), 240)
        self.assertEqual(E.load_rules()["groups"]["3"]["6"]["limit"], [[1, 4]])

    def test_real_captured_battle_arrays_support_signed_values_and_uint64(self):
        import hashlib
        source = Path(__file__).resolve().parents[1] / (
            "reports/python-pre-reset-element-last2-20261027-2335/summary.json")
        self.assertEqual(hashlib.sha256(source.read_bytes()).hexdigest(),
                         "527771fedf3dcf8ef59bdf7a70bb09411a5d70be697de0cc78f8f34a8e1b8c97")
        data = json.loads(source.read_text(encoding="utf-8"))
        trace = next(role["elementActions"][0]["battleTrace"] for role in data["roles"]
                     if role.get("elementActions"))
        for row in trace:
            command, value = row["command"], row["data"]
            raw = self.f.codec.enc_fields(self.f.codec.recv[str(command)], value)
            self.assertEqual(E.validate(self.f, command, self.f.codec.decode(command, raw)), value)
        fields = [{"name": "signed", "type": "int32"}, {"name": "hp", "type": "uint64"}]
        E.validate_fields(fields, {"signed": -100, "hp": 1 << 40})
        for value in ({"signed": True, "hp": 1}, {"signed": -(1 << 31)-1, "hp": 1},
                      {"signed": 1, "hp": 1 << 64}):
            with self.assertRaises(ValueError):
                E.validate_fields(fields, value)
