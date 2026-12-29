#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 约会专用二级界面（对标雷小伊的「日常设置」二级对话框）。

## 用户要求

> 记得和前端UI联动一下，别写了之后没法调用，
> 这点又可以去抄袭雷小伊了，学学人家的二级界面，自定义参数配置什么的

## 设计

通用对话框 (`config_dialog.AllConfigDialog`) 已能编辑所有参数，
但约会这种**有专属语义**的任务值得一个专用面板：

```
┌─ 酒吧约会 ──────────────────────────────────────────┐
│ 说明：partner_bid 必须是 open_love=1 的伙伴…         │
│                                                      │
│ 约会伙伴  [潮汐刺客 ★新手可得（实测有效） ▾]         │
│ 剧情      [103（200 钻，2 个钻石节点）    ▾]         │
│ 次数      [5  ▲▼]                                    │
│ ☐ 使用「跳过」按钮（会少拿钻石）                     │
│ ☐ 只查看不领取                                       │
│                                                      │
│ ┌─ 路径预览 ────────────────────────────────────┐   │
│ │ plot 103：37 步，钻石节点 p21 / p40           │   │
│ │ 理论收益 200 钻/次 × 5 次 = 1000 钻/天        │   │
│ └───────────────────────────────────────────────┘   │
│                          [恢复默认] [确定] [取消]    │
└──────────────────────────────────────────────────────┘
```

用法：
    from date_dialog import DateDialog
    dlg = DateDialog(parent, params)
    if dlg.exec_():
        params = dlg.result_params()
"""
import os
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

import task_config as TC  # noqa: E402


class DateDialog(QtWidgets.QDialog):
    """酒吧约会设置 —— ★ 档位多选（默认勾两个 200 档）。

    对标雷小伊的二级界面：表格 + 复选框 + 每行独立参数。
    """

    def __init__(self, parent=None, params=None):
        super().__init__(parent)
        self.params = params or TC.load_params()
        self.setWindowTitle("酒吧约会设置")
        self.setMinimumWidth(720)
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(10)

        # ---- 说明 ----
        lb = QtWidgets.QLabel(
            "★ 机制（已实测确认 + 用户实测佐证）：\n"
            "  · partner_bid 必须是 open_love=1 的伙伴（潮汐刺客 10512 实测有效）\n"
            "  · 只对**有奖励的节点**发 11024（客户端就是这么做的）\n"
            "  · 走哪条分支由我们发的 progress 决定（非随机）\n"
            "  · 节点**可以重复领**（用户实测 5 次 = 700~800 钻）\n"
            "  · 每次走 200 档 ⇒ 1000 钻/天；走 100 档 ⇒ 500 钻/天\n"
            "每行 = 一个档位；勾选多行会**依次执行**。")
        lb.setWordWrap(True)
        lb.setStyleSheet("color:#9ecbff;padding:8px;background:#0d1f33;border:1px solid #1f6feb;border-radius:4px;"
                         "border:1px solid #b8d0f0;border-radius:4px;")
        v.addWidget(lb)

        cur = TC.get("date", self.params)

        # ---- 伙伴 ----
        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("约会伙伴："))
        self.cb_partner = QtWidgets.QComboBox()
        for ov, ol in (TC.TASK_PARAMS.get("date", {}).get("params") or [{}])[0] \
                .get("options", []):
            self.cb_partner.addItem(str(ol), ov)
        # 若上面没取到（结构变了），用兜底
        if self.cb_partner.count() == 0:
            for ov, ol in [(10512, "潮汐刺客 ★新手可得（实测有效）"),
                           (10503, "正義主教"), (10507, "律令審判")]:
                self.cb_partner.addItem(str(ol), ov)
        self._sel(self.cb_partner, cur.get("partner", 10512))
        h.addWidget(self.cb_partner, 1)
        v.addLayout(h)

        # ---- ★ 档位多选表 ----
        gp = QtWidgets.QGroupBox("档位选择（多选，依次执行）")
        gv = QtWidgets.QVBoxLayout(gp)
        self.tb = QtWidgets.QTableWidget(0, 5)
        self.tb.setHorizontalHeaderLabels(
            ["启用", "档位", "单次", "次数", "关键分支"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 46)
        self.tb.setColumnWidth(1, 190)
        self.tb.setColumnWidth(2, 60)
        self.tb.setColumnWidth(3, 66)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb.itemChanged.connect(self._on_item_changed)
        gv.addWidget(self.tb)

        # 快捷按钮
        hb = QtWidgets.QHBoxLayout()
        b1 = QtWidgets.QPushButton("只选 200 档")
        b1.clicked.connect(lambda: self._preset("200"))
        hb.addWidget(b1)
        b2 = QtWidgets.QPushButton("只选 100 档")
        b2.clicked.connect(lambda: self._preset("100"))
        hb.addWidget(b2)
        b3 = QtWidgets.QPushButton("全选")
        b3.clicked.connect(lambda: self._preset("all"))
        hb.addWidget(b3)
        b4 = QtWidgets.QPushButton("全不选")
        b4.clicked.connect(lambda: self._preset("none"))
        hb.addWidget(b4)
        hb.addStretch(1)
        gv.addLayout(hb)
        v.addWidget(gp)

        # ---- 选项 ----
        h2 = QtWidgets.QHBoxLayout()
        self.ck_skip = QtWidgets.QCheckBox("使用「跳过」按钮（会少拿钻石）")
        self.ck_skip.setChecked(bool(cur.get("skip", False)))
        h2.addWidget(self.ck_skip)
        self.ck_dry = QtWidgets.QCheckBox("只查看不领取")
        self.ck_dry.setChecked(bool(cur.get("dry_run", False)))
        h2.addWidget(self.ck_dry)
        h2.addStretch(1)
        v.addLayout(h2)

        # ---- 汇总 ----
        self.lb_sum = QtWidgets.QLabel()
        self.lb_sum.setStyleSheet(
            "font-family:Consolas,monospace;color:#205020;padding:8px;"
            "background:#0d2818;border:1px solid #3fb950;border-radius:4px;")
        self.lb_sum.setWordWrap(True)
        v.addWidget(self.lb_sum)

        # ---- 按钮 ----
        h3 = QtWidgets.QHBoxLayout()
        b_def = QtWidgets.QPushButton("恢复默认")
        b_def.clicked.connect(self._reset)
        h3.addWidget(b_def)
        h3.addStretch(1)
        b_ok = QtWidgets.QPushButton("确定")
        b_ok.setDefault(True)
        b_ok.clicked.connect(self.accept)
        h3.addWidget(b_ok)
        b_no = QtWidgets.QPushButton("取消")
        b_no.clicked.connect(self.reject)
        h3.addWidget(b_no)
        v.addLayout(h3)

        self._load_tiers(cur)

    # ---------- 档位表 ----------
    def _load_tiers(self, cur):
        """把档位表填进表格。cur["tiers"] 可带用户上次的次数。"""
        try:
            import date_tiers as DT
            tiers = DT.load_tiers()
        except Exception:
            tiers = []
        saved = {}
        for t in (cur.get("tiers") or []):
            if isinstance(t, dict) and t.get("id"):
                saved[t["id"]] = t
        self._block = True
        self.tb.setRowCount(0)
        for t in tiers:
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            sv = saved.get(t["id"]) or {}
            # 启用
            ck = QtWidgets.QTableWidgetItem()
            ck.setFlags(QtCore.Qt.ItemIsUserCheckable | QtCore.Qt.ItemIsEnabled)
            on = sv.get("enabled", t.get("default", False))
            ck.setCheckState(QtCore.Qt.Checked if on else QtCore.Qt.Unchecked)
            ck.setData(QtCore.Qt.UserRole, t["id"])
            self.tb.setItem(r, 0, ck)
            # 名称
            nm = QtWidgets.QTableWidgetItem(t.get("label") or t["id"])
            nm.setData(QtCore.Qt.UserRole, t["id"])
            self.tb.setItem(r, 1, nm)
            # 单次
            d = QtWidgets.QTableWidgetItem(f"{t['dia']} 钻")
            d.setData(QtCore.Qt.UserRole, t["dia"])
            self.tb.setItem(r, 2, d)
            # 次数（可编辑）
            # ★ 默认 5 次（用户实测：节点可重复，5 次约 700~800 钻；
            #   全走 200 档则 1000 钻）
            n = QtWidgets.QTableWidgetItem(str(sv.get("times", 5)))
            self.tb.setItem(r, 3, n)
            # 分支
            ch = QtWidgets.QTableWidgetItem("; ".join(t.get("choices") or []))
            ch.setForeground(QtGui.QColor("#666"))
            self.tb.setItem(r, 4, ch)
        self._block = False
        self._refresh_sum()

    def _on_item_changed(self, it):
        if getattr(self, "_block", False):
            return
        if it.column() == 3:      # 次数列校验
            try:
                n = int(it.text())
                if n < 0 or n > 10:
                    raise ValueError
            except Exception:
                self._block = True
                it.setText("5")
                self._block = False
        self._refresh_sum()

    def _preset(self, mode):
        self._block = True
        for r in range(self.tb.rowCount()):
            ck = self.tb.item(r, 0)
            d = self.tb.item(r, 2)
            dia = int(d.data(QtCore.Qt.UserRole) or 0) if d else 0
            if mode == "200":
                on = dia >= 200
            elif mode == "100":
                on = dia < 200
            elif mode == "all":
                on = True
            else:
                on = False
            ck.setCheckState(QtCore.Qt.Checked if on else QtCore.Qt.Unchecked)
        self._block = False
        self._refresh_sum()

    def _refresh_sum(self):
        rows = self._selected_rows()
        total_runs = sum(r["times"] for r in rows)
        theory = sum(r["dia"] * r["times"] for r in rows)
        lines = []
        for r in rows:
            lines.append(f"  {r['label']:<26} {r['dia']:>3} 钻 × "
                         f"{r['times']} 次 = {r['dia'] * r['times']:>4} 钻")
        warn = ""
        if total_runs > 5:
            warn = (f"\n⚠️ 共 {total_runs} 次，超过每日上限 5 次 —— "
                    f"实际会跑到次数用完为止")
        self.lb_sum.setText(
            f"已选 {len(rows)} 个档位，共 {total_runs} 次\n"
            + "\n".join(lines)
            + f"\n{'─' * 46}\n理论收益：{theory} 钻/天{warn}")

    def _selected_rows(self):
        out = []
        try:
            import date_tiers as DT
            tiers = {t["id"]: t for t in DT.load_tiers()}
        except Exception:
            tiers = {}
        for r in range(self.tb.rowCount()):
            ck = self.tb.item(r, 0)
            if not ck or ck.checkState() != QtCore.Qt.Checked:
                continue
            tid = ck.data(QtCore.Qt.UserRole)
            t = tiers.get(tid) or {}
            n = self.tb.item(r, 3)
            try:
                times = max(0, int(n.text())) if n else 5
            except Exception:
                times = 5
            out.append({
                "id": tid,
                "plot": t.get("plot"),
                "dia": t.get("dia"),
                "path": t.get("path"),
                "label": (self.tb.item(r, 1).text() if self.tb.item(r, 1)
                          else tid),
                "times": times,
            })
        return out

    def _reset(self):
        self._sel(self.cb_partner, 10512)
        self.ck_skip.setChecked(False)
        self.ck_dry.setChecked(False)
        self._load_tiers({})

    @staticmethod
    def _sel(cb, val):
        for i in range(cb.count()):
            if cb.itemData(i) == val:
                cb.setCurrentIndex(i)
                return

    def values(self):
        return {
            "partner": self.cb_partner.currentData(),
            "tiers": self._selected_rows(),
            "skip": self.ck_skip.isChecked(),
            "dry_run": self.ck_dry.isChecked(),
        }

    def result_params(self):
        full = dict(self.params)
        full["date"] = self.values()
        return full


DT_FALLBACK = {}


class GuildRaceDialog(QtWidgets.QDialog):
    """公会副本竞态专用面板（二级界面）。"""

    def __init__(self, parent=None, params=None):
        super().__init__(parent)
        self.params = params or TC.load_params()
        self.setWindowTitle("公会副本竞态设置")
        self.setMinimumWidth(480)
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(10)
        spec = TC.TASK_PARAMS.get("guildrace") or {}
        lb = QtWidgets.QLabel(spec.get("desc") or "")
        lb.setWordWrap(True)
        lb.setStyleSheet("color:#e6edf3;padding:8px;background:#2a1f16;border:1px solid #d29922;border-radius:4px;"
                         "border:1px solid #f0c8b0;border-radius:4px;")
        v.addWidget(lb)

        cur = TC.get("guildrace", self.params)
        form = QtWidgets.QFormLayout()
        form.setLabelAlignment(QtCore.Qt.AlignRight)
        self.widgets = {}
        for p in spec.get("params", []):
            name, typ = p["name"], p["type"]
            val = cur.get(name, p.get("default"))
            if typ == "int":
                w = QtWidgets.QSpinBox()
                w.setRange(int(p.get("min", 0)), int(p.get("max", 999999)))
                w.setValue(int(val or 0))
            elif typ == "bool":
                w = QtWidgets.QCheckBox()
                w.setChecked(bool(val))
            else:
                w = QtWidgets.QLineEdit(str(val or ""))
            self.widgets[name] = (typ, w)
            form.addRow((p.get("label") or name) + "：", w)
        v.addLayout(form)

        warn = QtWidgets.QLabel(
            "⚠️ 原理：单个 TCP 段塞入多帧，利用服务端「读-改-写」非原子。\n"
            "   实测 N=8/16 时约 4~5 个请求通过，净扣 1 次但得多份奖励。\n"
            "   帧数过大可能触发风控，建议先用默认值 8。")
        warn.setWordWrap(True)
        warn.setStyleSheet("color:#e3b341;padding:8px;background:#2a2410;border:1px solid #d29922;border-radius:4px;"
                           "border:1px solid #e8d8a0;border-radius:4px;")
        v.addWidget(warn)

        h = QtWidgets.QHBoxLayout()
        b_def = QtWidgets.QPushButton("恢复默认")
        b_def.clicked.connect(self._reset)
        h.addWidget(b_def)
        h.addStretch(1)
        b_ok = QtWidgets.QPushButton("确定")
        b_ok.setDefault(True)
        b_ok.clicked.connect(self.accept)
        h.addWidget(b_ok)
        b_no = QtWidgets.QPushButton("取消")
        b_no.clicked.connect(self.reject)
        h.addWidget(b_no)
        v.addLayout(h)

    def _reset(self):
        d = TC.defaults("guildrace")
        for name, (typ, w) in self.widgets.items():
            val = d.get(name)
            if typ == "int":
                w.setValue(int(val or 0))
            elif typ == "bool":
                w.setChecked(bool(val))
            else:
                w.setText(str(val or ""))

    def values(self):
        out = {}
        for name, (typ, w) in self.widgets.items():
            if typ == "int":
                out[name] = w.value()
            elif typ == "bool":
                out[name] = w.isChecked()
            else:
                out[name] = w.text()
        return out

    def result_params(self):
        full = dict(self.params)
        full["guildrace"] = self.values()
        return full


if __name__ == "__main__":
    app = QtWidgets.QApplication(sys.argv)
    d = DateDialog()
    d.show()
    sys.exit(app.exec_())
