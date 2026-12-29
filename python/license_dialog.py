#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 授权门禁 GUI —— 后台管理授权/黑名单。

## 用户要求（原话）
> 「加一个角色验证，在我后台这边管理的，免得我免费发出去，
>   给仇人敌对用上了，加个黑名单设置，
>   检测到我后台设置的角色直接拒绝请求，或者给他发假完成，骗他一手」

## 界面
```
┌─ 授权门禁 ────────────────────────────────┐
│ [✓] 启用门禁                               │
│                                            │
│ ★ 白名单（只允许这些角色真跑）              │
│ ┌────────┬────────┬────────┐              │
│ │角色名   │区服    │rid     │  [添加][删除] │
│ └────────┴────────┴────────┘              │
│                                            │
│ ☠ 黑名单（敌对/盗用 → 拒绝或喂假）          │
│ ┌────────┬────────┬────────┐              │
│ │角色名   │区服    │rid     │  [添加][删除] │
│ └────────┴────────┴────────┘              │
│                                            │
│ 未授权角色处理: [假完成 ▼] (pass/reject/fake) │
│ 黑名单角色处理: [假完成 ▼]                   │
│                                            │
│ [📋 查看命中记录]        [保存]  [关闭]      │
└────────────────────────────────────────────┘
```
"""
import json
import os
import sys

sys.stdout.reconfigure(encoding="utf-8")

from PyQt5 import QtCore, QtWidgets  # noqa: E402

try:
    import license_guard as LG
except Exception:
    LG = None

POLICY_ITEMS = [
    ("pass", "正常放行"),
    ("reject", "直接拒绝（任务失败）"),
    ("fake", "★ 假完成（骗他一手）"),
]


def _policy_index(v):
    for i, (k, _) in enumerate(POLICY_ITEMS):
        if k == v:
            return i
    return 2


class LicenseDialog(QtWidgets.QDialog):
    """授权门禁管理。"""

    def __init__(self, parent=None):
        if getattr(sys, "frozen", False):
            raise PermissionError("发行版不提供授权管理")
        super().__init__(parent)
        self.setWindowTitle("★ 授权门禁 —— 防止白嫖 / 敌对使用")
        self.resize(760, 640)
        self._cfg = {}
        self._build()
        self._load()

    # ---------- 构建 ----------
    def _build(self):
        root = QtWidgets.QVBoxLayout(self)

        # 标题 + 启用
        top = QtWidgets.QHBoxLayout()
        self.chk_enable = QtWidgets.QCheckBox("启用门禁（关掉=全部放行）")
        self.chk_enable.setStyleSheet("font-weight:bold;")
        top.addWidget(self.chk_enable)
        top.addStretch(1)
        self.lbl_sum = QtWidgets.QLabel("")
        self.lbl_sum.setStyleSheet("color:#666;")
        top.addWidget(self.lbl_sum)
        root.addLayout(top)

        # 说明
        tip = QtWidgets.QLabel(
            "<b>规则</b>：<br>"
            "① <b>黑名单</b>优先级最高 —— 命中就按「黑名单处理」执行"
            "（<i>假完成</i>=假装在跑，实际不发任何真实协议，骗他一手）<br>"
            "② <b>白名单</b>非空时 —— 不在名单的角色按「未授权处理」执行<br>"
            "③ 白名单为空 —— 不限制角色（自己用）<br>"
            "④ 角色识别支持：<b>角色名</b> / <b>rid+区服</b> / <b>账号名</b>")
        tip.setWordWrap(True)
        tip.setStyleSheet("background:#fffbe6; border:1px solid #e0d28a;"
                          "padding:8px; color:#333;")
        root.addWidget(tip)

        # ★ 白名单
        root.addWidget(self._group("★ 白名单（只允许这些角色真跑）",
                                   "allow"))
        # ☠ 黑名单
        root.addWidget(self._group("☠ 黑名单（敌对/盗用 → 拒绝或喂假）",
                                   "deny"))

        # ★★★ 远程配置下发（用户要求：改文档就生效，不用重发版）
        rbox = QtWidgets.QGroupBox("★ 远程配置（改文档即生效，不用重发版）")
        rv = QtWidgets.QVBoxLayout(rbox)
        r1 = QtWidgets.QHBoxLayout()
        self.ed_remote = QtWidgets.QLineEdit()
        self.ed_remote.setPlaceholderText(
            "远程 JSON 地址（笔记/网盘直链/file:///D:/x.json）")
        r1.addWidget(self.ed_remote, 1)
        b = QtWidgets.QPushButton("立即拉取")
        b.clicked.connect(self.on_fetch_remote)
        r1.addWidget(b)
        b = QtWidgets.QPushButton("看缓存")
        b.clicked.connect(self.on_show_cache)
        r1.addWidget(b)
        rv.addLayout(r1)
        self.lbl_remote = QtWidgets.QLabel("")
        self.lbl_remote.setStyleSheet("color:#666;")
        self.lbl_remote.setWordWrap(True)
        rv.addWidget(self.lbl_remote)
        tip2 = QtWidgets.QLabel(
            "<b>直接把云文档链接贴进来就行</b>——腾讯文档 / 飞书 / 语雀 / "
            "Notion / 石墨 / 金山 / GitHub Gist 都支持（会自动从 HTML 里抠 JSON）。<br>"
            "工具<b>每次启动自动拉取</b>，改完保存即刻生效。<br>"
            "拉取失败会用<b>上次缓存</b>（不会断网就全放行）。<br>"
            "<span style=\"color:#999\">文档里放一段 JSON 即可（前后可以有说明文字）："
            "{\"enabled\":true, \"allow\":[\"角色名\"], \"deny\":[\"仇人\"]}</span>")
        tip2.setWordWrap(True)
        tip2.setStyleSheet("color:#666;")
        rv.addWidget(tip2)
        root.addWidget(rbox)

        # 策略
        box = QtWidgets.QGroupBox("处理策略")
        g = QtWidgets.QFormLayout(box)
        self.cmb_unknown = QtWidgets.QComboBox()
        self.cmb_deny = QtWidgets.QComboBox()
        for k, label in POLICY_ITEMS:
            self.cmb_unknown.addItem(label, k)
            self.cmb_deny.addItem(label, k)
        g.addRow("未授权角色（不在白名单）:", self.cmb_unknown)
        g.addRow("黑名单角色:", self.cmb_deny)
        self.chk_log = QtWidgets.QCheckBox("记录命中（写入 license_hits.jsonl，抓内鬼）")
        g.addRow("", self.chk_log)
        root.addWidget(box)

        # 按钮
        btns = QtWidgets.QHBoxLayout()
        b = QtWidgets.QPushButton("📋 查看命中记录")
        b.clicked.connect(self.on_hits)
        btns.addWidget(b)
        btns.addStretch(1)
        b = QtWidgets.QPushButton("保存")
        b.setDefault(True)
        b.clicked.connect(self.on_save)
        btns.addWidget(b)
        b = QtWidgets.QPushButton("关闭")
        b.clicked.connect(self.reject)
        btns.addWidget(b)
        root.addLayout(btns)

    def _group(self, title, key):
        box = QtWidgets.QGroupBox(title)
        v = QtWidgets.QVBoxLayout(box)
        # 表格
        tbl = QtWidgets.QTableWidget(0, 3)
        tbl.setHorizontalHeaderLabels(["角色名", "区服", "rid"])
        tbl.horizontalHeader().setStretchLastSection(True)
        tbl.setSelectionBehavior(QtWidgets.QTableWidget.SelectRows)
        tbl.setEditTriggers(QtWidgets.QTableWidget.NoEditTriggers)
        tbl.setMinimumHeight(120)
        v.addWidget(tbl)
        setattr(self, f"tbl_{key}", tbl)
        # 添加行
        row = QtWidgets.QHBoxLayout()
        e1 = QtWidgets.QLineEdit()
        e1.setPlaceholderText("角色名（必填）")
        e2 = QtWidgets.QLineEdit()
        e2.setPlaceholderText("区服（可选，如 ns_472）")
        e3 = QtWidgets.QLineEdit()
        e3.setPlaceholderText("rid（可选）")
        row.addWidget(e1)
        row.addWidget(e2)
        row.addWidget(e3)
        b = QtWidgets.QPushButton("添加")
        b.clicked.connect(lambda: self._add(key))
        row.addWidget(b)
        b = QtWidgets.QPushButton("删除选中")
        b.clicked.connect(lambda: self._del(key))
        row.addWidget(b)
        v.addLayout(row)
        setattr(self, f"in_name_{key}", e1)
        setattr(self, f"in_srv_{key}", e2)
        setattr(self, f"in_rid_{key}", e3)
        return box

    # ---------- 读写 ----------
    def _load(self):
        if LG is None:
            return
        cfg = LG.load(force=True)
        self._cfg = dict(cfg)
        self.chk_enable.setChecked(bool(cfg.get("enabled", True)))
        self.chk_log.setChecked(bool(cfg.get("log_hits", True)))
        self.cmb_unknown.setCurrentIndex(
            _policy_index(cfg.get("unknown_policy", "fake")))
        self.cmb_deny.setCurrentIndex(
            _policy_index(cfg.get("deny_policy", "fake")))
        self._fill("allow", cfg.get("allow") or [])
        self._fill("deny", cfg.get("deny") or [])
        self.lbl_sum.setText(LG.summary())
        # ★ 远程地址
        try:
            import license_remote as LR
            us = LR.urls()
            self.ed_remote.setText(us[0] if us else "")
            c = LR.cached()
            if c:
                self.lbl_remote.setText(
                    f"缓存：拉取于 {c.get('_fetched_at')}  "
                    f"白 {len(c.get('allow') or [])} / "
                    f"黑 {len(c.get('deny') or [])}")
            else:
                self.lbl_remote.setText("缓存：无（还没成功拉取过）")
        except Exception as e:
            self.lbl_remote.setText(f"远程模块不可用：{e}")

    def _fill(self, key, items):
        tbl = getattr(self, f"tbl_{key}")
        tbl.setRowCount(0)
        for x in items:
            n = s = r = ""
            if isinstance(x, str):
                n = x
            elif isinstance(x, dict):
                n = str(x.get("name") or "")
                s = str(x.get("srv") or x.get("srv_id") or "")
                r = str(x.get("rid") or "")
            elif isinstance(x, (list, tuple)) and len(x) >= 2:
                r, s = str(x[0]), str(x[1])
            i = tbl.rowCount()
            tbl.insertRow(i)
            tbl.setItem(i, 0, QtWidgets.QTableWidgetItem(n))
            tbl.setItem(i, 1, QtWidgets.QTableWidgetItem(s))
            tbl.setItem(i, 2, QtWidgets.QTableWidgetItem(r))

    def _collect(self, key):
        tbl = getattr(self, f"tbl_{key}")
        out = []
        for i in range(tbl.rowCount()):
            n = (tbl.item(i, 0).text() if tbl.item(i, 0) else "").strip()
            s = (tbl.item(i, 1).text() if tbl.item(i, 1) else "").strip()
            r = (tbl.item(i, 2).text() if tbl.item(i, 2) else "").strip()
            if not n and not r:
                continue
            if r:
                try:
                    out.append({"name": n, "srv": s, "rid": int(r)})
                    continue
                except Exception:
                    pass
            out.append(n or r)
        return out

    def _add(self, key):
        n = getattr(self, f"in_name_{key}").text().strip()
        s = getattr(self, f"in_srv_{key}").text().strip()
        r = getattr(self, f"in_rid_{key}").text().strip()
        if not n and not r:
            QtWidgets.QMessageBox.warning(self, "提示", "角色名或 rid 至少填一个")
            return
        tbl = getattr(self, f"tbl_{key}")
        i = tbl.rowCount()
        tbl.insertRow(i)
        tbl.setItem(i, 0, QtWidgets.QTableWidgetItem(n))
        tbl.setItem(i, 1, QtWidgets.QTableWidgetItem(s))
        tbl.setItem(i, 2, QtWidgets.QTableWidgetItem(r))
        getattr(self, f"in_name_{key}").clear()
        getattr(self, f"in_srv_{key}").clear()
        getattr(self, f"in_rid_{key}").clear()

    def _del(self, key):
        tbl = getattr(self, f"tbl_{key}")
        rows = sorted({x.row() for x in tbl.selectedItems()}, reverse=True)
        for r in rows:
            tbl.removeRow(r)

    # ---------- 动作 ----------
    def on_save(self):
        if LG is None:
            QtWidgets.QMessageBox.critical(self, "错误", "license_guard 不可用")
            return
        cfg = dict(self._cfg or {})
        cfg["enabled"] = self.chk_enable.isChecked()
        cfg["log_hits"] = self.chk_log.isChecked()
        cfg["unknown_policy"] = self.cmb_unknown.currentData()
        cfg["deny_policy"] = self.cmb_deny.currentData()
        cfg["allow"] = self._collect("allow")
        cfg["deny"] = self._collect("deny")
        # ★ 保存远程地址
        _u = self.ed_remote.text().strip()
        cfg["remote_urls"] = [_u] if _u else []
        try:
            json.dump(cfg, open(LG.CFG, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
            LG.reload()
            self.lbl_sum.setText(LG.summary())
            QtWidgets.QMessageBox.information(
                self, "已保存",
                f"保存成功\n\n{LG.summary()}\n\n文件：{LG.CFG}")
        except Exception as e:
            QtWidgets.QMessageBox.critical(self, "保存失败", str(e))

    def on_fetch_remote(self):
        """★ 立即拉取远程配置。"""
        try:
            import license_remote as LR
            url = self.ed_remote.text().strip()
            LR.set_url(url) if url else LR.set_url([])
            cfg, src = LR.fetch(force=True, log=print)
            self._reload_from_cfg(cfg)
            self.lbl_remote.setText(
                f"拉取成功（{src}）：白 {len(cfg.get('allow') or [])} / "
                f"黑 {len(cfg.get('deny') or [])}")
            QtWidgets.QMessageBox.information(
                self, "已拉取",
                f"来源：{src}\n白名单 {len(cfg.get('allow') or [])} 条\n"
                f"黑名单 {len(cfg.get('deny') or [])} 条\n\n"
                "已刷新到界面（记得点「保存」写入本地）")
        except Exception as e:
            QtWidgets.QMessageBox.critical(
                self, "拉取失败", f"{type(e).__name__}: {e}")

    def _reload_from_cfg(self, cfg):
        """把配置刷到界面控件。"""
        self.chk_enable.setChecked(bool(cfg.get("enabled", True)))
        self.chk_log.setChecked(bool(cfg.get("log_hits", True)))
        self.cmb_unknown.setCurrentIndex(
            _policy_index(cfg.get("unknown_policy", "fake")))
        self.cmb_deny.setCurrentIndex(
            _policy_index(cfg.get("deny_policy", "fake")))
        self._fill("allow", cfg.get("allow") or [])
        self._fill("deny", cfg.get("deny") or [])

    def on_show_cache(self):
        try:
            import license_remote as LR
            c = LR.cached()
            if not c:
                QtWidgets.QMessageBox.information(self, "缓存", "还没有缓存")
                return
            QtWidgets.QMessageBox.information(
                self, "远程缓存",
                json.dumps(c, ensure_ascii=False, indent=1)[:2000])
        except Exception as e:
            QtWidgets.QMessageBox.critical(self, "错误", str(e))

    def on_hits(self):
        if LG is None:
            return
        rows = LG.report()
        d = QtWidgets.QDialog(self)
        d.setWindowTitle(f"命中记录（{len(rows)} 条）")
        d.resize(760, 480)
        v = QtWidgets.QVBoxLayout(d)
        t = QtWidgets.QTableWidget(len(rows), 5)
        t.setHorizontalHeaderLabels(["时间", "角色", "区服", "处理", "原因"])
        t.horizontalHeader().setStretchLastSection(True)
        for i, x in enumerate(rows[-500:]):
            t.setItem(i, 0, QtWidgets.QTableWidgetItem(str(x.get("time") or "")))
            t.setItem(i, 1, QtWidgets.QTableWidgetItem(str(x.get("name") or "")))
            t.setItem(i, 2, QtWidgets.QTableWidgetItem(str(x.get("srv") or "")))
            t.setItem(i, 3, QtWidgets.QTableWidgetItem(str(x.get("action") or "")))
            t.setItem(i, 4, QtWidgets.QTableWidgetItem(str(x.get("why") or "")))
        v.addWidget(t)
        b = QtWidgets.QPushButton("关闭")
        b.clicked.connect(d.accept)
        v.addWidget(b)
        d.exec_()


def open_dialog(parent=None):
    return LicenseDialog(parent).exec_()


if __name__ == "__main__":
    app = QtWidgets.QApplication(sys.argv)
    d = LicenseDialog()
    d.show()
    sys.exit(app.exec_())
