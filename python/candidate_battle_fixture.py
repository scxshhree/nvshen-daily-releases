"""Frozen playback check against an explicit localhost-only synthetic server."""

import json
from pathlib import Path
import re
import sys


def validate_request(request):
    if (not isinstance(request, dict)
            or set(request) != {"schema", "mode", "request_id", "port"}
            or type(request["schema"]) is not int or request["schema"] != 1
            or request["mode"] != "loopback-playback"
            or type(request["port"]) is not int or not 1 <= request["port"] <= 65535
            or not isinstance(request["request_id"], str)
            or re.fullmatch(r"[0-9a-f]{32}", request["request_id"]) is None):
        raise ValueError("Invalid loopback-only playback request")
    return request


def run_from_file(path):
    from paths import app_path, res_path
    from candidate_entry import external_module_origins
    import app_info
    import battle_modes
    from nvshen_bot import Codec, GameClient

    report = {"passed": False, "scope": "synthetic-loopback-only",
              "realGameSettlementVerified": False, "fullFunctionVerified": False}
    client = None
    try:
        with open(path, encoding="utf-8") as stream:
            request = validate_request(json.load(stream))
        report["requestId"] = request["request_id"]
        report["build"] = app_info.BUILD
        with open(res_path("protos.json"), encoding="utf-8") as stream:
            codec = Codec(json.load(stream))
        client = GameClient(codec, "127.0.0.1", request["port"], log=lambda _: None)
        client.connect()
        bot = battle_modes.Bot(codec, {}, log=lambda _: None)
        bot.cli = client
        bot.ensure_conn = lambda force=False: False
        reply = bot.ask(23901, {"type": 3, "formation_type": 1, "pos_info": [],
                               "hallows_id": 0}, want={23901}, secs=2)
        first = bot.fight({20006}, deadline=2, combat_type=11)
        before = len(client.pkts)
        second = bot.fight({20006}, deadline=0.05, combat_type=11)
        report["challengeReplyConfirmed"] = len(reply) == 1 and reply[0][1].get("code") == 1
        report["syntheticSettlementConfirmed"] = (
            isinstance(first, dict) and first.get("combat_type") == 11
            and first.get("result") == 1 and len(bot.settle) == 1)
        report["oldSettlementNotReused"] = second is None
        report["secondWaitSentNoPacket"] = not any(
            direction == "TX" for direction, _, _ in client.pkts[before:])
        report["sentCommands"] = [command for direction, command, _ in client.pkts
                                  if direction == "TX"]
        report["frozen"] = bool(getattr(sys, "frozen", False))
        report["externalModuleOrigins"] = external_module_origins(
            sys.modules, getattr(sys, "_MEIPASS", app_path("")))
        report["passed"] = (
            report["challengeReplyConfirmed"] and report["syntheticSettlementConfirmed"]
            and report["oldSettlementNotReused"] and report["secondWaitSentNoPacket"]
            and report["sentCommands"] == [1197, 23901, 20001, 20019, 20005]
            and report["frozen"] and not report["externalModuleOrigins"])
    except Exception as error:
        report["error"] = type(error).__name__
    finally:
        if client is not None:
            client.close()
    output = Path(app_path("logs/candidate_battle_fixture.json"))
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0 if report["passed"] else 1
