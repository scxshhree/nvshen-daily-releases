#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""任务参数设置对话框 —— 让每个任务的参数可配置。

## 对标参考工具

参考工具（F:\\leixiaoyi）有 4 个设置对话框：
    配置对战方案 / 其他设置 / 因子关设置 / 日常设置

本模块提供等价能力：一个通用对话框，按 `task_config.TASK_PARAMS`
的定义**自动生成**控件（bool→复选框、int→数字框、choice→下拉框）。

## 用法

```python
from config_dialog import TaskConfigDialog
dlg = TaskConfigDialog(parent, task_key="helper", params=all_params)
if dlg.exec_():
    new_params = dlg.result_params()      # {task_key: {...}}
```
"""
from copy import deepcopy
import os
import sys

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from PyQt5 import QtCore, QtWidgets  # noqa: E402

import task_config as TC  # noqa: E402
import frontend_config as FRONT
from workspace_ui import HIDDEN_TASKS, plain


class SettingsDialog(QtWidgets.QDialog):
    def _owner(self):
        owner = self.parent()
        while owner is not None:
            if hasattr(owner, "_operation_active") and hasattr(owner, "bot"):
                return owner
            owner = owner.parent()
        return None

    def exec_(self):
        owner = self._owner()
        if owner is None:
            return super().exec_()
        if owner._closing or owner._operation_active() or owner._other_window_active():
            return QtWidgets.QDialog.Rejected
        self._cancelled = False
        owner._settings_dialog = self
        owner._busy(True)
        try:
            result = super().exec_()
            return QtWidgets.QDialog.Rejected if self._cancelled or owner._closing else result
        finally:
            owner._settings_dialog = None
            owner._busy(False)

    def start_catalog(self, target, mode):
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            return
        owner = self._owner()
        if owner is None or owner.bot is None or getattr(owner, "_settings_dialog", None) is not self:
            target.error.setText("当前账号未连接，请先连接角色再读取")
            return
        worker = FRONT.CatalogWorker(owner.bot, mode, self)
        self._catalog_worker = worker
        self._catalog_target = target
        self._catalog_page = getattr(self, "cur_key", None)
        target.error.setText("正在读取当前账号数据")
        worker.failed.connect(target.error.setText)
        worker.finished.connect(self._catalog_finished)
        try:
            worker.start()
        except Exception as error:
            target.error.setText("货架查询未启动：" + type(error).__name__)
            if not worker.isRunning():
                self._catalog_worker = None
                worker.deleteLater()

    def _catalog_finished(self):
        worker = self.sender()
        if worker is not self._catalog_worker:
            return
        if (not getattr(self, "_cancelled", False) and worker.output is not None
                and getattr(self, "cur_key", None) == self._catalog_page):
            self._catalog_target.apply_catalog(worker.output)
        self._catalog_worker = None
        worker.deleteLater()
        if getattr(self, "_cancelled", False):
            super().reject()

    def start_merchant(self, target, snapshot=None, product=None):
        if getattr(self, "_catalog_worker", None) is not None or getattr(self, "_cancelled", False):
            return
        owner = self._owner()
        if owner is None or owner.bot is None or getattr(owner, "_settings_dialog", None) is not self:
            target.error.setText("请先连接当前角色")
            return
        from exploration_shop_ui import MerchantWorker
        worker = MerchantWorker(owner.bot, self, snapshot, product)
        self._catalog_worker, self._catalog_target = worker, target
        self._catalog_page = getattr(self, "cur_key", None)
        target.error.setText("正在购买并复查结果" if product else "正在读取神秘商店")
        worker.failed.connect(target.error.setText)
        worker.finished.connect(self._catalog_finished)
        try:
            worker.start()
        except Exception as error:
            target.error.setText("商店操作未启动：" + type(error).__name__)
            if not worker.isRunning():
                self._catalog_worker = None
                worker.deleteLater()

    def reject(self):
        self._cancelled = True
        for dialog in self.findChildren(QtWidgets.QDialog):
            if dialog.isVisible():
                dialog.reject()
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            worker.requestInterruption()
            return
        super().reject()

    def closeEvent(self, event):
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            self.reject()
            event.ignore()
            return
        super().closeEvent(event)

    def accept(self):
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            return
        try:
            params = self.result_params()
            if "blackshop" in params:
                from blackshop_runtime import options
                options(params["blackshop"])
            if "exchange" in params:
                from exchange_runtime import parse_plan, parse_keep
                parse_plan(params["exchange"].get("items", ""))
                parse_keep(params["exchange"].get("keep", ""))
        except ValueError as error:
            self.validation_error.setText(str(error))
            return
        super().accept()


class TaskConfigDialog(SettingsDialog):
    """单个任务的参数编辑对话框（按定义自动生成控件）。"""

    def __init__(self, parent=None, task_key="", params=None):
        super().__init__(parent)
        self.task_key = task_key
        self.spec = FRONT.spec_for(task_key)
        self.params = deepcopy(TC.load_params() if params is None else params)
        self.widgets = {}          # name -> (type, widget)
        self.setWindowTitle(self.spec.get("title") or f"{task_key} 设置")
        self.setMinimumWidth(460)
        if task_key in ("blackshop", "exchange", "labyrinth"):
            self.resize(800, 620)
        self.run_requested = False
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(8)

        desc = self.spec.get("desc")
        if desc:
            lb = QtWidgets.QLabel(desc)
            lb.setWordWrap(True)
            lb.setStyleSheet("color:#8b949e;padding:6px;background:#161b22;border:1px solid #30363d;border-radius:4px;"
                             "border:1px solid #ddd;border-radius:3px;")
            v.addWidget(lb)

        cur = TC.get(self.task_key, self.params)
        form = QtWidgets.QFormLayout()
        form.setLabelAlignment(QtCore.Qt.AlignRight)
        form.setRowWrapPolicy(QtWidgets.QFormLayout.WrapLongRows)

        for p in self.spec.get("params", []):
            name = p["name"]
            typ = p["type"]
            val = cur.get(name, p.get("default"))
            lab = p.get("label") or name

            w = FRONT.special_widget(self.task_key, p, val, self)
            if w is not None:
                pass
            elif typ == "bool":
                w = QtWidgets.QCheckBox()
                w.setChecked(bool(val))
            elif typ == "int":
                w = QtWidgets.QSpinBox()
                w.setRange(int(p.get("min", 0)),
                           int(p.get("max", 999999)))
                w.setValue(int(val if val is not None else 0))
            elif typ == "choice":
                w = QtWidgets.QComboBox()
                for ov, ol in p.get("options", []):
                    w.addItem(str(ol), ov)
                # 选中当前值
                idx = 0
                for i in range(w.count()):
                    if w.itemData(i) == val:
                        idx = i
                        break
                w.setCurrentIndex(idx)
            else:  # text
                w = QtWidgets.QLineEdit(str(val if val is not None else ""))
            self.widgets[name] = (typ, w)
            form.addRow(lab + "：", w)
        host = QtWidgets.QWidget()
        host.setLayout(form)
        scroll = QtWidgets.QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QtWidgets.QFrame.NoFrame)
        scroll.setWidget(host)
        v.addWidget(scroll, 1)
        self.validation_error = QtWidgets.QLabel()
        self.validation_error.setWordWrap(True)
        v.addWidget(self.validation_error)

        # ★★ 任务专属的额外按钮（用户要求：派遣的「选订单」和「自动刷新」）
        self._add_special_buttons(v)

        # 按钮
        h = QtWidgets.QHBoxLayout()
        b_def = QtWidgets.QPushButton("恢复默认")
        b_def.clicked.connect(self._reset)
        h.addWidget(b_def)
        h.addStretch(1)
        if self.task_key == "blackshop":
            self.run_button = QtWidgets.QPushButton("保存并执行")
            self.run_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_MediaPlay))
            self.run_button.setEnabled(getattr(self._owner(), "bot", None) is not None)
            self.run_button.clicked.connect(self._save_and_run)
            h.addWidget(self.run_button)
        b_ok = QtWidgets.QPushButton("确定")
        b_ok.setDefault(True)
        b_ok.clicked.connect(self.accept)
        h.addWidget(b_ok)
        b_no = QtWidgets.QPushButton("取消")
        b_no.clicked.connect(self.reject)
        h.addWidget(b_no)
        v.addLayout(h)
        if self.task_key == "blackshop":
            for name in ("auto_refresh", "allow_diamonds", "allow_paid"):
                self.widgets[name][1].toggled.connect(self._blackshop_controls)
            self.widgets["allow_diamonds"][1].setToolTip("仅授权额外清单中的钻石商品；不授权付费刷新")
            self.widgets["allow_paid"][1].setToolTip("免费次数用完后每次20钻；不授权钻石购买商品")
            self.widgets["diamond_budget"][1].setToolTip("商品和付费刷新共用本轮额度；仍受托管设置中的商店每日预算与保留钻石约束")
            self._blackshop_controls()

    def _blackshop_controls(self, *_):
        self.widgets["max_refresh"][1].setEnabled(self._cur("auto_refresh"))
        self.widgets["allow_paid"][1].setEnabled(self._cur("auto_refresh"))
        self.widgets["diamond_budget"][1].setEnabled(
            self._cur("allow_diamonds") or self._cur("allow_paid") and self._cur("auto_refresh"))

    def _save_and_run(self):
        self.accept()
        self.run_requested = self.result() == QtWidgets.QDialog.Accepted

    def _add_special_buttons(self, v):
        """★ 任务专属按钮。

        ★★ 派遣（用户要求）：
            · 「选订单…」—— 弹窗勾选接哪些 / 不接哪些（86 种订单）
            · 「一键开启自动刷新」—— 把 auto_refresh/stop_on_coin 打开
        """
        if self.task_key in ("interstellar", "labyrinth"):
            button = QtWidgets.QPushButton("设为完整探索本轮")
            button.clicked.connect(self._full_exploration)
            v.addWidget(button)
            return
        if self.task_key != "dispatch":
            return
        box = QtWidgets.QGroupBox("★ 派遣订单（接什么 / 不接什么）")
        h = QtWidgets.QHBoxLayout(box)

        b_pick = QtWidgets.QPushButton("选订单…（86 种）")
        b_pick.setToolTip("勾选要接的订单；可切白名单/黑名单模式")
        b_pick.clicked.connect(self._pick_orders)
        h.addWidget(b_pick)

        b_refresh = QtWidgets.QPushButton("★ 一键开启自动刷新")
        b_refresh.setToolTip(
            "自动刷新到出现你要的订单为止；\n"
            "情报不足 或 下次刷新要花钻石 时自动停止")
        b_refresh.clicked.connect(self._enable_auto_refresh)
        h.addWidget(b_refresh)

        b_stop = QtWidgets.QPushButton("停止刷新（还原）")
        b_stop.clicked.connect(self._disable_auto_refresh)
        h.addWidget(b_stop)

        h.addStretch(1)
        self.lb_pick = QtWidgets.QLabel("")
        self.lb_pick.setStyleSheet("color:#58a6ff;")
        h.addWidget(self.lb_pick)
        v.addWidget(box)
        self._update_pick_label()

    def _full_exploration(self):
        if getattr(self, "_catalog_worker", None) is not None:
            return
        values = (dict(do_fight=True, skip_fight=True, floors=3, max_rounds=240,
                       next_floor=True, claim_box=True, claim_order=True, dry_run=False)
                  if self.task_key == "interstellar" else
                  dict(advance=True, max_rooms=3000, open_chests=True, mora_bet=4,
                       answer_try=True, claim_box=True, dry_run=False))
        for name, value in values.items():
            self._set(name, value)

    def _cur(self, name, default=None):
        typ, w = self.widgets.get(name, (None, None))
        if w is None:
            return default
        if typ == "bool":
            return w.isChecked()
        if typ == "int":
            return w.value()
        if typ == "choice":
            return w.currentData()
        return w.text()

    def _set(self, name, val):
        typ, w = self.widgets.get(name, (None, None))
        if w is None:
            return
        if typ == "bool":
            w.setChecked(bool(val))
        elif typ == "int":
            w.setValue(int(val or 0))
        elif typ == "choice":
            for i in range(w.count()):
                if w.itemData(i) == val:
                    w.setCurrentIndex(i)
                    break
        else:
            w.setText(str(val or ""))

    def _update_pick_label(self):
        if not hasattr(self, "lb_pick"):
            return
        mode = self._cur("pick_mode", "all")
        want = [x for x in str(self._cur("want_ids", "") or "").split(",")
                if x.strip()]
        block = [x for x in str(self._cur("block_ids", "") or "").split(",")
                 if x.strip()]
        m = {"all": "全都接", "white": "白名单", "black": "黑名单"}.get(
            mode, mode)
        self.lb_pick.setText(
            f"{m}：要接 {len(want)} 个 / 不接 {len(block)} 个")

    def _pick_orders(self):
        """弹「选订单」对话框。"""
        try:
            from dispatch_pick_dialog import DispatchPickDialog
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "打不开", str(e))
            return
        want = [x for x in str(self._cur("want_ids", "") or "").split(",")
                if x.strip()]
        block = [x for x in str(self._cur("block_ids", "") or "").split(",")
                 if x.strip()]
        dlg = DispatchPickDialog(self, want=want, block=block,
                                 mode=self._cur("pick_mode", "all"))
        if dlg.exec_() != QtWidgets.QDialog.Accepted:
            return
        mode, w, b, q = dlg.result_spec()
        self._set("pick_mode", mode)
        self._set("want_ids", ",".join(str(x) for x in w))
        self._set("block_ids", ",".join(str(x) for x in b))
        if q:
            self._set("quality_min", q)
        self._update_pick_label()
        QtWidgets.QMessageBox.information(
            self, "已应用",
            f"模式：{ {'all':'全都接','white':'只接勾选的','black':'勾选的不接'}.get(mode, mode) }\n"
            f"要接 {len(w)} 个 / 不接 {len(b)} 个\n"
            f"最低品质：{q}")

    def _enable_auto_refresh(self):
        self._set("auto_refresh", True)
        self._set("stop_on_coin", True)
        self._set("refresh_first", False)
        if int(self._cur("refresh_max", 2) or 0) < 8:
            self._set("refresh_max", 8)
        QtWidgets.QMessageBox.information(
            self, "自动刷新已开启",
            "★ 自动刷新逻辑：\n\n"
            "  刷到出现「你要的订单」为止\n\n"
            "★ 两个停止条件（任一命中就停）：\n"
            "  ① 派遣情报 < 2000（不够再派一单）\n"
            "  ② 下次刷新要花钻石（免费次数用完）\n\n"
            "（「要花钻石就停」已一并勾上，建议保持）")

    def _disable_auto_refresh(self):
        self._set("auto_refresh", False)
        self._set("refresh_first", False)
        QtWidgets.QMessageBox.information(self, "已停止", "自动刷新已关闭。")

    def _reset(self):
        d = TC.defaults(self.task_key)
        for name, (typ, w) in self.widgets.items():
            val = d.get(name)
            if typ == "bool":
                w.setChecked(bool(val))
            elif typ == "int":
                w.setValue(int(val or 0))
            elif typ == "choice":
                for i in range(w.count()):
                    if w.itemData(i) == val:
                        w.setCurrentIndex(i)
                        break
            else:
                w.setText(str(val or ""))

    def values(self):
        """返回本任务的参数字典。"""
        out = dict(self.params.get(self.task_key) or {})
        for name, (typ, w) in self.widgets.items():
            if typ == "bool":
                out[name] = w.isChecked()
            elif typ == "int":
                out[name] = w.value()
            elif typ == "choice":
                out[name] = w.currentData()
            else:
                out[name] = w.text()
        return out

    def result_params(self):
        """返回完整参数字典（保留其它任务已存的值）。"""
        full = dict(self.params)
        full[self.task_key] = self.values()
        return full


class AllConfigDialog(SettingsDialog):
    """全部任务的设置（左侧任务列表，右侧参数）。"""

    def __init__(self, parent=None, params=None):
        super().__init__(parent)
        self.params = deepcopy(TC.load_params() if params is None else params)
        self.setWindowTitle("日常设置")
        self.resize(760, 560)
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        h = QtWidgets.QHBoxLayout()
        v.addLayout(h, 1)

        # 左侧：任务列表
        self.lst = QtWidgets.QListWidget()
        self.lst.setFixedWidth(190)
        for k in TC.TASK_PARAMS:
            if k in HIDDEN_TASKS:
                continue
            spec = FRONT.spec_for(k)
            it = QtWidgets.QListWidgetItem(plain(spec.get("title") or k))
            it.setData(QtCore.Qt.UserRole, k)
            self.lst.addItem(it)
        self.lst.currentRowChanged.connect(self._on_sel)
        h.addWidget(self.lst)

        # 右侧：参数区
        right = QtWidgets.QVBoxLayout()
        h.addLayout(right, 1)
        self.lb_desc = QtWidgets.QLabel("")
        self.lb_desc.setWordWrap(True)
        self.lb_desc.setStyleSheet("color:#8b949e;padding:6px;background:#161b22;border:1px solid #30363d;border-radius:4px;"
                                   "border:1px solid #ddd;border-radius:3px;")
        right.addWidget(self.lb_desc)

        self.form_host = QtWidgets.QWidget()
        self.form = QtWidgets.QFormLayout(self.form_host)
        self.form.setLabelAlignment(QtCore.Qt.AlignRight)
        self.form.setRowWrapPolicy(QtWidgets.QFormLayout.WrapLongRows)
        scroll = QtWidgets.QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QtWidgets.QFrame.NoFrame)
        scroll.setWidget(self.form_host)
        right.addWidget(scroll, 1)

        self.widgets = {}
        self.cur_key = None
        self.validation_error = QtWidgets.QLabel()
        self.validation_error.setWordWrap(True)
        v.addWidget(self.validation_error)

        bottom = QtWidgets.QHBoxLayout()
        b_def = QtWidgets.QPushButton("全部恢复默认")
        b_def.clicked.connect(self._reset_all)
        bottom.addWidget(b_def)
        bottom.addStretch(1)
        b_ok = QtWidgets.QPushButton("确定")
        b_ok.setDefault(True)
        b_ok.clicked.connect(self.accept)
        bottom.addWidget(b_ok)
        b_no = QtWidgets.QPushButton("取消")
        b_no.clicked.connect(self.reject)
        bottom.addWidget(b_no)
        v.addLayout(bottom)

        if self.lst.count():
            self.lst.setCurrentRow(0)
        from workspace_ui import polish_tree
        polish_tree(self)

    # ---------- 切换任务 ----------
    def _commit(self):
        """把当前控件值写回 self.params。"""
        if not self.cur_key:
            return
        vals = {}
        for name, (typ, w) in self.widgets.items():
            if typ == "bool":
                vals[name] = w.isChecked()
            elif typ == "int":
                vals[name] = w.value()
            elif typ == "choice":
                vals[name] = w.currentData()
            else:
                vals[name] = w.text()
        self.params.setdefault(self.cur_key, {}).update(vals)

    def _clear_form(self):
        while self.form.count():
            item = self.form.takeAt(0)
            w = item.widget()
            if w:
                w.deleteLater()

    def _on_sel(self, row):
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            self.lst.blockSignals(True)
            for index in range(self.lst.count()):
                if self.lst.item(index).data(QtCore.Qt.UserRole) == self.cur_key:
                    self.lst.setCurrentRow(index)
                    break
            self.lst.blockSignals(False)
            return
        try:
            self._commit()
        except ValueError as error:
            self.validation_error.setText(str(error))
            self.lst.blockSignals(True)
            for index in range(self.lst.count()):
                if self.lst.item(index).data(QtCore.Qt.UserRole) == self.cur_key:
                    self.lst.setCurrentRow(index)
                    break
            self.lst.blockSignals(False)
            return
        it = self.lst.item(row)
        if not it:
            return
        key = it.data(QtCore.Qt.UserRole)
        self.cur_key = key
        spec = FRONT.spec_for(key)
        self.lb_desc.setText(spec.get("desc") or "")
        self._clear_form()
        self.widgets = {}
        cur = TC.get(key, self.params)
        for p in spec.get("params", []):
            name, typ = p["name"], p["type"]
            val = cur.get(name, p.get("default"))
            lab = p.get("label") or name
            w = FRONT.special_widget(key, p, val, self)
            if w is not None:
                pass
            elif typ == "bool":
                w = QtWidgets.QCheckBox()
                w.setChecked(bool(val))
            elif typ == "int":
                w = QtWidgets.QSpinBox()
                w.setRange(int(p.get("min", 0)), int(p.get("max", 999999)))
                w.setValue(int(val if val is not None else 0))
            elif typ == "choice":
                w = QtWidgets.QComboBox()
                for ov, ol in p.get("options", []):
                    w.addItem(str(ol), ov)
                for i in range(w.count()):
                    if w.itemData(i) == val:
                        w.setCurrentIndex(i)
                        break
            else:
                w = QtWidgets.QLineEdit(str(val if val is not None else ""))
            self.widgets[name] = (typ, w)
            self.form.addRow(lab + "：", w)

    def _reset_all(self):
        worker = getattr(self, "_catalog_worker", None)
        if worker is not None:
            return
        self.params = TC.all_defaults()
        self.cur_key = None
        self._on_sel(self.lst.currentRow())

    def result_params(self):
        self._commit()
        return self.params


if __name__ == "__main__":
    import sys
    app = QtWidgets.QApplication(sys.argv)
    d = AllConfigDialog()
    d.show()
    sys.exit(app.exec_())
