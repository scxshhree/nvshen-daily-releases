"""Human labels and native item/payment names; stored execution values stay intact."""

from copy import deepcopy
import json
from pathlib import Path
import re
from PyQt5 import QtCore, QtWidgets
import game_data as GD
import task_config as TC


DESCRIPTIONS = {
    "arena": "按所选策略选择最新对手并挑战，赛季首次战斗正常等待结算。",
    "stargod": "查看星神殿的伙伴加成和当前状态。",
    "stargodup": "领取待领輝光星石，按当前等级的实际材料消耗升级。",
    "endless2": "核验日常参与后由服务端继续战斗，不等待全部波次。使用已解锁阵法，同阵容伙伴不能重复。",
    "gemrealm": "60级开启，周一08:00至周日23:00开放。占领会取得坑位，掠夺只抢收益；全天自动补位在托管设置中配置。",
    "crossarena": "周二、周四、周六开放。使用现有挑战券，每次消耗3张，不买券。补足当天目标后领取次数宝箱。",
    "arenateam": "70级开启，周五12:00开始组队，周六开始挑战，周日23:00关闭。需要三人队伍，队长报名；白名单队员所在队伍不会被挑战。",
    "arenamany": "55级开启的限时多人擂臺，三局两胜。免费次数和付费次数分开计算，当前活动是否开放以游戏状态为准。",
    "heavenruins": "105级开启。领取已达标章节奖励，祈愿只用实际剩余免费次数，不花鑽石或道具抽取。",
    "homeworld": "完成日常任務中的進階歷練并领取神秘禮物后开通。可查看家园、领取已达标套装奖励和家园币。",
    "friendenergy": "一键赠送、领取友情點，可选择同意好友申请。",
    "shops": "只读查看各商店的道具、数量、支付货币、价格和限购，不执行购买。",
    "act_weekly": "每周轮换的活动。开放状态和剩余时间以当前活动页面为准。",
    "act_perm": "查看常驻活动与可领取奖励，常驻活动不按倒计时为零判定结束。",
    "reset_biweekly": "每14天轮换的阎浮战令及双周活动，当前进度和结束时间以游戏状态为准。",
    "actdaily": "完成日常任务、提交进度并领取活跃度；小助手参与本身不增加活跃度。",
    "starup": "选择并锁定伙伴后领取升星计划奖励。这里只领奖，不给伙伴升星，也不消耗伙伴。",
    "usegift": "使用自選信物会消耗礼包，获得所选聖潔信物或戰爭信物；每次核对礼包扣减和奖励到账。",
    "labyrinth": "50级开启，每两天刷新，首次进入后阵容固定。本层交互处理后再下楼；商店只查看，商品保留在总览中手动购买。猜拳按所选档位下注，寶箱只使用已有秘寶鑰匙。",
    "interstellar": "自动探索至三层通关或本轮伙伴全员阵亡。比较回復泉水与七星續命燈的预期收益，阵亡位置自动补位；跳过战斗动画，不购买商品或使用复活道具。",
    "hangji": "领取累积挂机奖励。派遣情報达到上限后不再累积，全天防溢出规则在托管设置中配置。",
    "blackshop": "",
    "dailytask": "提交已完成的日常任务并领取对应活跃度。",
    "date": "使用当前已解锁伙伴和剩余约会次数完成剧情，按实际结算领取奖励，不购买次数。",
    "endless": "使用实际出战阵容参与無盡試煉，后续战斗由服务器结算。",
    "resources": "查看已确认的当前角色资源。",
    "bag": "查看普通道具、装备和宠物背包，按道具名称显示。",
    "guildrace": "使用剩余免费次数完成公會Boss参与。允许购买时按当前档位扣钻：首档20，之后30、40、60。",
}
LABELS = {
    ("blackshop", "items"): "额外购买清单",
    ("exchange", "items"): "兑换清单",
    ("exchange", "keep"): "保留的货币与数量",
    ("equipmake", "base_id"): "合成产物",
    ("usegift", "sub_bid"): "获得的信物",
    ("usegift", "sort_id"): "信物分组",
    ("gemrealm", "list_players"): "列出玩家名称",
    ("gemrealm", "nemesis_id"): "专杀玩家ID",
    ("starup", "partner_id"): "指定伙伴",
    ("guildsecret", "boss_id"): "挑战领主",
    ("dispatch", "want_ids"): "要接的订单",
    ("dispatch", "block_ids"): "不接的订单",
    ("recruit", "high_times"): "高级招募次数",
    ("recruit", "normal_times"): "普通招募次数",
    ("recruit", "friend_times"): "友情招募次数",
    ("date", "partner"): "约会伙伴",
    ("endless", "use_max"): "使用已通关最高关卡",
    ("labyrinth", "shop_buy"): "神秘商店",
}
FIELDS = {
    "ok": "查询成功", "error": "异常原因", "name": "名称", "title": "名称", "desc": "说明",
    "note": "备注", "msg": "返回说明", "items": "道具", "item_list": "道具列表",
    "goods": "商品", "shops": "商店", "shop_list": "商店", "price": "原价",
    "discount": "折扣价", "price_pay": "支付数量", "cost": "消耗数量", "expend_num": "消耗数量",
    "num": "数量", "quantity": "数量", "item_num": "每份数量", "count": "次数",
    "free_count": "免费次数", "has_buy": "已购买", "bought": "已购买",
    "limit_count": "限购数量", "limit_day": "每日限购", "limit_week": "每周限购",
    "limit_month": "每月限购", "refresh_time": "刷新时间", "end_time": "结束时间",
    "remain_sec": "剩余秒数", "role": "角色", "role_name": "角色名", "lev": "等级",
    "level": "等级", "power": "战力", "star": "星级", "camp": "阵营", "camp_type": "阵营",
    "rank": "排名", "rank_list": "排行榜", "score": "积分", "status": "状态", "state": "状态",
    "progress": "进度", "target": "目标", "value": "数值", "reward": "奖励", "rewards": "奖励",
    "award": "奖励", "awards": "奖励", "reward_list": "奖励列表", "partners": "伙伴",
    "partner_list": "伙伴列表", "skills": "技能", "formations": "阵容", "pos": "位置",
    "order": "货架位置", "type": "类别", "day": "日期", "time": "时间", "total": "总数",
    "total_goods": "商品总数", "daily": "每日", "weekly": "每周", "chapter": "章节",
    "floor": "层数", "is_open": "已开放", "open_time": "开放时间", "is_lock": "已锁定",
    "need": "所需数量", "left": "剩余数量", "buy_count": "已购买次数",
    "item_name": "道具", "item_cn": "道具", "currency": "支付道具",
    "pay_type": "支付道具", "pay_type2": "第二种支付道具", "price2": "第二种支付数量",
    "expend_id": "消耗道具", "base_id": "道具", "item_bid": "道具", "item_id": "道具",
}


def display_data(value):
    """Translate known display fields without altering a protocol object in place."""
    from task_registry import RESOURCE_FIELDS
    fields = dict(FIELDS, **dict(RESOURCE_FIELDS))
    if isinstance(value, list):
        return [display_data(row) for row in value]
    if not isinstance(value, dict):
        return value
    result = {}
    for key, item in value.items():
        if key in ("evidence", "systems", "server_state", "config_table"):
            continue
        label = fields.get(key, key)
        if key in ("base_id", "item_bid", "item_id", "pay_type", "pay_type2", "expend_id") and type(item) is int:
            item = GD.item_name(item) if item else "无"
        elif key == "camp_type" and type(item) is int:
            item = GD.camp_name(item)
        elif isinstance(item, bool):
            item = "是" if item else "否"
        else:
            item = display_data(item)
        if label in result:
            label += "（补充）"
        result[label] = item
    return result


def label_text(text):
    text = re.sub(r"[（(]([^（）()]*?)[）)]", lambda match:
                  "" if re.search(r"\b\d{3}(?:\d{2}|xx)\b", match[1]) else match[0], str(text))
    text = re.sub(r"\b\d{3}(?:\d{2}|xx)(?:[~→/]\d{3}(?:\d{2}|xx))*\b", "", text)
    return text.replace("**", "").strip(" ·：")


def spec_for(key):
    spec = deepcopy(TC.TASK_PARAMS.get(key) or {})
    spec["title"] = label_text(spec.get("title") or "任务设置")
    spec["desc"] = DESCRIPTIONS.get(key, label_text(spec.get("desc") or ""))
    if key == "labyrinth":
        spec["params"] = [row for row in spec.get("params", []) if row["name"] not in (
            "shop", "shop_budget", "set_team", "use_kill", "kill_times")]
    for parameter in spec.get("params", []):
        parameter["label"] = LABELS.get((key, parameter["name"]), label_text(parameter.get("label", "")))
        if parameter["type"] == "choice":
            parameter["options"] = [(value, label_text(label)) for value, label in parameter["options"]]
        if key == "bag" and parameter["name"] == "pages":
            parameter["options"] = [(1, "普通道具"), (2, "普通道具与装备"), (3, "前三类背包"), (4, "全部背包")]
    return spec


def task_description(key, fallback=""):
    spec = spec_for(key)
    return spec.get("desc") or label_text(fallback)


def item_amount(identity, count):
    return "%s × %s" % (GD.item_name(identity), format(count, ","))


class ItemNumber(QtWidgets.QComboBox):
    """Search by name while preserving the native integer parameter contract."""
    def __init__(self, value, choices=None, zero="自动选择", parent=None):
        super().__init__(parent)
        self.setEditable(True)
        self.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.setMinimumContentsLength(12)
        self.setInsertPolicy(QtWidgets.QComboBox.NoInsert)
        self.addItem(zero, 0)
        for identity, name in sorted((GD.load_items() if choices is None else choices).items(),
                                     key=lambda row: (row[1], row[0])):
            self.addItem(name, identity)
        self.completer().setFilterMode(QtCore.Qt.MatchContains)
        self.completer().setCompletionMode(QtWidgets.QCompleter.PopupCompletion)
        self.setValue(value)

    def value(self):
        if self.currentIndex() < 0 or self.currentText() != self.itemText(self.currentIndex()):
            raise ValueError("请从名称列表中选择一个已收录条目")
        return self.currentData()

    def setValue(self, value):
        value = int(value or 0)
        index = self.findData(value)
        if index < 0:
            self.addItem("未收录选项（编号%s）" % value, value)
            index = self.count() - 1
        self.setCurrentIndex(index)


class ItemAmounts(QtWidgets.QWidget):
    """A name/quantity table serialized into the existing cart/keep text format."""
    def __init__(self, text, mode="blackshop", parent=None):
        super().__init__(parent)
        self.mode = mode
        self.original = ""
        self.entries = []
        self.catalog = {}
        self.host = parent
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.table = QtWidgets.QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(["道具", "购买份数" if mode == "blackshop" else "保留数量", "每份消耗"])
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.verticalHeader().hide()
        self.table.setMinimumHeight(110)
        layout.addWidget(self.table)
        row = QtWidgets.QHBoxLayout()
        self.item = ItemNumber(0, zero="选择道具")
        row.addWidget(self.item, 1)
        self.quantity = QtWidgets.QSpinBox()
        self.quantity.setRange(1 if mode == "blackshop" else 0, 100 if mode == "blackshop" else 2147483647)
        self.quantity.setValue(1)
        row.addWidget(self.quantity)
        add = QtWidgets.QPushButton("添加")
        add.clicked.connect(self.add)
        row.addWidget(add)
        remove = QtWidgets.QPushButton("移除")
        remove.clicked.connect(self.remove)
        row.addWidget(remove)
        layout.addLayout(row)
        if mode == "blackshop":
            query = QtWidgets.QPushButton("查看当前道具与消耗")
            query.clicked.connect(lambda: self.host.start_catalog(self, "blackshop"))
            layout.addWidget(query)
        self.error = QtWidgets.QLabel()
        self.error.setWordWrap(True)
        layout.addWidget(self.error)
        self.setText(text)

    def parse(self, text):
        if self.mode == "blackshop":
            from blackshop_runtime import parse_cart
            return parse_cart(text)
        from exchange_runtime import parse_keep
        return list(parse_keep(text).items())

    def setText(self, text):
        self.original = str(text or "")
        try:
            self.entries = self.parse(self.original)
            self.error.clear()
        except ValueError as error:
            self.entries = []
            self.error.setText(str(error))
        self.fill()

    def text(self):
        return self.original

    def add(self):
        try:
            identity = self.item.value()
            if not identity:
                raise ValueError("请选择道具")
            entries = dict(self.parse(self.original))
            entries[identity] = self.quantity.value()
            value = ",".join("%s:%s" % row for row in entries.items())
            self.parse(value)
            self.setText(value)
        except ValueError as error:
            self.error.setText(str(error))

    def remove(self):
        index = self.table.currentRow()
        if 0 <= index < len(self.entries):
            self.setText(",".join("%s:%s" % row for number, row in enumerate(self.entries) if number != index))

    def fill(self):
        self.table.setRowCount(len(self.entries))
        for index, (identity, count) in enumerate(self.entries):
            offers = self.catalog.get(identity, [])
            costs = "\n".join("%s；消耗%s" % (
                item_amount(identity, row["item_num"]),
                item_amount(row["pay_type"], row["discount"] or row["price"])) for row in offers)
            for column, text in enumerate((GD.item_name(identity), str(count),
                    costs or ("当前未上架" if self.catalog else "待查询当前货架")
                    if self.mode == "blackshop" else "不消耗，作为保留额")):
                self.table.setItem(index, column, QtWidgets.QTableWidgetItem(text))
        self.table.resizeRowsToContents()

    def apply_catalog(self, rows):
        self.catalog = {}
        for row in rows:
            self.catalog.setdefault(row["item_id"], []).append(row)
        self.fill()
        self.error.setText("当前货架：\n" + "\n".join(
            "%s；消耗%s" % (item_amount(row["item_id"], row["item_num"]),
                           item_amount(row["pay_type"], row["discount"] or row["price"])) for row in rows))


class ExchangePlan(QtWidgets.QWidget):
    def __init__(self, value, parent):
        super().__init__(parent)
        self.host = parent
        self.original = ""
        self.entries, self.catalog = [], {}
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.table = QtWidgets.QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(["获得道具", "份数", "每份消耗"])
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.verticalHeader().hide()
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.setMinimumHeight(100)
        layout.addWidget(self.table)
        self.combo = QtWidgets.QComboBox()
        self.combo.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.combo.setMinimumContentsLength(12)
        layout.addWidget(self.combo)
        line = QtWidgets.QHBoxLayout()
        query = QtWidgets.QPushButton("查看当前道具与消耗")
        query.clicked.connect(lambda: self.host.start_catalog(self, "exchange"))
        line.addWidget(query)
        self.quantity = QtWidgets.QSpinBox()
        self.quantity.setRange(1, 50)
        line.addWidget(self.quantity)
        add = QtWidgets.QPushButton("添加")
        add.clicked.connect(self.add)
        line.addWidget(add)
        remove = QtWidgets.QPushButton("移除")
        remove.clicked.connect(self.remove)
        line.addWidget(remove)
        layout.addLayout(line)
        self.error = QtWidgets.QLabel()
        self.error.setWordWrap(True)
        layout.addWidget(self.error)
        self.setText(value)

    def text(self):
        return self.original

    def setText(self, value):
        from exchange_runtime import parse_plan
        self.original = str(value or "")
        try:
            self.entries = parse_plan(self.original)
            self.error.clear()
        except ValueError as error:
            self.entries = []
            self.error.setText(str(error))
        self.fill()

    def serialize(self, entries):
        return ",".join(("%s:%s*%s" % (owner, identity, count) if kind == "shelf"
                         else "evt:%s:%s*%s" % (owner, identity, count))
                        for kind, owner, identity, count in entries)

    def fill(self):
        self.table.setRowCount(len(self.entries))
        for index, (kind, owner, identity, count) in enumerate(self.entries):
            row = self.catalog.get((kind, owner, identity))
            name, cost = self.describe(row) if row else ("待查询当前商品", "待查询当前消耗")
            for column, text in enumerate((name, str(count), cost)):
                self.table.setItem(index, column, QtWidgets.QTableWidgetItem(text))
        self.table.resizeRowsToContents()

    @staticmethod
    def describe(row):
        return ("、".join(item_amount(identity, count) for identity, count in row["awards"]),
                item_amount(row["currency"], row["cost"]))

    def apply_catalog(self, rows):
        self.catalog = rows
        self.combo.clear()
        for key, row in rows.items():
            name, cost = self.describe(row)
            self.combo.addItem("%s；消耗%s" % (name, cost), key)
        self.fill()
        self.error.setText("当前无可用商品" if not rows else "")

    def add(self):
        from exchange_runtime import parse_plan
        key = self.combo.currentData()
        if key is None:
            self.error.setText("请先读取当前账号货架")
            return
        try:
            from exchange_runtime import parse_plan
            existing = parse_plan(self.original)
        except ValueError as error:
            self.error.setText(str(error))
            return
        entries = [row for row in existing if row[:3] != key]
        value = self.serialize(entries + [(*key, self.quantity.value())])
        try:
            parse_plan(value)
            self.setText(value)
        except ValueError as error:
            self.error.setText(str(error))

    def remove(self):
        index = self.table.currentRow()
        if 0 <= index < len(self.entries):
            self.setText(self.serialize([row for number, row in enumerate(self.entries) if number != index]))


class CatalogWorker(QtCore.QThread):
    failed = QtCore.pyqtSignal(str)

    def __init__(self, bot, mode, parent):
        super().__init__(parent)
        self.bot, self.mode = bot, mode
        self.output = None

    def run(self):
        from task_feature import make_r
        from query_runtime import QueryReader
        from blackshop_runtime import stock
        import exchange_runtime as EX
        try:
            if self.mode not in ("blackshop", "exchange", "partners"):
                raise ValueError("不支持的商店查询")
            reader = QueryReader(make_r(self.bot), self.isInterruptionRequested)
            role, client = deepcopy(self.bot.role), self.bot.cli
            if self.mode == "blackshop":
                result = stock(reader.cli.codec, reader.send(13403, {"type": 4}, secs=6))["item_list"]
            elif self.mode == "partners":
                from panel_partner import fetch_partners
                result = fetch_partners(reader, log=lambda _: None, secs=6)
            else:
                shelves = {shop: EX.shelf(reader.cli.codec, reader.send(
                    13403, {"type": shop}, secs=6), shop) for shop in EX.SHOPS}
                events = EX.events(reader.cli.codec, reader.send(16660, {}, secs=6))
                result = EX.candidates(shelves, events, reader.cli.now())
            reader.check()
            if self.bot.role != role or self.bot.cli is not client:
                raise ValueError("当前角色或连接已变化，未应用货架")
            self.output = result
        except Exception as error:
            self.failed.emit(str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__)


class PartnerNumber(QtWidgets.QWidget):
    def __init__(self, value, parent):
        super().__init__(parent)
        self.host = parent
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.combo = ItemNumber(value, {}, zero="自动选择当前伙伴")
        layout.addWidget(self.combo)
        button = QtWidgets.QPushButton("读取当前伙伴")
        button.clicked.connect(lambda: self.host.start_catalog(self, "partners"))
        layout.addWidget(button)
        self.error = QtWidgets.QLabel()
        self.error.setWordWrap(True)
        layout.addWidget(self.error)

    def value(self):
        return self.combo.value()

    def setValue(self, value):
        self.combo.setValue(value)

    def apply_catalog(self, rows):
        selected = self.value()
        self.combo.clear()
        self.combo.addItem("自动选择当前伙伴", 0)
        for row in rows:
            self.combo.addItem("%s · %s星 · %s级 · 战力%s" % (
                row["name"], row["star"], row["lev"], format(row["power"], ",")), row["partner_id"])
        self.combo.setValue(selected)
        self.error.clear()


class OrderNames(QtWidgets.QWidget):
    def __init__(self, value, parent):
        super().__init__(parent)
        with Path(__file__).with_name("dispatch_cfg.json").open(encoding="utf-8") as stream:
            self.orders = json.load(stream)["orders"]
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.summary = QtWidgets.QPlainTextEdit()
        self.summary.setReadOnly(True)
        self.summary.setMaximumHeight(75)
        layout.addWidget(self.summary)
        button = QtWidgets.QPushButton("选择订单")
        button.clicked.connect(self.choose)
        layout.addWidget(button)
        self.setText(value)

    def identities(self):
        if not self.original.strip():
            return []
        tokens = self.original.replace("，", ",").split(",")
        if any(not re.fullmatch(r"\s*[0-9]+\s*", token) for token in tokens):
            raise ValueError("旧订单清单格式有误，未丢弃或改选")
        return list(dict.fromkeys(int(token) for token in tokens))

    def setText(self, value):
        self.original = str(value or "")
        try:
            self.summary.setPlainText("\n".join(
                self.orders.get(str(identity), {}).get("name", "未收录订单（编号%s）" % identity)
                for identity in self.identities()) or "未指定订单")
        except ValueError as error:
            self.summary.setPlainText(str(error))

    def text(self):
        return self.original

    def choose(self):
        try:
            selected = set(self.identities())
        except ValueError as error:
            self.summary.setPlainText(str(error))
            return
        dialog = QtWidgets.QDialog(self)
        dialog.setWindowTitle("选择派遣订单")
        dialog.resize(720, 520)
        layout = QtWidgets.QVBoxLayout(dialog)
        search = QtWidgets.QLineEdit()
        search.setPlaceholderText("搜索订单名称或奖励")
        layout.addWidget(search)
        choices = QtWidgets.QListWidget()
        for key, row in self.orders.items():
            name = row["name"]
            rewards = "、".join(item_amount(*pair) for pair in row["award"])
            cost = "、".join(item_amount(*pair) for pair in row["expend"])
            item = QtWidgets.QListWidgetItem("%s · 奖励%s · 消耗%s" % (name, rewards, cost))
            item.setData(QtCore.Qt.UserRole, int(key))
            item.setFlags(item.flags() | QtCore.Qt.ItemIsUserCheckable)
            item.setCheckState(QtCore.Qt.Checked if int(key) in selected else QtCore.Qt.Unchecked)
            choices.addItem(item)
        for identity in selected - {int(key) for key in self.orders}:
            item = QtWidgets.QListWidgetItem("未收录订单（编号%s）" % identity)
            item.setData(QtCore.Qt.UserRole, identity)
            item.setFlags(item.flags() | QtCore.Qt.ItemIsUserCheckable)
            item.setCheckState(QtCore.Qt.Checked)
            choices.addItem(item)
        search.textChanged.connect(lambda text: [
            choices.item(index).setHidden(text not in choices.item(index).text())
            for index in range(choices.count())])
        layout.addWidget(choices, 1)
        buttons = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Ok | QtWidgets.QDialogButtonBox.Cancel)
        buttons.accepted.connect(dialog.accept)
        buttons.rejected.connect(dialog.reject)
        layout.addWidget(buttons)
        if dialog.exec_() == QtWidgets.QDialog.Accepted:
            self.setText(",".join(str(choices.item(index).data(QtCore.Qt.UserRole))
                                 for index in range(choices.count())
                                 if choices.item(index).checkState() == QtCore.Qt.Checked))
        dialog.deleteLater()


def special_widget(key, parameter, value, parent=None):
    name = parameter["name"]
    if key == "labyrinth" and name == "shop_buy":
        from exploration_shop_ui import LabyrinthMerchant
        return LabyrinthMerchant(value, parent)
    if (key, name) in (("blackshop", "items"), ("exchange", "keep")):
        return ItemAmounts(value, "blackshop" if key == "blackshop" else "keep", parent)
    if key == "exchange" and name == "items":
        return ExchangePlan(value, parent)
    if key == "usegift" and name in ("sub_bid", "sort_id"):
        return ItemNumber(value, {identity: GD.item_name(identity) for identity in (17210, 17211)}
                          if name == "sub_bid" else {1: "聖潔信物", 2: "戰爭信物"},
                          zero="未选择，不使用礼包")
    if key == "equipmake" and name == "base_id":
        return ItemNumber(value)
    if key == "guildsecret" and name == "boss_id":
        with Path(__file__).with_name("guildsecret_cfg.json").open(encoding="utf-8") as stream:
            bosses = json.load(stream)["bosses"]
        return ItemNumber(value, {int(identity): row["name"] + " · " + row["difficulty"]
                                  for identity, row in bosses.items()}, zero="未选择，不自动挑战领主")
    if key == "dispatch" and name in ("want_ids", "block_ids"):
        return OrderNames(value, parent)
    if key == "starup" and name == "partner_id":
        return PartnerNumber(value, parent)
    return None
