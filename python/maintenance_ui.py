"""Owned background export/restore jobs, with no network activity."""

from datetime import datetime
from pathlib import Path
from PyQt5 import QtCore, QtWidgets

import maintenance_tools as M
from paths import APP_DIR


class MaintenanceWorker(QtCore.QThread):
    def __init__(self, kind, path, options=None, parent=None):
        super().__init__(parent)
        self.kind, self.path, self.options = kind, path, options or {}
        self.result, self.error = None, ""

    def run(self):
        try:
            operation = {"backup": M.backup_settings, "restore": M.restore_settings,
                         "diagnostics": M.export_diagnostics}[self.kind]
            self.result = operation(self.path, **self.options)
        except Exception as error:
            self.error = str(error) if isinstance(error, ValueError) else type(error).__name__


class MaintenanceController(QtCore.QObject):
    def __init__(self, window, menu):
        super().__init__(window)
        self.window, self.worker = window, None
        menu.addSeparator()
        menu.addAction("导出排错包", lambda: self.start("diagnostics"))
        menu.addAction("备份设置", lambda: self.start("backup"))
        menu.addAction("恢复设置", lambda: self.start("restore"))

    def active(self):
        return self.worker is not None

    def start(self, kind):
        window = self.window
        if (self.active() or window._closing or window._operation_active()
                or window._other_window_active()):
            window.log("[设置与维护] 请等待当前操作结束")
            return
        if kind == "restore" and window.chk_care.isChecked():
            window.log("[恢复设置] 请先关闭全天托管，未修改配置")
            return
        window._care_configuring = True
        window._care_cancelled = False
        window._busy(True)
        launched = False
        try:
            options = {}
            if kind == "diagnostics":
                dialog = QtWidgets.QDialog(window)
                dialog.setWindowTitle("导出排错包")
                form = QtWidgets.QFormLayout(dialog)
                label = QtWidgets.QComboBox()
                label.setEditable(True)
                label.addItem("")
                for row in window._last_multi_results.values():
                    name = row.get("label") or row.get("role") or ""
                    if name:
                        label.addItem(name)
                start, end = QtWidgets.QDateEdit(), QtWidgets.QDateEdit()
                for clock in (start, end):
                    clock.setCalendarPopup(True)
                    clock.setDisplayFormat("yyyy-MM-dd")
                    clock.setDate(QtCore.QDate.currentDate())
                form.addRow("账号备注或角色名（留空为全部）", label)
                form.addRow("起始日期", start)
                form.addRow("截止日期", end)
                buttons = QtWidgets.QDialogButtonBox(
                    QtWidgets.QDialogButtonBox.Save | QtWidgets.QDialogButtonBox.Cancel)
                buttons.accepted.connect(dialog.accept)
                buttons.rejected.connect(dialog.reject)
                form.addRow(buttons)
                if dialog.exec_() != QtWidgets.QDialog.Accepted:
                    return
                if start.date() > end.date():
                    raise ValueError("起始日期不能晚于截止日期")
                options = {"label": label.currentText().strip(),
                           "date_from": start.date().toString("yyyy-MM-dd"),
                           "date_to": end.date().toString("yyyy-MM-dd")}
            if kind == "restore":
                path, _ = QtWidgets.QFileDialog.getOpenFileName(
                    window, "恢复设置", APP_DIR, "配置备份 (*.zip)")
                if not path:
                    return
                payloads = M.inspect_backup(path)
                title = "恢复以下设置？\n" + "\n".join(payloads) + "\n账号、钻石账本和操作记录保持不变。"
                if QtWidgets.QMessageBox.question(window, "恢复设置", title,
                        QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                        QtWidgets.QMessageBox.No) != QtWidgets.QMessageBox.Yes:
                    return
            else:
                prefix = "排错包" if kind == "diagnostics" else "配置备份"
                name = prefix + "-" + datetime.now().strftime("%Y%m%d-%H%M%S") + ".zip"
                path, _ = QtWidgets.QFileDialog.getSaveFileName(
                    window, prefix, str(Path(APP_DIR) / name), "ZIP (*.zip)")
                if not path:
                    return
                if not path.lower().endswith(".zip"):
                    path += ".zip"
            if window._closing or window._care_cancelled:
                return
            self.worker = MaintenanceWorker(kind, path, options, self)
            self.worker.finished.connect(self.finished)
            self.worker.start()
            launched = True
            window.log("[设置与维护] 正在处理")
        except Exception as error:
            window.log("[设置与维护] 未完成：" + (
                str(error) if isinstance(error, ValueError) else type(error).__name__))
        finally:
            if not launched:
                window._care_configuring = False
                window._busy(False)

    def finished(self):
        worker = self.worker
        if worker is None or worker.isRunning():
            return
        window = self.window
        try:
            if worker.error:
                window.log("[设置与维护] 未完成：" + worker.error)
            elif worker.kind == "restore":
                import task_config as TC
                import care_settings as CS
                import json
                window.params = TC.all_defaults()
                path = Path(APP_DIR) / "task_params.json"
                if path.exists():
                    for key, value in json.loads(path.read_text(encoding="utf-8-sig")).items():
                        window.params[key].update(value)
                window._care_settings = CS.load_settings(window.params)
                window.chk_dispatch_diamonds.setChecked(window._care_settings["dispatch"]["diamond_refresh"])
                import whitelist
                whitelist._CACHE = {"cfg": None, "names": None, "rids": None}
                desktop = window._desktop
                from desktop_runtime import load
                desktop.settings = load()
                for key, action in (("close_to_tray", desktop.close_action),
                                    ("prevent_sleep", desktop.sleep_action)):
                    action.blockSignals(True)
                    action.setChecked(desktop.settings[key])
                    action.blockSignals(False)
                desktop.update_power()
                window.log("[恢复设置] 已完成；账号与操作记录未改动")
            else:
                window.log("[设置与维护] 已导出：" + worker.path)
        except Exception as error:
            window.log("[设置与维护] 文件处理完成，但界面重新载入失败：" + type(error).__name__)
        finally:
            self.worker = None
            window._care_configuring = False
            window._busy(False)
            worker.deleteLater()
            if window._closing:
                QtCore.QTimer.singleShot(0, window.close)
