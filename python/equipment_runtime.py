"""Single lowest-tier equipment synthesis, with independent item verification."""


def _valid(data):
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing"))


def _number(data, name, minimum=0):
    value = data.get(name)
    if type(value) is not int or value < minimum:
        raise ValueError(f"裝備合成字段 {name} 无效")
    return value


def lowest_recipes(config):
    """Only chain roots are lowest-tier products; never fall back to chain tops."""
    if not isinstance(config, dict) or not config.get("groups"):
        raise ValueError("裝備合成配置未加载")
    by_id = config.get("by_id")
    if not isinstance(by_id, dict):
        raise ValueError("裝備合成配置索引无效")
    result, seen = [], set()
    for group in config["groups"]:
        ids = group.get("ids") if isinstance(group, dict) else None
        if (not isinstance(ids, list) or not ids
                or any(type(bid) is not int or bid <= 0 for bid in ids)
                or len(set(ids)) != len(ids) or seen.intersection(ids)):
            raise ValueError("裝備合成配置分组无效")
        seen.update(ids)
        row = by_id.get(ids[0])
        if (not isinstance(row, dict) or _number(row, "id", 1) != ids[0]
                or _number(row, "mat_bid", 1) in ids
                or _number(row, "mat_num", 1) <= 0
                or _number(row, "coin_bid", 1) != 1):
            raise ValueError("裝備合成最低阶配置无效")
        _number(row, "coin")
        result.append(row)
    return sorted(result, key=lambda row: (row["coin"], row["id"]))


def run_equipment(r, log=None, dry=False, *, stop=None, base_id=0, num=1,
                  times=1, one_key=False, ids=None, max_previews=None):
    log = log or (lambda _: None)
    stopped = stop or (lambda: False)
    out = {"ok": False, "idle": False, "dry": bool(dry), "made": 0,
           "attempted": 0, "tried": [], "plan": None,
           "before": None, "after": None, "verification": {}, "msg": ""}

    def finish(message, ok=False, idle=False):
        out.update(ok=ok, idle=idle, msg=message)
        log("  " + message)
        return out

    def check_stop():
        if stopped():
            raise InterruptedError("裝備合成已停止；未继续合成或提交日常")

    def request(command, values=None, secs=8):
        check_stop()
        reply = r.send(command, values or {}, secs=secs)
        check_stop()
        if not _valid(reply):
            raise ValueError(f"裝備合成 {command} 回包未确认，未重发")
        return reply

    def daily():
        rows = request(10400).get("quest_list")
        if not isinstance(rows, list):
            raise ValueError("裝備合成日常列表无效")
        matches = [row for row in rows if isinstance(row, dict) and row.get("id") == 90024]
        if (len(matches) != 1 or type(matches[0].get("finish")) is not int
                or matches[0]["finish"] not in (0, 1, 2)):
            raise ValueError("裝備合成日常状态未确认")
        return {"finish": matches[0]["finish"]}

    def inventory():
        cli = getattr(r, "cli", None)
        history = getattr(cli, "frames", None)
        if not isinstance(history, list):
            raise ValueError("裝備合成缺少可关联的装备背包帧")
        after = len(history)
        reply = request(10501, secs=9)
        pages = []
        for command, body in history[after:]:
            if command == 10501:
                page = body if isinstance(body, dict) else cli.codec.decode(command, body)
                if not _valid(page):
                    raise ValueError("裝備合成装备背包数据无效")
                pages.append(page)
        if not pages:
            pages = [reply]
        instances = {}
        for page in pages:
            rows = page.get("item_list")
            if not isinstance(rows, list):
                raise ValueError("裝備合成装备背包列表无效")
            for row in rows:
                if not isinstance(row, dict):
                    raise ValueError("裝備合成装备物品无效")
                identity = _number(row, "id", 1)
                value = (_number(row, "base_id", 1), _number(row, "quantity"))
                if identity in instances and instances[identity] != value:
                    raise ValueError("裝備合成装备背包快照冲突")
                instances[identity] = value
        totals = {}
        for bid, quantity in instances.values():
            totals[bid] = totals.get(bid, 0) + quantity
        return totals

    try:
        check_stop()
        if (type(base_id) is not int or base_id < 0
                or type(num) is not int or type(times) is not int or min(num, times) < 0
                or type(one_key) is not bool):
            raise ValueError("裝備合成参数无效")
        if one_key or num > 1 or times > 1:
            raise ValueError("裝備合成仅允许最低阶一个，不执行批量或全链合成")
        if num == 0 or times == 0 or (isinstance(ids, (list, tuple)) and not ids):
            return finish("裝備合成数量为零；未查询或合成", True, True)
        if max_previews is not None and (type(max_previews) is not int or max_previews < 0):
            raise ValueError("裝備合成预览次数无效")
        if max_previews == 0:
            return finish("裝備合成预览上限为零；未查询或合成", True, True)
        from task_feature import eqm_compose_table
        config = eqm_compose_table()
        roots = lowest_recipes(config)
        allowed = {row["id"] for row in roots}
        if base_id and base_id not in allowed:
            raise ValueError("指定产物不是最低阶装备，未合成")
        if ids is not None:
            if (not isinstance(ids, (list, tuple))
                    or any(type(bid) is not int or bid not in allowed for bid in ids)):
                raise ValueError("指定产物包含非最低阶装备，未合成")
            roots = [row for row in roots if row["id"] in ids]
        if base_id:
            roots = [row for row in roots if row["id"] == base_id]
        if max_previews is not None:
            roots = roots[:max_previews]
        before_daily = daily()
        out["before"] = before_daily
        if before_daily["finish"] in (1, 2) and not dry:
            return finish("裝備合成日常已达标；未消耗另一件材料", True, True)
        before = inventory()
        for row in roots:
            check_stop()
            bid, material, need = row["id"], row["mat_bid"], row["mat_num"]
            if before.get(material, 0) < need:
                continue
            preview = request(11079, {"base_id": bid, "num": 1})
            status, cost = _number(preview, "type"), _number(preview, "coin")
            items = preview.get("list")
            if not isinstance(items, list) or status not in (0, 1, 2, 3):
                raise ValueError("裝備合成预览状态无效")
            capacities = {}
            for item in items:
                if not isinstance(item, dict):
                    raise ValueError("裝備合成预览清单无效")
                product, count = _number(item, "bid", 1), _number(item, "num")
                if product in capacities:
                    raise ValueError("裝備合成预览产物重复")
                capacities[product] = count
            out["tried"].append({"base_id": bid, "type": status, "coin": cost,
                                 "products": [{"bid": product, "num": count}
                                              for product, count in capacities.items()]})
            if status != 0 or not capacities:
                continue
            if bid not in capacities:
                raise ValueError("裝備合成预览没有匹配的目标产物")
            if capacities[bid] < 1:
                continue
            batch_cost = 0
            for product, count in capacities.items():
                recipe = config["by_id"].get(product)
                if not isinstance(recipe, dict):
                    raise ValueError("裝備合成预览含未知产物，未合成")
                batch_cost += _number(recipe, "coin") * count
            # 11079 describes the entire available batch, even with num=1.
            if cost > batch_cost:
                raise ValueError("裝備合成预览总价超过清单配置，未合成")
            out["plan"] = {"base_id": bid, "num": 1, "material": material,
                           "material_num": need, "preview_coin": cost,
                           "configured_single_coin": row["coin"],
                           "preview_quantity": capacities[bid]}
            if dry:
                return finish("预览：最低阶装备一个；未合成或提交日常", True)
            check_stop()
            out["attempted"] = 1
            accepted = request(11080, {"base_id": bid, "num": 1}, secs=9)
            if type(accepted.get("result")) is not int or accepted["result"] != 1:
                return finish("裝備合成被拒绝或结果未知；未重发或尝试其它产物")
            out["verification"]["accepted"] = True
            after = inventory()
            product_delta = after.get(bid, 0) - before.get(bid, 0)
            material_delta = before.get(material, 0) - after.get(material, 0)
            verified = product_delta == 1 and material_delta == need
            out["verification"].update(
                productDelta=product_delta, materialDelta=material_delta,
                inventoryConfirmed=verified)
            if verified:
                out["made"] = 1
            after_daily = daily()
            out["after"] = after_daily
            ready = after_daily["finish"] in (1, 2)
            out["verification"]["dailyConfirmed"] = ready
            if not verified or not ready:
                return finish("裝備合成产物、材料或日常进度未确认；未再次合成")
            return finish("裝備合成最低阶一个已核实；日常由统一收尾提交", True)
        return finish("最低阶装备材料或金币不足；未尝试高阶合成", True, True)
    except InterruptedError as error:
        return finish(str(error))
    except Exception as error:
        message = str(error) if isinstance(error, ValueError) else type(error).__name__
        return finish(f"裝備合成未完成：{message}")
