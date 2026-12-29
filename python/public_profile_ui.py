"""Public player profile and exact partner attributes in a modal native window."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets

from config_dialog import SettingsDialog
import public_profile as P


class ProfileWorker(QtCore.QThread):
    def __init__(self, dialog, action, argument):
        super().__init__(dialog)
        self.bot, self.client, self.socket = dialog.bot, dialog.client, dialog.socket
        self.role = deepcopy(dialog.role)
        self.action, self.argument = action, deepcopy(argument)
        self.output, self.error = None, ""
        self.cancelled = False

    def stopped(self):
        return (self.cancelled or self.isInterruptionRequested() or self.bot.cli is not self.client
                or self.client.sock is not self.socket or self.bot.role != self.role)

    def run(self):
        from task_feature import make_r
        try:
            session = P.PublicProfileSession(make_r(self.bot), self.stopped)
            if self.action == "nickname":
                self.output = session.search_nickname(*self.argument)
            elif self.action == "profile":
                self.output = session.profile(*self.argument)
            elif self.action == "partner":
                self.output = session.partner(*self.argument)
            else:
                raise ValueError("未知公开查询操作")
            if self.stopped():
                self.output = None
        except (ValueError, RuntimeError) as error:
            self.error = str(error)
        except Exception:
            self.error = "公开资料读取失败"


def table(headers):
    widget = QtWidgets.QTableWidget(0, len(headers))
    widget.setHorizontalHeaderLabels(headers)
    widget.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
    widget.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
    widget.verticalHeader().hide()
    widget.horizontalHeader().setSectionResizeMode(QtWidgets.QHeaderView.Stretch)
    return widget


def fill(widget, rows):
    widget.setRowCount(len(rows))
    for row, values in enumerate(rows):
        for column, value in enumerate(values):
            item = QtWidgets.QTableWidgetItem(str(value))
            item.setToolTip(str(value))
            widget.setItem(row, column, item)


class PublicProfileDialog(SettingsDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.bot, self.client = parent.bot, parent.bot.cli
        self.socket, self.role = self.client.sock, deepcopy(parent.bot.role)
        self.native = P.rules()
        self._catalog_worker, self._cancelled = None, False
        self._resume_query = None
        self._last_query = None
        self._resume_count = 0
        self.profile, self.candidates = None, []
        self.setWindowTitle("玩家公开资料")
        self.setMinimumSize(520, 560)
        self.resize(880, 680)
        root = QtWidgets.QVBoxLayout(self)
        search = QtWidgets.QHBoxLayout()
        search.addWidget(QtWidgets.QLabel("区服"))
        self.server = QtWidgets.QComboBox()
        self.server.setEditable(True)
        self.server.setMinimumContentsLength(12)
        self.server.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.servers = deepcopy(getattr(getattr(parent, "login_obj", None), "servers", {}) or {})
        own_server = self.role["srv_id"]
        self.servers.setdefault(own_server, {"srv_name": self.role.get("srv_name") or own_server})
        for ident, row in self.servers.items():
            self.server.addItem(str(row.get("srv_name") or row.get("name") or ident) + " [" + ident + "]", ident)
        self.server.setCurrentIndex(self.server.findData(own_server))
        search.addWidget(self.server, 2)
        search.addWidget(QtWidgets.QLabel("玩家ID"))
        self.rid = QtWidgets.QLineEdit(str(self.role["rid"]))
        self.rid.setMaximumWidth(150)
        self.rid.setMaxLength(10)
        self.rid.returnPressed.connect(self.search)
        search.addWidget(self.rid, 1)
        self.search_button = QtWidgets.QPushButton("查询")
        self.search_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogContentsView))
        self.search_button.clicked.connect(self.search)
        search.addWidget(self.search_button)
        root.addLayout(search)
        nickname_line = QtWidgets.QHBoxLayout()
        nickname_line.addWidget(QtWidgets.QLabel("昵称"))
        self.nickname = QtWidgets.QLineEdit()
        self.nickname.setMaxLength(64)
        self.nickname.setPlaceholderText("昵称或昵称片段")
        self.nickname.returnPressed.connect(self.search_nickname)
        nickname_line.addWidget(self.nickname, 1)
        self.fuzzy = QtWidgets.QCheckBox("模糊")
        self.fuzzy.setChecked(True)
        self.fuzzy.setToolTip("匹配昵称片段，兼容全半角及装饰符号")
        nickname_line.addWidget(self.fuzzy)
        self.only_server = QtWidgets.QCheckBox("仅所选区服")
        nickname_line.addWidget(self.only_server)
        self.nickname_button = QtWidgets.QPushButton("找人")
        self.nickname_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogContentsView))
        self.nickname_button.clicked.connect(self.search_nickname)
        nickname_line.addWidget(self.nickname_button)
        root.addLayout(nickname_line)
        self.candidate_table = table(["昵称", "区服", "玩家ID", "等级", "战力", "来源"])
        self.candidate_table.horizontalHeader().setMinimumSectionSize(66)
        self.candidate_table.setMaximumHeight(150)
        self.candidate_table.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.candidate_table.itemSelectionChanged.connect(self.select_candidate)
        self.candidate_table.itemDoubleClicked.connect(lambda *_: self.open_candidate())
        self.candidate_table.hide()
        root.addWidget(self.candidate_table)
        self.open_candidate_button = QtWidgets.QPushButton("查看所选玩家")
        self.open_candidate_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_ArrowForward))
        self.open_candidate_button.clicked.connect(self.open_candidate)
        self.open_candidate_button.hide()
        root.addWidget(self.open_candidate_button)
        self.summary = QtWidgets.QLabel("")
        self.summary.setWordWrap(True)
        root.addWidget(self.summary)
        self.partners = QtWidgets.QComboBox()
        self.partners.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.partners.currentIndexChanged.connect(self.select_partner)
        root.addWidget(self.partners)
        self.tabs = QtWidgets.QTabWidget()
        self.attributes = table(["属性", "数值", "原始值"])
        self.tabs.addTab(self.attributes, "详细属性")
        equipment_page = QtWidgets.QWidget()
        equipment_layout = QtWidgets.QVBoxLayout(equipment_page)
        self.equipment = table(["类别", "位置", "名称", "编号"])
        equipment_layout.addWidget(self.equipment)
        self.star_status = QtWidgets.QLabel("")
        self.star_status.setWordWrap(True)
        equipment_layout.addWidget(self.star_status)
        self.tabs.addTab(equipment_page, "装备与星神")
        totem_page = QtWidgets.QWidget()
        totem_layout = QtWidgets.QVBoxLayout(totem_page)
        self.totem_status = QtWidgets.QLabel("")
        self.totem_status.setWordWrap(True)
        totem_layout.addWidget(self.totem_status)
        self.totems = table(["图腾", "星级", "部署位置"])
        totem_layout.addWidget(self.totems)
        self.tabs.addTab(totem_page, "图腾")
        root.addWidget(self.tabs, 1)
        self.status = QtWidgets.QLabel("待查询")
        self.status.setWordWrap(True)
        root.addWidget(self.status)
        buttons = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Close)
        buttons.button(QtWidgets.QDialogButtonBox.Close).setText("关闭")
        buttons.rejected.connect(self.reject)
        root.addWidget(buttons)
        self.rid.textEdited.connect(self.invalidate)
        self.server.currentTextChanged.connect(self.invalidate)
        self.nickname.textEdited.connect(self.clear_candidates)
        self.only_server.toggled.connect(self.clear_candidates)
        self.fuzzy.toggled.connect(self.clear_candidates)
        self.controls()

    def live(self):
        owner = self._owner()
        return (not self._cancelled and owner is not None and not owner._closing
                and owner.bot is self.bot and self.bot.cli is self.client
                and self.client.sock is self.socket and self.bot.role == self.role)

    def controls(self):
        busy = self._catalog_worker is not None or self._recovering()
        available = self.live() or self.recovery_ready()
        for control in (self.server, self.rid, self.search_button, self.partners,
                        self.nickname, self.nickname_button, self.only_server, self.fuzzy, self.candidate_table):
            control.setEnabled(not busy and available)
        self.open_candidate_button.setEnabled(not busy and available
            and 0 <= self.candidate_table.currentRow() < len(self.candidates))

    def _recovering(self):
        return getattr(getattr(self._owner(), "_recovery", None), "worker", None) is not None

    def recovery_ready(self):
        owner = self._owner()
        return (not self._cancelled and self._catalog_worker is None and owner is not None
                and not owner._closing and owner.bot is self.bot and self.bot.cli is self.client
                and all(self.bot.role.get(key) == self.role.get(key) for key in ("rid", "srv_id")))

    def attach_bot(self, bot):
        from connection_recovery import role_key
        if (self._cancelled or self._catalog_worker is not None
                or role_key(bot.role) != role_key(self.role)):
            return False
        self.bot, self.client = bot, bot.cli
        self.socket, self.role = self.client.sock, deepcopy(bot.role)
        # Detail snapshots belong to the old connection, not the new session.
        pending = self._resume_query or self._last_query
        self.profile = None
        self.partners.blockSignals(True)
        self.partners.clear()
        self.partners.blockSignals(False)
        self.clear_candidates()
        self.summary.clear()
        self.star_status.clear()
        self.totem_status.clear()
        for widget in (self.attributes, self.equipment, self.totems):
            widget.setRowCount(0)
        self._resume_query = pending
        self.status.setText("已恢复连接，正在重新读取公开资料")
        return True

    def connection_checked(self):
        from saved_role_account import session_is_live
        self.controls()
        if not self.live() or self._recovering():
            return
        if not session_is_live(self.bot):
            self.status.setText(self._owner().lb_connection.text())
            return
        pending, self._resume_query = self._resume_query, None
        if pending is not None:
            action, argument = pending
            if action == "partner":
                action, argument = "profile", (argument[0]["rid"], argument[0]["server"])
            QtCore.QTimer.singleShot(0, lambda: self.start(action, argument, resumed=True))

    def connection_checking(self, reconnect):
        self.controls()
        if reconnect:
            self.status.setText("正在恢复原角色连接")

    def clear_candidates(self, *_):
        if self._catalog_worker is not None:
            return
        self.candidates = []
        self.candidate_table.setRowCount(0)
        self.candidate_table.hide()
        self.open_candidate_button.hide()
        self.controls()

    def invalidate(self, *_):
        if self._catalog_worker is not None:
            return
        self.profile = None
        self.clear_candidates()
        self.partners.clear()
        self.summary.clear()
        self.totem_status.clear()
        self.star_status.clear()
        for widget in (self.attributes, self.equipment, self.totems):
            widget.setRowCount(0)
        self.status.setText("待查询")

    def search_nickname(self):
        if self._catalog_worker is not None or not (self.live() or self.recovery_ready()):
            return
        try:
            name = self.nickname.text().strip()
            if not name:
                raise ValueError("请输入玩家昵称")
            server = P.resolve_server(self.server.currentText(), self.servers) if self.only_server.isChecked() else None
            self.invalidate()
            self.start("nickname", (name, server, self.fuzzy.isChecked()))
        except ValueError as error:
            self.status.setText(str(error))

    def select_candidate(self):
        self.controls()

    def open_candidate(self):
        if self._catalog_worker is not None or not (self.live() or self.recovery_ready()):
            return
        index = self.candidate_table.currentRow()
        if not 0 <= index < len(self.candidates):
            return
        row = deepcopy(self.candidates[index])
        server_index = self.server.findData(row["srv_id"])
        if server_index >= 0:
            self.server.setCurrentIndex(server_index)
        else:
            self.server.setEditText(row["srv_id"])
        self.rid.setText(str(row["rid"]))
        self.search()

    def show_candidates(self, result):
        self.candidates = deepcopy(result["candidates"])
        rows = [(row["name"], (self.servers.get(row["srv_id"], {}).get("srv_name")
                              or self.servers.get(row["srv_id"], {}).get("name") or row["srv_id"]),
                 row["rid"], row["lev"], f"{row['power']:,}", "、".join(row["sources"]))
                for row in self.candidates]
        fill(self.candidate_table, rows)
        self.candidate_table.clearSelection()
        self.candidate_table.setCurrentCell(-1, -1)
        self.candidate_table.setVisible(bool(rows))
        self.open_candidate_button.setVisible(bool(rows))
        unavailable = "、".join(row["name"] for row in result["sources"] if not row["ok"])
        self.status.setText((f"匹配 {len(rows)} 人" if rows else "当前可查询名单未找到匹配玩家")
                            + (f"；另有{result['filteredOut']}人被区服筛选排除" if result.get("filteredOut") else "")
                            + ("；未读取到：" + unavailable if unavailable else ""))
        self.status.setToolTip("、".join(row["name"] for row in result["sources"] if row["ok"]))

    def search(self):
        if self._catalog_worker is not None or not (self.live() or self.recovery_ready()):
            return
        try:
            if not self.rid.text().strip().isascii() or not self.rid.text().strip().isdecimal():
                raise ValueError("玩家ID必须为有效正整数")
            rid = int(self.rid.text().strip())
            server = P.resolve_server(self.server.currentText(), self.servers)
            P.target(rid, server)
            self.invalidate()
            self.start("profile", (rid, server))
        except ValueError as error:
            self.status.setText(str(error))

    def select_partner(self, *_):
        if self.profile is not None and self.partners.currentData() is not None:
            self.attributes.setRowCount(0)
            self.equipment.setRowCount(0)
            self.star_status.clear()
            self.start("partner", (self.profile, self.partners.currentData()))

    def start(self, action, argument, resumed=False):
        owner = self._owner()
        if (self._catalog_worker is not None or self._recovering()
                or not (self.live() or self.recovery_ready())
                or getattr(owner, "_settings_dialog", None) is not self):
            return
        if not resumed:
            self._resume_count = 0
        self._last_query = (action, deepcopy(argument))
        from saved_role_account import session_is_live
        if not session_is_live(self.bot) and getattr(owner, "_recovery", None) is not None:
            self._resume_query = self._last_query
            if owner.chk_reconnect.isChecked():
                self.status.setText("连接已断开，等待重连后重新读取公开资料")
                QtCore.QTimer.singleShot(0, owner._recovery.tick)
            else:
                self.status.setText("连接已断开，自动重连已关闭")
            return
        worker = ProfileWorker(self, action, argument)
        self._catalog_worker = worker
        worker.finished.connect(self.finished_operation)
        self.status.setText("正在读取公开资料")
        self.controls()
        worker.start()

    def show_detail(self, detail):
        from panel_bag import load_item_names, item_name
        import stargod_equipment as E
        hero, names = detail["hero"], load_item_names()
        fill(self.attributes, detail["attributes"])
        rows = []
        for category, field, position in (
                ("装备", "eqms", "type"), ("神器", "artifacts", "artifact_pos"),
                ("神圣装备", "holy_eqm", "id")):
            for item in hero[field]:
                rows.append((category, item[position], item_name(item["base_id"], names), item["base_id"]))
        stars = detail["stars"]
        if stars:
            book = E.rules()["fish"]
            for category, field in (("星神", "fishing_list"), ("链接星神", "fishing_ext_list")):
                for item in stars[field]:
                    rows.append((category, item["slot_id"],
                                 book.get(str(item["fish_id"]), {}).get("name", "未知星神")
                                 + f" {item['star']}星", item["fish_id"]))
        fill(self.equipment, rows)
        self.star_status.setText(detail["starError"])
        self.status.setText(f"已读取伙伴详情 · 战力 {hero['power']:,}")

    def show_profile(self, result):
        self.profile = deepcopy(result)
        raw = result["profile"]
        vip = str(raw["vip_lev"]) if raw["is_show_vip"] else "未公开"
        self.summary.setText(f"{raw['name']} · 等级 {raw['lev']} · 战力 {raw['power']:,}"
                             f" · 公会 {raw['gname'] or '无'} · VIP {vip}")
        self.partners.blockSignals(True)
        self.partners.clear()
        for item in result["partners"]:
            self.partners.addItem(f"{item['name']} · {item['star']}星 · 等级{item['lev']}",
                                  item["partner_id"])
        self.partners.blockSignals(False)
        self.totem_status.setText(result["totemStatus"])
        totems = result["totems"]
        rows = []
        if totems is not None:
            self.totem_status.setText(f"当前角色图腾 · {totems['level']}阶")
            positions = {item["army_id"]: item["pos"] for item in totems["army_deployment_list"]}
            for item in totems["army_list"]:
                rows.append((self.native["totems"].get(str(item["army_id"]), {}).get(
                    "name", "未知图腾"), item["star"], positions.get(item["army_id"], "未部署")))
        fill(self.totems, rows)
        if result["detail"] is not None:
            self.show_detail(result["detail"])
        else:
            self.status.setText("此玩家未公开展示伙伴")

    def finished_operation(self):
        worker = self.sender()
        if worker is not self._catalog_worker:
            return
        self._catalog_worker = None
        current = (not self._cancelled and self._owner() is not None
                   and self._owner().bot is self.bot and self.bot.cli is worker.client
                   and self.bot.role == worker.role)
        if current and not worker.cancelled and not worker.isInterruptionRequested():
            if worker.output is not None and self.live():
                if worker.action == "nickname":
                    self.show_candidates(worker.output)
                elif worker.action == "profile":
                    self.show_profile(worker.output)
                else:
                    self.show_detail(worker.output)
            else:
                self.attributes.setRowCount(0)
                self.equipment.setRowCount(0)
                from saved_role_account import session_is_live
                dead = not session_is_live(self.bot)
                owner = self._owner()
                can_resume = (dead and self._resume_count < 1
                              and getattr(owner, "_recovery", None) is not None
                              and owner.chk_reconnect.isChecked())
                if can_resume:
                    self._resume_count += 1
                    self._resume_query = (worker.action, deepcopy(worker.argument))
                    self.status.setText("连接已断开，等待重连后重新读取公开资料")
                    QtCore.QTimer.singleShot(0, owner._recovery.tick)
                else:
                    self.status.setText(worker.error or "未读取到公开资料")
        worker.deleteLater()
        self.controls()
        if self._cancelled:
            super().reject()

    def reject(self):
        self._resume_query = None
        worker = self._catalog_worker
        if worker is not None:
            worker.cancelled = True
        recovery = getattr(self._owner(), "_recovery", None)
        if recovery is not None and recovery.worker is not None:
            recovery.stop()
        super().reject()

    def result_params(self):
        return {}
