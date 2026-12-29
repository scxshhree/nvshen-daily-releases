"""Serial game-content reads and complete, cancellable Main GUI publication."""

from copy import deepcopy
import json
from pathlib import Path
import socket
import struct
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PyQt5 import QtCore, QtWidgets
import content_runtime as C
import content_view as CV
import formation_runtime as F
import gui_bridge as GB
import query_runtime as Q
import task_feature as TF
from task_registry import TaskResult
import test_formation_editor as E
import test_formation_runtime as T
import test_detail_runtime as D
from test_partner_reader_runtime import hero
from test_bag_snapshot_runtime import page


def detail(pid):
    stats = ("atk", "def_p", "def_s", "hp", "speed", "hit_rate", "dodge_rate",
             "crit_rate", "crit_ratio", "hit_magic", "dodge_magic", "def")
    return {"partner_id": pid, **{key: 100 for key in stats}, "eqms": [], "artifacts": []}


class ContentSession(E.EditorSession):
    AUTO_DETAIL = object()

    def __init__(self):
        super().__init__()
        import probe_grow as G
        bids = list(G.cfg().base)[:len(self.heroes)]
        self.heroes = [dict(row, bid=bid) for row, bid in zip(self.heroes, bids)]
        self.pages = {command: page(command, 10001, command - 10499) for command in range(10500, 10504)}
        codec = self.client.codec
        self.pages = {cmd: codec.decode(cmd, codec.enc_fields(codec.recv[str(cmd)], value))
                      for cmd, value in self.pages.items()}
        self.partner_detail = self.AUTO_DETAIL
        self.client.pkts = []
        original_send = self.client.send
        def send(command, values):
            original_send(command, values)
            self.client.pkts.append(("TX", command, deepcopy(values)))
        self.client.send = send
        original_pump = self.client.pump
        def pump(**kwargs):
            values = original_pump(**kwargs)
            self.client.frames.extend(values)
            self.client.pkts.extend(("RX", command, value) for command, value in values)
            return values
        self.client.pump = pump

    def route(self, command, values):
        if command in self.pages:
            self.after_send(command)
            return deepcopy(self.pages[command])
        if command == 11026:
            self.after_send(command)
            return ({"partners": [detail(values["partner_ids"][0]["partner_id"])]}
                    if self.partner_detail is self.AUTO_DETAIL else deepcopy(self.partner_detail))
        return super().route(command, values)


class ContentRuntimeTests(unittest.TestCase):
    calls = T.FormationRuntimeTests.calls

    def setUp(self):
        T.FormationRuntimeTests.setUp(self)
        self.game = ContentSession()
        self.reader = Q.QueryReader(self.game.reader, lambda: self.stopped)

    def capture(self):
        value = C.snapshot(self.reader, "partners")
        self.game.client.sent.clear()
        return value["roster"]

    def test_all_reads_once_serially_and_reuses_this_roster_for_common_formation(self):
        value = C.snapshot(self.reader, "all", mode="arena")
        self.assertEqual(self.calls(), [11025, 10500, 10501, 10502, 10503, 11211, 24100])
        self.assertEqual(len(value["partners"]), 12)
        self.assertIs(value["formation"]["heroes"], value["partners"])
        self.assertEqual(len(value["items"]), 4)
        self.assertEqual({row["bag_key"] for row in value["items"]}, {"bag", "store1", "store2", "pet"})
        self.assertTrue(all(row["name"] for row in value["items"]))
        self.assertEqual(value["partnerEvidence"]["frames"], 2)

    def test_only_requested_section_is_read_with_no_mutations(self):
        for section, commands in (("partners", [11025]), ("bag", [10500, 10501, 10502, 10503])):
            self.game.client.sent.clear()
            C.snapshot(self.reader, section)
            self.assertEqual(self.calls(), commands)
        self.game.client.close.assert_not_called()
        self.game.bot.ol.connect.assert_not_called()

    def test_content_waits_up_to_twenty_seconds_on_same_roster_request_without_changing_default(self):
        import panel_partner as P
        with patch.object(P, "fetch_partners", wraps=P.fetch_partners) as fetch:
            C.snapshot(self.reader, "partners")
        self.assertEqual(fetch.call_args.kwargs["secs"], 20)
        self.assertEqual(self.calls(), [11025])
        self.assertEqual(P.fetch_partners.__defaults__[-1], 10)

    def test_roster_wait_limit_cannot_be_unbounded_boolean_zero_or_over_twenty(self):
        import panel_partner as P
        for seconds in (True, 0, -1, 21, None, "20", float("inf")):
            with self.subTest(seconds=seconds), self.assertRaises(ValueError):
                P.fetch_partners(self.reader, log=lambda _: None, secs=seconds)
        self.assertEqual(self.calls(), [])

    def test_partner_camp_names_match_frontend_not_legacy_light_dark_aliases(self):
        import panel_partner as P
        self.assertEqual(P.CAMP_NAME[4], "登神者")
        self.assertEqual(P.CAMP_NAME[5], "異化魔")
        value = C.snapshot(self.reader, "partners")
        self.assertTrue(all(row["camp_name"] == P.CAMP_NAME[row["camp"]]
                            for row in value["partners"]))

    def test_valid_empty_roster_and_all_four_empty_pages_are_success_not_missing(self):
        self.game.heroes = []
        for value in self.game.pages.values():
            value["item_list"] = []
        value = C.snapshot(self.reader, "all", mode="arena")
        self.assertEqual(value["partners"], [])
        self.assertEqual(value["items"], [])
        self.assertEqual(len(value["bags"]), 4)

    def test_bad_page_refuses_whole_snapshot_instead_of_partial_fallback_or_second_pass(self):
        self.game.pages[10502] = None
        with self.assertRaises(ValueError):
            C.snapshot(self.reader, "all", mode="arena")
        self.assertEqual(self.calls(), [11025, 10500, 10501, 10502])
        self.assertNotIn(11000, self.calls())

    def test_invalid_scope_or_selected_identity_refuses_before_any_query(self):
        for section, selected in (("bad", None), ("growth", None),
                                   ("growth", {"partner_id": True, "bid": 10101}),
                                   ("partner_detail", {"partner_id": 1, "bid": 0})):
            with self.assertRaises(ValueError):
                C.snapshot(self.reader, section, selected=selected)
        self.assertEqual(self.calls(), [])

    def test_growth_uses_snapshot_and_fresh_detail_inventory_without_heavy_query_or_cache_leak(self):
        import probe_grow as G
        roster = self.capture()
        before = dict(G._CACHE)
        value = C.snapshot(self.reader, "growth", selected={"partner_id": 1, "bid": 10101}, roster=roster)
        self.assertEqual(self.calls(), [11026, 10500])
        self.assertEqual(len(value["plan"]), 3)
        self.assertTrue(all(row["name"] and row["need"] for row in value["plan"]))
        self.assertEqual(G._CACHE, before)
        self.assertEqual(value["selected"]["bid"], 10101)
        self.assertEqual(value["rosterInfo"], roster.info())
        self.assertIn("inventoryReadAt", value)
        self.assertIn("detailReadAt", value)
        self.assertEqual(value["detail"], detail(1))

    def test_stale_selected_partner_or_changed_bid_cannot_query_details_or_calculate(self):
        roster = self.capture()
        for selected in ({"partner_id": 999, "bid": 10101}, {"partner_id": 1, "bid": 10102}):
            self.game.client.sent.clear()
            with self.assertRaisesRegex(ValueError, "完整名单"):
                C.snapshot(self.reader, "partner_detail", selected=selected, roster=roster)
            self.assertEqual(self.calls(), [])

    def test_partner_detail_uses_actual_batch_schema_and_exact_identity(self):
        roster = self.capture()
        value = C.snapshot(self.reader, "partner_detail", selected={"partner_id": 1, "bid": 10101},
                           roster=roster)
        self.assertEqual(self.calls(), [11026])
        self.assertEqual(self.game.client.sent[-1][1], {"partner_ids": [{"partner_id": 1}]})
        self.assertEqual(value["detail"], detail(1))
        self.assertEqual(value["rosterInfo"]["version"], roster.version)

    def test_actual_codec_batch_detail_and_four_bag_pages_roundtrip(self):
        codec = self.game.client.codec
        values = {"partner_ids": [{"partner_id": 1}]}
        raw = codec.enc_fields(codec.send["11026"], values)
        self.assertEqual(codec.dec_fields(codec.send["11026"], raw), (values, len(raw)))
        for command, value in [(11026, {"partners": [detail(1)]})] + list(self.game.pages.items()):
            raw = codec.enc_fields(codec.recv[str(command)], value)
            self.assertEqual(codec.decode(command, raw), value)

    def test_unknown_wrong_identity_bool_and_truncated_detail_are_not_success(self):
        roster = self.capture()
        bad = [None, {}, {"partners": []}, {"partners": [detail(2)]},
               {"partners": [dict(detail(1), atk=True)]},
               {"partners": [dict(detail(1), _trailing=1)]},
               {"partners": [detail(1)] * 2}]
        for value in bad:
            self.game.partner_detail = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                C.snapshot(self.reader, "partner_detail", selected={"partner_id": 1, "bid": 10101},
                           roster=roster)

    def test_stop_or_changed_source_during_read_sends_nothing_further(self):
        self.game.after_send = lambda command: setattr(self, "stopped", True)
        with self.assertRaises(Q.QueryStopped):
            C.snapshot(self.reader, "all", mode="arena")
        self.assertEqual(self.calls(), [11025])
        self.game.client.close.assert_not_called()

    def test_growth_missing_config_or_unknown_bid_cannot_offer_guessed_costs(self):
        import probe_grow as G
        roster = self.capture()
        with patch.object(G, "cfg", return_value=type("Config", (), {
                "base": {}, "lev": {}, "brach": {}, "star": {}})()):
            with self.assertRaisesRegex(ValueError, "配置"):
                C.snapshot(self.reader, "growth", selected={"partner_id": 1, "bid": 10101},
                           roster=roster)

    def light(self, roster, section="partner_detail"):
        return C.snapshot(self.reader, section, selected={"partner_id": 1, "bid": 10101}, roster=roster)

    def test_missing_snapshot_never_falls_back_to_heavy_download(self):
        for section in ("growth", "partner_detail"):
            with self.subTest(section=section), self.assertRaises(C.StaleRoster):
                self.light(None, section)
        self.assertEqual(self.calls(), [])

    def test_expiry_is_latched_and_cannot_be_reset_by_a_detail_or_inventory_read(self):
        roster = self.capture()
        roster.created -= C.ROSTER_MAX_AGE + 1
        with self.assertRaisesRegex(C.StaleRoster, "过期"):
            self.light(roster)
        roster.created = time.monotonic()
        with self.assertRaisesRegex(C.StaleRoster, "过期"):
            self.light(roster, "growth")
        self.assertEqual(self.calls(), [])

    def test_display_and_returned_rows_cannot_mutate_snapshot_payload(self):
        value = C.snapshot(self.reader, "partners")
        roster = value["roster"]
        original = deepcopy(value["partners"])
        value["partners"][0]["raw"]["lev"] = 999
        value["partners"][0]["bid"] = 99999
        rows = roster.rows(self.reader)
        self.assertEqual(rows, original)
        rows[0]["raw"]["lev"] = 888
        self.assertNotEqual(roster.rows(self.reader)[0]["raw"]["lev"], 888)
        self.assertEqual(self.light(roster)["selected"]["bid"], 10101)

    def test_incoming_partner_updates_invalidate_even_without_a_valid_payload(self):
        for command in (11001, 11002, 11006, 11007, 11012, 11031, 11091, 26400, 26420, 26425):
            with self.subTest(command=command):
                roster = self.capture()
                self.game.client.frames.append((command, b"bad"))
                with self.assertRaisesRegex(C.StaleRoster, "伙伴变化"):
                    self.light(roster)
                self.assertEqual(self.calls(), [])

    def test_sent_mutation_without_an_ack_invalidates_snapshot(self):
        roster = self.capture()
        self.game.client.pkts.append(("TX", 11003, {"partner_id": 1}))
        with self.assertRaisesRegex(C.StaleRoster, "其它操作"):
            self.light(roster)
        self.assertEqual(self.calls(), [])

    def test_replaced_cleared_or_truncated_transport_histories_are_not_current(self):
        for name in ("frames", "pkts"):
            for change in ("replace", "clear", "truncate", "anchor"):
                with self.subTest(name=name, change=change):
                    roster = self.capture()
                    values = getattr(self.game.client, name)
                    if change == "replace":
                        setattr(self.game.client, name, list(values))
                    elif change == "clear":
                        values.clear()
                    elif change == "truncate":
                        values.pop()
                    else:
                        values[-1] = tuple(list(values[-1]))
                    with self.assertRaisesRegex(C.StaleRoster, "连接记录"):
                        self.light(roster)
                    self.assertEqual(self.calls(), [])

    def test_source_role_client_socket_and_transport_errors_refuse_cached_data(self):
        for change in ("role", "client", "socket", "transport"):
            with self.subTest(change=change):
                game = ContentSession()
                reader = Q.QueryReader(game.reader)
                roster = C.snapshot(reader, "partners")["roster"]
                if change == "role":
                    game.bot.role["rid"] += 1
                elif change == "client":
                    game.bot.cli = object()
                elif change == "socket":
                    game.client.sock = object()
                else:
                    game.client._transport_err = "fixture"
                with self.assertRaises(C.StaleRoster):
                    roster.check_source(game.bot)
                self.assertEqual([cmd for cmd, _ in game.client.sent], [11025])

    def test_partial_receive_or_incomplete_roster_flag_never_authorizes_light_reads(self):
        for name, value in (("rx", b"\x00"), ("_partner_query_incomplete", True)):
            roster = self.capture()
            setattr(self.game.client, name, value)
            with self.assertRaisesRegex(C.StaleRoster, "未收完整"):
                self.light(roster)
            self.assertEqual(self.calls(), [])
            setattr(self.game.client, name, b"" if name == "rx" else False)

    def test_updates_during_detail_or_inventory_discard_entire_growth_result(self):
        for command in (11026, 10500):
            with self.subTest(command=command):
                roster = self.capture()
                self.game.after_send = lambda cmd: (
                    self.game.client.frames.append((11007, b"changed")) if cmd == command else None)
                with self.assertRaises(C.StaleRoster):
                    self.light(roster, "growth")
                self.assertEqual(self.calls(), [11026] if command == 11026 else [11026, 10500])
                self.game.after_send = lambda _: None

    def test_expiry_during_read_refuses_whole_result_without_retry(self):
        roster = self.capture()
        self.game.after_send = lambda _: setattr(roster, "created", roster.created - C.ROSTER_MAX_AGE - 1)
        with self.assertRaises(C.StaleRoster):
            self.light(roster)
        self.assertEqual(self.calls(), [11026])

    def test_roster_update_during_full_refresh_cannot_create_a_new_snapshot(self):
        self.game.after_send = lambda _: self.game.client.frames.append((11002, b"changed"))
        with self.assertRaisesRegex(C.StaleRoster, "刷新期间"):
            C.snapshot(self.reader, "partners")
        self.assertEqual(self.calls(), [11025])

    def test_valid_attribute_push_before_later_complete_basic_rows_is_superseded(self):
        for command, value in ((11007, {"ref_partners": [detail(1), detail(12)]}),
                               (11002, detail(1))):
            self.game.after_send = lambda _: self.game.client.frames.append((command, value))
            result = C.snapshot(self.reader, "partners")
            self.assertEqual(len(result["partners"]), 12)
            result["roster"].check_source(self.game.bot)
        self.game.after_send = lambda _: None

    def test_valid_push_after_roster_or_unknown_id_before_roster_is_not_superseded(self):
        for frames in (
                [(11025, {"partners": [hero(1)]}), (11007, {"ref_partners": [detail(1)]})],
                [(11007, {"ref_partners": [detail(99)]}), (11025, {"partners": [hero(1)]})],
                [(11006, {"partner_id": 1}), (11025, {"partners": [hero(1)]})],
                [(11007, {"ref_partners": [detail(1)] * 2}), (11025, {"partners": [hero(1)]})]):
            with self.subTest(frames=frames), self.assertRaises(C.StaleRoster):
                C._check_roster_refresh(self.reader, frames)

    def test_new_explicit_refresh_recovers_with_new_version_not_revalidated_old_token(self):
        old = self.capture()
        self.game.client.pkts.append(("TX", 11003, {}))
        with self.assertRaises(C.StaleRoster):
            self.light(old)
        fresh = self.capture()
        self.assertNotEqual(old.version, fresh.version)
        self.assertEqual(self.light(fresh)["rosterInfo"]["version"], fresh.version)
        self.assertIsNotNone(old.failure)
        self.assertEqual(self.calls(), [11026])

    def test_actual_codec_fragmented_detail_does_not_request_large_roster(self):
        import nvshen_bot as NB
        for section, commands in (("partner_detail", [11026]), ("growth", [11026, 10500])):
            with self.subTest(section=section):
                codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
                local, remote = socket.socketpair()
                remote.settimeout(3)
                client = NB.GameClient(codec, "loopback-only", 0)
                client.sock = local
                client.frames = list(self.game.client.frames)
                bot = SimpleNamespace(cli=client, role=dict(self.game.bot.role))
                source = TF.RShim(client, bot=bot)
                source.MIN_GAP = 0
                reader = Q.QueryReader(source)
                rows = C.snapshot(self.reader, "partners")["partners"]
                roster = C.RosterSnapshot(reader, rows)
                seen, errors = [], []
                def receive(count):
                    data = b""
                    while len(data) < count:
                        chunk = remote.recv(count - len(data))
                        if not chunk:
                            raise EOFError("fixture closed")
                        data += chunk
                    return data
                def serve():
                    try:
                        for expected in commands:
                            while True:
                                size, = struct.unpack(">I", receive(4))
                                packet = receive(size)
                                command, = struct.unpack_from(">H", packet)
                                seen.append(command)
                                if command != 1197:
                                    break
                            if command != expected:
                                raise AssertionError("Unexpected heavy request: " + str(command))
                            value = {"partners": [detail(1)]} if command == 11026 else self.game.pages[10500]
                            body = codec.enc_fields(codec.recv[str(command)], value)
                            packet = struct.pack(">IH", len(body) + 2, command) + body
                            remote.sendall(packet[:7])
                            time.sleep(.03)
                            remote.sendall(packet[7:])
                    except Exception as error:
                        errors.append(repr(error))
                worker = threading.Thread(target=serve)
                worker.start()
                try:
                    result = C.snapshot(reader, section, selected={"partner_id": 1, "bid": 10101},
                                        roster=roster)
                    self.assertEqual(result["detail"], detail(1))
                    self.assertEqual(result["rosterInfo"], roster.info())
                finally:
                    worker.join(4)
                    client.close()
                    remote.close()
                self.assertFalse(worker.is_alive())
                self.assertEqual(errors, [])
                self.assertEqual([cmd for cmd in seen if cmd != 1197], commands)


class ContentMainTests(unittest.TestCase):
    setUpClass = classmethod(D.DetailMainTests.setUpClass.__func__)
    cleanup_window = D.DetailMainTests.cleanup_window
    connect_fixture = D.DetailMainTests.connect_fixture
    spin = D.DetailMainTests.spin
    event = D.DetailMainTests.event
    cleanup_details = D.DetailMainTests.cleanup_details

    def setUp(self):
        D.DetailMainTests.setUp(self)
        self.game = ContentSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.extra.append(patch.object(TF, "make_r", return_value=self.game.reader))
        self.extra[-1].start()

    def open_content(self, tab=0):
        self.window.on_content(tab)
        self.tabs = self.window.content_tabs
        self.dialogs.append(self.window.content_win)
        self.settle()
        self.assertTrue(self.tabs.last_result.ok, self.window.lb_content.text())
        return self.tabs

    def settle(self):
        self.spin(lambda: not self.window._operation_active())

    def commands(self):
        return [cmd for cmd, _ in self.game.client.sent]

    def test_actual_menu_fetches_only_selected_partner_or_bag_page(self):
        tabs = self.open_content(0)
        self.assertEqual(self.commands(), [11025])
        self.assertEqual(tabs.p_partner.tb.rowCount(), 12)
        self.assertEqual(tabs.partners, tabs.p_partner.partners)
        self.game.client.sent.clear()
        self.window.on_content(1)
        self.settle()
        self.assertEqual(self.commands(), [10500, 10501, 10502, 10503])
        self.assertEqual(tabs.p_bag.tb.rowCount(), 4)
        self.assertIn("家園", {tabs.p_bag.tb.item(i, 4).text() for i in range(4)})

    def test_all_refresh_reuses_roster_and_publishes_all_three_views_only_at_finish(self):
        tabs = self.open_content()
        self.game.client.sent.clear()
        self.window.btn_content_refresh_all.click()
        self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertEqual(self.commands(), [11025, 10500, 10501, 10502, 10503, 11211, 24100])
        self.assertEqual(tabs.p_form.heroes, sorted(tabs.partners, key=F.FD.sort_key))
        self.assertTrue(tabs.p_form.btn_save.isEnabled())

    def test_background_read_locks_main_other_pages_and_global_reentry_until_real_finish(self):
        tabs = self.open_content()
        entered, release, threads = self.event(), self.event(), []
        original = C.snapshot
        def snapshot(*args, **kwargs):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(*args, **kwargs)
        with patch.object(C, "snapshot", side_effect=snapshot):
            tabs.p_partner.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertNotEqual(threads, [threading.get_ident()])
            worker = self.window.worker
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(self.window.btn_content_refresh_all.isEnabled())
            self.assertTrue(self.window.content_win.stop_button.isEnabled())
            self.assertFalse(tabs.p_grow.query_detail())
            self.assertFalse(tabs.p_form.refresh())
            self.window.on_simple_daily()
            self.assertFalse(tabs.refresh_all())
            self.assertIs(self.window.worker, worker)
            release.set()
            self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertTrue(self.window.btn_content_refresh_all.isEnabled())
        self.assertFalse(self.window.content_win.stop_button.isEnabled())

    def test_failed_all_refresh_preserves_previous_views_and_disables_old_formation_authority(self):
        tabs = self.open_content()
        tabs.refresh_all()
        self.settle()
        old_partners, old_items = deepcopy(tabs.partners), deepcopy(tabs.items)
        self.game.pages[10502] = None
        tabs.refresh_all()
        self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.partners, old_partners)
        self.assertEqual(tabs.items, old_items)
        self.assertFalse(tabs.p_form.btn_save.isEnabled())

    def test_more_than_five_hundred_partners_and_eight_hundred_items_are_visible(self):
        self.game.heroes = [hero(i, bid=10101) for i in range(1, 672)]
        tabs = self.open_content()
        self.assertEqual(tabs.p_partner.tb.rowCount(), 671)
        self.game.pages[10500]["item_list"] = [
            {"id": i, "base_id": 10001, "quantity": i} for i in range(1, 812)]
        tabs.p_bag.btn_refresh.click()
        self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertEqual(tabs.p_bag.tb.rowCount(), 814)

    def test_filters_use_frontend_name_and_distinguish_bag_sources_without_new_queries(self):
        tabs = self.open_content(1)
        before = self.commands()
        tabs.p_bag.cb_bag.setCurrentIndex(tabs.p_bag.cb_bag.findData("store2"))
        self.assertEqual(tabs.p_bag.tb.rowCount(), 1)
        self.assertEqual(tabs.p_bag.tb.item(0, 4).text(), "家園")
        tabs.p_bag.ed_search.setText("not-a-match")
        self.assertEqual(tabs.p_bag.tb.rowCount(), 0)
        self.assertEqual(self.commands(), before)

    def test_actual_partner_selection_runs_background_growth_then_correct_detail_button(self):
        tabs = self.open_content()
        version = tabs._roster_snapshot.version
        self.game.client.sent.clear()
        tabs.p_partner.tb.selectRow(0)
        self.settle()
        self.assertTrue(tabs.last_result.ok, self.window.lb_content.text())
        self.assertEqual(tabs.p_grow.tb.rowCount(), 3)
        self.assertEqual(self.commands(), [11026, 10500])
        self.assertEqual(tabs._roster_snapshot.version, version)
        self.assertIn("库存：", tabs.p_grow.lb_snapshot.text())
        selected = tabs.p_grow.partner
        self.game.partner_detail = {"partners": [detail(selected["partner_id"])]}
        self.game.client.sent.clear()
        tabs.p_grow.btn_detail.click()
        self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertEqual(self.commands(), [11026])
        self.assertEqual(json.loads(tabs.p_grow.txt.toPlainText())["partner_id"], selected["partner_id"])
        self.assertEqual(tabs.p_grow.tb.rowCount(), 3)
        self.assertIn("库存：", tabs.p_grow.lb_snapshot.text())
        self.assertIn("属性：", tabs.p_grow.lb_snapshot.text())
        self.assertEqual(self.game.client.sent[-1][1], {"partner_ids": [{"partner_id": selected["partner_id"]}]})

    def test_expired_snapshot_prompts_refresh_without_heavy_fallback_or_stale_plan(self):
        tabs = self.open_content()
        tabs.p_partner.tb.selectRow(0)
        self.settle()
        tabs._roster_snapshot.created -= C.ROSTER_MAX_AGE + 1
        self.game.client.sent.clear()
        tabs.p_grow.btn_detail.click()
        self.assertEqual(self.commands(), [])
        self.assertIsNone(tabs._roster_snapshot)
        self.assertIsNone(tabs.p_grow.partner)
        self.assertEqual(tabs.p_grow.tb.rowCount(), 0)
        self.assertIn("过期", self.window.lb_content.text())
        self.assertEqual(tabs.p_partner.tb.rowCount(), 12)
        tabs.p_partner.btn_refresh.click()
        self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertEqual(self.commands(), [11025])
        self.assertIsNotNone(tabs._roster_snapshot)

    def test_failed_full_refresh_never_restores_old_snapshot_authority(self):
        tabs = self.open_content()
        old = tabs._roster_snapshot
        self.game.pages[10502] = None
        tabs.refresh_all()
        self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertIsNone(tabs._roster_snapshot)
        self.assertEqual(tabs.p_partner.tb.rowCount(), 12)
        self.game.client.sent.clear()
        self.assertFalse(tabs.p_grow.set_partner(tabs.partners[0]))
        self.assertEqual(self.commands(), [])
        self.assertIsNot(tabs._roster_snapshot, old)

    def test_late_roster_update_after_done_before_real_finish_discards_result(self):
        tabs = self.open_content()
        entered, release = self.event(), self.event()
        original = GB.GuiContentWorker.run
        def run(worker):
            original(worker)
            self.game.client.frames.append((11007, b"changed after done"))
            entered.set()
            release.wait(4)
        with patch.object(GB.GuiContentWorker, "run", run):
            tabs.p_partner.tb.selectRow(0)
            self.spin(entered.is_set)
            self.assertTrue(tabs.has_active_work())
            self.assertEqual(tabs.p_grow.tb.rowCount(), 0)
            release.set()
            self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertIsNone(tabs._roster_snapshot)
        self.assertEqual(tabs.p_grow.tb.rowCount(), 0)
        self.assertEqual(tabs.p_partner.tb.rowCount(), 12)

    def test_replaced_token_while_light_worker_runs_cannot_publish_old_preview(self):
        tabs = self.open_content()
        entered, release = self.event(), self.event()
        original = C.snapshot
        def snapshot(*args, **kwargs):
            value = original(*args, **kwargs)
            entered.set()
            release.wait(4)
            return value
        with patch.object(C, "snapshot", side_effect=snapshot):
            tabs.p_partner.tb.selectRow(0)
            self.spin(entered.is_set)
            tabs._roster_snapshot = None
            release.set()
            self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.p_grow.tb.rowCount(), 0)

    def test_old_role_selection_cannot_read_on_new_session_and_account_mismatch_refuses(self):
        tabs = self.open_content()
        self.game.client.sent.clear()
        self.bot.role["rid"] += 1
        self.assertFalse(tabs.p_grow.set_partner(tabs.partners[0]))
        self.assertEqual(self.commands(), [])
        self.window.ed_account.setText("other-fixture")
        self.assertFalse(tabs.refresh_all())
        self.assertEqual(self.commands(), [])

    def test_query_failure_after_role_change_clears_old_roles_views(self):
        tabs = self.open_content()
        self.bot.role["rid"] += 1
        self.game.client.handler = lambda *_: None
        tabs.p_partner.btn_refresh.click()
        self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.p_partner.tb.rowCount(), 0)
        self.assertEqual(tabs.p_bag.tb.rowCount(), 0)

    def test_stop_content_close_and_main_close_never_close_borrowed_socket_early(self):
        tabs = self.open_content()
        entered, release = self.event(), self.event()
        original = C.snapshot
        def snapshot(*args, **kwargs):
            entered.set()
            release.wait(4)
            return original(*args, **kwargs)
        with patch.object(C, "snapshot", side_effect=snapshot):
            tabs.p_partner.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.content_win.close())
            self.game.client.close.assert_not_called()
            release.set()
            self.spin(lambda: not tabs.has_active_work()
                      and self.window.content_win.isHidden())
        self.assertFalse(tabs.last_result.ok)
        self.bot.close.assert_not_called()

    def test_closed_content_window_refuses_late_refresh_until_reopened_from_main(self):
        tabs = self.open_content()
        self.assertTrue(self.window.content_win.close())
        self.game.client.sent.clear()
        self.assertFalse(tabs.refresh_partners())
        self.assertFalse(tabs.p_form.refresh())
        self.assertEqual(self.commands(), [])
        self.window.on_content(0)
        self.settle()
        self.assertTrue(tabs.last_result.ok)
        self.assertEqual(self.commands(), [11025])

    def test_constructor_and_start_failure_restore_controls_without_reusing_old_draft(self):
        tabs = self.open_content()
        for method in ("__init__", "start"):
            with patch.object(GB.GuiContentWorker, method, side_effect=RuntimeError("Fixture")):
                self.assertFalse(tabs.refresh_all())
            self.assertFalse(tabs.has_active_work())
            self.assertTrue(self.window.btn_daily.isEnabled())
            self.assertTrue(self.window.btn_content_refresh_all.isEnabled())

    def test_early_done_keeps_lock_and_does_not_publish_partial_snapshot(self):
        tabs = self.open_content()
        old = deepcopy(tabs.partners)
        entered, release = self.event(), self.event()
        def run(worker):
            worker.snapshot = {"partners": []}
            worker.done.emit({"content": TaskResult(True, 0, "Fixture")})
            entered.set()
            release.wait(4)
        with patch.object(GB.GuiContentWorker, "run", run):
            tabs.p_partner.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertTrue(tabs.has_active_work())
            self.assertEqual(tabs.partners, old)
            self.assertFalse(self.window.btn_daily.isEnabled())
            release.set()
            self.settle()
        self.assertEqual(tabs.partners, [])

    def test_denied_authorization_never_queries_or_changes_existing_rows(self):
        tabs = self.open_content()
        old = deepcopy(tabs.partners)
        self.game.client.sent.clear()
        with patch.object(D.MAIN.LG, "check", return_value=(False, "fake", "Fixture")):
            tabs.p_partner.btn_refresh.click()
            self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.partners, old)
        self.assertEqual(self.commands(), [])

    def test_late_connection_change_discards_snapshot_and_preserves_same_role_rows(self):
        tabs = self.open_content()
        old = deepcopy(tabs.partners)
        self.game.after_send = lambda command: setattr(self.bot.cli, "sock", object())
        tabs.p_partner.btn_refresh.click()
        self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.partners, old)
        self.game.client.close.assert_not_called()

    def test_poststart_exception_holds_reservations_until_worker_finishes(self):
        tabs = self.open_content()
        entered, release = self.event(), self.event()
        original, original_start = C.snapshot, GB.GuiContentWorker.start
        def snapshot(*args, **kwargs):
            entered.set()
            release.wait(4)
            return original(*args, **kwargs)
        def start(worker):
            original_start(worker)
            entered.wait(2)
            raise RuntimeError("Fixture poststart")
        with patch.object(C, "snapshot", side_effect=snapshot), patch.object(GB.GuiContentWorker, "start", start):
            self.assertFalse(tabs.refresh_all())
            self.assertTrue(tabs.has_active_work())
            self.assertTrue(self.window._operation_active())
            self.assertFalse(self.window.btn_content_refresh_all.isEnabled())
            release.set()
            self.settle()
        self.assertFalse(tabs.last_result.ok)

    def test_main_close_waits_until_content_worker_releases_original_socket(self):
        tabs = self.open_content()
        self.window.show()
        entered, release = self.event(), self.event()
        original = C.snapshot
        def snapshot(*args, **kwargs):
            entered.set()
            release.wait(4)
            return original(*args, **kwargs)
        with patch.object(C, "snapshot", side_effect=snapshot):
            tabs.p_partner.btn_refresh.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.close())
            self.bot.close.assert_not_called()
            release.set()
            self.spin(lambda: not self.window.isVisible())
        self.bot.close.assert_called_once()

    def test_stop_button_never_publishes_success_or_reconnects(self):
        tabs = self.open_content()
        old = deepcopy(tabs.partners)
        entered, release = self.event(), self.event()
        original = C.snapshot
        def snapshot(*args, **kwargs):
            entered.set()
            release.wait(4)
            return original(*args, **kwargs)
        with patch.object(C, "snapshot", side_effect=snapshot):
            tabs.p_partner.btn_refresh.click()
            self.spin(entered.is_set)
            self.window.content_win.stop_button.click()
            release.set()
            self.settle()
        self.assertFalse(tabs.last_result.ok)
        self.assertEqual(tabs.partners, old)
        self.game.bot.ol.connect.assert_not_called()


if __name__ == "__main__":
    unittest.main()
