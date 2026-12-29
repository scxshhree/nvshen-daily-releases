"""Explicit frozen read-only login probe. Credentials never enter its receipt."""

from collections import Counter
from datetime import datetime
import json
from pathlib import Path
import re
import time


def asset_evidence(client):
    """Summarize only asset payload shape; never serialize authentication traffic."""
    from nvshen_bot import valid_asset_snapshot
    fields = client.codec.recv["10302"]
    for command, body in reversed(client.frames):
        if command != 10302:
            continue
        if not isinstance(body, bytes):
            return {"verified": False, "reason": "raw-asset-body-unavailable"}
        value = client.codec.decode(command, body)
        complete = valid_asset_snapshot(value)
        round_trip = complete and client.codec.enc_fields(fields, value) == body
        return {"verified": complete and round_trip, "bytes": len(body),
                "fields": len(fields), "trailing": value.get("_trailing", 0),
                "decoderError": bool(value.get("_dec_err")),
                "codecRoundTrip": round_trip,
                "suffixFields": [field["name"] for field in fields[-2:]]}
    return {"verified": False, "reason": "no-asset-frame"}


READ_COMMANDS = frozenset({10300, 10400, 10905, 20030, 20300, 23900, 29331})
SESSION_COMMANDS = frozenset({1110, 10102, 1197, 1198, 1199})


def validate_request(request):
    required = {"schema", "mode", "role", "server", "accounts_path", "roles_path", "request_id"}
    if (not isinstance(request, dict) or set(request) != required
            or type(request["schema"]) is not int or request["schema"] != 1
            or request["mode"] != "read-only"
            or any(not isinstance(request[key], str) or not request[key].strip()
                   for key in required - {"schema", "mode"})
            or re.fullmatch(r"[0-9a-f]{32}", request["request_id"]) is None
            or any(not Path(request[key]).is_absolute()
                   for key in ("accounts_path", "roles_path"))):
        raise ValueError("Invalid explicit read-only probe request")
    return request


def guarded_send(original, counts, blocked):
    def send(client, command, body):
        if command not in READ_COMMANDS | SESSION_COMMANDS:
            blocked.append(command)
            raise PermissionError("Command is not permitted in the read-only probe")
        counts[command] += 1
        return original(client, command, body)
    return send


def run_probe(request):
    validate_request(request)
    import activity_shop_rewards as shops
    import daily_runtime as daily
    import license_guard
    import license_remote
    from nvshen_bot import GameClient
    from offline_login3 import OfflineLogin
    from saved_role_account import account_for_role
    import task_feature
    import task_runner

    report = {"generatedAt": datetime.now().astimezone().isoformat(),
              "mode": "read-only", "passed": False, "fullFunctionVerified": False,
              "requestId": request["request_id"],
              "blockedCommands": [], "phases": []}
    account = account_for_role(request["role"], request["server"],
                               request["accounts_path"], request["roles_path"])
    login, bot = None, None
    counts = Counter()
    original = GameClient._send_raw
    GameClient._send_raw = guarded_send(original, counts, report["blockedCommands"])
    started = time.monotonic()
    try:
        login = OfflineLogin(account["account"], account["password"],
                             channel=account.get("channel", "gjx"), log=lambda _: None)
        roles = login.fetch_roles(request["server"])
        exact = [role for role in roles if role.get("name") == request["role"]
                 and role.get("srv_id") == request["server"]]
        if len(exact) != 1:
            raise RuntimeError("Requested role was not uniquely returned")
        report["phases"].append("exact-role-matched")
        bot = login.connect(exact[0])
        if bot is None or not login._valid_assets(bot.assets):
            raise RuntimeError("Fresh post-entry assets were not confirmed")
        report["phases"].append("fresh-assets-confirmed")
        report["loginSeconds"] = round(time.monotonic() - started, 3)
        if license_remote.urls():
            license_remote.fetch(log=lambda _: None)
        report["authorizationGuardInstalled"] = license_guard.install(log=lambda _: None)
        if not report["authorizationGuardInstalled"]:
            raise RuntimeError("Normal application authorization guard was not installed")
        tasks = task_runner.build_tasks()
        result = task_runner.Runner(bot, params={}, log=lambda _: None).run_task(tasks["resources"])
        verified = result is not None and result.ok and any(
            isinstance(row, dict) and row.get("cmd") == 10302
            and login._valid_assets(row.get("reply")) for row in result.replies)
        report["resourceTaskVerified"] = verified
        if not verified:
            raise RuntimeError("Resource task did not return a genuine typed asset snapshot")
        report["assetProtocolVerification"] = asset_evidence(bot.cli)
        if not report["assetProtocolVerification"]["verified"]:
            raise RuntimeError("Asset protocol did not fully consume and round-trip its payload")
        r = task_feature.make_r(bot, lambda _: None)
        snapshot = daily.daily_snapshot(r)
        report["daily"] = {str(key): {"finish": row["finish"], "progress": row["progress"]}
                           for key, row in snapshot.items()}
        report["chests"] = daily.chest_snapshot(r)
        state = r.send(20030, {}, secs=8)
        if (not isinstance(state, dict) or state.get("_dec_err") or state.get("_trailing")
                or type(state.get("is_in_combat")) is not int
                or state["is_in_combat"] not in (0, 1)):
            raise RuntimeError("Read-only battle status was not confirmed")
        report["isInCombat"] = state["is_in_combat"]
        state = r.send(29331, {}, secs=8)
        shops._pass(state)
        report["battlePass"] = {key: state[key] for key in (
            "group_id", "activity", "junior_status", "senior_status")}
        report["battlePass"]["rewardRows"] = len(state["reward_list"])
        report["phases"].append("read-only-snapshots-confirmed")
        report["passed"] = not report["blockedCommands"]
    except Exception as error:
        report["error"] = type(error).__name__
    finally:
        try:
            if bot is not None:
                bot.close()
            elif login is not None and getattr(login, "_pending_cli", None) is not None:
                login._pending_cli.close()
        finally:
            GameClient._send_raw = original
        report["attemptedCommands"] = [{"command": command, "count": count}
                                        for command, count in sorted(counts.items())]
        report["gatewayAttempts"] = list(getattr(login, "gateway_attempts", []))
        report["directoryAttempts"] = list(getattr(login, "directory_attempts", []))
        report["seconds"] = round(time.monotonic() - started, 3)
    return report


def run_from_file(path):
    from paths import app_path
    import app_info
    from candidate_entry import external_module_origins
    import sys

    try:
        with open(path, encoding="utf-8") as stream:
            request = json.load(stream)
        report = run_probe(request)
        report["build"] = app_info.BUILD
        report["frozen"] = bool(getattr(sys, "frozen", False))
        report["externalModuleOrigins"] = external_module_origins(
            sys.modules, getattr(sys, "_MEIPASS", app_path("")))
        report["passed"] = (report["passed"] and report["frozen"]
                            and not report["externalModuleOrigins"])
    except Exception as error:
        report = {"passed": False, "error": type(error).__name__,
                  "fullFunctionVerified": False}
    output = Path(app_path("logs/candidate_live_readonly.json"))
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0 if report["passed"] else 1
