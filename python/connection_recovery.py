"""Idle-only connection checks and bounded exact-role reconnection for Main."""

from copy import deepcopy
import time
from PyQt5 import QtCore

from saved_role_account import session_is_live


def role_key(role):
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("原角色身份缺失，未自动选角")
    return role["rid"], role["srv_id"]


def same_role(role, key):
    try:
        return role_key(role) == key
    except ValueError:
        return False


def reconnect_once(login, role, stopped):
    from offline_login3 import OfflineLogin
    import license_guard as LG
    key = role_key(role)
    fresh, bot = None, None
    try:
        fresh = OfflineLogin(login.account, login.password, channel=login.ch.id, log=lambda _: None)
        fresh.cancelled = stopped
        roles = fresh.fetch_roles(key[1])
        if stopped():
            raise RuntimeError("重连已停止")
        if not isinstance(roles, list):
            raise ValueError("登录未返回角色列表")
        matches = [row for row in roles if same_role(row, key)]
        if len(matches) != 1:
            raise ValueError("登录未返回原角色，未进入其他角色")
        bot = fresh.connect(matches[0])
        if bot is None:
            raise RuntimeError("重新进服失败")
        if stopped() or role_key(bot.role) != key or not session_is_live(bot):
            raise RuntimeError("重连已停止或原角色连接未确认")
        allowed, action, _ = LG.check(bot)
        if not allowed or action != "pass":
            raise ValueError("原角色未通过正常授权")
        return bot, fresh
    except Exception:
        if bot is not None:
            bot.close()
        elif fresh is not None and getattr(fresh, "_pending_cli", None) is not None:
            fresh._pending_cli.close()
        raise


class RecoveryWorker(QtCore.QThread):
    def __init__(self, bot, login, reconnect, parent):
        super().__init__(parent)
        self.bot, self.client = bot, bot.cli
        self.socket, self.role = self.client.sock, deepcopy(bot.role)
        self.login, self.reconnect = login, reconnect
        self.output, self.error, self.dead = None, "", False
        self.cancelled = False

    def cancel(self):
        self.cancelled = True
        self.requestInterruption()

    def stopped(self):
        return (self.cancelled or self.isInterruptionRequested() or self.bot.cli is not self.client
                or not same_role(self.bot.role, role_key(self.role)))

    def run(self):
        try:
            if self.stopped():
                return
            if self.reconnect:
                self.client.close()
                self.output = reconnect_once(self.login, self.role, self.stopped)
            else:
                # Lack of a heartbeat reply is not evidence that a socket is dead.
                if session_is_live(self.bot):
                    self.client.send(1199, {})
                    self.client.pump(seconds=1, quiet_break=.1, until=lambda command: command == 1199)
                self.dead = not session_is_live(self.bot)
        except OSError:
            self.dead = True
            self.error = "连接通信异常"
        except Exception as error:
            self.error = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        if self.stopped() and self.output is not None:
            self.output[0].close()
            self.output = None


class ConnectionRecovery(QtCore.QObject):
    def __init__(self, window):
        super().__init__(window)
        self.window, self.worker, self.target = window, None, None
        self.attempts, self.due, self.last_probe = 0, 0, time.monotonic()
        self.last_recovered, self.paused, self.manual = 0, False, False
        self.timer = QtCore.QTimer(self)
        self.timer.setInterval(3000)
        self.timer.timeout.connect(self.tick)
        self.timer.start()
        window.chk_reconnect.toggled.connect(self.enabled_changed)
        window.btn_reconnect.clicked.connect(self.retry)

    def bind(self, bot):
        login = getattr(bot, "ol", None)
        if (login is None or not getattr(login, "account", None)
                or not getattr(login, "password", None) or not getattr(login, "ch", None)):
            self.target = None
            return
        try:
            key = role_key(bot.role)
        except ValueError:
            self.target = None
            return
        self.target = (bot, login, key, self.window._connected_account)
        self.attempts, self.paused, self.manual = 0, False, False
        self.last_recovered = 0
        self.due = self.last_probe = time.monotonic()

    def forget(self):
        self.target = None
        self.stop()

    def stop(self):
        self.paused, self.manual = True, False
        if self.worker is not None:
            self.worker.cancel()

    def enabled_changed(self, enabled):
        if not enabled:
            self.stop()
        else:
            self.paused, self.attempts, self.due = False, 0, 0

    def retry(self):
        if self.worker is not None:
            return
        self.manual, self.paused, self.attempts, self.due = True, False, 0, 0
        self.tick()

    def eligible(self):
        w = self.window
        dialog = getattr(w, "_settings_dialog", None)
        cooperative = (dialog is not None
                       and callable(getattr(dialog, "recovery_ready", None))
                       and dialog.recovery_ready())
        busy = (w._operation_active(allow_settings=dialog) if cooperative else w._operation_active())
        if (self.target is None or self.paused or w._closing or busy
                or w._other_window_active() or getattr(getattr(w, "_desktop", None), "paused", False)
                or getattr(w, "_batch_queue", None) is not None or getattr(w, "_pending_batch_run", False)):
            return False
        bot, login, key, account = self.target
        panel = getattr(w, "_panel_win", None)
        if panel is not None:
            known = getattr(panel, "known_shared_sessions", lambda: [])()
            if any(other is not bot and getattr(getattr(other, "ol", None), "account", None)
                   == login.account for other in known):
                return False
        return (w.bot is bot and w._connected_account == account
                and account == (w.ed_account.text().strip(), w._cur_channel())
                and w.ed_password.text() == login.password and same_role(bot.role, key))

    def tick(self):
        w, now = self.window, time.monotonic()
        if self.worker is not None or not (w.chk_reconnect.isChecked() or self.manual):
            return
        if not self.eligible():
            return
        bot, login, key, account = self.target
        if getattr(w, "chk_care", None) is not None and w.chk_care.isChecked():
            return
        dead = not session_is_live(bot)
        if dead and self.last_recovered and now - self.last_recovered < 60 and not self.manual:
            self.paused = True
            w.lb_connection.setText("短时间再次掉线，自动重连已暂停")
            w.log("[连接] 重连后短时间再次断开，已暂停；请检查同账号游戏客户端")
            return
        if now < self.due or (not dead and not self.manual and now - self.last_probe < 30):
            return
        reconnect = dead or self.manual
        self.manual = False
        if reconnect:
            if self.attempts >= 3:
                self.paused = True
                w.lb_connection.setText("重连未成功，可点击立即重连")
                return
            self.attempts += 1
            w.log(f"[连接] 正在重连原角色（第{self.attempts}/3次）")
        self.last_probe = now
        worker = RecoveryWorker(bot, login, reconnect, self)
        worker.dialog = getattr(w, "_settings_dialog", None)
        self.worker = worker
        w.lb_connection.setText("正在重连原角色" if reconnect else "正在检查连接")
        w._busy(True)
        if worker.dialog is not None and callable(getattr(worker.dialog, "connection_checking", None)):
            worker.dialog.connection_checking(reconnect)
        worker.finished.connect(self.finished)
        worker.start()

    def finished(self):
        worker, w = self.sender(), self.window
        if worker is not self.worker:
            return
        valid = (not worker.cancelled and not worker.isInterruptionRequested() and not w._closing and not self.paused
                 and self.target is not None and w.bot is worker.bot
                 and worker.bot.cli is worker.client
                 and same_role(worker.bot.role, self.target[2])
                 and w._connected_account == self.target[3]
                 and (w.ed_account.text().strip(), w._cur_channel()) == self.target[3]
                 and w.ed_password.text() == worker.login.password)
        if valid and worker.output is not None:
            bot, login = worker.output
            w.login_obj = login
            w._on_roles([bot.role], w.cred, login)
            w._on_bot(bot, recovering=True)
            self.last_recovered = time.monotonic()
            w.lb_connection.setText("已重连；未重放中断操作")
            w.log("[连接] 原角色已重新进服；中断操作保留原结果，未自动重发")
            panel = getattr(w, "_panel_win", None)
            if panel is not None and not getattr(panel, "_owns_bot", True):
                attach = getattr(panel, "attach_bot", None)
                if callable(attach):
                    attach(bot)
            dialog = getattr(w, "_settings_dialog", None)
            if dialog is worker.dialog and dialog is not None:
                dialog.attach_bot(bot)
        elif worker.output is not None:
            worker.output[0].close()
        elif valid and worker.reconnect:
            self.due = time.monotonic() + (15 if self.attempts == 1 else 45)
            if self.attempts >= 3:
                self.paused = True
            w.lb_connection.setText("重连失败，稍后重试" if not self.paused else "重连已暂停，可手动重试")
            w.log("[连接] " + (worker.error or "未确认原角色连接"))
        elif valid:
            w.lb_connection.setText("连接已断开，等待自动重连" if worker.dead else "连接正常")
        self.worker = None
        worker.deleteLater()
        w._busy(getattr(w, "_settings_dialog", None) is not None)
        dialog = getattr(w, "_settings_dialog", None)
        if dialog is not None and callable(getattr(dialog, "connection_checked", None)):
            dialog.connection_checked()
        if valid and worker.dead and not worker.reconnect:
            QtCore.QTimer.singleShot(0, self.tick)
        if w._closing:
            QtCore.QTimer.singleShot(0, w.close)
