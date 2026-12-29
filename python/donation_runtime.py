"""One daily gold donation and independently verified guild-box claims."""

from task_registry import TaskResult


# GuildData.data_donate_box, and GuildDonateWindow's once-per-day rule.
BOX_THRESHOLDS = {1: 1000, 2: 2000, 3: 3000}


def _mapping(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, upper=0xffffffff):
    if type(value) is not int or not 0 <= value <= upper:
        raise ValueError("状态数值无效")
    return value


def donation_state(reply):
    reply = _mapping(reply)
    donated, claimed = {}, set()
    for field in ("donate_list", "boxes"):
        if not isinstance(reply.get(field), list):
            raise ValueError("捐献状态缺少有效列表")
    for row in reply["donate_list"]:
        row = _mapping(row)
        dtype = _integer(row.get("type"), 255)
        number = _integer(row.get("num"), 255)
        if dtype not in (1, 2, 3) or dtype in donated:
            raise ValueError("捐献类型未知或重复")
        donated[dtype] = number
    for row in reply["boxes"]:
        row = _mapping(row)
        bid = _integer(row.get("box_id"), 255)
        if bid not in BOX_THRESHOLDS or bid in claimed:
            raise ValueError("宝箱编号未知或重复")
        claimed.add(bid)
    return {
        "donated": donated, "claimed": claimed,
        "experience": _integer(reply.get("donate_exp")),
        "day_send_num": _integer(reply.get("day_send_num"), 255),
        "day_recv_num": _integer(reply.get("day_recv_num"), 255),
    }


def run_donation(r, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    acts = []
    summary = {"donated": 0, "claimed": [], "attempted": 0, "dry": False}

    def outcome(ok, detail, *, idle=False, skipped=False):
        count = summary["donated"] + len(summary["claimed"])
        return TaskResult(ok, count, detail, [dict(summary)] + acts,
                          idle=idle, skipped=skipped)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；本次操作如已发出，其结果未复查")
        return _mapping(reply)

    def fresh_state():
        return donation_state(query(13523))

    def accepted(reply, bid=None):
        if type(reply.get("code")) is not int or reply["code"] != 1:
            raise ValueError("操作被拒绝或结果未知，未重试")
        if bid is not None and (
                type(reply.get("box_id")) is not int or reply["box_id"] != bid):
            raise ValueError("领奖应答编号不匹配，未继续领取")

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("捐献参数无效")
        for key in ("do_donate", "donate", "claim", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("捐献开关必须是明确的布尔值")
        types = ps.get("types", [1])
        if (not isinstance(types, list) or len(types) > 1
                or any(type(value) is not int or value != 1 for value in types)):
            raise ValueError("仅允许金幣捐獻一次，不使用鑽石捐獻")
        donate = bool(ps.get("do_donate", ps.get("donate", False))) and bool(types)
        claim = bool(ps.get("claim", True))
        dry = bool(ps.get("dry_run", False))
        summary["dry"] = dry
        guild = query(13518)
        if _integer(guild.get("gid")) == 0:
            return outcome(True, "未加入公會", idle=True)
        state = fresh_state()
        has_donated = sum(state["donated"].values()) > 0
        due = [bid for bid, required in BOX_THRESHOLDS.items()
               if state["experience"] >= required and bid not in state["claimed"]]
        summary["plan"] = {"donate": donate and not has_donated,
                           "boxes": due if claim else []}
        log(f"  公會捐獻：今日{'已捐獻' if has_donated else '未捐獻'}；"
            f"捐獻活躍度 {state['experience']}；可领宝箱 {len(due)} 个")
        if dry:
            return outcome(True, "预览：未捐献、未领取宝箱", skipped=True)

        if donate and not has_donated:
            before = state
            summary["attempted"] += 1
            accepted(query(13524, {"type": 1}))
            state = fresh_state()
            if (sum(state["donated"].values()) != 1
                    or state["donated"].get(1, 0) != before["donated"].get(1, 0) + 1):
                raise ValueError("捐献已受理，但新状态未确认一次金幣捐獻")
            summary["donated"] = 1
            log("  已独立确认金幣捐獻一次")

        if claim:
            for bid, required in BOX_THRESHOLDS.items():
                if state["experience"] < required or bid in state["claimed"]:
                    continue
                summary["attempted"] += 1
                accepted(query(13574, {"box_id": bid}), bid)
                after = fresh_state()
                if (bid not in after["claimed"]
                        or not state["claimed"].issubset(after["claimed"])):
                    raise ValueError("领奖已受理，但新状态未确认宝箱领取")
                summary["claimed"].append(bid)
                state = after
                log(f"  已独立确认领取捐献宝箱第 {bid} 档")

        done = summary["donated"] + len(summary["claimed"])
        return outcome(True, f"确认捐献 {summary['donated']} 次，"
                       f"领取宝箱 {len(summary['claimed'])} 个", idle=(done == 0))
    except Exception as error:
        if isinstance(error, (ValueError, RuntimeError)):
            detail = str(error)
        else:
            detail = type(error).__name__ + "：未确认结果，未重试"
        log("  公會捐獻停止：" + detail)
        return outcome(False, detail)
