#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""账号管理对话框 —— 多账号保存 / 切换 / 批量执行。

## 对标参考工具

参考工具有「账号管理」按钮 + 账号下拉框 + 左侧账号/角色列表。
本模块提供等价能力，并加上**多账号批量**（脱机工具的核心价值）。

## 功能

  · 从账号文件导入（account_list.json / roles_all.json）
  · 手动增删改（账号 / 密码 / 备注）
  · 勾选多个账号 → 「批量登录」拿到角色 / 「批量执行」跑同一套任务
  · 双击某行 → 回填到主界面登录框

数据落在 `accounts_saved.json`。
"""
import json
import os
import sys
import threading
from concurrent.futures import ThreadPoolExecutor, as_completed
from copy import deepcopy

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402
from credential_store import CredentialError, decode_accounts

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
SAVED = os.path.join(HERE, "accounts_saved.json")


# ============================================================
def load_accounts():
    """读已保存账号；首次从 account_list.json 导入。"""
    if os.path.exists(SAVED):
        try:
            with open(SAVED, encoding="utf-8-sig") as stream:
                d = json.load(stream)
            return decode_accounts(d)
        except CredentialError:
            raise
        except Exception as error:
            raise CredentialError("账号文件无法读取，未重置或覆盖") from error
    out = []
    p = os.path.join(HERE, "account_list.json")
    if os.path.exists(p):
        try:
            raw = json.load(open(p, encoding="utf-8"))
            for u, pw in raw.items():
                out.append({"account": u, "password": pw, "note": "导入",
                            "enabled": True})
        except Exception:
            pass
    return out


def save_accounts(lst):
    try:
        from credential_store import save
        save(SAVED, lst)
        return True
    except Exception:
        return False


def _saved_revision():
    try:
        with open(SAVED, "rb") as stream:
            return stream.read()
    except FileNotFoundError:
        return None


def add_login_account(account, password, channel):
    """Add the explicitly supplied login without changing existing entries."""
    account = account.strip()
    if not account or not password or not channel:
        raise ValueError("请先填写账号、密码并选择渠道")
    revision = _saved_revision()
    rows = load_accounts()
    if any(row.get("account") == account for row in rows):
        raise ValueError("该账号已在列表中，未覆盖原有资料")
    if _saved_revision() != revision:
        raise ValueError("账号列表已变化，请重试")
    rows.append({"account": account, "password": password, "channel": channel,
                 "note": "", "enabled": True})
    if not save_accounts(rows):
        raise ValueError("账号保存失败，原有资料未覆盖")


def bind_caretaker_role(account, channel, role, expected_revision):
    """Persist only an explicitly selected, freshly queried role."""
    from unattended_runtime import account_key
    binding = {key: role.get(key) for key in ("rid", "srv_id", "name")}
    account_key({"account": account, "channel": channel, "primary_role": binding})
    if _saved_revision() != expected_revision:
        raise ValueError("账号资料已变化，请重新选择后绑定")
    rows = load_accounts()
    matches = [row for row in rows if row.get("account") == account
               and (row.get("channel") or "gjx") == channel]
    if len(matches) != 1:
        raise ValueError("请先用登录框旁的加号添加该账号，再绑定托管角色")
    matches[0]["channel"] = channel
    matches[0]["primary_role"] = binding
    if _saved_revision() != expected_revision:
        raise ValueError("账号资料已变化，请重新选择后绑定")
    if not save_accounts(rows):
        raise ValueError("托管角色保存失败，原有资料未覆盖")
    return binding


class RoleLookupWorker(QtCore.QThread):
    progress = QtCore.pyqtSignal(int, int, str)

    def __init__(self, rows, parent=None):
        super().__init__(parent)
        self.rows = deepcopy(rows)
        self.results = []
        self.error = ""
        self.cancelled = threading.Event()

    def stop(self):
        self.cancelled.set()
        self.requestInterruption()

    def _query(self, index, account):
        if self.cancelled.is_set():
            return None
        login, roles, error = None, None, ""
        try:
            from offline_login3 import OfflineLogin
            from saved_role_account import select_primary_role
            login = OfflineLogin(account["account"], account["password"],
                                 log=lambda _: None, channel=account.get("channel"))
            binding = account.get("primary_role")
            fresh = (login.fetch_roles(binding["srv_id"]) if binding
                     else login.fetch_roles())
            select_primary_role(fresh, binding)
            roles = deepcopy(fresh)
        except Exception as failure:
            error = "查询失败（" + type(failure).__name__ + "）"
        finally:
            pending = getattr(login, "_pending_cli", None)
            if pending is not None:
                try:
                    pending.close()
                except Exception as failure:
                    roles = None
                    error = "连接关闭失败（" + type(failure).__name__ + "）"
        return {"index": index, "roles": roles, "error": error}

    def run(self):
        try:
            with ThreadPoolExecutor(max_workers=min(12, len(self.rows))) as pool:
                futures = {pool.submit(self._query, index, row): row
                           for index, row in self.rows}
                for future in as_completed(futures):
                    result = future.result()
                    if result is None:
                        continue
                    self.results.append(result)
                    row = futures[future]
                    label = ((row.get("primary_role") or {}).get("name")
                             or row.get("note") or row["account"])
                    detail = result["error"] or f"{len(result['roles'])} 个角色"
                    self.progress.emit(len(self.results), len(self.rows), f"{label}：{detail}")
        except Exception as failure:
            self.error = "查询线程失败（" + type(failure).__name__ + "）"


# ============================================================
class PasswordDelegate(QtWidgets.QStyledItemDelegate):
    def createEditor(self, parent, option, index):
        editor = QtWidgets.QLineEdit(parent)
        editor.setEchoMode(QtWidgets.QLineEdit.Password)
        reveal = editor.addAction(self.parent().style().standardIcon(
            QtWidgets.QStyle.SP_FileDialogContentsView), QtWidgets.QLineEdit.TrailingPosition)
        reveal.setToolTip("显示或隐藏本次编辑的密码")
        reveal.setCheckable(True)
        reveal.toggled.connect(lambda checked: editor.setEchoMode(
            QtWidgets.QLineEdit.Normal if checked else QtWidgets.QLineEdit.Password))
        return editor

    def setEditorData(self, editor, index):
        editor.setText(index.data(QtCore.Qt.UserRole) or "")

    def setModelData(self, editor, model, index):
        model.setData(index, editor.text(), QtCore.Qt.UserRole)
        model.setData(index, "********" if editor.text() else "", QtCore.Qt.EditRole)


class AccountDialog(QtWidgets.QDialog):
    """账号管理 + 批量执行入口。"""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle("账号管理")
        self.resize(680, 460)
        self.accounts = load_accounts()
        self.picked = None
        self.batch_keys = None      # 供主界面批量执行用
        self._lookup_worker = None
        self._lookup_busy = False
        self._lookup_close_result = None
        self._lookup_enabled = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)

        tip = QtWidgets.QLabel(
            "勾选多个账号可「批量登录」；双击某行回填到主界面登录框。"
            "批量执行时每个账号依次跑同一套勾选任务（避免同账号并发互踢）。")
        tip.setWordWrap(True)
        tip.setStyleSheet("color:#8b949e;padding:6px;background:#161b22;border:1px solid #30363d;border-radius:4px;"
                          "border:1px solid #ddd;border-radius:3px;")
        v.addWidget(tip)

        self.tb = QtWidgets.QTableWidget(0, 6)
        self.tb.setHorizontalHeaderLabels(
            ["启用", "账号", "密码", "渠道", "备注", "角色数"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 46)
        self.tb.setColumnWidth(1, 140)
        self.tb.setColumnWidth(2, 130)
        self.tb.setColumnWidth(3, 130)
        self.tb.setColumnWidth(4, 120)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb.setItemDelegateForColumn(2, PasswordDelegate(self.tb))
        self.tb.cellDoubleClicked.connect(self._on_dbl)
        v.addWidget(self.tb, 1)

        # 编辑行
        h = QtWidgets.QHBoxLayout()
        self.ed_acc = QtWidgets.QLineEdit()
        self.ed_acc.setPlaceholderText("账号")
        h.addWidget(self.ed_acc, 2)
        self.ed_pw = QtWidgets.QLineEdit()
        self.ed_pw.setPlaceholderText("密码")
        self.ed_pw.setEchoMode(QtWidgets.QLineEdit.Password)
        h.addWidget(self.ed_pw, 2)
        # ★ 新增账号时也能选渠道
        self.cb_ch = QtWidgets.QComboBox()
        try:
            import channels as CH
            for cid, label in CH.channel_choices():
                self.cb_ch.addItem(label, cid)
        except Exception:
            self.cb_ch.addItem("女神转生（gjx）", "gjx")
        self.cb_ch.setToolTip("该账号所属的渠道（同一套游戏的不同发行包）")
        h.addWidget(self.cb_ch, 2)
        self.ed_note = QtWidgets.QLineEdit()
        self.ed_note.setPlaceholderText("备注")
        h.addWidget(self.ed_note, 1)
        b_add = QtWidgets.QPushButton("添加")
        b_add.clicked.connect(self._add)
        h.addWidget(b_add)
        v.addLayout(h)

        # 操作按钮
        h2 = QtWidgets.QHBoxLayout()
        b_del = QtWidgets.QPushButton("删除选中")
        b_del.clicked.connect(self._del)
        h2.addWidget(b_del)
        b_imp = QtWidgets.QPushButton("从文件导入")
        b_imp.clicked.connect(self._import)
        h2.addWidget(b_imp)
        protect_button = QtWidgets.QPushButton("保护本地密码")
        protect_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_DialogSaveButton))
        protect_button.clicked.connect(self._protect_passwords)
        h2.addWidget(protect_button)
        b_role = QtWidgets.QPushButton("批量查角色")
        b_role.setToolTip("并发查询勾选账号的角色列表，不进入角色")
        b_role.clicked.connect(self._batch_roles)
        h2.addWidget(b_role)
        self.btn_lookup_stop = QtWidgets.QPushButton("停止查询")
        self.btn_lookup_stop.setEnabled(False)
        self.btn_lookup_stop.clicked.connect(self.request_stop_work)
        h2.addWidget(self.btn_lookup_stop)
        b_batch = QtWidgets.QPushButton("批量执行")
        b_batch.setToolTip("对选中账号依次执行主界面勾选的任务")
        b_batch.setStyleSheet("font-weight:bold;")
        b_batch.clicked.connect(self._batch_run)
        h2.addWidget(b_batch)
        h2.addStretch(1)
        b_close = QtWidgets.QPushButton("关闭")
        b_close.clicked.connect(self.reject)
        h2.addWidget(b_close)
        v.addLayout(h2)

        self.lb_status = QtWidgets.QLabel("")
        self.lb_status.setWordWrap(True)
        v.addWidget(self.lb_status)
        self._lookup_controls = [self.tb, self.ed_acc, self.ed_pw, self.cb_ch,
                                 self.ed_note, b_add, b_del, b_imp, b_role, b_batch,
                                 protect_button]

        self._reload()

    # ---------- 表格 ----------
    def _reload(self):
        self.tb.setRowCount(0)
        try:
            import channels as CH
            chs = CH.channel_choices()
        except Exception:
            chs = [("gjx", "女神转生（gjx）")]
        for a in self.accounts:
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            chk = QtWidgets.QTableWidgetItem()
            chk.setFlags(QtCore.Qt.ItemIsUserCheckable
                         | QtCore.Qt.ItemIsEnabled)
            chk.setCheckState(QtCore.Qt.Checked if a.get("enabled", True)
                              else QtCore.Qt.Unchecked)
            self.tb.setItem(r, 0, chk)
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(a.get("account", "")))
            password = QtWidgets.QTableWidgetItem("********" if a.get("password") else "")
            password.setData(QtCore.Qt.UserRole, a.get("password", ""))
            self.tb.setItem(r, 2, password)
            # ★ 渠道列（下拉）
            cb = QtWidgets.QComboBox()
            for cid, label in chs:
                cb.addItem(label, cid)
            cur = a.get("channel") or "gjx"
            for i in range(cb.count()):
                if cb.itemData(i) == cur:
                    cb.setCurrentIndex(i)
                    break
            self.tb.setCellWidget(r, 3, cb)
            self.tb.setItem(r, 4, QtWidgets.QTableWidgetItem(a.get("note", "")))
            nrole = a.get("roles")
            self.tb.setItem(r, 5, QtWidgets.QTableWidgetItem(
                str(len(nrole)) if isinstance(nrole, list) else ""))

    def _sync_back(self):
        """把表格里的勾选状态写回 self.accounts。"""
        if self.has_active_work():
            return False
        for r in range(self.tb.rowCount()):
            if r >= len(self.accounts):
                break
            it = self.tb.item(r, 0)
            self.accounts[r]["enabled"] = bool(
                it and it.checkState() == QtCore.Qt.Checked)
            for c, key in ((1, "account"), (2, "password"), (4, "note")):
                w = self.tb.item(r, c)
                if w:
                    self.accounts[r][key] = (w.data(QtCore.Qt.UserRole) or "") if c == 2 else w.text()
            # ★ 渠道（cellWidget）
            cb = self.tb.cellWidget(r, 3)
            if cb is not None:
                self.accounts[r]["channel"] = cb.currentData()
        return save_accounts(self.accounts)

    def _protect_passwords(self):
        if self._sync_back():
            self.lb_status.setText("密码已受本机当前 Windows 用户保护；旧文件恢复副本也已加密")
        else:
            self.lb_status.setText("密码保护未完成，原账号文件未覆盖")

    def _add(self):
        if self.has_active_work():
            return
        acc = self.ed_acc.text().strip()
        if not acc:
            return
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未添加")
            return
        try:
            ch = self.cb_ch.currentData() or "gjx"
        except Exception:
            ch = "gjx"
        self.accounts.append({"account": acc, "password": self.ed_pw.text(),
                              "channel": ch,
                              "note": self.ed_note.text(), "enabled": True})
        if not save_accounts(self.accounts):
            self.accounts.pop()
            self.lb_status.setText("账号保存失败，未添加")
            return
        self._reload()
        self.ed_acc.clear()
        self.ed_pw.clear()
        self.ed_note.clear()

    def _del(self):
        if self.has_active_work():
            return
        rows = sorted({i.row() for i in self.tb.selectedIndexes()},
                      reverse=True)
        if not rows:
            return
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未删除")
            return
        previous = deepcopy(self.accounts)
        for r in rows:
            if r < len(self.accounts):
                self.accounts.pop(r)
        if not save_accounts(self.accounts):
            self.accounts = previous
            self.lb_status.setText("账号保存失败，未删除")
        self._reload()

    def _on_dbl(self, row, col):
        if self.has_active_work():
            return
        if col == 2 and row < len(self.accounts):
            self.tb.editItem(self.tb.item(row, col))
            return
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未回填")
            return
        if row < len(self.accounts):
            self.picked = dict(self.accounts[row])
            self.accept()

    def _import(self):
        if self.has_active_work():
            return
        path, _ = QtWidgets.QFileDialog.getOpenFileName(
            self, "选择账号文件", HERE, "JSON (*.json);;所有文件 (*)")
        if not path:
            return
        try:
            with open(path, encoding="utf-8-sig") as stream:
                raw = json.load(stream)
            if isinstance(raw, list):
                raw = decode_accounts(raw)
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "错误", f"读取失败：{e}")
            return
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未导入")
            return
        previous = deepcopy(self.accounts)
        n = 0
        try:
            dft_ch = self.cb_ch.currentData() or "gjx"
        except Exception:
            dft_ch = "gjx"
        if isinstance(raw, dict):
            for u, pw in raw.items():
                if isinstance(pw, str):
                    self.accounts.append({"account": u, "password": pw,
                                          "channel": dft_ch,
                                          "note": os.path.basename(path),
                                          "enabled": True})
                    n += 1
        elif isinstance(raw, list):
            for it in raw:
                if isinstance(it, dict) and it.get("account"):
                    it.setdefault("enabled", True)
                    it.setdefault("channel", dft_ch)
                    self.accounts.append(it)
                    n += 1
        if not save_accounts(self.accounts):
            self.accounts = previous
            self.lb_status.setText("账号保存失败，未导入")
            return
        self._reload()
        self.lb_status.setText(f"从 {os.path.basename(path)} 导入 {n} 条")

    # ---------- 批量 ----------
    def _selected(self):
        if self.has_active_work():
            return []
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未开始批量任务")
            return []
        return [a for a in self.accounts if a.get("enabled")]

    def _batch_roles(self):
        if self.has_active_work():
            return
        if not self._sync_back():
            self.lb_status.setText("账号保存失败，未开始查询")
            return
        sel = [(index, row) for index, row in enumerate(self.accounts) if row.get("enabled")]
        if not sel:
            QtWidgets.QMessageBox.information(self, "提示", "没有勾选账号")
            return
        names = [row.get("account") for _, row in sel]
        if (any(not isinstance(name, str) or not name.strip() for name in names)
                or len(set(names)) != len(names)):
            self.lb_status.setText("勾选账号为空或重复，未开始查询")
            return
        try:
            self._lookup_source = deepcopy(self.accounts)
            self._lookup_path, self._lookup_revision = SAVED, _saved_revision()
            worker = RoleLookupWorker(sel, self)
        except Exception as failure:
            self.lb_status.setText("查询未启动（" + type(failure).__name__ + "）")
            return
        self._lookup_worker = worker
        self._lookup_close_result = None
        self._lookup_busy = True
        self._lookup_enabled = [(widget, widget.isEnabled()) for widget in self._lookup_controls]
        for widget, _ in self._lookup_enabled:
            widget.setEnabled(False)
        self.btn_lookup_stop.setEnabled(True)
        self.lb_status.setText(f"正在查询 {len(sel)} 个账号…")
        worker.progress.connect(self._lookup_progress)
        worker.finished.connect(self._lookup_finished)
        try:
            worker.start()
        except Exception as failure:
            worker.error = "查询未启动（" + type(failure).__name__ + "）"
            if worker.isRunning():
                self.request_stop_work()
            else:
                self._lookup_finished()

    def has_active_work(self):
        return bool(self._lookup_busy or self._lookup_worker is not None
                    and self._lookup_worker.isRunning())

    def request_stop_work(self):
        if self._lookup_worker is not None:
            self._lookup_worker.stop()
            self.btn_lookup_stop.setEnabled(False)
            self.lb_status.setText("正在停止查询，等待已发出的请求结束…")

    @QtCore.pyqtSlot(int, int, str)
    def _lookup_progress(self, count, total, detail):
        if self._lookup_busy and not self._lookup_worker.cancelled.is_set():
            self.lb_status.setText(f"[{count}/{total}] {detail}")

    @QtCore.pyqtSlot()
    def _lookup_finished(self):
        worker = self._lookup_worker
        if worker is None or worker.isRunning():
            return
        try:
            self._apply_lookup_results(worker)
        except Exception as failure:
            self.lb_status.setText("查询结果未保存（" + type(failure).__name__ + "）")
        finally:
            self._lookup_worker = None
            self._lookup_busy = False
            for widget, enabled in self._lookup_enabled:
                widget.setEnabled(enabled)
            self._lookup_enabled = []
            self.btn_lookup_stop.setEnabled(False)
            worker.deleteLater()
        if self._lookup_close_result is not None:
            result, self._lookup_close_result = self._lookup_close_result, None
            self.done(result)

    def _apply_lookup_results(self, worker):
        if worker.cancelled.is_set():
            self.lb_status.setText("查询已停止，未更新角色缓存")
            return
        if worker.error:
            self.lb_status.setText(worker.error)
            return
        # Late network results must not replace edits made by another window.
        if (self.accounts != self._lookup_source or SAVED != self._lookup_path
                or _saved_revision() != self._lookup_revision):
            self.lb_status.setText("账号资料已变化，未覆盖新资料；请重新打开账号管理")
            return
        updated = deepcopy(self.accounts)
        successes = 0
        for result in worker.results:
            if result["roles"] is not None:
                updated[result["index"]]["roles"] = result["roles"]
                successes += 1
        failures = len(worker.rows) - successes
        if successes and not save_accounts(updated):
            self.lb_status.setText("角色查询结束，但保存失败；原角色缓存已保留")
            return
        self.accounts = updated
        self._reload()
        self.lb_status.setText(f"角色查询结束：成功 {successes}，失败 {failures}"
                               + ("；失败账号保留原角色缓存" if failures else ""))

    def done(self, result):
        if self.has_active_work():
            self._lookup_close_result = result
            self.request_stop_work()
            return
        super().done(result)

    def closeEvent(self, event):
        if self.has_active_work():
            self.done(QtWidgets.QDialog.Rejected)
            event.ignore()
            return
        super().closeEvent(event)

    def _batch_run(self):
        if self.has_active_work():
            return
        sel = self._selected()
        if not sel:
            QtWidgets.QMessageBox.information(self, "提示", "没有勾选账号")
            return
        self.picked = {"batch": sel}
        self.accept()


if __name__ == "__main__":
    app = QtWidgets.QApplication(sys.argv)
    d = AccountDialog()
    d.show()
    sys.exit(app.exec_())
