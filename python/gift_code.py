"""Supplied gift codes only; normal saved-role sessions, no code discovery."""

import argparse
from contextlib import contextmanager
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import re

from paths import APP_DIR
from query_runtime import QueryReader, validate_fields
from task_registry import TaskResult


HERE = Path(APP_DIR)
CODES_FILE = HERE / "gift_codes.json"
DEFAULT_CODES = ["NSVUHCNE", "NSWRKT3F"]
CMD_REDEEM = 10945
MAX_CODES = 200
MAX_FILE_BYTES = 65536
ALREADY_CLAIMED = frozenset({
    "已经领取过该礼包", "已經領取過該禮包", "已领取过该礼包", "已領取過該禮包",
    "已经兑换过该礼包", "已經兌換過該禮包", "已兑换过该礼包", "已兌換過該禮包",
})


@contextmanager
def receipt(role):
    if (type(role[0]) is not int or role[0] <= 0
            or not isinstance(role[1], str) or not role[1]):
        raise ValueError("禮包碼角色身份不完整")
    key = hashlib.sha256(json.dumps(role[:2]).encode()).hexdigest()
    path = HERE / "giftcode_receipts" / (key + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    handle = lock.open("x", encoding="utf-8")
    try:
        try:
            data = json.loads(_read_text(path)) if path.exists() else {}
            if (not isinstance(data, dict) or len(data) > MAX_CODES
                    or any(normalize([code]) != [code] or status not in (
                        "pending", "accepted", "alreadyClaimed") for code, status in data.items())):
                raise ValueError("禮包碼本地收据无效，未继续兑换")

            def write(code, outcome):
                if outcome is None:
                    data.pop(code, None)
                else:
                    data[code] = outcome
                if len(data) > MAX_CODES:
                    raise ValueError("禮包碼收据已达上限，未发送兑换")
                temporary = path.with_suffix(".tmp")
                temporary.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
                temporary.replace(path)
            yield data, write
        finally:
            handle.close()
    finally:
        lock.unlink()


def normalize(codes):
    if not isinstance(codes, list):
        raise ValueError("禮包碼清单必须为列表")
    result = []
    for code in codes:
        if not isinstance(code, str):
            raise ValueError("禮包碼必须为文本")
        code = code.strip().strip(",;\"'").upper()
        if not re.fullmatch(r"[A-Z0-9][A-Z0-9_-]{0,127}", code):
            raise ValueError("禮包碼格式无效，未发送兑换")
        if code not in result:
            result.append(code)
    if len(result) > MAX_CODES:
        raise ValueError("禮包碼超过本轮上限200个，未发送兑换")
    return result


def _read_text(path):
    with Path(path).open("rb") as source:
        data = source.read(MAX_FILE_BYTES + 1)
    if len(data) > MAX_FILE_BYTES:
        raise ValueError("禮包碼文件超过64KB")
    return data.decode("utf-8-sig")


def load_codes(path=None):
    path = Path(CODES_FILE if path is None else path)
    codes = list(DEFAULT_CODES)
    if path.exists():
        data = json.loads(_read_text(path))
        if not isinstance(data, dict) or not isinstance(data.get("codes"), list):
            raise ValueError("禮包碼库结构无效")
        codes.extend(data["codes"])
    return normalize(codes)


def save_codes(codes):
    codes = normalize(codes)
    path = Path(CODES_FILE)
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps({"codes": codes}, ensure_ascii=False, indent=2),
                         encoding="utf-8")
    temporary.replace(path)


def supplied_codes(params):
    codes = load_codes()
    paths = [HERE / "giftcodes.txt", HERE / "gift_codes.txt"]
    explicit = params.get("codes_file", "")
    extra = params.get("codes", "")
    if not isinstance(explicit, str) or not isinstance(extra, str):
        raise ValueError("禮包碼或文件路径必须为文本")
    if explicit.strip():
        path = Path(explicit.strip())
        path = path if path.is_absolute() else HERE / path
        if not path.is_file():
            raise ValueError("指定的禮包碼文件不存在")
        paths.append(path)
    seen = set()
    for path in paths:
        absolute = path.resolve()
        if absolute in seen or not path.exists():
            continue
        seen.add(absolute)
        for line in _read_text(path).splitlines():
            line = line.strip()
            if line and not line.startswith("#"):
                codes.append(line)
    codes.extend(value for value in re.split(r"[,;\s]+", extra.strip()) if value)
    return normalize(codes)


def run_codes(reader, codes, *, dry_run=True, log=None, stop=None):
    log = log or (lambda _: None)
    session = QueryReader(reader, stop)
    current_role = deepcopy(getattr(session.bot, "role", {}) or {})
    role = tuple(current_role.get(key) for key in ("rid", "srv_id", "name"))
    summary = {"kind": "giftCodes", "requested": 0, "accepted": 0,
               "alreadyClaimed": 0, "rejected": 0, "unknownWrite": False,
               "rewardDeliveryVerified": False}
    records = []
    day = None

    def check():
        nonlocal day
        session.check()
        current = getattr(session.bot, "role", {}) or {}
        if (getattr(session.client, "_transport_err", None)
                or role != tuple(current.get(key) for key in ("rid", "srv_id", "name"))):
            raise RuntimeError("禮包碼连接异常或角色已变化，未继续兑换")
        now = session.client.now()
        if type(now) is not int or now < 0:
            raise ValueError("禮包碼服务器时间未确认")
        today = (now + 8 * 3600) // 86400
        if day is not None and today != day:
            raise RuntimeError("禮包碼执行已跨日，未继续兑换")
        day = today

    def result(ok, detail, **flags):
        return TaskResult(ok, summary["accepted"], detail, [summary] + records, **flags)

    try:
        if type(dry_run) is not bool:
            raise ValueError("禮包碼只看开关必须为布尔值")
        codes = normalize(codes)
        summary["requested"] = len(codes)
        if dry_run:
            return result(True, f"禮包碼预览 {len(codes)} 个；未发送兑换", skipped=True)
        check()
        fields = session.client.codec.recv.get(str(CMD_REDEEM))
        if not isinstance(fields, list) or not fields:
            raise ValueError("禮包碼回包协议缺失")
        with receipt(role) as (saved, write):
            if any(saved.get(code) == "pending" for code in codes):
                summary["unknownWrite"] = True
                raise RuntimeError("清单包含历史结果未知的兑换，请先人工核实；未重发")
            for code in codes:
                check()
                if saved.get(code) in ("accepted", "alreadyClaimed"):
                    summary["alreadyClaimed"] += 1
                    records.append({"code": code, "outcome": "localReceipt", "confirmed": False})
                    continue
                # No queryable history or code identity exists in the native ACK.
                # Reserve before sending; unknown writes stay fenced across runs.
                write(code, "pending")
                record = {"cmd": CMD_REDEEM, "code": code, "reply": None,
                          "confirmed": False, "outcome": "unknown"}
                records.append(record)
                summary["unknownWrite"] = True
                reply = reader.send(CMD_REDEEM, {"card_id": code}, secs=10)
                record["reply"] = reply
                check()
                validate_fields(fields, reply)
                if reply["code"] not in (0, 1):
                    raise ValueError("禮包碼返回未知状态，未重发或继续兑换")
                if reply["code"] == 1:
                    write(code, "accepted")
                    summary["accepted"] += 1
                    record.update(confirmed=True, outcome="accepted")
                    log(f"  禮包碼 {code}：服务端确认兑换；奖励到账未独立核实")
                elif reply["msg"].strip().rstrip("。.!！") in ALREADY_CLAIMED:
                    write(code, "alreadyClaimed")
                    summary["alreadyClaimed"] += 1
                    record["outcome"] = "alreadyClaimed"
                    log(f"  禮包碼 {code}：已领取，不重复兑换")
                else:
                    write(code, None)
                    summary["rejected"] += 1
                    record["outcome"] = "rejected"
                    log(f"  禮包碼 {code}：拒绝（{reply['msg']}）")
                summary["unknownWrite"] = False
        return result(not summary["rejected"],
                      f"禮包碼：服务端确认 {summary['accepted']}，"
                      f"已领取 {summary['alreadyClaimed']}，拒绝 {summary['rejected']}；"
                      "未把受理回包当作钻石或物品到账证明",
                      idle=not summary["accepted"] and not summary["rejected"])
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        if summary["unknownWrite"]:
            detail = "禮包碼本次兑换结果未知，未重发或继续；" + detail
        return result(False, detail)


def run_giftcodes(reader, params=None, log=None, stop=None):
    try:
        params = {} if params is None else params
        if not isinstance(params, dict):
            raise ValueError("禮包碼参数必须为对象")
        dry_run = params.get("dry_run", True)
        if type(dry_run) is not bool:
            raise ValueError("禮包碼只看开关必须为布尔值")
        codes = supplied_codes(params)
    except Exception as error:
        return TaskResult(False, 0, "禮包碼清单读取失败：" + type(error).__name__)
    return run_codes(reader, codes, dry_run=dry_run, log=log, stop=stop)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("codes", nargs="*")
    parser.add_argument("--codes-file", default="")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--add")
    parser.add_argument("--only", help="Exact saved main name or account, never substring matching")
    parser.add_argument("--execute", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.add:
            if args.execute or args.codes or args.codes_file or args.only or args.list:
                raise ValueError("加码不能与执行或其它清单选项混用")
            save_codes(load_codes() + [args.add])
            print("禮包碼库已更新")
            return 0
        codes = supplied_codes({"codes": " ".join(args.codes), "codes_file": args.codes_file})
        if args.list or not args.execute:
            print(json.dumps({"preview": True, "codes": codes, "loginRequested": False},
                             ensure_ascii=False, indent=2))
            return 0
        import account_dialog
        from offline_login3 import OfflineLogin
        from saved_role_account import select_primary_role
        import license_guard
        import task_feature

        accounts = [row for row in account_dialog.load_accounts() if row.get("enabled") is True]
        if args.only:
            accounts = [row for row in accounts if args.only in (
                row.get("account"), (row.get("primary_role") or {}).get("name"))]
            if len(accounts) != 1:
                raise ValueError("必须精确匹配一个已保存的大号")
        if not accounts or len({row["account"] for row in accounts}) != len(accounts):
            raise ValueError("已保存账号为空或重复，未登录")
        if any(not row.get("primary_role") for row in accounts):
            raise ValueError("存在未绑定大号的账号，未登录")
        success = True
        for account in accounts:
            login = bot = None
            try:
                login = OfflineLogin(account["account"], account["password"],
                                     channel=account["channel"], log=lambda _: None)
                binding = account["primary_role"]
                role = select_primary_role(login.fetch_roles(binding["srv_id"]), binding)
                bot = login.connect(role)
                allowed, action, _ = license_guard.check(bot)
                if not allowed or action != "pass":
                    raise RuntimeError("正常授权未通过")
                outcome = run_codes(task_feature.make_r(bot), codes, dry_run=False)
                print(json.dumps({"role": binding["name"], "ok": outcome.ok,
                                  "done": outcome.done, "detail": outcome.detail}, ensure_ascii=False))
                success = success and outcome.ok
            finally:
                if bot is not None:
                    bot.close()
                pending = getattr(login, "_pending_cli", None)
                if pending is not None:
                    pending.close()
        return 0 if success else 1
    except Exception as error:
        print("禮包碼未完成：" + type(error).__name__)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
