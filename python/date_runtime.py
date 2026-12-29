"""Normal story-node dating with fresh quota and complete reward confirmations."""

from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _error, _options
from paths import res_path
from query_runtime import validate_fields
from task_registry import TaskResult


def load_rules():
    rules = json.loads(Path(res_path("date_cfg.json")).read_text(encoding="utf-8"))
    if (rules.get("schema") != 1 or rules.get("dailyCount") != 5
            or not isinstance(rules.get("partners"), dict) or len(rules["partners"]) != 22
            or not isinstance(rules.get("plots"), dict)
            or set(rules["plots"]) != {"101", "102", "103", "104"}):
        raise ValueError("酒店約會原生配置缺失或版本改变")
    if any(not key.isdecimal() or not isinstance(name, str) or not name
           for key, name in rules["partners"].items()):
        raise ValueError("酒店約會伙伴配置无效")
    for graph in rules["plots"].values():
        if not isinstance(graph, dict) or not graph or "1" not in graph:
            raise ValueError("酒店約會剧情配置无效")
        for key, row in graph.items():
            if (not key.isdecimal() or int(key) <= 0 or not isinstance(row, dict)
                    or set(row) != {"next", "reward", "point"}
                    or not isinstance(row["next"], list)
                    or len(set(row["next"])) != len(row["next"])
                    or any(type(n) is not int or n <= int(key) or str(n) not in graph for n in row["next"])
                    or type(row["point"]) is not int or row["point"] < 0):
                raise ValueError("酒店約會剧情节点或分支无效")
            reward_items(row["reward"])
    return rules


def reward_items(items):
    if not isinstance(items, list):
        raise ValueError("酒店約會奖励配置无效")
    result = {}
    for row in items:
        if (not isinstance(row, list) or len(row) != 2
                or any(type(n) is not int or not 0 < n <= 0xffffffff for n in row)
                or row[0] in result):
            raise ValueError("酒店約會奖励身份或数量无效")
        result[row[0]] = row[1]
    return result


def best_path(graph, progress=1):
    row = graph[str(progress)]
    tails = [best_path(graph, n) for n in row["next"]] or [([], 0)]
    path, diamonds = max(tails, key=lambda item: item[1])
    return [progress] + path, diamonds + reward_items(row["reward"]).get(3, 0)


def plan(params, rules):
    ps = _options(params, ("dry_run", "skip"))
    partner = ps.get("partner", 0)
    if type(partner) is not int or partner != 0 and str(partner) not in rules["partners"]:
        raise ValueError("酒店約會伙伴不支持约会，请手动选择")
    tiers = ps.get("tiers")
    if tiers is None:
        tiers = [{"plot": ps.get("plot", 103), "times": ps.get("times", 5)}]
    if not isinstance(tiers, list) or len(tiers) > 20:
        raise ValueError("酒店約會档位列表无效")
    result = []
    for tier in tiers:
        if not isinstance(tier, dict) or type(tier.get("enabled", True)) is not bool:
            raise ValueError("酒店約會档位无效")
        plot, times = tier.get("plot"), tier.get("times", 0)
        if (type(plot) is not int or str(plot) not in rules["plots"]
                or type(times) is not int or not 0 <= times <= 10):
            raise ValueError("酒店約會剧情或次数无效")
        graph = rules["plots"][str(plot)]
        path = tier.get("path")
        if path is None:
            path = best_path(graph)[0]
        if (not isinstance(path, list) or not path or path[0] != 1
                or any(type(n) is not int or str(n) not in graph for n in path)
                or len(path) != len(set(path))
                or any(b not in graph[str(a)]["next"] for a, b in zip(path, path[1:]))
                or graph[str(path[-1])]["next"]):
            raise ValueError("酒店約會已选剧情分支不完整或无效，未替换为其他分支")
        nodes = [n for n in path if graph[str(n)]["reward"]]
        diamonds = sum(reward_items(graph[str(n)]["reward"]).get(3, 0) for n in nodes)
        if "dia" in tier and (type(tier["dia"]) is not int or tier["dia"] != diamonds):
            raise ValueError("酒店約會档位收益与所选分支不符")
        if tier.get("enabled", True) and times:
            result.append({"id": tier.get("id", str(plot)), "plot": plot, "times": times,
                           "path": list(path), "nodes": nodes, "diamonds": diamonds})
    return ps, partner, result


def state(codec, reply, partner=None, rules=None):
    rules = load_rules() if rules is None else rules
    validate_fields(codec.recv["11027"], reply)
    if (str(reply["partner_id"]) not in rules["partners"]
            or partner is not None and reply["partner_id"] != partner
            or reply["plot_num"] > rules["dailyCount"]):
        raise ValueError("酒店約會伙伴身份或剩余次数未确认")
    return deepcopy(reply)


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "酒店約會")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise ValueError("酒店約會已跨日，未继续执行")

    def request(self, command, values=None):
        if command not in (11025, 11027, 11023, 11024):
            raise ValueError("不是酒店約會正常流程协议")
        values = {} if values is None else values
        validate_fields(self.codec.send[str(command)], values)
        self.check()
        record = {"cmd": command, "vals": deepcopy(values), "reply": None, "confirmed": False}
        if command in (11023, 11024):
            record["attempted"] = True
        self.records.append(record)
        # Keep the complete shared roster window. Other three native handlers
        # replace a single reply, so their local wait needs no post-reply silence.
        reply = self.reader.send(command, values, secs=8 if command == 11025 else 6,
                                 quiet=.6 if command == 11025 else 0)
        record["reply"] = deepcopy(reply)
        self.check()
        validate_fields(self.codec.recv[str(command)], reply)
        if command not in (11023, 11024):
            record["confirmed"] = True
        return reply


def run_date(reader, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    summary = {"kind": "native-date", "completed": 0, "attempted": 0, "nodeDiamonds": 0,
               "confirmedNodes": [], "runs": []}
    session = None

    def outcome(ok, detail, **flags):
        return TaskResult(ok, summary["completed"], detail,
                          [summary] + (session.records if session else []), **flags)

    try:
        rules = load_rules()
        ps, requested_partner, tiers = plan(params, rules)
        summary["tiers"] = deepcopy(tiers)
        if not tiers:
            return outcome(True, "酒店約會未选择执行档位", skipped=True)
        session = Session(reader, stop)
        roster = session.request(11025)
        ids = [row["partner_id"] for row in roster["partners"]]
        if len(ids) != len(set(ids)):
            raise ValueError("酒店約會伙伴列表重复，未使用部分名单")
        owned = {row["bid"] for row in roster["partners"]}
        candidates = [int(bid) for bid in rules["partners"] if int(bid) in owned]
        if not candidates:
            return outcome(True, "酒店約會没有可约会伙伴", idle=True)
        partner = (requested_partner if requested_partner in candidates else
                   10512 if 10512 in candidates else candidates[0])
        summary["preferredPartner"] = requested_partner
        summary["partnerFallback"] = bool(requested_partner and partner != requested_partner)
        if summary["partnerFallback"]:
            log(f"  酒店約會优选伙伴未持有，沿用自动选择：{rules['partners'][str(partner)]}")
        summary.update(partner=partner, partnerName=rules["partners"][str(partner)])
        current = state(session.codec, session.request(11027, {"partner_id": partner}), partner, rules)
        summary["before"] = deepcopy(current)
        summary["after"] = deepcopy(current)
        if ps.get("dry_run", False):
            return outcome(True, f"酒店約會剩余{current['plot_num']}次，已查询所选剧情，未开始", skipped=True)
        for tier in tiers:
            graph = rules["plots"][str(tier["plot"])]
            for _ in range(tier["times"]):
                if current["plot_num"] == 0:
                    return outcome(True, f"酒店約會已确认{summary['completed']}次，今日剩余次数为零",
                                   idle=not summary["completed"])
                before = state(session.codec, session.request(11027, {"partner_id": partner}), partner, rules)
                if before["plot_num"] != current["plot_num"]:
                    raise ValueError("酒店約會剩余次数已变化，未混用计划")
                skip = int(ps.get("skip", False))
                summary["attempted"] += 1
                started = session.request(11023, {"partner_bid": partner,
                                                  "plot_id": tier["plot"], "skip": skip})
                if started["code"] != 1 or started["skip"] != skip:
                    raise ValueError("酒店約會开始未确认；未重发")
                session.records[-1]["confirmed"] = True
                run = {"tier": tier["id"], "plot": tier["plot"], "skip": skip,
                       "before": before["plot_num"], "nodes": [], "confirmed": False}
                summary["runs"].append(run)
                previous_point = None
                for node in ([] if skip else tier["nodes"]):
                    reply = session.request(11024, {"partner_bid": partner, "plot_id": tier["plot"],
                                                    "progress": node})
                    actual = reward_items([[row["item_id"], row["item_num"]] for row in reply["rewards"]])
                    if (reply["code"] != 1 or actual != reward_items(graph[str(node)]["reward"])
                            or previous_point is not None
                            and reply["total_point"] != previous_point + reply["add_point"]):
                        raise ValueError("酒店約會剧情奖励未确认；未重发或追加节点")
                    previous_point = reply["total_point"]
                    session.records[-1]["confirmed"] = True
                    observation = {"run": summary["attempted"], "plot": tier["plot"], "node": node,
                                   "rewards": deepcopy(reply["rewards"])}
                    summary["confirmedNodes"].append(observation)
                    run["nodes"].append(node)
                    summary["nodeDiamonds"] += actual.get(3, 0)
                after = state(session.codec, session.request(11027, {"partner_id": partner}), partner, rules)
                summary["after"] = deepcopy(after)
                if after["plot_num"] != before["plot_num"] - 1:
                    raise ValueError("酒店約會开始和节点已应答，但剩余次数未减少一次；未追加约会")
                current = after
                run.update(after=after["plot_num"], confirmed=True)
                summary["completed"] += 1
                log(f"  酒店約會已确认{summary['completed']}次，剩余{after['plot_num']}次")
        return outcome(True, f"酒店約會已确认{summary['completed']}次，节点回包钻石{summary['nodeDiamonds']}",
                       idle=not summary["completed"])
    except Exception as error:
        return outcome(False, "酒店約會未完成：" + _error(error) + "；未自动重发")
