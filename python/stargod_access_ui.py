"""Modal cloud verification using the main window's existing busy owner."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets

from config_dialog import SettingsDialog
import stargod_access as access


class PasswordWorker(QtCore.QThread):
    def __init__(self, password, parent):
        super().__init__(parent)
        self.password, self.output, self.error = password, False, ""

    def run(self):
        try:
            if not self.isInterruptionRequested():
                self.output = access.verify_password(self.password)
        except (ValueError, RuntimeError) as error:
            self.error = str(error)
        except Exception:
            self.error = "云端密码验证失败"
        finally:
            self.password = ""


class StarGodAccessDialog(SettingsDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.bot, self.client = parent.bot, parent.bot.cli
        self.socket, self.role = self.client.sock, deepcopy(self.bot.role)
        self._catalog_worker, self._cancelled, self.verified = None, False, False
        self.setWindowTitle("星神穿戴验证")
        self.setMinimumWidth(340)
        self.resize(380, 160)
        layout = QtWidgets.QVBoxLayout(self)
        form = QtWidgets.QFormLayout()
        self.password = QtWidgets.QLineEdit()
        self.password.setEchoMode(QtWidgets.QLineEdit.Password)
        self.password.setMaxLength(256)
        self.password.setPlaceholderText("星神穿戴密码")
        form.addRow("密码", self.password)
        layout.addLayout(form)
        self.status = QtWidgets.QLabel("")
        self.status.setWordWrap(True)
        layout.addWidget(self.status)
        buttons = QtWidgets.QDialogButtonBox(
            QtWidgets.QDialogButtonBox.Ok | QtWidgets.QDialogButtonBox.Cancel)
        self.verify_button = buttons.button(QtWidgets.QDialogButtonBox.Ok)
        self.verify_button.setText("验证")
        buttons.button(QtWidgets.QDialogButtonBox.Cancel).setText("取消")
        buttons.accepted.connect(self.verify)
        buttons.rejected.connect(self.reject)
        self.password.returnPressed.connect(self.verify)
        layout.addWidget(buttons)

    def live(self):
        owner = self._owner()
        return (not self._cancelled and owner is not None and not owner._closing
                and owner.bot is self.bot and self.bot.cli is self.client
                and self.client.sock is self.socket and self.bot.role == self.role)

    def verify(self):
        if self._catalog_worker is not None or not self.live():
            return
        password = self.password.text()
        if not password:
            self.status.setText("请输入星神穿戴密码")
            return
        self.password.clear()
        self.password.setEnabled(False)
        self.verify_button.setEnabled(False)
        self.status.setText("正在验证云端密码")
        worker = PasswordWorker(password, self)
        self._catalog_worker = worker
        worker.finished.connect(self.finished_verification)
        worker.start()

    def finished_verification(self):
        worker = self.sender()
        if worker is not self._catalog_worker:
            return
        self._catalog_worker = None
        if self.live() and not worker.isInterruptionRequested():
            self.verified = worker.output is True
            if self.verified:
                super().accept()
            else:
                self.status.setText(worker.error or "密码不正确")
                self.password.setEnabled(True)
                self.verify_button.setEnabled(True)
                self.password.setFocus()
        else:
            self.verified = False
            super().reject()
        worker.deleteLater()

    def reject(self):
        self.verified = False
        self.password.clear()
        super().reject()

    def result_params(self):
        return {}


def authorize(parent):
    dialog = StarGodAccessDialog(parent)
    try:
        return (dialog.exec_() == QtWidgets.QDialog.Accepted
                and dialog.verified and dialog.live())
    finally:
        dialog.deleteLater()
