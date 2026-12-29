"""Attachment eligibility and independently verified mail claim counts."""

from types import SimpleNamespace
import unittest
from unittest.mock import patch

import nvshen_bot as NB
import task_runner as TR


class MailRuntimeTests(unittest.TestCase):
    def mail(self, ident=1, server="fixture", status=0, attachments=1):
        return {"id": ident, "srv_id": server, "status": status,
                "has_items": attachments}

    def run_mail(self, before, reply=None, after=None, ctx=None):
        calls = []
        replies = iter([before, reply, after])

        def ask(cli, command, *args, **kwargs):
            calls.append(command)
            return next(replies)

        with patch.object(TR, "ask", side_effect=ask):
            result = TR._mk_mail().run(SimpleNamespace(cli=object()), ctx or {})
        return result, calls

    def test_planner_never_claims_read_or_claimed_mail_without_attachments(self):
        self.assertEqual(NB.plan_mail({"mail": [
            self.mail(status=0, attachments=0),
            self.mail(2, status=1, attachments=0),
            self.mail(3, status=2, attachments=0)]}), [])

    def test_unread_and_read_attachments_are_both_eligible(self):
        plan = NB.plan_mail({"mail": [
            self.mail(status=0), self.mail(2, status=1),
            self.mail(3, status=2)]})
        self.assertEqual(len(plan), 1)
        self.assertIn("2 封", plan[0][2])
        self.assertEqual(plan[0][:2], (10802, {}))

    def test_mail_ids_are_scoped_by_server(self):
        rows = NB.mail_entries({"mail": [self.mail(), self.mail(server="other")]})
        self.assertEqual(len(rows), 2)

    def test_no_attachments_is_idle_and_sends_no_claim(self):
        result, calls = self.run_mail({"mail": [
            self.mail(status=2, attachments=0)]})
        self.assertTrue(result.ok)
        self.assertTrue(result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls, [10800])

    def test_empty_mailbox_is_valid_idle(self):
        result, calls = self.run_mail({"mail": []})
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls, [10800])

    def test_bad_probe_does_not_mutate(self):
        for before in (None, {}, {"mail": None},
                       {"mail": [], "_dec_err": "truncated"},
                       {"mail": [{"id": 1}]},
                       {"mail": [self.mail(), self.mail()]}):
            with self.subTest(before=before):
                result, calls = self.run_mail(before)
                self.assertFalse(result.ok)
                self.assertEqual(calls, [10800])

    def test_dry_run_does_not_claim(self):
        result, calls = self.run_mail({"mail": [self.mail()]},
                                     ctx={"params": {"mail": {"dry_run": True}}})
        self.assertTrue(result.ok)
        self.assertTrue(result.skipped)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls, [10800])

    def test_claim_requires_acknowledged_ids_and_independent_claimed_state(self):
        before = {"mail": [self.mail(), self.mail(2)]}
        reply = {"ids": [{"id": 1, "srv_id": "fixture"},
                         {"id": 2, "srv_id": "fixture"}], "msg": "claimed"}
        after = {"mail": [self.mail(status=2, attachments=0),
                          self.mail(2, status=2, attachments=0)]}
        result, calls = self.run_mail(before, reply, after)
        self.assertTrue(result.ok)
        self.assertEqual(result.done, 2)
        self.assertEqual(calls, [10800, 10802, 10800])
        self.assertEqual(result.replies[0]["confirmed"], 2)

    def test_still_eligible_mail_is_not_counted_as_a_reward(self):
        before = {"mail": [self.mail()]}
        result, calls = self.run_mail(
            before, {"ids": [{"id": 1, "srv_id": "fixture"}]}, before)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(calls.count(10802), 1)

    def test_empty_ids_is_not_a_successful_action(self):
        before = {"mail": [self.mail()]}
        result, _ = self.run_mail(before, {"ids": [], "msg": "nothing"}, before)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)

    def test_partial_claim_retains_confirmed_count_and_failure(self):
        before = {"mail": [self.mail(), self.mail(2)]}
        result, _ = self.run_mail(
            before, {"ids": [{"id": 1, "srv_id": "fixture"}]},
            {"mail": [self.mail(status=2, attachments=0), self.mail(2)]})
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)

    def test_other_server_or_unrequested_id_cannot_satisfy_claim(self):
        for row in ({"id": 1, "srv_id": "other"},
                    {"id": 99, "srv_id": "fixture"}):
            with self.subTest(row=row):
                result, _ = self.run_mail(
                    {"mail": [self.mail()]}, {"ids": [row]},
                    {"mail": [self.mail(status=2, attachments=0)]})
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)

    def test_unknown_reply_or_recheck_is_failure_and_never_replayed(self):
        for reply, after in (
                (None, {"mail": [self.mail(status=2, attachments=0)]}),
                ({"code": 1}, {"mail": [self.mail(status=2, attachments=0)]}),
                ({"ids": [], "_dec_err": "bad"}, {"mail": []}),
                ({"ids": [{"id": 1, "srv_id": "fixture"}]}, None),
                ({"ids": [{"id": 1, "srv_id": "fixture"}]}, {"mail": []})):
            with self.subTest(reply=reply, after=after):
                result, calls = self.run_mail({"mail": [self.mail()]}, reply, after)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(calls.count(10802), 1)

    def test_cancel_before_query_does_not_send(self):
        result, calls = self.run_mail({}, ctx={"stop": lambda: True})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [])

    def test_cancel_after_query_does_not_claim(self):
        stops = iter([False, True])
        result, calls = self.run_mail(
            {"mail": [self.mail()]}, ctx={"stop": lambda: next(stops)})
        self.assertFalse(result.ok)
        self.assertEqual(calls, [10800])

    def test_catalog_uses_verified_mail_implementation(self):
        self.assertEqual(TR.build_tasks()["mail"].run.__qualname__,
                         "_mk_mail.<locals>.run")

    def test_unknown_claim_preserves_sanitized_boundary_evidence_without_replay(self):
        before = {"mail": [dict(self.mail(), subject="Do not retain subject", from_name="Private sender")]}
        result, calls = self.run_mail(
            before, {"_dec_err": "fixture truncated", "_len": 3},
            {"mail": [self.mail(status=2, attachments=0)]})
        self.assertFalse(result.ok)
        record = result.replies[0]
        self.assertEqual(record["replyEvidence"]["_dec_err"], "fixture truncated")
        self.assertEqual(record["recheckEvidence"]["rows"][0]["status"], 2)
        self.assertIn("confirmationError", record)
        self.assertNotIn("subject", str(record))
        self.assertNotIn("Private sender", str(record))
        self.assertEqual(calls.count(10802), 1)

    def test_boolean_states_trailing_bytes_and_duplicate_ack_are_not_confirmations(self):
        for before in (
                {"mail": [self.mail(status=True)]},
                {"mail": [self.mail(ident=True)]},
                {"mail": [self.mail(attachments=True)]},
                {"mail": [self.mail()], "_trailing": 1}):
            with self.subTest(before=before):
                result, calls = self.run_mail(before)
                self.assertFalse(result.ok)
                self.assertEqual(calls, [10800])
        after = {"mail": [self.mail(status=2, attachments=0)]}
        identity = {"id": 1, "srv_id": "fixture"}
        for reply, recheck in (
                ({"ids": [identity], "_trailing": 1}, after),
                ({"ids": [identity, identity]}, after),
                ({"ids": [dict(identity, id=True)]}, after),
                ({"ids": [identity]}, dict(after, _trailing=1))):
            with self.subTest(reply=reply, recheck=recheck):
                result, calls = self.run_mail({"mail": [self.mail()]}, reply, recheck)
                self.assertFalse(result.ok)
                self.assertEqual(result.done, 0)
                self.assertEqual(calls.count(10802), 1)


if __name__ == "__main__":
    unittest.main()
