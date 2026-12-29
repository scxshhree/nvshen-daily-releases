"""Background signed update checks; install only when the application exits."""

import json
from pathlib import Path
import sys
from PyQt5 import QtCore, QtWidgets

import app_info as AI
import app_updater as U
import version_policy as V
from paths import APP_DIR


class UpdateWorker(QtCore.QThread):
    policy_ready = QtCore.pyqtSignal(dict)

    def __init__(self, source, target, parent):
        super().__init__(parent)
        self.source, self.target = source, target
        self.output, self.error, self.cancelled = None, "", False
        self.policy = None
        self.policy_verified = False
        self.download_optional = True
        self.pending = None

    def stop(self):
        self.cancelled = True
        self.requestInterruption()

    def run(self):
        try:
            self.policy = V.fetch(AI.UPDATE_MANIFEST_URL or self.source)
            V.accept(self.policy, Path(self.target).parent / "app_updates" / "version-policy.json")
            self.policy_verified = True
            self.policy_ready.emit(self.policy)
            manifest = self.policy["release"]
            if (V.update_available(self.policy, AI.UPDATE_SEQUENCE) and not self.cancelled
                    and (self.download_optional or V.required(self.policy, AI.UPDATE_SEQUENCE))):
                if self.pending is not None:
                    try:
                        request = U.inspect_request(self.pending)
                        if (request["manifest"] == manifest
                                and Path(request["target"]).resolve() == Path(self.target).resolve()
                                and request["old_sha256"] == U.digest(self.target)):
                            request["policy"] = self.policy
                            U.atomic_json(self.pending, request)
                            self.output = self.pending
                    except (OSError, ValueError, KeyError):
                        pass
                if self.output is None:
                    self.output = U.stage_update(self.source, manifest, self.target,
                                                lambda: self.cancelled or self.isInterruptionRequested(), policy=self.policy)
        except Exception as error:
            self.error = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__


class AppUpdateController(QtCore.QObject):
    def __init__(self, window, menu):
        super().__init__(window)
        self.window, self.worker, self.pending = window, None, None
        self.restart = False
        self.policy, self.blocked, self._gate = None, False, None
        self.settings_path = Path(APP_DIR) / "app_update_settings.json"
        self.settings = {"enabled": True, "source": ""}
        try:
            if self.settings_path.is_file():
                value = json.loads(self.settings_path.read_text(encoding="utf-8"))
                if (set(value) != {"enabled", "source"} or type(value["enabled"]) is not bool
                        or not isinstance(value["source"], str)):
                    raise ValueError("更新设置无效")
                self.settings = value
        except (OSError, ValueError):
            window.log("[程序更新] 设置读取失败，原文件保留")
        self._load_pending()
        update_menu = menu.addMenu("程序更新")
        self.auto_action = update_menu.addAction("自动检查并下载，退出后更新")
        self.auto_action.setCheckable(True)
        self.auto_action.setChecked(self.settings["enabled"])
        self.auto_action.toggled.connect(self.set_enabled)
        self.check_action = update_menu.addAction("立即检查更新", lambda: self.check(True))
        self.install_action = update_menu.addAction("立即更新并重启", self.install_now)
        self.install_action.setEnabled(self.pending is not None)
        update_menu.addAction("更新源设置", self.edit_source)
        self.status_action = update_menu.addAction("新版已就绪，退出后更新" if self.pending else "尚未检查")
        self.status_action.setEnabled(False)
        self.timer = QtCore.QTimer(self)
        self.timer.setInterval(30 * 60 * 1000)
        self.timer.timeout.connect(self.check)
        if getattr(sys, "frozen", False) and not any(flag in sys.argv for flag in (
                "--exe-selfcheck", "--candidate-selfcheck", "--apply-app-update")):
            self.timer.start()
            self.set_blocked(True, "正在验证版本")
            QtCore.QTimer.singleShot(0, self.check)

    def source(self):
        if self.settings["source"]:
            return self.settings["source"]
        if AI.UPDATE_MANIFEST_URL:
            return AI.UPDATE_MANIFEST_URL
        local = Path(APP_DIR) / "app_update_feed" / "latest.json"
        return str(local) if local.is_file() else ""

    def _load_pending(self):
        marker = Path(APP_DIR) / "app_updates" / "pending.json"
        if not marker.is_file():
            return
        try:
            request = Path(json.loads(marker.read_text(encoding="utf-8"))["request"])
            value = U.inspect_request(request)
            authorized_rollback = ("policy" in value and V.permits_downgrade(value["policy"], value["manifest"])
                                   and value["manifest"]["sequence"] != AI.UPDATE_SEQUENCE)
            if ((value["manifest"]["sequence"] > AI.UPDATE_SEQUENCE or authorized_rollback)
                    and Path(value["target"]).resolve() == Path(sys.executable).resolve()
                    and U.digest(sys.executable) == value["old_sha256"]):
                self.pending = request
        except (OSError, ValueError, KeyError):
            pass

    def set_enabled(self, enabled):
        self.settings["enabled"] = bool(enabled)
        U.atomic_json(self.settings_path, self.settings)

    def edit_source(self):
        source, accepted = QtWidgets.QInputDialog.getText(
            self.window, "更新源", "HTTPS 更新清单地址或本地清单路径", text=self.settings["source"])
        if accepted:
            try:
                if source.strip():
                    U.source_url(source)
                self.settings["source"] = source.strip()
                U.atomic_json(self.settings_path, self.settings)
                self.check(True)
            except ValueError as error:
                QtWidgets.QMessageBox.warning(self.window, "更新源", str(error))

    def check(self, manual=False):
        if self.worker is not None or self.window._closing:
            return
        if not getattr(sys, "frozen", False):
            if manual:
                self.window.log("[程序更新] 请在桌面 EXE 中检查更新")
            return
        source = self.source()
        if not source:
            self.status_action.setText("尚未设置发布源")
            if manual:
                self.edit_source()
            return
        self.status_action.setText("正在检查并准备更新")
        self.worker = UpdateWorker(source, sys.executable, self)
        self.worker.pending = self.pending
        self.install_action.setEnabled(False)
        self.worker.download_optional = manual or self.settings["enabled"]
        self.worker.policy_ready.connect(self.policy_received)
        self.worker.finished.connect(self.finished)
        self.worker.start()

    def finished(self):
        worker, self.worker = self.worker, None
        if worker.output is not None and not worker.cancelled:
            self.pending = worker.output
            U.atomic_json(Path(APP_DIR) / "app_updates" / "pending.json", {"request": str(self.pending)})
            self.install_action.setEnabled(True)
            self.status_action.setText("新版已就绪，退出后更新")
            self.window.log("[程序更新] 新版已校验，正常退出后自动安装；账号设置保持不变")
            if self.blocked:
                self.show_gate("当前版本已停用，新版已准备好")
        elif worker.error and not worker.cancelled:
            self.status_action.setText("更新检查未完成")
            self.window.log("[程序更新] " + worker.error)
            if not worker.policy_verified or self.blocked:
                self.set_blocked(True, "版本验证或下载未完成，请重试")
                self.show_gate("版本验证或下载未完成，请重试")
        else:
            self.status_action.setText("已是当前发布版本")
        worker.deleteLater()
        if self.window._closing:
            QtCore.QTimer.singleShot(0, self.window.close)

    def set_blocked(self, blocked, reason=""):
        self.blocked = bool(blocked)
        V.set_blocked(blocked, reason)

    def policy_received(self, policy):
        V.verify(policy)
        self.policy = policy
        if self.pending is not None:
            try:
                request = U.inspect_request(self.pending)
                if request.get("policy") != policy or request["manifest"] != policy["release"]:
                    self.pending = None
            except (OSError, ValueError, KeyError):
                self.pending = None
            self.install_action.setEnabled(self.pending is not None and self.worker is None)
        required = V.required(policy, AI.UPDATE_SEQUENCE)
        if required and not self.blocked:
            self.window.on_stop()
        self.set_blocked(required, "当前版本已停用，请安装指定版本" if required else "")
        if required:
            self.show_gate("当前版本已停用，正在准备更新")
        elif self._gate is not None:
            self._gate.hide()

    def show_gate(self, text):
        if self.window._closing:
            return
        if self._gate is None:
            self._gate = RequiredUpdateDialog(self)
        self._gate.message.setText(text)
        self._gate.install.setEnabled(self.pending is not None and self.worker is None)
        self._gate.retry.setEnabled(self.worker is None)
        self._gate.show()

    def mandatory_install(self):
        if self.pending is None or self.worker is not None or self.policy is None:
            return
        self.restart = True
        self._gate.hide()
        self.window._desktop.request_exit()

    def install_now(self):
        w = self.window
        if self.pending is None:
            return
        if self.worker is not None or self.policy is None:
            w.log("[程序更新] 请等待最新版本策略验证完成")
            return
        if w._operation_active(ignore_version=True) or w._other_window_active() or w.chk_care.isChecked():
            w.log("[程序更新] 请先结束任务或全天托管；新版会保留到退出时安装")
            return
        if QtWidgets.QMessageBox.question(w, "程序更新", "退出并安装新版，然后重新打开？",
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                QtWidgets.QMessageBox.No) != QtWidgets.QMessageBox.Yes:
            return
        self.restart = True
        w._desktop.request_exit()

    def prepare_close(self):
        self.timer.stop()
        if self.worker is not None:
            self.worker.stop()
            return False
        if (self.pending is not None and self.policy is not None
                and (self.settings["enabled"] or self.restart or self.blocked)):
            try:
                U.launch_helper(self.pending, restart=self.restart)
                self.pending = None
            except Exception as error:
                self.window.log("[程序更新] 安装未启动，保留下载包：" + type(error).__name__)
        return True


class RequiredUpdateDialog(QtWidgets.QDialog):
    def __init__(self, controller):
        super().__init__(controller.window)
        self.setWindowTitle("版本更新")
        self.setWindowModality(QtCore.Qt.ApplicationModal)
        self.setMinimumWidth(380)
        layout = QtWidgets.QVBoxLayout(self)
        self.message = QtWidgets.QLabel()
        self.message.setWordWrap(True)
        layout.addWidget(self.message)
        buttons = QtWidgets.QHBoxLayout()
        self.retry = QtWidgets.QPushButton("重试")
        self.retry.clicked.connect(lambda: controller.check(True))
        buttons.addWidget(self.retry)
        self.install = QtWidgets.QPushButton("更新并重启")
        self.install.clicked.connect(controller.mandatory_install)
        buttons.addWidget(self.install)
        exit_button = QtWidgets.QPushButton("退出")
        exit_button.clicked.connect(lambda: (self.hide(), controller.window._desktop.request_exit()))
        buttons.addWidget(exit_button)
        layout.addLayout(buttons)

    def reject(self):
        pass

    def closeEvent(self, event):
        event.ignore()
