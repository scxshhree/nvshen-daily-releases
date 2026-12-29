"""Diamond junior pass purchases: cost, immediate returns, resources and replay fences."""

from copy import deepcopy
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

import battlepass_runtime as BP
import pass_unlock as U
import task_feature as TF
import task_runner as TR
from test_pyramid_free import PyramidGame, empty


class UnlockGame(PyramidGame):
    def __init__(self):
        super().__init__()
        self.states = {
            29331: dict(end_time=900, group_id=44, activity=120, junior_status=0,
                        senior_status=0, reward_list=[]),
            29620: dict(end_time=900, activity=180, junior_status=0,
                        senior_status=0, reward_list=[])}
        self.money.update(gold=5000, red_gold=100)
        self.items = {}
        self.emit_assets = True
        self.price_delta = 0
        self.activate_update = self.claim_update = self.grant = True
        self.ack = {"flag": 1, "msg": ""}
        self.after_action = lambda command: None
        self.before_action = lambda command: None
        self.push_money()

    def push_money(self):
        if self.emit_assets:
            self.client.frames.append((10302, deepcopy(self.money)))

    def route(self, command, values):
        self.after_send(command)
        if command == 24952:
            return dict(period=0, cur_day=0, end_time=0, lev=0,
                        rmb_status=0, win_count=0, list=[])
        if command == 25219:
            return {"recruit_list": []}
        if command in (29331, 29620):
            return deepcopy(self.states[command])
        if command in (10500, 10501, 10502, 10503):
            result = empty(self.client.codec.recv[str(command)])
            if command == 10500:
                fields = next(field["fields"] for field in self.client.codec.recv[str(command)]
                              if field["name"] == "item_list")
                for index, (bid, count) in enumerate(self.items.items(), 1):
                    item = empty(fields)
                    item.update(id=index, base_id=bid, quantity=count)
                    result["item_list"].append(item)
            return result
        self.before_action(command)
        if command in (29332, 29621):
            query = 29331 if command == 29332 else 29620
            if self.activate_update:
                self.states[query]["junior_status"] = 1
            cost = (100 if command == 29332 else 150) + self.price_delta
            red = min(cost, self.money["red_gold"])
            self.money["red_gold"] -= red
            self.money["gold"] -= cost - red
            self.push_money()
        elif command in (29333, 29622):
            query = 29331 if command == 29333 else 29620
            config = U.load_config()
            rules = config["holiday"]["44"] if query == 29331 else config["meme"]
            if self.claim_update:
                before = BP.state(self.client.codec, query, self.states[query])
                self.states[query] = BP.expected_after(command, before, values)
            if self.grant:
                for bid, count in rules["rewards"][str(values["reward_id"])]["items"]:
                    if bid == 3:
                        self.money["gold"] += count
                    else:
                        self.items[bid] = self.items.get(bid, 0) + count
                self.push_money()
        else:
            raise AssertionError("No cash charge, levels, draws or other gameplay")
        self.after_action(command)
        return deepcopy(self.ack)


class PassUnlockTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        replacement = patch.object(U, "RECEIPT_DIR", Path(directory.name) / "receipts")
        replacement.start()
        self.addCleanup(replacement.stop)
        self.game = UnlockGame()

    def run_unlock(self, query=29331, params=None, **kwargs):
        return U.run_unlock(self.game.reader, query, params if params is not None else {
            "execute": True, "allow_meme_resources": True}, **kwargs)

    def codes(self):
        return [code for code, _ in self.game.client.sent]

    def saved(self):
        return U.read_receipt((self.game.bot.role["rid"], self.game.bot.role["srv_id"]))

    def test_literal_prices_rewards_and_asset_mapping_are_exported_from_native_sources(self):
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_battlepass_data import build_config
        exported = build_config()["diamondUnlocks"]
        self.assertEqual(U.load_config(), exported)
        self.assertEqual(exported["holiday"]["44"]["cost"], [3, 100])
        self.assertEqual(exported["holiday"]["44"]["rewards"]["1"]["items"], [[3, 100]])
        self.assertEqual(exported["meme"]["cost"], [3, 150])
        self.assertEqual(exported["assetFields"]["22"], "hero_exp")

    def test_unlock_and_two_tiers_restore_diamonds_and_deliver_resources_once(self):
        def reserved(command):
            self.assertEqual(self.saved()["pending"]["stage"],
                             "activate" if command == 29332 else "claim")
        self.game.before_action = reserved
        result = self.run_unlock()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        summary = result.replies[0]
        self.assertEqual(summary["confirmedUnlocks"], 1)
        self.assertEqual(summary["plan"]["policy"], "immediate-diamond-return")
        self.assertTrue(summary["verifiedResourceDelivery"])
        self.assertFalse(summary["unknownWrite"])
        self.assertEqual(self.game.money["gold"] + self.game.money["red_gold"], 5100)
        self.assertEqual(self.game.items, {10001: 100})
        self.assertEqual(self.codes().count(29332), 1)
        self.assertIsNone(self.saved()["pending"])
        self.assertIn("29331", self.saved()["completed"])
        self.game.client.sent.clear()
        self.assertTrue(self.run_unlock().idle)
        self.assertEqual(self.codes(), [29331])

    def test_meme_resource_policy_is_explicit_and_never_claimed_as_diamond_refund(self):
        self.assertTrue(self.run_unlock(29620, {"execute": True}).idle)
        self.assertEqual(self.codes(), [29620])
        self.game.client.sent.clear()
        result = self.run_unlock(29620)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        summary = result.replies[0]
        self.assertEqual(summary["plan"]["policy"], "user-authorized-meme-resources")
        self.assertEqual(summary["plan"]["diamondReturn"], 0)
        self.assertEqual(self.game.money["gold"] + self.game.money["red_gold"], 4950)
        self.assertEqual(self.game.items, {72005: 15, 216001: 5})
        self.assertEqual(self.codes().count(29621), 1)

    def test_gem_essence_offer_requires_explicit_opt_in_and_all_ten_tiers(self):
        before = dict(self.game.states[29331], group_id=22, activity=840)
        self.assertIsNone(U.plan_unlock(29331, before))
        plan = U.plan_unlock(29331, before, allow_gem_essence=True)
        self.assertEqual(plan["cost"], 100)
        self.assertEqual(plan["diamondReturn"], 0)
        self.assertEqual(plan["items"], {204100100: 10000})
        self.assertEqual(plan["rewardIds"], list(range(1, 11)))
        self.assertIsNone(U.plan_unlock(29331, dict(before, activity=549), allow_gem_essence=True))
        self.assertIsNone(U.plan_unlock(29331, before, max_cost=99, allow_gem_essence=True))

    def test_preview_no_ready_zero_budget_low_budget_and_no_extra_gain_never_purchase(self):
        for kind in ("preview", "not-ready", "zero-claims", "few-claims", "low-cost", "equal-only"):
            self.game = UnlockGame()
            options = {"execute": True}
            if kind == "preview":
                options["execute"] = False
            elif kind == "not-ready":
                self.game.states[29331]["activity"] = 49
            elif kind == "zero-claims":
                options["max_claim"] = 0
            elif kind == "few-claims":
                options["max_claim"] = 1
            elif kind == "low-cost":
                options["max_unlock_cost"] = 99
            else:
                self.game.states[29331]["activity"] = 50
            result = self.run_unlock(params=options)
            self.assertTrue(result.ok, (kind, result.detail))
            self.assertNotIn(29332, self.codes())
        self.assertFalse(U.RECEIPT_DIR.exists())

    def test_insufficient_balance_never_reserves_or_purchases(self):
        self.game.money.update(gold=0, red_gold=99)
        self.game.push_money()
        result = self.run_unlock()
        self.assertTrue(result.idle, result.detail)
        self.assertNotIn(29332, self.codes())
        self.assertIsNone(self.saved()["pending"])

    def test_bad_options_and_unsupported_family_fail_before_queries(self):
        for options in (False, [], {"execute": 1}, {"allow_meme_resources": "true"},
                        {"max_claim": True}, {"max_unlock_cost": -1}):
            self.assertFalse(self.run_unlock(params=options).ok)
        self.assertFalse(self.run_unlock(24952).ok)
        self.assertEqual(self.codes(), [])

    def test_unknown_activation_ack_or_no_new_status_keeps_pending_and_blocks_restart(self):
        for index, kind in enumerate(("missing", "reject", "truncated", "unchanged")):
            self.game = UnlockGame()
            self.game.bot.role["rid"] += index
            if kind == "missing":
                self.game.ack = None
            elif kind == "reject":
                self.game.ack = {"flag": 0, "msg": ""}
            elif kind == "truncated":
                self.game.ack = {"flag": 1}
            else:
                self.game.activate_update = False
            result = self.run_unlock()
            self.assertFalse(result.ok, kind)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.codes().count(29332), 1)
            self.assertNotIn(29333, self.codes())
            self.game.client.sent.clear()
            self.game.client.now = lambda: 100000
            self.assertFalse(self.run_unlock().ok)
            self.assertEqual(self.codes(), [])

    def test_actual_price_mismatch_or_missing_fresh_currency_push_never_claims(self):
        for index, kind in enumerate(("price", "push")):
            self.game = UnlockGame()
            self.game.bot.role["rid"] += index
            if kind == "price":
                self.game.price_delta = 1
            else:
                self.game.emit_assets = False
            result = self.run_unlock()
            self.assertFalse(result.ok)
            self.assertTrue(result.replies[0]["unknownWrite"])
            self.assertEqual(self.codes().count(29332), 1)
            self.assertNotIn(29333, self.codes())

    def test_unknown_claim_or_claimed_flag_without_loot_never_replays(self):
        for index, kind in enumerate(("ack", "state", "loot")):
            self.game = UnlockGame()
            self.game.bot.role["rid"] += index
            def change(command):
                if command == 29333:
                    if kind == "ack":
                        self.game.ack = None
                    elif kind == "state":
                        self.game.claim_update = False
                    else:
                        self.game.grant = False
            self.game.before_action = change
            result = self.run_unlock()
            self.assertFalse(result.ok, (kind, result.detail))
            self.assertIsNotNone(self.saved()["pending"])
            self.assertEqual(self.codes().count(29332), 1)
            self.game.client.sent.clear()
            self.assertFalse(self.run_unlock().ok)
            self.assertEqual(self.codes(), [])

    def test_role_socket_stop_day_or_expiry_after_activation_never_claims(self):
        for index, kind in enumerate(("role", "socket", "stop", "day", "expiry")):
            self.game, stopped = UnlockGame(), [False]
            self.game.bot.role["rid"] += index
            def change(command):
                if command != 29332:
                    return
                if kind == "role":
                    self.game.bot.role["rid"] += 99
                elif kind == "socket":
                    self.game.client.sock = object()
                elif kind == "stop":
                    stopped[0] = True
                else:
                    self.game.client.now = lambda: 100000 if kind == "day" else 1000
            self.game.after_action = change
            result = self.run_unlock(stop=lambda: stopped[0])
            self.assertFalse(result.ok, kind)
            self.assertNotIn(29333, self.codes())
            self.assertEqual(self.codes().count(29332), 1)

    def test_corrupt_ledger_or_stale_lock_fail_closed(self):
        path = U.receipt_path((self.game.bot.role["rid"], self.game.bot.role["srv_id"]))
        path.parent.mkdir()
        path.write_text("{}", encoding="utf-8")
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.codes(), [])
        path.unlink()
        path.with_suffix(".lock").write_text("fixture", encoding="utf-8")
        self.assertFalse(self.run_unlock().ok)
        self.assertNotIn(29332, self.codes())

    def test_completed_ledger_blocks_a_rolled_back_locked_state(self):
        self.assertTrue(self.run_unlock().ok)
        self.game.states[29331].update(junior_status=0, reward_list=[])
        self.game.client.sent.clear()
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.codes(), [29331])

    def test_registered_battlepass_uses_both_policies_and_returns_current_final_states(self):
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR.build_tasks()["battlepass"].run(self.game.bot, {
                "params": {"battlepass": {"unlock_profitable": True, "allow_meme_resources": True}},
                "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 4)
        self.assertEqual(result.replies[0]["confirmedUnlocks"], 2)
        self.assertEqual(result.replies[0]["remainingClaims"], 0)
        self.assertEqual(self.codes().count(29332), 1)
        self.assertEqual(self.codes().count(29621), 1)
        self.assertEqual(self.game.money["gold"] + self.game.money["red_gold"], 4950)
        self.assertEqual(set(self.saved()["completed"]), {"29331", "29620"})

    def test_registered_preview_disabled_purchase_and_zero_claim_budget_never_unlock(self):
        for options in ({"unlock_profitable": False}, {"unlock_profitable": True, "dry_run": True},
                        {"unlock_profitable": True, "claim": False},
                        {"unlock_profitable": True, "max_claim": 0}):
            self.game = UnlockGame()
            with patch.object(TF, "make_r", return_value=self.game.reader):
                result = TR.build_tasks()["battlepass"].run(self.game.bot, {
                    "params": {"battlepass": options}, "log": lambda _: None})
            self.assertTrue(result.ok, result.detail)
            self.assertFalse(set(self.codes()) & {29332, 29621, 29333, 29622})
        self.assertFalse(U.RECEIPT_DIR.exists())

    def test_unknown_first_family_blocks_second_family_purchase(self):
        self.game.ack = None
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR.build_tasks()["battlepass"].run(self.game.bot, {
                "params": {"battlepass": {"unlock_profitable": True, "allow_meme_resources": True}},
                "log": lambda _: None})
        self.assertFalse(result.ok)
        self.assertEqual(self.codes().count(29332), 1)
        self.assertNotIn(29620, self.codes())
        self.assertNotIn(29621, self.codes())

    def test_registered_existing_unlock_cannot_replay_an_unknown_claim(self):
        def missing_claim(command):
            if command == 29333:
                self.game.ack = None
                self.game.claim_update = self.game.grant = False
        self.game.before_action = missing_claim
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.saved()["pending"]["stage"], "claim")
        self.assertEqual(self.game.states[29331]["junior_status"], 1)
        self.game.before_action = lambda command: None
        self.game.ack = {"flag": 1, "msg": ""}
        self.game.client.sent.clear()
        with patch.object(TF, "make_r", return_value=self.game.reader):
            result = TR.build_tasks()["battlepass"].run(self.game.bot, {
                "params": {"battlepass": {"unlock_profitable": False}},
                "log": lambda _: None})
        self.assertFalse(result.ok, result.detail)
        self.assertNotIn(29333, self.codes())
        self.assertNotIn(29621, self.codes())
        self.assertIsNotNone(self.saved()["pending"])

    def test_transaction_baseline_is_durable_before_first_write(self):
        def inspect(command):
            paths = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
            self.assertEqual(len(paths), 1)
            evidence = json.loads(paths[0].read_text(encoding="utf-8"))
            self.assertEqual(evidence["role"], [self.game.bot.role["rid"], self.game.bot.role["srv_id"]])
            self.assertEqual(evidence["beforeResources"]["money"]["gold"], 5000)
            self.assertEqual(evidence["beforeResources"]["money"]["red_gold"], 100)
            self.assertEqual(evidence["plan"]["cost"], 100)
            event = evidence["events"][-1]
            self.assertEqual(event["kind"], "reserved")
            self.assertEqual(event["token"]["stage"], "activate" if command == 29332 else "claim")
        self.game.before_action = inspect
        result = self.run_unlock()
        self.assertTrue(result.ok, result.detail)
        paths = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
        evidence = json.loads(paths[0].read_text(encoding="utf-8"))
        self.assertEqual(evidence["events"][-1]["kind"], "completed")
        self.assertEqual(evidence["events"][-1]["confirmedClaims"], 2)
        self.assertTrue(evidence["events"][-1]["verifiedResourceDelivery"])

    def test_evidence_write_failure_stops_before_money_or_pending_changes(self):
        with patch.object(U, "_write_evidence", side_effect=OSError("fixture disk failure")):
            result = self.run_unlock()
        self.assertFalse(result.ok)
        self.assertNotIn(29332, self.codes())
        self.assertIsNone(self.saved()["pending"])
        self.assertEqual(self.game.money["gold"] + self.game.money["red_gold"], 5100)

    def test_missing_activation_reply_retains_baseline_without_replaying(self):
        self.game.ack = None
        self.assertFalse(self.run_unlock().ok)
        paths = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
        self.assertEqual(len(paths), 1)
        evidence = json.loads(paths[0].read_text(encoding="utf-8"))
        self.assertEqual(evidence["beforeResources"]["money"]["gold"], 5000)
        self.assertEqual(evidence["events"][-1]["kind"], "reserved")
        self.assertEqual(evidence["events"][-1]["token"], self.saved()["pending"])
        before = paths[0].read_bytes()
        self.game.client.sent.clear()
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.codes(), [])
        self.assertEqual(paths[0].read_bytes(), before)

    def test_claim_evidence_failure_never_sends_that_claim_or_clears_pending(self):
        native = U._write_evidence
        def write(path, value):
            event = value["events"][-1]
            if event["kind"] == "reserved" and event["token"]["stage"] == "claim":
                raise OSError("fixture journal unavailable")
            return native(path, value)
        with patch.object(U, "_write_evidence", side_effect=write):
            result = self.run_unlock()
        self.assertFalse(result.ok)
        self.assertEqual(result.replies[0]["confirmedUnlocks"], 1)
        self.assertNotIn(29333, self.codes())
        self.assertEqual(self.saved()["pending"]["stage"], "activate")
        self.game.client.sent.clear()
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.codes(), [])

    def test_twelve_concurrent_roles_keep_separate_baselines_and_results(self):
        barrier = threading.Barrier(12)
        def execute(index):
            game = UnlockGame()
            game.bot.role["rid"] += index
            game.money["gold"] += index * 1000
            game.push_money()
            def wait(command):
                if command == 29332:
                    barrier.wait(10)
            game.before_action = wait
            result = U.run_unlock(game.reader, 29331, {"execute": True})
            return game.bot.role, result
        with ThreadPoolExecutor(max_workers=12) as pool:
            results = list(pool.map(execute, range(12)))
        self.assertTrue(all(result.ok for _, result in results),
                        [result.detail for _, result in results])
        files = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
        self.assertEqual(len(files), 12)
        evidence = [json.loads(path.read_text(encoding="utf-8")) for path in files]
        self.assertEqual(len({row["role"][0] for row in evidence}), 12)
        self.assertEqual({row["beforeResources"]["money"]["gold"] for row in evidence},
                         {5000 + index * 1000 for index in range(12)})
        self.assertTrue(all(row["events"][-1]["kind"] == "completed" for row in evidence))
        self.assertFalse(list(U.RECEIPT_DIR.glob("*.lock")))
        self.assertTrue(all(U.read_receipt((role["rid"], role["srv_id"]))["pending"] is None
                            for role, _ in results))

    def test_abrupt_process_exit_keeps_original_baseline_lock_and_pending(self):
        code = (
            "import os, sys; from pathlib import Path; "
            "import pass_unlock as U; from test_pass_unlock import UnlockGame; "
            "U.RECEIPT_DIR = Path(sys.argv[1]); g = UnlockGame(); "
            "g.after_action = lambda c: os._exit(23) if c == 29332 else None; "
            "U.run_unlock(g.reader, 29331, {'execute': True})"
        )
        completed = subprocess.run([sys.executable, "-X", "utf8", "-c", code, str(U.RECEIPT_DIR)],
                                   cwd=Path(__file__).resolve().parent,
                                   capture_output=True, timeout=20)
        self.assertEqual(completed.returncode, 23, completed.stderr.decode("utf-8", errors="replace"))
        self.assertEqual(self.saved()["pending"]["stage"], "activate")
        self.assertTrue(U.receipt_path(self.saved()["role"]).with_suffix(".lock").is_file())
        files = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
        self.assertEqual(len(files), 1)
        before = files[0].read_bytes()
        evidence = json.loads(before.decode("utf-8"))
        self.assertEqual(evidence["beforeResources"]["money"]["gold"], 5000)
        self.assertEqual(evidence["events"][-1]["kind"], "reserved")
        self.assertFalse(self.run_unlock().ok)
        self.assertEqual(self.codes(), [])
        self.assertEqual(files[0].read_bytes(), before)

    def registered(self, options):
        with patch.object(TF, "make_r", return_value=self.game.reader):
            return TR.build_tasks()["battlepass"].run(self.game.bot, {
                "params": {"battlepass": options}, "log": lambda _: None})

    def test_meme_only_scope_unlocks_just_the_selected_native_pass(self):
        result = self.registered({
            "meme_only": True, "unlock_profitable": True, "allow_meme_resources": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(result.replies[0]["checkedQueries"], [29620])
        self.assertNotIn(29331, self.codes())
        self.assertNotIn(29332, self.codes())
        self.assertNotIn(29333, self.codes())
        self.assertNotIn(24952, self.codes())
        self.assertNotIn(25219, self.codes())
        self.assertEqual(self.codes().count(29621), 1)
        self.assertEqual(self.game.money["gold"] + self.game.money["red_gold"], 4950)
        self.assertEqual(set(self.saved()["completed"]), {"29620"})
        self.assertIn("模因戰令", result.detail)

    def test_meme_only_preview_or_zero_budget_never_queries_another_family(self):
        for options in ({"dry_run": True}, {"max_claim": 0}, {"max_unlock_cost": 0}):
            self.game.client.sent.clear()
            result = self.registered(dict(
                meme_only=True, unlock_profitable=True, allow_meme_resources=True, **options))
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(self.codes())
            self.assertEqual(set(self.codes()), {29620})
        self.assertFalse(U.RECEIPT_DIR.exists())

    def test_meme_only_requires_bool_and_never_bypasses_a_different_pending_pass(self):
        for invalid in (1, "true", None, []):
            result = self.registered({"meme_only": invalid})
            self.assertFalse(result.ok, invalid)
            self.assertEqual(self.codes(), [])
        self.game.ack = None
        self.assertFalse(self.run_unlock().ok)
        self.game.client.sent.clear()
        before = U.receipt_path(self.saved()["role"]).read_bytes()
        result = self.registered({
            "meme_only": True, "unlock_profitable": True, "allow_meme_resources": True})
        self.assertFalse(result.ok)
        self.assertEqual(self.codes(), [])
        self.assertEqual(U.receipt_path(self.saved()["role"]).read_bytes(), before)

    def test_meme_only_claims_existing_earned_tiers_without_activating_another_pass(self):
        self.game.states[29620]["junior_status"] = 1
        result = self.registered({"meme_only": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(set(self.codes()), {29620, 29622, 10500, 10501, 10502, 10503})
        self.assertEqual(self.game.states[29331]["junior_status"], 0)

    def test_registered_existing_pass_persists_baseline_and_reservation_before_claim(self):
        self.game.states[29620]["junior_status"] = 1
        def inspect(command):
            self.assertEqual(command, 29622)
            pending = self.saved()["pending"]
            self.assertIsNotNone(pending)
            self.assertEqual(pending["stage"], "claim")
            files = list((U.RECEIPT_DIR / "evidence").glob("*/*.json"))
            self.assertEqual(len(files), 1)
            evidence = json.loads(files[0].read_text(encoding="utf-8"))
            self.assertEqual(evidence["beforeResources"]["money"]["gold"], 5000)
            self.assertEqual(evidence["plan"]["cost"], 0)
        self.game.before_action = inspect
        result = self.registered({"meme_only": True, "unlock_profitable": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertIsNone(self.saved()["pending"])
        self.assertEqual(self.saved()["completed"]["29620"]["reward_id"], 2)
        self.assertNotIn(29621, self.codes())

    def test_unknown_existing_pass_claim_ack_blocks_all_later_registered_io(self):
        self.game.states[29620]["junior_status"] = 1
        self.game.ack = None
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": True}).ok)
        self.assertIsNotNone(self.saved()["pending"])
        self.game.client.sent.clear()
        self.game.ack = {"flag": 1, "msg": ""}
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": True}).ok)
        self.assertEqual(self.codes(), [])

    def test_existing_pass_flags_without_resources_cannot_complete_the_receipt(self):
        self.game.states[29620]["junior_status"] = 1
        self.game.grant = False
        result = self.registered({"meme_only": True, "unlock_profitable": True})
        self.assertFalse(result.ok)
        self.assertIsNotNone(self.saved()["pending"])
        self.assertNotIn("29620", self.saved()["completed"])

    def test_existing_pass_newly_earned_tiers_are_allowed_but_same_period_rollback_is_not(self):
        self.game.states[29620]["junior_status"] = 1
        self.assertTrue(self.registered({"meme_only": True, "unlock_profitable": True, "max_claim": 1}).ok)
        self.game.client.sent.clear()
        self.assertTrue(self.registered({"meme_only": True, "unlock_profitable": True}).ok)
        self.assertEqual(self.codes().count(29622), 1)
        self.game.states[29620]["reward_list"] = []
        self.game.client.sent.clear()
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": True}).ok)
        self.assertNotIn(29622, self.codes())

    def test_existing_managed_preview_counts_each_remaining_tier_once(self):
        self.game.states[29620]["junior_status"] = 1
        result = self.registered({
            "meme_only": True, "unlock_profitable": True, "dry_run": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["remainingClaims"], 2)
        self.assertEqual(set(self.codes()), {29620})
        self.assertFalse(U.RECEIPT_DIR.exists())

    def test_existing_claim_disk_failure_never_writes_and_zero_purchase_budget_still_claims(self):
        self.game.states[29620]["junior_status"] = 1
        with patch.object(U, "_write_evidence", side_effect=OSError("fixture disk failure")):
            result = self.registered({"meme_only": True, "unlock_profitable": True})
        self.assertFalse(result.ok)
        self.assertNotIn(29622, self.codes())
        self.assertIsNone(self.saved()["pending"])
        self.game.client.sent.clear()
        result = self.registered({
            "meme_only": True, "unlock_profitable": True, "max_unlock_cost": 0})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertNotIn(29621, self.codes())

    def test_existing_claim_abrupt_exit_preserves_pending_baseline_and_blocks_replay(self):
        code = (
            "import os, sys; from pathlib import Path; "
            "import pass_unlock as U; from test_pass_unlock import UnlockGame; "
            "U.RECEIPT_DIR = Path(sys.argv[1]); g = UnlockGame(); "
            "g.states[29620]['junior_status'] = 1; "
            "g.after_action = lambda c: os._exit(23) if c == 29622 else None; "
            "U.run_unlock(g.reader, 29620, {'execute': True}, claim_only=True)"
        )
        result = subprocess.run(
            [sys.executable, "-X", "utf8", "-c", code, str(U.RECEIPT_DIR)],
            cwd=Path(__file__).resolve().parent, capture_output=True, timeout=20)
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(self.saved()["pending"]["stage"], "claim")
        self.assertEqual(self.saved()["pending"]["query"], 29620)
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": True}).ok)
        self.assertEqual(self.codes(), [])

    def test_purchase_off_or_absent_never_disables_existing_junior_claim_journal(self):
        for index, purchase in enumerate((None, False)):
            self.game = UnlockGame()
            self.game.bot.role["rid"] += index
            self.game.states[29620]["junior_status"] = 1
            def inspect(command):
                if command == 29622:
                    self.assertEqual(self.saved()["pending"]["stage"], "claim")
            self.game.before_action = inspect
            options = {"meme_only": True}
            if purchase is not None:
                options["unlock_profitable"] = purchase
            result = self.registered(options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 2)
            self.assertIsNone(self.saved()["pending"])
            self.assertEqual(self.saved()["completed"]["29620"]["reward_id"], 2)
            self.assertNotIn(29621, self.codes())
            self.assertNotIn(29332, self.codes())

    def test_purchase_off_unknown_claim_remains_blocked_across_switch_changes(self):
        self.game.states[29620]["junior_status"] = 1
        self.game.ack = None
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": False}).ok)
        self.assertIsNotNone(self.saved()["pending"])
        self.game.client.sent.clear()
        self.game.ack = {"flag": 1, "msg": ""}
        for purchase in (True, False):
            self.assertFalse(self.registered({
                "meme_only": True, "unlock_profitable": purchase}).ok)
            self.assertEqual(self.codes(), [])

    def test_purchase_off_missing_reward_resources_stays_unresolved(self):
        self.game.states[29620]["junior_status"] = 1
        self.game.grant = False
        result = self.registered({"meme_only": True, "unlock_profitable": False})
        self.assertFalse(result.ok)
        self.assertIsNotNone(self.saved()["pending"])
        self.assertNotIn("29620", self.saved()["completed"])

    def test_purchase_off_preview_of_pending_unlocked_pass_remains_readonly(self):
        self.game.states[29620]["junior_status"] = 1
        self.game.ack = None
        self.assertFalse(self.registered({"meme_only": True, "unlock_profitable": False}).ok)
        original = U.receipt_path(self.saved()["role"]).read_bytes()
        self.game.client.sent.clear()
        result = self.registered({
            "meme_only": True, "unlock_profitable": False, "dry_run": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(self.codes(), [29620])
        self.assertEqual(U.receipt_path(self.saved()["role"]).read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
