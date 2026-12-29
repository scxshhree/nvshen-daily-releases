#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""女神转生 脱机日常 —— GUI 版。

布局参考 `F:\\leixiaoyi`（雷小伊脱机日常）：
  ┌──────────────┬───────────────────────────────┬──────────────┐
  │ 账号 / 资源   │ 任务列表（勾选 / 状态列）        │ 信息面板      │
  │ 精灵背包      │                               │              │
  ├──────────────┴───────────────────────────────┴──────────────┤
  │ 日志输出                                                      │
  └──────────────────────────────────────────────────────────────┘

用法：
    python nvshen_gui.py
"""
import json
import os
import sys
import threading
import time
import traceback
from collections import deque

# ★ 发行版：路径相对模块位置（不再硬编码）
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets

from task_registry import (RESOURCE_FIELDS, load_config, load_saved_choices,
                           save_choices)
from daily_runtime import SIMPLE_DAILY_FLOW
import task_runner as TR
import gui_bridge as GB
import workspace_ui as WUI
from activity_discovery_ui import yield_activity_prefetch

# ★ ClickGUI 主题（用户要求：「UI 走 clickgui 吧…这个太素了」）
try:
    import theme as TH
except Exception:
    TH = None


def TH_C(name, default="#e6edf3"):
    """取主题色（`theme` 缺了时给默认值）。"""
    if TH is None:
        return default
    try:
        return TH.C.get(name, default)
    except Exception:
        return default
import app_info as AI
from session_log import SessionLog, redact


class Worker(GB.GuiTaskWorker):
    """任务执行线程（委托 gui_bridge.GuiTaskWorker，修掉两个 bug）。"""
    task_status = QtCore.pyqtSignal(str, str, str)
    finished_all = QtCore.pyqtSignal(dict)
    resources_ready = QtCore.pyqtSignal(dict)
    bag_ready = QtCore.pyqtSignal(dict)
    progress = QtCore.pyqtSignal(int, int)

    def __init__(self, keys, action="run", account=None, srv=None, cred=None,
                 parent=None, bot=None, params=None, formation=0):
        super().__init__(bot, keys, parent, params=params, formation=formation)
        self.action = action
        self.account = account
        self.srv = srv
        self.cred = cred
        self.bot = bot
        # 基类 status -> 旧的 task_status
        self.status.connect(lambda k, s, d: self.task_status.emit(k, s, d))
        # ★ 基类 done -> finished_all（之前漏了这条，导致 _on_done 永不触发）
        self.done.connect(self.finished_all.emit)

    def set_bot(self, bot):
        self.bot = bot


class LoginWorker(GB.GuiLoginWorker):
    """纯脱机登录/进服（委托 gui_bridge.GuiLoginWorker）。

    roles_ready 现在是 (roles, cred, login_obj) 三个参数。
    """
    pass


class MainWindow(QtWidgets.QMainWindow):
    _queued_log = QtCore.pyqtSignal(str)
    _config_status = QtCore.pyqtSignal(str)
    login_stage_finished = QtCore.pyqtSignal(str, bool)
    task_batch_finished = QtCore.pyqtSignal(str, dict)
    multi_batch_finished = QtCore.pyqtSignal(dict)

    def __init__(self):
        super().__init__()
        self._advanced_mode = False
        self._queued_log.connect(self.log, QtCore.Qt.QueuedConnection)
        self._config_status.connect(self._show_config_status,
                                    QtCore.Qt.QueuedConnection)
        self.setWindowTitle(
            f"{AI.APP_NAME}  v{AI.VERSION} ({AI.BUILD})")
        if TH:
            pm = TH.load_asset("_sliced/common/common_common_90074.png")
            if pm is not None:
                self.setWindowIcon(QtGui.QIcon(pm))
        self.resize(1360, 880)
        self.tasks = TR.build_tasks()
        self.cfg = load_config()
        self.state = load_saved_choices()
        self.worker = None
        self.lw = None                 # 登录线程
        self.bot = None                # ★ 已进服的 bot（跑任务用）
        self.login_obj = None          # ★ 登录器实例（进服时复用会话）
        self._login_active = False
        self._login_workers = []
        self._login_error = ""
        self._login_input = ("", "", "")
        self._stop_login = False
        self._connected_account = None
        self._worker_mode = None
        self._pending_worker_results = None
        self._last_daily_result = None
        self._last_dashboard_result = None
        self._detail_target = None
        self._busy_controls = []
        self._closing = False
        self.roles = []
        self.cred = {}
        self.bot_role = None
        self.multi_worker = None       # ★ 多开线程
        self._multi_active = False
        self._multi_mode = None
        self._pending_multi_results = None
        self._last_multi_results = {}
        self._multi_logs = {}
        self._multi_details = {}
        self._multi_detail_secrets = ()
        # ★ 日志缓冲（120ms 一批，防 GUI 卡顿）
        self._log_buf = []
        self._log_buf_dash = []
        self._log_timer = None
        self._session_log = None
        self._session_log_error = None
        try:
            self._session_log = SessionLog(AI.LOG_DIR)
            self.destroyed.connect(
                lambda _=None, sink=self._session_log: sink.close())
        except OSError as exc:
            self._session_log_error = type(exc).__name__
        self.log(f"[启动] {AI.version_string()}  PID={os.getpid()}")
        if self._session_log is not None:
            self.log(f"[日志] {self._session_log.path}")
        else:
            self.log(f"[日志] 无法自动保存：{self._session_log_error}；"
                     "仍可手动保存界面日志")
        # ★ 任务参数与阵容方案（可在「日常设置 / 战斗配置」里改）
        import task_config as _TC
        from maintenance_tools import rollback_restore
        rollback_restore(HERE)
        self.params = _TC.load_params()
        self.formation_no = int(self.state.get("formation_no") or 0)
        self._build_ui()
        self._restore_state()
        self._init_scheduler()
        self._health_log = None
        self._health_timer = QtCore.QTimer(self)
        self._health_timer.setInterval(60000)
        self._health_timer.timeout.connect(self._sample_care_health)
        self._health_timer.start()
        from desktop_runtime import DesktopController
        self._desktop = DesktopController(self)
        from connection_recovery import ConnectionRecovery
        self._recovery = ConnectionRecovery(self)
        from activity_discovery_ui import ActivityDiscoveryController
        self._activity_discovery = ActivityDiscoveryController(self)
        from maintenance_ui import MaintenanceController
        self._maintenance = MaintenanceController(self, self._desktop.maintenance_menu)
        from app_update_ui import AppUpdateController
        self._app_update = AppUpdateController(self, self._desktop.maintenance_menu)
        # ★★★ 授权门禁（用户要求：防止白嫖/敌对使用）
        #   挂到 Runner.run_task 上：黑名单/未授权 → 拒绝 或 喂假完成
        try:
            # ★ 先拉远程配置（改文档即生效），再装门禁
            import license_remote as _LR
            if _LR.urls():
                _rc, _src = _LR.fetch(log=self.log)
                self.log(f"[授权] 远程配置来自 {_src}")
            import license_guard as _LG
            if _LG.install(log=self.log):
                self.log(f"[授权] {_LG.summary()}")
        except Exception as _e:
            self.log(f"[授权] 门禁未启用（{type(_e).__name__}）："
                     f"{_e}\n{traceback.format_exc()}")
        # ★★★ 客户端配置自动同步（检测游戏更新）——用户要求
        #     「每次更新都让框架自动捕获更新一波」
        #   后台线程，不卡 UI；无更新静默，有更新写日志 + 状态栏提示
        try:
            self._check_config_update()
        except Exception:
            pass

    # ---------- ★★★ 游戏配置自动同步 ----------
    def _check_config_update(self):
        """启动时检查游戏配置有没有更新（后台线程，不阻塞 UI）。

        ★ 背景（用户诉求）：
          「那你能做到每次更新都让框架自动捕获更新一波吗」
          「我之前想要你写的就是这种框架，自动更新适配的」

        ★ 做法：
          `config_sync.check()` 比对 `src_lua/config/*.lua` 的指纹和
          抽出来的「权威名字表」，有变化就报告改了哪些名字/等级门。
          · 无更新 ⇒ 完全静默（不打扰）
          · 有更新 ⇒ 日志列出变化 + 状态栏提示
        """
        import threading

        def _work():
            try:
                import config_sync as CS
                rep = CS.check(verbose=False)
                if rep.get("changed"):
                    txt = rep.get("report") or ""
                    for ln in txt.splitlines():
                        if ln.strip():
                            self.log("[配置更新] " + ln.strip())
                    self._config_status.emit("★ 游戏配置有更新（看日志）")
                    # 接受本次更新（重建快照），避免每次都报同一条
                    try:
                        CS.accept()
                    except Exception:
                        pass
            except Exception as _e:
                self.log(f"[配置更新] 检查失败 {type(_e).__name__}: {_e}")

        threading.Thread(target=_work, daemon=True).start()

    @QtCore.pyqtSlot(str)
    def _show_config_status(self, text):
        label = getattr(self, "lb_multi_sum", None)
        if label is not None:
            label.setText(text)

    # ---------- ★ 定时任务（对标参考工具的「时钟」按钮）----------
    def _init_scheduler(self):
        """启动定时任务调度器。

        ★ 参考工具底部有个时钟图标按钮做定时任务，我们之前没有。
        调度器每 30 秒 tick 一次，到点就按配置跑任务。
        """
        self.sched = None
        try:
            import scheduler as SCH
            self.sched = SCH.Scheduler(on_due=self._on_schedule_due, on_ready=self._schedule_ready)
            self.sched.start()
            n = len([s for s in self.sched.schedules if s.get("enabled")])
            if n:
                self.log(f"[定时] 已启动，{n} 个启用的定时任务")
        except Exception as e:
            self.log(f"[定时] 启动失败（不影响其它功能）: {type(e).__name__}")
        self._init_care()

    def _init_care(self):
        from unattended_runtime import CareState
        self._care_plan = None
        self._care_state = None
        self._care_timer = QtCore.QTimer(self)
        self._care_timer.setInterval(30000)
        self._care_timer.timeout.connect(self._care_tick)
        try:
            import care_settings as CS
            self._care_settings = CS.load_settings(self.params)
            self.chk_dispatch_diamonds.setChecked(self._care_settings["dispatch"]["diamond_refresh"])
            self._care_state = CareState()
            if self._care_state.value["enabled"]:
                self._care_state.acquire()
                self.chk_care.blockSignals(True)
                self.chk_care.setChecked(True)
                self.chk_care.blockSignals(False)
                self.lb_care.setText("等待轮巡")
                self._care_timer.start()
                QtCore.QTimer.singleShot(1000, self._care_tick)
        except Exception as error:
            self.lb_care.setText("托管待检查")
            self.log("[托管] " + str(error))

    def _toggle_care(self, enabled):
        from unattended_runtime import CareState
        try:
            import care_settings as CS
            if enabled:
                self._care_settings = CS.load_settings(self.params)
            state = getattr(self, "_care_state", None)
            if state is None:
                self._care_state = state = CareState()
            state.enable(enabled)
            timer = getattr(self, "_care_timer", None)
            if timer is None:
                self._care_timer = timer = QtCore.QTimer(self)
                timer.setInterval(30000)
                timer.timeout.connect(self._care_tick)
            if enabled:
                timer.start()
                self.lb_care.setText("等待轮巡")
                QtCore.QTimer.singleShot(0, self._care_tick)
            else:
                timer.stop()
                self.lb_care.setText("已关闭")
                if getattr(self, "_care_plan", None) is not None and self._multi_active:
                    self.multi_worker.stop()
        except Exception as error:
            self.chk_care.blockSignals(True)
            self.chk_care.setChecked(False)
            self.chk_care.blockSignals(False)
            if getattr(self, "_care_timer", None) is not None:
                self._care_timer.stop()
            self.lb_care.setText("托管待检查")
            self.log("[托管] " + str(error))

    def _edit_care(self):
        if self._closing or self._operation_active() or self._other_window_active():
            return
        import care_settings as CS
        from care_dialog import CareSettingsDialog
        from unattended_runtime import CareState
        self._care_configuring = True
        self._care_cancelled = False
        self._busy(True)
        dialog = None
        try:
            state = getattr(self, "_care_state", None)
            if state is None:
                self._care_state = state = CareState()
            state.acquire()
            token = CS.fingerprint()
            from account_dialog import load_accounts
            dialog = CareSettingsDialog(CS.load_settings(self.params), self, accounts=load_accounts())
            self._care_dialog = dialog
            if (dialog.exec_() == QtWidgets.QDialog.Accepted
                    and not self._closing and not self._care_cancelled):
                self._care_settings = CS.save_settings(dialog.result_settings(), token)
                self.chk_dispatch_diamonds.setChecked(self._care_settings["dispatch"]["diamond_refresh"])
                self.log("[托管] 细则已保存，下轮按新设置执行")
        except Exception as error:
            self.log("[托管设置] 未保存：" + str(error))
        finally:
            self._care_dialog = None
            if dialog is not None:
                dialog.deleteLater()
            self._care_configuring = False
            self._busy(False)

    def _care_tick(self):
        state = getattr(self, "_care_state", None)
        if (state is None or not self.chk_care.isChecked() or self._closing
                or getattr(getattr(self, "_desktop", None), "paused", False)
                or self._operation_active() or self._other_window_active()):
            return
        try:
            from account_dialog import load_accounts
            import care_settings as CS
            self._care_settings = CS.load_settings(self.params)
            plan = state.plan(load_accounts(), settings=self._care_settings)
            if plan is None:
                blocked = sum(any(row.get(field) in ("reserved", "blocked")
                                  for field in ("daily_state", "maintenance_state", "goldtouch_state",
                                                "gem_state", "interstellar_state", "labyrinth_state"))
                              for row in state.value["roles"].values())
                self.lb_care.setText(f"等待轮巡 · {blocked}号待检查" if blocked else "等待轮巡")
                return
            before = state.begin(plan)
            self._care_plan = plan
            started = self._start_multi(daily_mode=plan["kind"] == "daily", care_plan=plan)
            if not started and not self._multi_active:
                self._care_plan = None
                state.commit(before)
                self.lb_care.setText("等待空闲")
        except Exception as error:
            self._care_timer.stop()
            self.lb_care.setText("托管待检查")
            self.log("[托管] 本轮未继续：" + str(error))

    def _care_finished(self, results):
        plan = getattr(self, "_care_plan", None)
        if plan is None:
            return
        self._care_plan = None
        try:
            self._care_state.finish(plan, results)
            self.lb_care.setText("等待轮巡" if self.chk_care.isChecked() else "已关闭")
        except Exception as error:
            self._care_timer.stop()
            self.lb_care.setText("托管待检查")
            self.log("[托管] 结果保存失败，保留预留记录：" + str(error))

    def _sample_care_health(self):
        try:
            from care_health import HealthLog
            if self._health_log is None:
                self._health_log = HealthLog(AI.LOG_DIR)
            self._health_log.sample(self)
        except Exception as error:
            self._health_timer.stop()
            self.log("[运行记录] 采样停止：" + type(error).__name__)

    def _show_care_status(self):
        from care_status_ui import CareStatusDialog
        dialog = getattr(self, "_care_status_dialog", None)
        if dialog is None:
            dialog = CareStatusDialog(self)
            self._care_status_dialog = dialog
            dialog.finished.connect(lambda _: setattr(self, "_care_status_dialog", None))
        else:
            dialog.refresh()
        dialog.show()
        dialog.raise_()
        dialog.activateWindow()

    def _reconcile_care(self, account, kind):
        if self._closing or self._operation_active() or self._other_window_active():
            self.log("[核查] 当前操作尚未结束，请空闲后查询")
            return
        from copy import deepcopy
        from account_dialog import load_accounts
        from care_reconcile import ReconcileWorker
        from unattended_runtime import account_key, CareState
        current = [row for row in load_accounts() if account_key(row) == account_key(account)]
        if len(current) != 1:
            return
        state = getattr(self, "_care_state", None)
        if state is None:
            self._care_state = state = CareState()
        state.acquire()
        # Drop an existing same-account session before the independent read-only login.
        panel = getattr(self, "_panel_win", None)
        if panel is not None and not getattr(panel, "_closed", False) and not panel.do_logout():
            return
        if self.bot is not None:
            self.bot.close()
            self.bot = None
        pending = getattr(self.login_obj, "_pending_cli", None)
        if pending is not None:
            pending.close()
        self.login_obj = None
        self.roles = []
        self.lst_roles.clear()
        self._connected_account = None
        self._reset_session_display()
        worker = ReconcileWorker(current[0], kind, state.value["roles"].get(account_key(account), {}), self)
        worker.accounts_before = deepcopy(load_accounts())
        self._care_reconciler = worker
        self._busy(True)
        worker.finished.connect(self._care_reconcile_finished)
        try:
            worker.start()
        except Exception:
            if not worker.isRunning():
                self._care_reconciler = None
                self._busy(False)
            raise

    def _care_reconcile_finished(self):
        worker = self._care_reconciler
        try:
            from account_dialog import load_accounts
            from care_reconcile import apply_result
            if worker.cancelled or worker.isInterruptionRequested() or self._closing:
                return
            if worker.accounts_before != load_accounts():
                raise RuntimeError("账号资料已变化，未应用核查结果")
            result = worker.result or {"error": "核查没有返回结果"}
            if result.get("error"):
                raise RuntimeError(result["error"])
            apply_result(self._care_state, worker.account, result)
            self.log("[核查] " + result["detail"])
        except Exception as error:
            self.log("[核查] " + str(error))
        finally:
            self._care_reconciler = None
            worker.deleteLater()
            self._busy(False)
            dialog = getattr(self, "_care_status_dialog", None)
            if dialog is not None:
                dialog.refresh()

    def _schedule_keys(self, schedule):
        from task_registry import automatic_task_keys
        keys = schedule.get("tasks") or self.checked_keys()
        if (not isinstance(keys, list) or not keys
                or any(not isinstance(key, str) or key not in self.tasks for key in keys)
                or len(set(keys)) != len(keys) or automatic_task_keys(keys) != keys):
            raise ValueError("定时任务含未知、重复或不允许自动执行的项目")
        return list(keys)

    def _schedule_ready(self, schedule):
        if (self._closing or self._operation_active() or self._other_window_active() or self.bot is None
                or getattr(getattr(self, "_desktop", None), "paused", False)):
            return False
        if self._connected_account != (self.ed_account.text().strip(), self._cur_channel()):
            return False
        try:
            from account_dialog import load_accounts
            from saved_role_account import select_primary_role, session_is_live
            if not session_is_live(self.bot):
                return False
            username, channel = self._connected_account
            saved = [row for row in load_accounts()
                     if row.get("account") == username and (row.get("channel") or "gjx") == channel]
            if (len(saved) != 1 or saved[0].get("enabled") is not True
                    or not saved[0].get("primary_role")):
                return False
            select_primary_role([self.bot.role], saved[0]["primary_role"])
            accounts = schedule.get("accounts", [])
            if not isinstance(accounts, list) or (accounts and accounts != [self._connected_account[0]]):
                raise ValueError("定时指定账号不是当前会话；未自动切号或使用其它角色")
            keys = self._schedule_keys(schedule)
            import spend_guard
            if spend_guard.audit(keys, self.params):
                raise ValueError("定时任务包含需确认消费的项目，请手动执行")
        except Exception:
            return False
        return True

    def _on_schedule_due(self, s, reason=""):
        """Dispatch without changing selection or persisting temporary choices."""
        if not self._schedule_ready(s):
            self.log("[定时] 会话忙碌、账号不符或任务需手动确认，本次未启动")
            return False
        keys = self._schedule_keys(s)
        self.log(f"[定时] 触发「{s.get('name') or '定时任务'}」：{reason}")
        from copy import deepcopy
        options = deepcopy(self.params)
        if "endless2" in keys or "endless" in keys:
            options.setdefault("endless2", {}).update(daily_only=True, resume_only=False)
        started = self._start_worker(keys, action="schedule", params=options)
        return bool(started or (self._worker_mode == "schedule"
                               and self.worker is not None and self.worker.isRunning()))

    def _check_only(self, keys):
        """只勾选指定的任务 key。"""
        want = set(keys)
        for _cat, tb in getattr(self, "tables", {}).items():
            for r in range(tb.rowCount()):
                it = tb.item(r, 0)
                if not it:
                    continue
                k = it.data(QtCore.Qt.UserRole)
                it.setCheckState(QtCore.Qt.Checked if k in want
                                 else QtCore.Qt.Unchecked)

    # ---------- ★★★ 游戏数据查询窗口（协议驱动，只读）----------
    @yield_activity_prefetch
    def on_public_profile(self):
        if self._closing or self._operation_active() or self._other_window_active():
            return
        if (self.bot is None or self._connected_account !=
                (self.ed_account.text().strip(), self._cur_channel())):
            QtWidgets.QMessageBox.information(self, "玩家公开资料", "请先连接当前选中的角色")
            return
        from public_profile_ui import PublicProfileDialog
        dialog = PublicProfileDialog(self)
        dialog.exec_()
        dialog.deleteLater()

    @yield_activity_prefetch
    def on_stargod_equipment(self):
        if not self._advanced_mode:
            return
        if self._closing or self._operation_active() or self._other_window_active():
            return
        if (self.bot is None or self._connected_account !=
                (self.ed_account.text().strip(), self._cur_channel())):
            QtWidgets.QMessageBox.information(self, "星神穿戴", "请先连接当前选中的角色")
            return
        from stargod_access_ui import authorize
        if not authorize(self):
            return
        from stargod_equipment_ui import StarGodEquipmentDialog
        dialog = StarGodEquipmentDialog(self)
        dialog.exec_()
        dialog.deleteLater()

    def _enable_advanced_mode(self):
        if self._advanced_mode:
            return
        self._advanced_mode = True
        self._stargod_equipment_action.setVisible(True)
        self.statusBar().showMessage("高级模式已开启", 5000)

    @yield_activity_prefetch
    def on_holy_refine(self):
        if self._closing or self._operation_active() or self._other_window_active():
            return
        if (self.bot is None or self._connected_account !=
                (self.ed_account.text().strip(), self._cur_channel())):
            QtWidgets.QMessageBox.information(self, "戰體洗練", "请先连接当前选中的角色")
            return
        from holy_refine_ui import HolyRefineDialog
        dialog = HolyRefineDialog(self)
        dialog.exec_()
        dialog.deleteLater()

    @yield_activity_prefetch
    def on_game_panels(self):
        """打开「游戏数据窗口」—— 伙伴/背包/排行榜/角色 只读查询。

        ★ 不加载美术资源，纯协议收包 + Qt 表格 ⇒ 内存占用极小。
        """
        if self._operation_active():
            return
        try:
            import panel_window as PW
            w = getattr(self, "_panel_win", None)
            if w is not None and getattr(w, "_closed", False):
                w.deleteLater()
                self._panel_win = w = None
            if w is not None:
                try:
                    if not w._owns_bot and self.bot is not None and w._bot is not self.bot:
                        w.attach_bot(self.bot)
                    w.show(); w.raise_(); w.activateWindow(); return
                except Exception:
                    pass
            identity = self._connected_account or ("", "")
            w = PW.GamePanels(account=identity[0] or None, channel=identity[1] or None,
                              session_provider=lambda: [self.bot])
            try:
                bot = self.bot
                if bot is not None:
                    w.attach_bot(bot)
            except Exception as error:
                self.log("[数据窗口] 未接入当前会话：" + str(error))
            self._panel_win = w
            w.show()
        except Exception as e:
            self.log(f"打开游戏数据窗口失败：{type(e).__name__}: {e}")

    # ---------- ★★★ 授权门禁（角色验证 / 黑名单 / 假完成）----------
    def on_license(self):
        """打开授权门禁管理对话框。"""
        if getattr(sys, "frozen", False):
            import license_guard as LG
            QtWidgets.QMessageBox.information(self, "授权状态", LG.summary())
            return
        try:
            import license_dialog as LD
            LD.LicenseDialog(self).exec_()
        except Exception as e:
            QtWidgets.QMessageBox.critical(
                self, "错误", f"打开授权门禁失败：{type(e).__name__}: {e}")


    def on_scheduler(self):
        """打开定时任务配置窗口。"""
        try:
            import scheduler as SCH
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "打不开", f"缺 scheduler：{e}")
            return
        dlg = QtWidgets.QDialog(self)
        dlg.setWindowTitle("定时任务 —— 到点自动跑日常")
        dlg.resize(760, 520)
        v = QtWidgets.QVBoxLayout(dlg)

        v.addWidget(QtWidgets.QLabel(
            "到点自动执行已勾选的任务。daily = 每天某时刻（可选只在某几天）；"
            "interval = 每隔 N 分钟。"))

        tb = QtWidgets.QTableWidget(0, 7)
        tb.setHorizontalHeaderLabels(
            ["启用", "名称", "方式", "时间/间隔", "下次", "派发", "任务"])
        tb.horizontalHeader().setStretchLastSection(True)
        for c, w in ((0, 45), (1, 130), (2, 60), (3, 110), (4, 130),
                     (5, 50)):
            tb.setColumnWidth(c, w)
        tb.verticalHeader().setVisible(False)
        v.addWidget(tb, 1)

        def reload():
            ss = SCH.load_schedules()
            tb.blockSignals(True)
            tb.setRowCount(0)
            for s in ss:
                i = tb.rowCount()
                tb.insertRow(i)
                chk = QtWidgets.QTableWidgetItem()
                chk.setFlags(QtCore.Qt.ItemIsUserCheckable
                             | QtCore.Qt.ItemIsEnabled)
                chk.setCheckState(QtCore.Qt.Checked if s.get("enabled")
                                  else QtCore.Qt.Unchecked)
                chk.setData(QtCore.Qt.UserRole, s.get("id"))
                tb.setItem(i, 0, chk)
                tb.setItem(i, 1, QtWidgets.QTableWidgetItem(s.get("name")))
                mode = s.get("mode") or "daily"
                tb.setItem(i, 2, QtWidgets.QTableWidgetItem(
                    "每天" if mode == "daily" else "间隔"))
                if mode == "daily":
                    ds = "".join(SCH.WEEK[d][1] for d in (s.get("days") or [])
                                 if type(d) is int and 0 <= d <= 6)
                    when = f"{s.get('time')}（{ds}）"
                else:
                    when = f"{s.get('interval_min')} 分钟"
                tb.setItem(i, 3, QtWidgets.QTableWidgetItem(when))
                tb.setItem(i, 4, QtWidgets.QTableWidgetItem(
                    SCH.next_run(s)))
                count = QtWidgets.QTableWidgetItem(str(s.get("run_count") or 0))
                state = {"reserved": "启动预留待检查", "unknown": "启动结果未确认，已暂停自动派发",
                         "started": "已启动", "not_started": "未启动"}.get(s.get("dispatch_state"), "尚未派发")
                count.setToolTip(f"{state}；派发次数不代表任务成功次数")
                tb.setItem(i, 5, count)
                tb.setItem(i, 6, QtWidgets.QTableWidgetItem(
                    "、".join(self.tasks[key].name if key in self.tasks else "未知任务"
                             for key in (s.get("tasks") or [])) or "（全部已勾选）"))
            tb.blockSignals(False)
            return ss

        def toggle(item):
            if item.column() != 0:
                return
            ss = SCH.load_schedules()
            sid = item.data(QtCore.Qt.UserRole)
            on = item.checkState() == QtCore.Qt.Checked
            for s in ss:
                if s.get("id") == sid:
                    s["enabled"] = on
            SCH.save_schedules(ss)
            if getattr(self, "sched", None):
                self.sched.reload()
            self.log(f"[定时] {'启用' if on else '停用'} id={sid}")

        tb.itemChanged.connect(toggle)

        h = QtWidgets.QHBoxLayout()
        b_add = QtWidgets.QPushButton("新增")
        b_del = QtWidgets.QPushButton("删除选中")
        b_edit = QtWidgets.QPushButton("编辑…")
        b_test = QtWidgets.QPushButton("立即试跑")
        h.addWidget(b_add)
        h.addWidget(b_edit)
        h.addWidget(b_del)
        h.addWidget(b_test)
        h.addStretch(1)
        b_close = QtWidgets.QPushButton("关闭")
        b_close.clicked.connect(dlg.accept)
        h.addWidget(b_close)
        v.addLayout(h)

        def selected_id():
            rows = {i.row() for i in tb.selectedIndexes()}
            if not rows:
                return None
            it = tb.item(sorted(rows)[0], 0)
            return it.data(QtCore.Qt.UserRole) if it else None

        def on_add():
            ss = SCH.load_schedules()
            SCH.add_schedule(ss, name=f"定时任务{len(ss) + 1}")
            SCH.save_schedules(ss)
            if getattr(self, "sched", None):
                self.sched.reload()
            reload()

        def on_del():
            sid = selected_id()
            if sid is None:
                return
            ss = [s for s in SCH.load_schedules() if s.get("id") != sid]
            SCH.save_schedules(ss)
            if getattr(self, "sched", None):
                self.sched.reload()
            reload()

        def on_edit():
            sid = selected_id()
            if sid is None:
                return
            ss = SCH.load_schedules()
            cur = next((s for s in ss if s.get("id") == sid), None)
            if not cur:
                return
            self._edit_schedule(dlg, cur)
            SCH.save_schedules(ss)
            if getattr(self, "sched", None):
                self.sched.reload()
            reload()

        def on_test():
            sid = selected_id()
            ss = SCH.load_schedules()
            cur = next((s for s in ss if s.get("id") == sid), None)
            if not cur:
                QtWidgets.QMessageBox.information(dlg, "提示", "先选一条")
                return
            r = SCH.due_reason(cur)
            if not r:
                QtWidgets.QMessageBox.information(
                    dlg, "现在不会触发",
                    f"「{cur.get('name')}」此刻不满足条件。\n"
                    f"下次：{SCH.next_run(cur)}")
                return
            if QtWidgets.QMessageBox.question(
                    dlg, "确认", f"立即跑「{cur.get('name')}」？\n原因：{r}"
                    ) == QtWidgets.QMessageBox.Yes:
                if not self._schedule_ready(cur):
                    self.log("[定时] 当前会话不满足执行条件，未记作已跑")
                    return
                self.sched.reload()
                self.sched.tick(schedule_id=sid)
                reload()

        b_add.clicked.connect(on_add)
        b_del.clicked.connect(on_del)
        b_edit.clicked.connect(on_edit)
        b_test.clicked.connect(on_test)

        reload()
        dlg.exec_()

    def _edit_schedule(self, parent, s):
        """编辑一条定时任务。"""
        import scheduler as SCH
        dlg = QtWidgets.QDialog(parent)
        dlg.setWindowTitle("编辑定时任务")
        dlg.resize(460, 380)
        f = QtWidgets.QFormLayout(dlg)

        ed_name = QtWidgets.QLineEdit(s.get("name") or "")
        f.addRow("名称", ed_name)

        cb_mode = QtWidgets.QComboBox()
        cb_mode.addItem("每天某时刻", "daily")
        cb_mode.addItem("每隔 N 分钟", "interval")
        cb_mode.setCurrentIndex(0 if (s.get("mode") or "daily") == "daily"
                                else 1)
        f.addRow("方式", cb_mode)

        ed_time = QtWidgets.QLineEdit(s.get("time") or "08:00")
        ed_time.setPlaceholderText("HH:MM，如 08:00")
        f.addRow("时间", ed_time)

        sp_int = QtWidgets.QSpinBox()
        sp_int.setRange(1, 1440)
        sp_int.setValue(int(s.get("interval_min") or 120))
        sp_int.setSuffix(" 分钟")
        f.addRow("间隔", sp_int)

        # 星期
        w = QtWidgets.QWidget()
        wh = QtWidgets.QHBoxLayout(w)
        wh.setContentsMargins(0, 0, 0, 0)
        chks = []
        for i, nm in enumerate(SCH.WEEK):
            c = QtWidgets.QCheckBox(nm[1])
            c.setChecked(i in (s.get("days") or []))
            wh.addWidget(c)
            chks.append(c)
        f.addRow("星期", w)

        cb_catch = QtWidgets.QCheckBox("过点后补跑（3 小时内）")
        cb_catch.setChecked(bool(s.get("catch_up")))
        f.addRow("", cb_catch)

        task_list = QtWidgets.QListWidget()
        task_list.setObjectName("scheduleTasks")
        from task_registry import automatic_task_keys
        for key in automatic_task_keys(self.tasks):
            item = QtWidgets.QListWidgetItem(self.tasks[key].name)
            item.setData(QtCore.Qt.UserRole, key)
            item.setFlags(item.flags() | QtCore.Qt.ItemIsUserCheckable)
            item.setCheckState(QtCore.Qt.Checked if key in (s.get("tasks") or []) else QtCore.Qt.Unchecked)
            task_list.addItem(item)
        f.addRow("任务（空选沿用当前勾选）", task_list)

        bb = QtWidgets.QDialogButtonBox(
            QtWidgets.QDialogButtonBox.Ok | QtWidgets.QDialogButtonBox.Cancel)
        bb.accepted.connect(dlg.accept)
        bb.rejected.connect(dlg.reject)
        f.addRow(bb)

        def sync_mode():
            daily = cb_mode.currentData() == "daily"
            ed_time.setEnabled(daily)
            sp_int.setEnabled(not daily)
            for c in chks:
                c.setEnabled(daily)
            cb_catch.setEnabled(daily)

        cb_mode.currentIndexChanged.connect(sync_mode)
        sync_mode()

        if dlg.exec_() == QtWidgets.QDialog.Accepted:
            try:
                SCH._clock({"time": ed_time.text().strip() or "08:00"})
            except ValueError as error:
                QtWidgets.QMessageBox.warning(parent, "时间无效", str(error))
                return s
            s["name"] = ed_name.text().strip() or "定时任务"
            s["mode"] = cb_mode.currentData()
            s["time"] = ed_time.text().strip() or "08:00"
            s["interval_min"] = sp_int.value()
            s["days"] = [i for i, c in enumerate(chks) if c.isChecked()]
            s["catch_up"] = cb_catch.isChecked()
            ks = [task_list.item(i).data(QtCore.Qt.UserRole) for i in range(task_list.count())
                  if task_list.item(i).checkState() == QtCore.Qt.Checked]
            s["tasks"] = ks
        return s

    # ---------- ★ 游戏内容窗口（复刻参考工具：伙伴/背包/养成/布阵）----------
    @yield_activity_prefetch
    def on_content(self, tab=0, formation_mode=None):
        """打开「游戏内容」窗口。

        对标参考工具雷小伊的内容浏览：伙伴图鉴 / 背包 / 养成 / 布阵。
        依赖 content_view（缺了会提示，不影响主界面）。
        """
        if self._operation_active() or self._other_window_active():
            return
        try:
            from content_view import ContentTabs, ContentWindow
        except Exception as e:
            QtWidgets.QMessageBox.warning(
                self, "打不开", f"缺 content_view 模块：{e}")
            return
        if getattr(self, "content_win", None) is None:
            self.content_win = ContentWindow(self)
            self.content_win.setWindowFlags(QtCore.Qt.Widget)
            self.content_win.setWindowTitle(
                "游戏内容 —— 伙伴 / 背包 / 养成 / 布阵")
            self.content_win.resize(1020, 700)
            lay = QtWidgets.QVBoxLayout(self.content_win)
            self.content_tabs = ContentTabs(
                self.content_win,
                get_bot=lambda: getattr(self, "bot", None),
                log=self.log, operation_owner=self)
            self.content_win.tabs = self.content_tabs
            lay.addWidget(self.content_tabs, 1)
            h = QtWidgets.QHBoxLayout()
            b = QtWidgets.QPushButton("全部刷新")
            b.setToolTip("重新拉取伙伴 / 背包 / 阵容")
            b.clicked.connect(self.content_tabs.refresh_all)
            self.btn_content_refresh_all = b
            h.addWidget(b)
            b3 = QtWidgets.QPushButton("只刷伙伴")
            b3.clicked.connect(self.content_tabs.refresh_partners)
            self.btn_content_refresh_partners = b3
            h.addWidget(b3)
            h.addStretch(1)
            self.lb_content = QtWidgets.QLabel("")
            self.lb_content.setStyleSheet("color:#666;")
            h.addWidget(self.lb_content)
            self.content_win.refresh_controls = [b, b3]
            stop = QtWidgets.QToolButton()
            stop.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserStop))
            stop.setToolTip("停止游戏内容查询")
            stop.setEnabled(False)
            stop.clicked.connect(self.content_tabs.request_stop_work)
            self.content_win.stop_button = stop
            h.addWidget(stop)
            lay.addLayout(h)
            self.game_layout.addWidget(self.content_win)
            self.game_empty.hide()
            WUI.polish_tree(self.content_win)
        self.content_win._content_closing = False
        self.content_tabs.setCurrentIndex(tab)
        if tab == 3 and formation_mode is not None:
            index = self.content_tabs.p_form.cb_mode.findData(formation_mode)
            if index < 0:
                self.lb_content.setText("布阵玩法未确认，未查询")
                return
            self.content_tabs.p_form.cb_mode.setCurrentIndex(index)
        self.content_win.show()
        self.main_tabs.setCurrentIndex(3)
        if not getattr(self, "bot", None):
            try:
                self.lb_content.setText(
                    "⚠️ 未进服 —— 先登录并连接进服"
                    "（图鉴 / 日程不需要进服）")
            except Exception:
                pass
            # ★ 图鉴/日程是纯本地的，未进服也刷
            for p in ("p_codex", "p_sched"):
                try:
                    getattr(self.content_tabs, p).refresh()
                except Exception:
                    pass
            return
        try:
            self.lb_content.setText("加载中…")
            if tab == 3:
                self.content_tabs.p_form.refresh()
            elif tab == 0:
                self.content_tabs.refresh_partners()
            elif tab == 1:
                self.content_tabs.p_bag.refresh()
            else:
                self.content_tabs.refresh_all()
            if self._worker_mode in ("formation_editor", "content"):
                self.lb_content.setText("正在查询游戏内容…")
        except Exception as e:
            self.lb_content.setText(f"刷新失败 {type(e).__name__}")

    def _content_refresh(self):
        """刷新游戏内容窗口（没开就先开）。"""
        if self._operation_active() or self._other_window_active():
            return
        if getattr(self, "content_win", None) is None:
            self.on_content(0)
            return
        if not getattr(self, "bot", None):
            try:
                self.lb_content.setText("⚠️ 未进服")
            except Exception:
                pass
            return
        try:
            self.content_tabs.refresh_all()
            if self._worker_mode == "content":
                self.lb_content.setText("正在查询游戏内容…")
        except Exception as e:
            self.lb_content.setText(f"刷新失败 {type(e).__name__}")

    # ---------- UI ----------
    def _build_ui(self):
        self._build_menu()
        central = QtWidgets.QWidget()
        self.setCentralWidget(central)
        root = QtWidgets.QVBoxLayout(central)
        root.setContentsMargins(6, 6, 6, 6)
        root.setSpacing(6)

        # ===== 主区：仪表盘 / 任务 两个页签 =====
        #   ★ 用户要求：「首页换成仪表盘，集成一些重点内容」
        self.main_tabs = QtWidgets.QTabWidget()
        self.main_tabs.addTab(WUI.scroll_page(self._dash_panel()), "概览")
        self.main_tabs.addTab(self._task_panel(), "任务")
        self.activity_center = WUI.ActivityCenter(self)
        self.main_tabs.addTab(self.activity_center, "活动")
        game = QtWidgets.QWidget()
        self.game_layout = QtWidgets.QVBoxLayout(game)
        self.game_layout.setContentsMargins(0, 0, 0, 0)
        self.game_empty = QtWidgets.QLabel("伙伴 · 背包 · 养成 · 布阵")
        self.game_empty.setAlignment(QtCore.Qt.AlignCenter)
        self.game_layout.addWidget(self.game_empty)
        self.main_tabs.addTab(WUI.scroll_page(game), "游戏")
        records = QtWidgets.QWidget()
        records_layout = QtWidgets.QHBoxLayout(records)
        records_layout.addWidget(self._right_panel())
        records_layout.addWidget(self._log_panel(), 1)
        self.main_tabs.addTab(records, "记录")
        self.main_tabs.tabBar().hide()
        self.navigation = WUI.Navigation(self.main_tabs)
        self.navigation.advanced_requested.connect(self._enable_advanced_mode)
        root.addWidget(self.navigation)
        self.main_tabs.currentChanged.connect(self._on_dash_tab)

        top = QtWidgets.QHBoxLayout()
        top.setSpacing(6)
        login_scroll = WUI.scroll_page(self._left_panel())
        login_scroll.setFixedWidth(310)
        top.addWidget(login_scroll, 0)
        top.addWidget(self.main_tabs, 1)
        root.addLayout(top, 1)

        daily = QtWidgets.QHBoxLayout()
        self.btn_daily = QtWidgets.QPushButton("一键日常")
        self.btn_daily.setStyleSheet("font-weight:bold;padding:6px 18px;")
        self.btn_daily.clicked.connect(self.on_simple_daily)
        daily.addWidget(self.btn_daily)
        self.btn_daily_batch = QtWidgets.QPushButton("批量日常")
        self.btn_daily_batch.clicked.connect(self.on_multi_daily)
        daily.addWidget(self.btn_daily_batch)
        self.btn_gapscan = QtWidgets.QPushButton("查漏补缺")
        self.btn_gapscan.setToolTip("只读查询当前账号的日常任务、活跃宝箱和组队竞技场")
        self.btn_gapscan.clicked.connect(lambda: self._start_worker(["gapscan"], action="run"))
        daily.addWidget(self.btn_gapscan)
        self.chk_dispatch_diamonds = QtWidgets.QCheckBox("派遣钻刷")
        self.chk_dispatch_diamonds.setChecked(
            self.params.get("dispatch", {}).get("stop_on_coin", True) is False)
        self.chk_dispatch_diamonds.setToolTip("免费和道具优先；勾选后允许钻石刷新，每轮最多8次")
        daily.addWidget(self.chk_dispatch_diamonds)
        self.lb_daily = QtWidgets.QLabel("日常：未运行")
        self.lb_daily.setWordWrap(True)
        daily.addWidget(self.lb_daily, 1)
        self.daily_progress = QtWidgets.QProgressBar()
        self.daily_progress.setRange(0, len(SIMPLE_DAILY_FLOW) + 1)
        self.daily_progress.setValue(0)
        self.daily_progress.setFormat("流程 %v / %m")
        self.daily_progress.setObjectName("dailyProgress")
        self.daily_progress.setProperty("outcome", "idle")
        self.daily_progress.setMaximumWidth(180)
        daily.addWidget(self.daily_progress)
        self.btn_daily_stop = QtWidgets.QPushButton("停止")
        self.btn_daily_stop.setEnabled(False)
        self.btn_daily_stop.clicked.connect(self.on_stop)
        daily.addWidget(self.btn_daily_stop)
        root.addLayout(daily)
        care = QtWidgets.QHBoxLayout()
        self.chk_care = QtWidgets.QCheckBox("全天托管")
        self.chk_care.setObjectName("unattendedEnabled")
        self.chk_care.setToolTip("按托管设置执行日常、派遣和宝石补位；程序须保持运行。"
                                "结果未确认时暂停对应账号的该项任务。")
        self.chk_care.toggled.connect(self._toggle_care)
        care.addWidget(self.chk_care)
        self.lb_care = QtWidgets.QLabel("已关闭")
        self.lb_care.setWordWrap(True)
        care.addWidget(self.lb_care, 1)
        self.btn_care_settings = QtWidgets.QPushButton("托管设置")
        self.btn_care_settings.setIcon(TH.icon("help") if TH else QtGui.QIcon())
        self.btn_care_settings.clicked.connect(self._edit_care)
        care.addWidget(self.btn_care_settings)
        self.btn_care_status = QtWidgets.QToolButton()
        self.btn_care_status.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogInfoView))
        self.btn_care_status.setToolTip("托管状态与执行历史")
        self.btn_care_status.clicked.connect(self._show_care_status)
        care.addWidget(self.btn_care_status)
        root.addLayout(care)

        # ===== 下半：日志 =====
        WUI.polish_tree(self)
    # ---------- 菜单栏（发行版需要「关于/帮助/日志」入口）----------
    def _build_menu(self):
        mb = self.menuBar()

        m_file = mb.addMenu("文件(&F)")
        a = m_file.addAction("打开数据目录")
        a.triggered.connect(self.on_open_datadir)
        a = m_file.addAction("保存日志…")
        a.triggered.connect(self.on_save_log)
        m_file.addSeparator()
        a = m_file.addAction("退出")
        a.triggered.connect(self.close)

        m_task = mb.addMenu("任务(&T)")
        a = m_task.addAction("日常设置…")
        a.triggered.connect(self.on_task_config)
        a = m_task.addAction("战斗配置…")
        a.triggered.connect(self.on_formation)
        a = m_task.addAction("账号管理…")
        a.triggered.connect(self.on_accounts)
        m_task.addSeparator()
        a = m_task.addAction("定时任务…")
        a.setShortcut("Ctrl+T")
        a.setToolTip("到点自动跑日常（对标参考工具的时钟按钮）")
        a.triggered.connect(self.on_scheduler)
        # ★★★ 授权门禁（用户要求：角色验证 + 黑名单 + 假完成）
        a = m_task.addAction("授权状态…" if getattr(sys, "frozen", False) else "授权管理（开发）…")
        a.setToolTip("查看授权状态" if getattr(sys, "frozen", False) else "开发环境授权管理")
        a.triggered.connect(self.on_license)

        # ★★★ 游戏数据查询窗口（协议驱动，不加载美术资源）
        a = m_task.addAction("高级查询…")
        a.setShortcut("Ctrl+G")
        a.setToolTip("伙伴/背包/排行榜/角色 只读查询")
        a.triggered.connect(self.on_game_panels)
        m_task.addSeparator()
        a = m_task.addAction("全选 / 全不选 / 反选")
        a.triggered.connect(lambda: self._invert())

        # ★ 游戏内容（复刻参考工具雷小伊的内容浏览）
        m_game = mb.addMenu("游戏(&G)")
        a = m_game.addAction("玩家公开资料…")
        a.triggered.connect(self.on_public_profile)
        a = m_game.addAction("星神穿戴…")
        self._stargod_equipment_action = a
        a.setVisible(False)
        a.triggered.connect(self.on_stargod_equipment)
        a = m_game.addAction("戰體洗練…")
        a.triggered.connect(self.on_holy_refine)
        a = m_game.addAction("黑市自动购买…")
        a.triggered.connect(lambda: self.on_task_config_single("blackshop"))
        a = m_game.addAction("伙伴图鉴")
        a.setShortcut("Ctrl+1")
        a.triggered.connect(lambda: self.on_content(0))
        a = m_game.addAction("背包")
        a.setShortcut("Ctrl+2")
        a.triggered.connect(lambda: self.on_content(1))
        a = m_game.addAction("养成")
        a.setShortcut("Ctrl+3")
        a.triggered.connect(lambda: self.on_content(2))
        a = m_game.addAction("布阵")
        a.setShortcut("Ctrl+4")
        a.triggered.connect(lambda: self.on_content(3))
        a = m_game.addAction("图鉴")
        a.setShortcut("Ctrl+5")
        a.setToolTip("本地配置表图鉴（单位/技能/装备/神圣装备/宝石/\n"
                     "精炼/觉醒/星魂/机师/神器/徽章/公会技能）—— 不需要进服")
        a.triggered.connect(lambda: self.on_content(5))
        a = m_game.addAction("日程")
        a.setShortcut("Ctrl+6")
        a.setToolTip("每日日程 / 限时玩法开放时间 / 重置时刻\n"
                     "（22 个玩法，不需要进服）")
        a.triggered.connect(lambda: self.on_content(6))
        a = m_game.addAction("战报")
        a.setShortcut("Ctrl+7")
        a.setToolTip("录像大厅 / 我的录像 / 组队战报 / 天梯战报\n"
                     "双击看每个伙伴的血量·DPS·承伤·治疗")
        a.triggered.connect(lambda: self.on_content(7))
        a = m_game.addAction("账号信息")
        a.setShortcut("Ctrl+8")
        a.setToolTip("角色/邮件/好友/公会/排行榜/签到/活动/\n"
                     "商店/卡池/任务/图鉴/挂机")
        a.triggered.connect(lambda: self.on_content(8))
        m_game.addSeparator()
        a = m_game.addAction("全部刷新")
        a.triggered.connect(self._content_refresh)

        m_help = mb.addMenu("帮助(&H)")
        a = m_help.addAction("使用说明")
        a.triggered.connect(self.on_help)
        a = m_help.addAction("环境自检")
        a.triggered.connect(self.on_selfcheck)
        m_help.addSeparator()
        a = m_help.addAction("关于")
        a.triggered.connect(self.on_about)

        # ★★ 主题菜单（用户要求抄 OpenZen UI）
        m_theme = mb.addMenu("主题(&U)")
        self._theme_acts = QtWidgets.QActionGroup(self)
        for key, label, tip in (
            ("github", "GitHub Dark（默认）",
             "深蓝黑底 + 蓝色强调色，信息层次清楚"),
            ("openzen", "★ OpenZen 风格",
             "抄自 github.com/Margele/OpenZen：\n"
             "近黑底 + 纯白启用项 + #AAAAAA 未启用项\n"
             "行更紧凑（20px），选中用半透明白"),
        ):
            act = QtWidgets.QAction(label, self)
            act.setCheckable(True)
            act.setChecked(TH.THEME_NAME == key)
            act.setToolTip(tip)
            act.triggered.connect(
                lambda _c, k=key: self.on_theme(k))
            self._theme_acts.addAction(act)
            m_theme.addAction(act)

    def _sync_name_style(self, tb, item):
        """★ OpenZen 风格：勾选变化时同步「名称列」样式。

        出处：`ModuleListPanel.java:241-277`
            启用   → 纯白 + 粗体
            未启用 → #AAAAAA + 常规
        """
        try:
            if item is None or item.column() != 0:
                return
            r = item.row()
            nm = tb.item(r, 1)
            if nm is None:
                return
            on = item.checkState() == QtCore.Qt.Checked
            nm.setForeground(QtGui.QColor(
                "#ffffff" if on else TH.palette()["text_dim"]))
            f = nm.font()
            f.setBold(bool(on))
            nm.setFont(f)
        except Exception:
            pass

    def on_theme(self, name):
        """★ 切换主题（github / openzen）。"""
        try:
            import theme as _TH
            _TH.set_theme(name)
            app = QtWidgets.QApplication.instance()
            _TH.apply(app)
            # 记住选择
            self.state["theme"] = name
            try:
                import task_registry as _TR
                _TR.save_choices(self._saved_checked_keys(),
                                 self.ed_account.text().strip())
            except Exception:
                pass
            self.log(f"主题已切换为 {name}")
        except Exception as e:
            self.log(f"[!] 切换主题失败 {type(e).__name__}: {e}")

    def _left_panel(self):
        box = QtWidgets.QGroupBox("登录")
        box.setMinimumWidth(286)
        v = QtWidgets.QVBoxLayout(box)
        v.setSpacing(5)

        # ---- 账号密码 ----
        g = QtWidgets.QGridLayout()
        g.addWidget(QtWidgets.QLabel("账号"), 0, 0)
        self.ed_account = QtWidgets.QLineEdit(str(self.state.get("account") or ""))
        self.ed_account.setPlaceholderText("渠道账号，如 demo_user / demo_user")
        g.addWidget(self.ed_account, 0, 1)
        g.addWidget(QtWidgets.QLabel("密码"), 1, 0)
        self.ed_password = QtWidgets.QLineEdit()
        self.ed_password.setEchoMode(QtWidgets.QLineEdit.Password)
        self.ed_password.setPlaceholderText("渠道密码")
        g.addWidget(self.ed_password, 1, 1)
        # ★ 渠道选择（女神转生 gjx / 绝区女神 h365 / …）
        g.addWidget(QtWidgets.QLabel("渠道"), 2, 0)
        self.cb_channel = QtWidgets.QComboBox()
        try:
            import channels as CH
            for cid, label in CH.channel_choices():
                self.cb_channel.addItem(label, cid)
            saved_ch = str(self.cfg.get("channel", CH.DEFAULT))
            for i in range(self.cb_channel.count()):
                if self.cb_channel.itemData(i) == saved_ch:
                    self.cb_channel.setCurrentIndex(i)
                    break
        except Exception:
            self.cb_channel.addItem("女神转生（gjx）", "gjx")
        self.cb_channel.setToolTip(
            "同一套游戏的不同渠道发行包。\n"
            "女神转生 = com.game.nns.gjx（p18）\n"
            "绝区女神 = com.game.nns.h365（H365）\n"
            "切换后 chanleId / 包名 / app_name 会跟着变。")
        g.addWidget(self.cb_channel, 2, 1)
        v.addLayout(g)

        # 已知账号快捷下拉
        h = QtWidgets.QHBoxLayout()
        self.cb_known = QtWidgets.QComboBox()
        self.cb_known.addItem("— 从已存账号选 —", "")
        self._reload_known_accounts()
        self.cb_known.currentIndexChanged.connect(self._on_known)
        h.addWidget(self.cb_known, 1)
        self.btn_add_account = QtWidgets.QToolButton()
        self.btn_add_account.setText("+")
        self.btn_add_account.setToolTip("将当前账号手动添加到已存账号")
        self.btn_add_account.clicked.connect(self._add_login_account)
        h.addWidget(self.btn_add_account)
        v.addLayout(h)

        h2 = QtWidgets.QHBoxLayout()
        self.btn_login = QtWidgets.QPushButton("登录")
        self.btn_login.setToolTip("账号密码 → SDK → 角色列表，全程无需模拟器")
        self.btn_login.clicked.connect(self.on_login)
        h2.addWidget(self.btn_login, 1)
        self.btn_device = QtWidgets.QPushButton("设备凭据")
        self.btn_device.setToolTip("从模拟器 CONFIG.xml 读已登录的 code（进服用）")
        self.btn_device.clicked.connect(self.on_read_device)
        h2.addWidget(self.btn_device)
        v.addLayout(h2)

        recovery = QtWidgets.QHBoxLayout()
        self.chk_reconnect = QtWidgets.QCheckBox("断线自动重连")
        self.chk_reconnect.setChecked(True)
        self.chk_reconnect.setToolTip("空闲时检查连接，仅恢复原账号原角色，不重发中断操作")
        recovery.addWidget(self.chk_reconnect)
        self.btn_reconnect = QtWidgets.QToolButton()
        self.btn_reconnect.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.btn_reconnect.setToolTip("立即重连原角色")
        recovery.addWidget(self.btn_reconnect)
        self.lb_connection = QtWidgets.QLabel("未连接")
        self.lb_connection.setWordWrap(True)
        recovery.addWidget(self.lb_connection, 1)
        v.addLayout(recovery)

        # ★ 游戏内容（复刻参考工具）：伙伴 / 背包 / 养成 / 布阵
        h3 = QtWidgets.QHBoxLayout()
        self.btn_content = QtWidgets.QPushButton("游戏内容")
        self.btn_content.setStyleSheet("font-weight:bold;")
        self.btn_content.setToolTip(
            "打开内容浏览窗口（对标雷小伊）：\n"
            "  伙伴图鉴 / 背包 / 养成 / 布阵\n"
            "需要先「连接进服」")
        self.btn_content.clicked.connect(lambda: self.on_content(0))
        h3.addWidget(self.btn_content, 1)
        v.addLayout(h3)

        # ★ 定时任务（对标参考工具底部的时钟图标按钮）
        h4 = QtWidgets.QHBoxLayout()
        self.btn_sched = QtWidgets.QPushButton("⏰ 定时任务")
        self.btn_sched.setToolTip(
            "到点自动跑日常。\n"
            "· 每天某时刻（可选只在某几天）\n"
            "· 每隔 N 分钟\n"
            "参考工具的这个功能在底部时钟按钮上。")
        self.btn_sched.clicked.connect(self.on_scheduler)
        h4.addWidget(self.btn_sched, 1)
        v.addLayout(h4)

        # ---- 区服 / 角色选择 ----
        v.addWidget(QtWidgets.QLabel("区服 / 角色"))
        self.lst_roles = QtWidgets.QListWidget()
        self.lst_roles.setMinimumHeight(120)
        self.lst_roles.itemDoubleClicked.connect(lambda _: self.on_connect())
        self.lst_roles.currentRowChanged.connect(lambda _: self._update_care_binding())
        v.addWidget(self.lst_roles, 1)

        h3 = QtWidgets.QHBoxLayout()
        self.btn_connect = QtWidgets.QPushButton("连接进服")
        self.btn_connect.setEnabled(False)
        self.btn_connect.clicked.connect(self.on_connect)
        h3.addWidget(self.btn_connect, 1)
        self.btn_refresh = QtWidgets.QPushButton("刷新资源/背包")
        self.btn_refresh.clicked.connect(self.on_refresh)
        h3.addWidget(self.btn_refresh)
        v.addLayout(h3)

        self.btn_bind_care = QtWidgets.QPushButton("绑定为托管主号")
        self.btn_bind_care.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_DialogApplyButton))
        self.btn_bind_care.setToolTip("将角色列表中选中的角色保存为该账号的全天托管目标")
        self.btn_bind_care.setEnabled(False)
        self.btn_bind_care.clicked.connect(self._bind_care_role)
        v.addWidget(self.btn_bind_care)

        self.lb_role = QtWidgets.QLabel("未登录")
        self.lb_role.setStyleSheet("color:#0a0;font-weight:bold;")
        self.lb_role.setWordWrap(True)
        v.addWidget(self.lb_role)

        # ---- 资源 ----
        v.addWidget(QtWidgets.QLabel("资源"))
        self.tbl_res = QtWidgets.QTableWidget(0, 2)
        self.tbl_res.setHorizontalHeaderLabels(["名称", "数量"])
        self.tbl_res.horizontalHeader().setStretchLastSection(True)
        self.tbl_res.setColumnWidth(0, 130)
        self.tbl_res.verticalHeader().setVisible(False)
        self.tbl_res.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tbl_res, 2)

        # ---- 背包 ----
        v.addWidget(QtWidgets.QLabel("背包"))
        self.tbl_bag = QtWidgets.QTableWidget(0, 2)
        self.tbl_bag.setHorizontalHeaderLabels(["道具", "数量"])
        self.tbl_bag.horizontalHeader().setStretchLastSection(True)
        self.tbl_bag.setColumnWidth(0, 130)
        self.tbl_bag.verticalHeader().setVisible(False)
        self.tbl_bag.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tbl_bag, 2)
        return box

    def _add_login_account(self):
        from account_dialog import add_login_account
        try:
            account = self.ed_account.text().strip()
            add_login_account(account, self.ed_password.text(), self.cb_channel.currentData())
            self._reload_known_accounts()
            self.cb_known.setCurrentIndex(self.cb_known.findData(account))
            self.log("[账号] 已手动添加账号")
        except Exception as error:
            QtWidgets.QMessageBox.warning(self, "添加账号", str(error))

    def _on_known(self, idx):
        u = self.cb_known.itemData(idx)
        if not u:
            return
        account = self._known_accounts.get(u)
        if account:
            self._apply_saved_account(account)

    def _reload_known_accounts(self):
        from account_dialog import load_accounts
        previous = self.cb_known.blockSignals(True)
        try:
            self.cb_known.clear()
            self.cb_known.addItem("— 从已存账号选 —", "")
            self._known_accounts = {row["account"]: row for row in load_accounts()
                                    if row.get("account") and row.get("enabled", True)}
            for username, row in self._known_accounts.items():
                binding = row.get("primary_role") or {}
                self.cb_known.addItem(binding.get("name") or row.get("note") or username, username)
        except Exception as error:
            self._known_accounts = {}
            self.log("[账号] 读取失败，原文件保留：" + str(error))
        finally:
            self.cb_known.blockSignals(previous)

    def _apply_saved_account(self, account):
        self.ed_account.setText(account.get("account", ""))
        self.ed_password.setText(account.get("password", ""))
        channel = account.get("channel") or "gjx"
        index = self.cb_channel.findData(channel)
        if index >= 0:
            self.cb_channel.setCurrentIndex(index)

    def _saved_role_binding(self, username, channel):
        from account_dialog import load_accounts
        matches = [row for row in load_accounts() if row.get("account") == username
                   and (row.get("channel") or "gjx") == channel]
        return matches[0].get("primary_role") if len(matches) == 1 else None

    def _update_care_binding(self):
        button = getattr(self, "btn_bind_care", None)
        if button is None:
            return
        role = self._sel_role()
        button.setEnabled(bool(role and self.login_obj and not self._operation_active()))
        try:
            binding = self._saved_role_binding(self.ed_account.text().strip(), self._cur_channel())
        except Exception:
            binding = None
        same = bool(role and binding and all(role.get(key) == binding.get(key)
                                            for key in ("rid", "srv_id", "name")))
        button.setText("已绑定为托管主号" if same else "绑定为托管主号")
        button.setToolTip(
            "当前托管目标：%s @ %s" % (binding["name"], binding["srv_id"]) if binding else
            "将角色列表中选中的角色保存为该账号的全天托管目标")

    def _bind_care_role(self):
        if self._closing or self._operation_active() or self._other_window_active():
            return
        role = self._sel_role()
        account, channel = self.ed_account.text().strip(), self._cur_channel()
        if (not role or not self.login_obj or self._stop_login
                or self._login_input[0::2] != (account, channel)
                or role not in self.roles):
            QtWidgets.QMessageBox.information(self, "绑定托管角色", "请先登录，并在角色列表中选择要托管的角色")
            return
        import account_dialog as AD
        from unattended_runtime import account_key
        self._care_configuring = True
        self._care_cancelled = False
        self._busy(True)
        try:
            account_key({"account": account, "channel": channel, "primary_role": role})
            revision = AD._saved_revision()
            rows = [row for row in AD.load_accounts() if row.get("account") == account
                    and (row.get("channel") or "gjx") == channel]
            if len(rows) != 1:
                raise ValueError("请先用登录框旁的加号添加该账号，再绑定托管角色")
            old = rows[0].get("primary_role")
            detail = "账号：%s\n托管角色：%s @ %s\n" % (account, role["name"], role["srv_id"])
            if old and old != {key: role.get(key) for key in ("rid", "srv_id", "name")}:
                detail += "替换原绑定：%s @ %s\n" % (old.get("name"), old.get("srv_id"))
            answer = QtWidgets.QMessageBox.question(
                self, "绑定托管角色", detail + "\n确认保存？",
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No, QtWidgets.QMessageBox.No)
            if (answer != QtWidgets.QMessageBox.Yes or self._closing
                    or getattr(self, "_care_cancelled", False)):
                return
            binding = AD.bind_caretaker_role(account, channel, role, revision)
            self._reload_known_accounts()
            self.log("[托管] 已绑定 %s @ %s；账号管理中启用的账号才参与托管" %
                     (binding["name"], binding["srv_id"]))
        except Exception as error:
            QtWidgets.QMessageBox.warning(self, "绑定托管角色", str(error))
        finally:
            self._care_configuring = False
            self._busy(False)
            self._update_care_binding()

    def _reset_session_display(self, keep_daily=False):
        """Clear role-bound snapshots without changing task choices or settings."""
        self.activity_center.clear()
        if not keep_daily:
            self._last_daily_result = None
        self._last_dashboard_result = None
        self._last_formation_result = None
        self._invalidate_formation_preview()
        for table in ((self.tbl_res, self.tbl_bag) if keep_daily else
                      (self.tbl_res, self.tbl_bag, self.tb_stats)):
            table.setRowCount(0)
        for table in (() if keep_daily else self.tables.values()):
            blocked = table.blockSignals(True)
            try:
                for row in range(table.rowCount()):
                    status = table.item(row, 3)
                    if status is not None:
                        status.setText("")
                        status.setToolTip("")
                        status.setData(QtCore.Qt.ForegroundRole, None)
                    key = table.item(row, 0).data(QtCore.Qt.UserRole)
                    detail = table.item(row, 4)
                    if detail is not None and key in self.tasks:
                        from frontend_config import task_description
                        detail.setText(task_description(key, self.tasks[key].desc))
                        detail.setToolTip("")
            finally:
                table.blockSignals(blocked)
        if not keep_daily:
            self.progress.setValue(0)
            self.daily_progress.setRange(0, len(SIMPLE_DAILY_FLOW) + 1)
            self.daily_progress.setValue(0)
            self.daily_progress.setToolTip("")
            self._set_daily_outcome("idle")
            self.lb_daily.setText("日常：未运行")
            self.lb_daily.setToolTip("")
        self.lb_info.setText("尚未查询当前角色")
        self.lb_role.setText("未连接")
        if getattr(self, "dash", None) is not None:
            self.dash.set_role(None)
            self.dash.set_formation_status("尚未查询当前角色阵容", TH_C("text_dim"))
        tabs = getattr(self, "content_tabs", None)
        if tabs is not None:
            tabs._query_generation += 1
            tabs.last_result = None
            tabs.clear_source()
            self.lb_content.setText("角色连接已变化，请重新查询")
        import detail_views as DV
        for dialog in self.findChildren(DV.DetailDialog):
            if (getattr(dialog, "owner", None) is self
                    and (hasattr(dialog, "_source_bot") or isinstance(dialog, DV.RoleDetail))):
                dialog.close()

    @yield_activity_prefetch
    def refresh_dashboard(self):
        """Refresh selection counts locally and activity data on the Main worker."""
        if self._operation_active() or self._other_window_active():
            return False
        if not getattr(self, "dash", None):
            return
        try:
            self.dash.set_task_stats(self.tasks, set(self.checked_keys()))
        except Exception:
            pass
        bot = getattr(self, "bot", None)
        if not bot:
            self.dash.set_formation_status("未进服 —— 点「登录」")
            return
        self.dash.lb_key.setText("活动查询中…")
        self._last_dashboard_result = None
        monitor = getattr(self, "_activity_discovery", None)
        if monitor is not None:
            monitor.query_started()
        return self._start_worker(["dashboard"], action="dashboard")

    def _on_dash_tab(self, idx):
        """切到「首页仪表盘」时自动刷新一次。"""
        if idx == 3 and getattr(self, "content_win", None) is None:
            self.on_content(0)
        if idx == 0:
            try:
                monitor = getattr(self, "_activity_discovery", None)
                if monitor is None or monitor.overview_refresh_due():
                    self.refresh_dashboard()
                else:
                    self.dash.set_task_stats(self.tasks, set(self.checked_keys()))
            except Exception:
                pass

    def _set_task_checked(self, key, on):
        """★ 二级界面里勾选任务 → 同步主界面任务表的复选框。"""
        try:
            t = self.tasks.get(key)
            if not t:
                return
            tb = self.tables.get(WUI.task_group(key, t))
            if not tb:
                return
            for r in range(tb.rowCount()):
                it = tb.item(r, 0)
                if it is None:
                    continue
                # ★ 任务 key 存在 Qt.UserRole 里（见 _center_panel 填行）
                if it.data(QtCore.Qt.UserRole) == key:
                    tb.blockSignals(True)
                    it.setCheckState(QtCore.Qt.Checked if on
                                     else QtCore.Qt.Unchecked)
                    tb.blockSignals(False)
                    break
        except Exception:
            pass

    # ---------- ★ 首页仪表盘（用户要求）----------
    def _dash_panel(self):
        """首页仪表盘 —— 集成角色/资源/活动/周期/任务 + 布阵一键保存。"""
        try:
            import dashboard as DB
            self.dash = DB.Dashboard(self)
            # ★ 仪表盘上的布阵按钮 → 主窗口执行
            self.dash.request_formation.connect(self._dash_formation)
            self.dash.cb_mode.currentIndexChanged.connect(self._invalidate_formation_preview)
            # ★ 二级界面里勾选任务 → 回写主界面任务表
            self.dash.on_task_toggle = self._set_task_checked
            return self.dash
        except Exception as e:
            self.dash = None
            w = QtWidgets.QWidget()
            v = QtWidgets.QVBoxLayout(w)
            lb = QtWidgets.QLabel(f"仪表盘加载失败：{e}\n（不影响任务页）")
            lb.setWordWrap(True)
            v.addWidget(lb)
            v.addStretch(1)
            return w

    @yield_activity_prefetch
    def _dash_formation(self, action):
        """Run homepage formation actions on one pinned, reserved connection."""
        if self._closing or self._operation_active() or self._other_window_active():
            return False
        bot = getattr(self, "bot", None)
        if bot is None:
            self.dash.set_formation_status("未进服，未操作阵容", "#f85149")
            return False
        if self._connected_account != (self.ed_account.text().strip(), self._cur_channel()):
            self._invalidate_formation_preview()
            self.dash.set_formation_status("当前账号与进服会话不同，请先连接对应角色", "#d29922")
            return False
        if action not in ("query", "auto", "save"):
            return False
        mode, plan = self.dash.cur_mode(), None
        if action == "save":
            source = getattr(self, "_dash_lineup_source", None)
            identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                             for key in ("rid", "srv_id", "name"))
            expected = (bot, bot.cli, getattr(bot.cli, "sock", None), identity, mode)
            plan = getattr(self, "_dash_lineup", None)
            source_valid = (source is not None and source[0] is bot and source[1] is bot.cli
                            and source[2] is expected[2] and source[3:] == expected[3:])
            if plan is None or not source_valid:
                self._invalidate_formation_preview()
                self.dash.set_formation_status("预览不属于当前角色、连接或玩法，请重新预览", "#d29922")
                return False
            people = sum(len(team["pos_info"]) for team in plan["target"])
            answer = QtWidgets.QMessageBox.question(
                self, "确认保存阵容",
                f"保存「{plan['base']['label']}」的 {len(plan['target'])} 支队伍，共 {people} 人？\n"
                "保留当前阵法与星舰。这会改变游戏中的出战伙伴。",
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                QtWidgets.QMessageBox.No)
            current_bot = self.bot
            if (answer != QtWidgets.QMessageBox.Yes or self._closing or current_bot is not bot
                    or self._connected_account != (self.ed_account.text().strip(), self._cur_channel())
                    or bot.cli is not expected[1] or getattr(bot.cli, "sock", None) is not expected[2]
                    or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                         for key in ("rid", "srv_id", "name"))
                    or self.dash.cur_mode() != mode or self._dash_lineup is not plan):
                return False
        self._invalidate_formation_preview()
        generation = self._formation_generation
        self.dash.set_formation_status(
            {"query": "查询阵容中…", "auto": "生成阵容预览中…", "save": "核对并保存阵容中…"}[action])
        started = self._start_worker(["formation"], action="formation", params={
            "formation": {"action": action, "mode": mode, "plan": plan, "generation": generation}})
        if not started and not self._operation_active():
            self.dash.set_formation_status("布阵操作未启动，请重新查询或预览", "#d29922")
        return bool(started)

    def _invalidate_formation_preview(self, *_args):
        self._dash_lineup = None
        self._dash_lineup_source = None
        self._formation_generation = getattr(self, "_formation_generation", 0) + 1
        if getattr(self, "dash", None) is not None:
            self.dash.btn_form_save.setEnabled(False)
        if getattr(self, "_worker_mode", None) == "formation" and self.worker is not None and self.worker.isRunning():
            self.worker.stop()

    # ---------- 任务面板（原 _center_panel）----------
    def _task_panel(self):
        """任务页（包一层 QWidget 以便放进主区页签）。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 0, 0, 0)
        v.addWidget(self._center_panel())
        return w

    def _center_panel(self):
        box = QtWidgets.QGroupBox("任务")
        v = QtWidgets.QVBoxLayout(box)
        v.setSpacing(5)

        # 分类页签
        self.tabs = QtWidgets.QTabWidget()
        self.tables = {}          # category -> QTableWidget
        cats = WUI.task_groups(self.tasks)
        for cat in cats:
            # ★ 5 列，对标参考工具（开 / 名称 / 战斗配置 / 进度 / 说明）
            tb = QtWidgets.QTableWidget(0, 5)
            tb.setHorizontalHeaderLabels(["", "名称", "战斗配置", "状态", "说明"])
            tb.horizontalHeader().setStretchLastSection(True)
            tb.setColumnWidth(0, 30)
            tb.setColumnWidth(1, 158)
            tb.setColumnWidth(2, 72)
            tb.setColumnWidth(3, 88)
            tb.verticalHeader().setVisible(False)
            tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
            tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
            # 双击「战斗配置」列可选阵容方案
            tb.cellDoubleClicked.connect(
                lambda r, c, t=tb: self._on_cell_dbl(t, r, c))
            tb.setContextMenuPolicy(QtCore.Qt.CustomContextMenu)
            tb.customContextMenuRequested.connect(
                lambda pos, t=tb: self._task_context_menu(t, pos))
            self.tables[cat] = tb
            self.tabs.addTab(tb, cat)

        # 填行
        for k, t in self.tasks.items():
            if k in WUI.HIDDEN_TASKS:
                continue
            tb = self.tables[WUI.task_group(k, t)]
            r = tb.rowCount()
            tb.insertRow(r)
            chk = QtWidgets.QTableWidgetItem()
            chk.setFlags(QtCore.Qt.ItemIsUserCheckable | QtCore.Qt.ItemIsEnabled)
            chk.setCheckState(QtCore.Qt.Checked if t.default else QtCore.Qt.Unchecked)
            chk.setData(QtCore.Qt.UserRole, k)
            tb.setItem(r, 0, chk)
            name_it = QtWidgets.QTableWidgetItem(WUI.plain(t.name))
            # ★★ OpenZen 风格（用户点名抄的）：
            #   启用态 = 纯白 + 粗体；未启用 = #AAAAAA + 常规
            #   出处：ModuleListPanel.java:241-277
            try:
                _on = chk.checkState() == QtCore.Qt.Checked
                name_it.setForeground(QtGui.QColor(
                    "#ffffff" if _on else TH.palette()["text_dim"]))
                f = name_it.font()
                f.setBold(bool(_on))
                name_it.setFont(f)
            except Exception:
                pass
            tb.setItem(r, 1, name_it)
            # 战斗配置列（仅战斗任务有意义）
            cfg_it = QtWidgets.QTableWidgetItem(
                f"方案 {self.formation_no}" if t.need_team else "—")
            if t.need_team:
                cfg_it.setForeground(QtGui.QColor("#0055cc"))
            cfg_it.setData(QtCore.Qt.UserRole, k)
            tb.setItem(r, 2, cfg_it)
            tb.setItem(r, 3, QtWidgets.QTableWidgetItem(""))
            from frontend_config import task_description
            desc_it = QtWidgets.QTableWidgetItem(task_description(k, t.desc))
            desc_it.setForeground(QtGui.QColor("#666"))
            tb.setItem(r, 4, desc_it)
            # ★★ OpenZen 风格：勾选变化时同步「名称列」的启用态样式
            #   （启用=白+粗 / 未启用=#AAAAAA+常规）
            try:
                tb.itemChanged.connect(
                    lambda it, _tb=tb: self._sync_name_style(_tb, it))
            except Exception:
                pass
        v.addWidget(self.tabs, 1)

        # ★★ 多开页签（多账号并发）
        self._build_multi_tab()

        # 按钮行
        h = QtWidgets.QHBoxLayout()
        self.btn_start = QtWidgets.QPushButton("运行勾选")
        self.btn_start.setStyleSheet("font-weight:bold;padding:6px 22px;")
        self.btn_start.clicked.connect(self.on_start)
        h.addWidget(self.btn_start)
        self.btn_stop = QtWidgets.QPushButton("停止")
        self.btn_stop.setEnabled(False)
        self.btn_stop.clicked.connect(self.on_stop)
        h.addWidget(self.btn_stop)
        h.addStretch(1)
        self.btn_all = QtWidgets.QPushButton("全选")
        self.btn_all.clicked.connect(lambda: self._set_all(True))
        h.addWidget(self.btn_all)
        self.btn_none = QtWidgets.QPushButton("全不选")
        self.btn_none.clicked.connect(lambda: self._set_all(False))
        h.addWidget(self.btn_none)
        self.btn_invert = QtWidgets.QPushButton("反选")
        self.btn_invert.clicked.connect(self._invert)
        h.addWidget(self.btn_invert)
        # ★ 对标参考工具：设置类按钮
        v.addLayout(h)
        h = QtWidgets.QHBoxLayout()
        self.btn_cfg = QtWidgets.QPushButton("日常设置")
        self.btn_cfg.setToolTip("按任务配置参数（点金档位/招募次数/竞技场场次…）")
        self.btn_cfg.clicked.connect(self.on_task_config)
        h.addWidget(self.btn_cfg)
        # ★ 单项设置（对标雷小伊的二级界面）：选中任务后点这个
        self.btn_cfg_one = QtWidgets.QPushButton("任务设置")
        self.btn_cfg_one.setToolTip(
            "对**选中的任务**打开专用设置面板\n"
            "（双击任务行也可；约会/竞态有专用面板）")
        self.btn_cfg_one.clicked.connect(self.on_config_for_selected)
        h.addWidget(self.btn_cfg_one)
        self.btn_formation = QtWidgets.QPushButton("战斗配置")
        self.btn_formation.setToolTip("选择阵容方案（双击「战斗配置」列也可改）")
        self.btn_formation.clicked.connect(self.on_formation)
        h.addWidget(self.btn_formation)
        self.btn_accounts = QtWidgets.QPushButton("账号管理")
        self.btn_accounts.setToolTip("保存/切换多账号，支持批量执行")
        self.btn_accounts.clicked.connect(self.on_accounts)
        h.addWidget(self.btn_accounts)
        v.addLayout(h)

        self.progress = QtWidgets.QProgressBar()
        self.progress.setFormat("%v / %m")
        v.addWidget(self.progress)
        return box

    # ================= ★★ 多开页签 =================
    def _build_multi_tab(self):
        """多账号并发执行页签。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setSpacing(6)

        tip = QtWidgets.QLabel(
            "★ 多开：多个**不同账号**同时跑同一套任务。\n"
            "  · 同一账号不能并发（会互踢），已自动去重\n"
            "  · 独立账号最多并发 12 个；登录失败保留具体阶段原因\n"
            "  · 任务勾选沿用「资源/日常/活动/战斗」页签里的选择")
        tip.setWordWrap(True)
        tip.setStyleSheet("color:#9ecbff;padding:6px;background:#0d1f33;border:1px solid #1f6feb;border-radius:4px;"
                          "border:1px solid #b8d0f0;border-radius:4px;")
        v.addWidget(tip)

        # 控制行
        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("并发数"))
        self.sp_conc = QtWidgets.QSpinBox()
        self.sp_conc.setRange(1, 12)
        self.sp_conc.setValue(int(self.state.get("concurrency", 12) or 12))
        self.sp_conc.setToolTip("同时运行的独立账号数，范围 1~12")
        h.addWidget(self.sp_conc)
        h.addSpacing(10)

        self.btn_multi = QtWidgets.QPushButton("▶ 多开执行")
        self.btn_multi.setStyleSheet("font-weight:bold;padding:5px 18px;")
        self.btn_multi.setToolTip("用「账号管理」里勾选的账号并发执行")
        self.btn_multi.clicked.connect(self.on_multi_start)
        h.addWidget(self.btn_multi)
        self.btn_multi_daily = QtWidgets.QPushButton("批量日常")
        self.btn_multi_daily.clicked.connect(self.on_multi_daily)
        h.addWidget(self.btn_multi_daily)

        self.btn_multi_stop = QtWidgets.QPushButton("■ 停止")
        self.btn_multi_stop.setEnabled(False)
        self.btn_multi_stop.clicked.connect(self.on_multi_stop)
        h.addWidget(self.btn_multi_stop)

        h.addSpacing(10)
        self.btn_multi_accounts = QtWidgets.QPushButton("选账号…")
        self.btn_multi_accounts.setToolTip("打开账号管理，勾选要并发执行的账号")
        self.btn_multi_accounts.clicked.connect(self.on_accounts)
        h.addWidget(self.btn_multi_accounts)

        h.addStretch(1)
        self.lb_multi_sum = QtWidgets.QLabel("就绪")
        self.lb_multi_sum.setWordWrap(True)
        self.lb_multi_sum.setStyleSheet("font-weight:bold;")
        v.addLayout(h)
        self.lb_multi_sum.setAlignment(QtCore.Qt.AlignRight)
        v.addWidget(self.lb_multi_sum)

        # 账号状态表
        self.tb_multi = QtWidgets.QTableWidget(0, 7)
        self.tb_multi.setHorizontalHeaderLabels(
            ["账号", "渠道", "角色", "状态", "成/跳/失", "说明", "进度"])
        self.tb_multi.horizontalHeader().setStretchLastSection(True)
        self.tb_multi.setColumnWidth(0, 130)
        self.tb_multi.setColumnWidth(1, 80)
        self.tb_multi.setColumnWidth(2, 180)
        self.tb_multi.setColumnWidth(3, 110)
        self.tb_multi.setColumnWidth(4, 80)
        self.tb_multi.verticalHeader().setVisible(False)
        self.tb_multi.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb_multi.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb_multi.cellDoubleClicked.connect(self._show_multi_detail)
        v.addWidget(self.tb_multi, 1)

        # 每个账号的进度条（合并到一个单元格里显示）
        self.multi_rows = {}       # account -> row index
        self.tabs.addTab(w, "多开")
        self.multi_tab = w

    def _multi_fill(self, accounts, daily_total=None):
        """把账号填进多开表。"""
        self.tb_multi.setRowCount(0)
        self.multi_rows = {}
        for dialog in list(self._multi_details.values()):
            dialog.close()
        self._multi_details.clear()
        self._multi_logs = {}
        self._history_saved_accounts = set()
        self._multi_detail_secrets = tuple(a.get("password") for a in accounts if a.get("password"))
        for a in accounts:
            r = self.tb_multi.rowCount()
            self.tb_multi.insertRow(r)
            self.multi_rows[a.get("account")] = r
            self.tb_multi.setItem(r, 0, QtWidgets.QTableWidgetItem(
                (a.get("primary_role") or {}).get("name") or a.get("note") or a.get("account", "")))
            self.tb_multi.item(r, 0).setData(QtCore.Qt.UserRole, a.get("account"))
            self._multi_logs[a.get("account")] = deque(maxlen=2000)
            self.tb_multi.setItem(r, 1, QtWidgets.QTableWidgetItem(
                a.get("channel") or self._cur_channel()))
            self.tb_multi.setItem(r, 2, QtWidgets.QTableWidgetItem(""))
            self.tb_multi.setItem(r, 3, QtWidgets.QTableWidgetItem("等待"))
            self.tb_multi.setItem(r, 4, QtWidgets.QTableWidgetItem("0/0/0"))
            self.tb_multi.setItem(r, 5, QtWidgets.QTableWidgetItem(""))
            progress = QtWidgets.QProgressBar()
            progress.setAttribute(QtCore.Qt.WA_TransparentForMouseEvents)
            progress.setRange(0, daily_total if daily_total is not None else 1)
            progress.setValue(0)
            if self._multi_mode == "simple_daily":
                progress.setObjectName("dailyProgress")
                progress.setProperty("outcome", "running")
                progress.setFormat("流程 %v / %m")
            else:
                progress.setFormat("%v/%m")
            self.tb_multi.setCellWidget(r, 6, progress)

    def _multi_set(self, account, state, detail=""):
        r = self.multi_rows.get(account)
        if r is None:
            return
        it = self.tb_multi.item(r, 3)
        if it:
            it.setText(state)
            if state.startswith("✅"):
                it.setForeground(QtGui.QColor("#0a7d20"))
            elif state.startswith("❌"):
                it.setForeground(QtGui.QColor("#c02020"))
            elif state.startswith("⚠️"):
                it.setForeground(QtGui.QColor("#d29922"))
            elif "执行中" in state or "中" in state:
                it.setForeground(QtGui.QColor("#0055cc"))
            else:
                it.setForeground(QtGui.QColor("#666"))
        d = self.tb_multi.item(r, 5)
        if d and detail:
            d.setText(str(detail)[:80])
            d.setToolTip(str(detail))

    def _multi_role(self, account, role):
        r = self.multi_rows.get(account)
        if r is None:
            return
        it = self.tb_multi.item(r, 2)
        if it:
            it.setText(str(role))

    def _multi_counts(self, account, ok, skip, fail, manual=0):
        r = self.multi_rows.get(account)
        if r is None:
            return
        it = self.tb_multi.item(r, 4)
        if it:
            it.setText(f"{ok}/{skip}/{fail}")
            it.setToolTip(f"成功 {ok}\n跳过 {skip}\n失败 {fail}\n待手动 {manual}")

    def _multi_summary(self):
        if not getattr(self, "multi_worker", None):
            return
        try:
            s = self.multi_worker.summary()
        except Exception:
            return
        self.lb_multi_sum.setText(
            f"共 {s['total']} · 运行 {s['running']} · "
            f"完成 {s['ok']} · 部分 {s.get('part', 0)} · 失败 {s['fail']}")

    @yield_activity_prefetch
    def on_multi_start(self):
        """★ 多开执行：并发跑所有勾选的账号。"""
        self._start_multi(daily_mode=False)

    @yield_activity_prefetch
    def on_multi_daily(self):
        self._start_multi(daily_mode=True)

    def _start_multi(self, daily_mode=False, care_plan=None):
        if (self._closing or self._operation_active() or self._other_window_active()
                or getattr(getattr(self, "_desktop", None), "paused", False)):
            return
        if getattr(self, "multi_worker", None) \
                and self.multi_worker.isRunning():
            QtWidgets.QMessageBox.information(self, "提示", "多开正在运行")
            return
        keys = (["actchain"] if daily_mode else
                [{"gem": "gemrealm", "maintenance": "dispatch"}.get(
                    care_plan["kind"], care_plan["kind"])] if care_plan else self.checked_keys())
        if not keys:
            QtWidgets.QMessageBox.information(self, "提示", "请先勾选任务")
            return

        # 取账号（从账号库读，勾选的）
        try:
            import account_dialog as AD
            accs = (care_plan["accounts"] if care_plan else
                    [a for a in AD.load_accounts() if a.get("enabled", True)])
        except Exception:
            accs = []
        if not accs:
            QtWidgets.QMessageBox.information(
                self, "提示",
                "没有可用账号。点「选账号…」打开账号管理，添加并勾选。")
            return

        conc = care_plan.get("settings", {}).get("concurrency", self.sp_conc.value()) if care_plan else self.sp_conc.value()
        if care_plan is not None and care_plan["kind"] == "gem":
            conc = 1
        if not daily_mode and care_plan is None:
            if not self._confirm_spend(keys):
                return
            self.state["concurrency"] = conc
            try:
                save_choices(self._saved_checked_keys(), self.ed_account.text().strip())
            except Exception:
                pass

        # 同账号去重提示
        seen = set()
        uniq = []
        for a in accs:
            k = a.get("account")
            if k and k not in seen:
                seen.add(k)
                uniq.append(a)
        if len(uniq) < len(accs):
            self.log(f"[多开] 去重：{len(accs)} -> {len(uniq)}（同账号不能并发）")
        accs = uniq

        import multi_instance as MI
        try:
            options = self.params
            if care_plan is not None and not daily_mode:
                settings = care_plan.get("settings") or getattr(self, "_care_settings", None)
                if care_plan["kind"] in ("interstellar", "labyrinth"):
                    from copy import deepcopy
                    options = deepcopy(self.params)
                    if care_plan["kind"] == "interstellar":
                        options.setdefault("interstellar", {}).update(
                            do_fight=True, skip_fight=True, next_floor=True,
                            max_rounds=240, floors=3, dry_run=False)
                    else:
                        options.setdefault("labyrinth", {}).update(
                            advance=True, max_rooms=settings["exploration"]["max_rooms"],
                            dry_run=False)
                elif care_plan["kind"] == "gem":
                    options = {"gemrealm": {"caretaker": True, "rules": settings["gem"]}}
                elif care_plan["kind"] == "goldtouch":
                    options = {"goldtouch": {"dry_run": False, "do_base": True}}
                else:
                    options = {"dispatch": {"maintenance": True,
                                       "gold_budget": care_plan["gold_budget"],
                                       "diamond_refresh": settings["dispatch"]["diamond_refresh"],
                                       "options": settings["dispatch"] if settings else None}}
            elif care_plan is not None and not care_plan["settings"]["dispatch"]["enabled"]:
                from copy import deepcopy
                options = deepcopy(self.params)
                options.setdefault("dispatch", {}).update(max_orders=0, claim_first=False)
            if care_plan is not None and daily_mode:
                from copy import deepcopy
                from unattended_runtime import account_key
                options = deepcopy(options)
                options.setdefault("hangji", {})["idle_headroom"] = care_plan["settings"]["dispatch"]["idle_headroom"]
                options["_care_daily"] = {}
                for account in accs:
                    name = account["account"]
                    ledger = self._care_state.value["roles"].get(account_key(account), {})
                    excluded = list(care_plan.get("daily_excluded", {}).get(name, []))
                    options["_care_daily"][name] = {
                        "excluded_keys": excluded,
                        "retry_keys": care_plan.get("daily_retry", {}).get(name),
                        "skip_finalization": ledger.get("daily_finalization_blocked", False)}
            multi_worker = MI.MultiWorker(
                accs, keys, params=options, formation=self.formation_no,
                concurrency=conc, channel_default=self._cur_channel(), daily_mode=daily_mode,
                dispatch_refresh_diamonds=(False if care_plan else self.chk_dispatch_diamonds.isChecked())
                if daily_mode else None)
        except Exception as error:
            self.log("[多开] 未能建立任务：" + (
                str(error) if isinstance(error, ValueError) else type(error).__name__))
            if daily_mode:
                self.lb_daily.setText("批量日常未启动：设置无效" if isinstance(error, ValueError)
                                      else "批量日常未启动：任务建立失败")
                self._set_daily_outcome("error")
            return
        # Release existing sessions before any same-account batch login can kick them.
        data_window = getattr(self, "_panel_win", None)
        if data_window is not None and not getattr(data_window, "_closed", False):
            if not data_window.do_logout():
                self.log("[多开] 数据窗口尚未释放连接，未启动")
                multi_worker.deleteLater()
                return
        if self.bot is not None:
            self.bot.close()
            self.bot = None
        pending = getattr(self.login_obj, "_pending_cli", None)
        if pending is not None:
            pending.close()
        self.login_obj = None
        self.roles = []
        self.lst_roles.clear()
        self._connected_account = None
        self._reset_session_display()
        self.lb_role.setText("批量会话")
        self._multi_mode = "simple_daily" if daily_mode else "selected"
        self._multi_active = True
        self._pending_multi_results = None
        self._last_multi_results = {}
        self._multi_fill(
            accs, len(multi_worker.mr.daily_keys) + 1 if daily_mode else None)
        if daily_mode:
            self.main_tabs.setCurrentIndex(1)
            self.tabs.setCurrentWidget(self.multi_tab)
        self.log(f"=== 多开：{len(accs)} 个账号，并发 {conc}，"
                 f"任务 {len(keys)} 个 ===")

        self.multi_worker = multi_worker
        self.multi_worker.log_line.connect(self.log)
        self.multi_worker.inst_status.connect(self._multi_on_status)
        self.multi_worker.inst_log.connect(self._multi_on_log)
        self.multi_worker.inst_result.connect(
            lambda account, row, owner=multi_worker:
            self._multi_on_result(account, row) if self.multi_worker is owner else None)
        self.multi_worker.inst_progress.connect(self._multi_on_progress)
        self.multi_worker.all_done.connect(self._multi_on_done)
        self.multi_worker.finished.connect(self._on_multi_thread_finished)
        self._busy(True)
        self.btn_multi.setEnabled(False)
        self.btn_multi_stop.setEnabled(True)
        self.lb_multi_sum.setText("启动中…")
        try:
            self.multi_worker.start()
            if care_plan is not None:
                self.lb_care.setText("日常轮巡中" if daily_mode else
                                     {"gem": "宝石补位中", "interstellar": "星際開拓中",
                                      "labyrinth": "隕落迷宮中"}.get(care_plan["kind"], "派遣轮巡中"))
            return True
        except Exception as error:
            if self.multi_worker.isRunning():
                self.log("[多开] 启动返回异常，原线程仍运行，等待结束：" + type(error).__name__)
                return True
            self._multi_active = False
            self._multi_mode = None
            self._busy(False)
            self.btn_multi_stop.setEnabled(False)
            self.lb_multi_sum.setText("启动失败")
            self.log("[多开] 启动失败：" + type(error).__name__)
            return False

    def _multi_on_status(self, account, state, detail):
        self._multi_set(account, state, detail)
        dialog = self._multi_details.get(account)
        if dialog is not None and account not in self._last_multi_results:
            dialog.set_result({"state": state, "detail": detail})
        self._multi_summary()

    def _multi_on_log(self, account, s):
        # 日志打到主日志区（已带账号前缀）
        self.log(s)
        line = redact(s, self._multi_detail_secrets)
        self._multi_logs.setdefault(account, deque(maxlen=2000)).append(line)
        dialog = self._multi_details.get(account)
        if dialog is not None:
            dialog.append_log(line)

    def _multi_on_result(self, account, result):
        self._last_multi_results[account] = result
        saved = getattr(self, "_history_saved_accounts", set())
        if account not in saved and result.get("state", "").startswith(("✅", "⚠️", "❌", "已取消")):
            try:
                from run_history import save_result
                row = self.multi_rows.get(account)
                label = self.tb_multi.item(row, 0).text() if row is not None else account
                plan = getattr(self, "_care_plan", None)
                kind = plan["kind"] if plan else "daily" if self._multi_mode == "simple_daily" else "所选任务"
                save_result(label, kind, result, self._multi_logs.get(account, ()), self._multi_detail_secrets)
                saved.add(account)
                self._history_saved_accounts = saved
            except Exception as error:
                self.log("[历史] 本账号详情未保存：" + type(error).__name__)
        dialog = self._multi_details.get(account)
        if dialog is not None:
            dialog.set_result(result)

    def _show_multi_detail(self, row, column=0):
        item = self.tb_multi.item(row, 0)
        if item is None:
            return
        account = item.data(QtCore.Qt.UserRole)
        if not account:
            return
        dialog = self._multi_details.get(account)
        if dialog is None:
            from multi_result_dialog import MultiResultDialog
            result = self._last_multi_results.get(account) or {
                "state": self.tb_multi.item(row, 3).text(),
                "detail": self.tb_multi.item(row, 5).toolTip() or self.tb_multi.item(row, 5).text()}
            dialog = MultiResultDialog(self, item.text(), result, self._multi_logs.get(account, ()),
                                       self._multi_detail_secrets)
            self._multi_details[account] = dialog
            dialog.finished.connect(
                lambda _=0, key=account, owner=dialog:
                self._multi_details.pop(key, None) if self._multi_details.get(key) is owner else None)
        dialog.show()
        dialog.raise_()
        dialog.activateWindow()

    def _multi_on_done(self, results):
        self._pending_multi_results = results

    def _multi_on_progress(self, account, value, total):
        row = self.multi_rows.get(account)
        if row is not None:
            progress = self.tb_multi.cellWidget(row, 6)
            progress.setMaximum(total)
            progress.setValue(value)

    def _apply_multi_results(self, results):
        from multi_instance import batch_outcome_counts
        counts = batch_outcome_counts(results.values())
        self.lb_multi_sum.setText(
            f"完成 {counts['ok']} / 待检查 {counts['part']} / "
            f"失败 {counts['fail']} / 取消 {counts['cancelled']} / 共 {counts['total']}")
        # 回填每个账号的计数
        for acc, v in (results or {}).items():
            self._multi_on_result(acc, v)
            self._multi_set(acc, v.get("state", ""), v.get("detail", ""))
            row = self.multi_rows.get(acc)
            daily = v.get("daily")
            if row is not None and daily:
                self.tb_multi.item(row, 5).setToolTip(daily.get("detail", ""))
                progress = self.tb_multi.cellWidget(row, 6)
                self._set_daily_outcome(daily.get("outcome", "error"), progress)
                progress.setToolTip(daily.get("detail", ""))
            elif row is not None and self._multi_mode == "simple_daily":
                progress = self.tb_multi.cellWidget(row, 6)
                self._set_daily_outcome(
                    "stopped" if v.get("state") == "已取消" else "error", progress)
                progress.setToolTip(v.get("detail", ""))
            self._multi_counts(acc, v.get("ok", 0), v.get("skip", 0),
                               v.get("fail", 0), v.get("manual", 0))
            self._multi_role(acc, v.get("role", ""))
        self.log("=== 多开执行结束 ===")

    def _on_multi_thread_finished(self):
        results = self._pending_multi_results
        if results is None:
            results = {item.account: {"state": "❌ 失败", "detail": "线程退出但未返回结果", "fail": 1}
                       for item in self.multi_worker.mr.insts}
        self._pending_multi_results = None
        self._last_multi_results = results
        self._apply_multi_results(results)
        self._multi_active = False
        self._multi_mode = None
        self._busy(False)
        self.btn_multi_stop.setEnabled(False)
        self._care_finished(results)
        self.multi_batch_finished.emit(results)
        if self._closing:
            QtCore.QTimer.singleShot(0, self.close)

    def on_multi_stop(self):
        if getattr(self, "_care_plan", None) is not None and self.chk_care.isChecked():
            self.chk_care.setChecked(False)
        if getattr(self, "multi_worker", None):
            self.multi_worker.stop()
            self.log("[多开] 已请求停止…")
            self.btn_multi_stop.setEnabled(False)

    # ================= 右侧 / 日志 =================
    def _right_panel(self):
        box = QtWidgets.QGroupBox("信息")
        box.setFixedWidth(210)
        v = QtWidgets.QVBoxLayout(box)
        self.lb_info = QtWidgets.QLabel("就绪")
        self.lb_info.setWordWrap(True)
        self.lb_info.setAlignment(QtCore.Qt.AlignTop)
        v.addWidget(self.lb_info, 1)
        v.addWidget(QtWidgets.QLabel("执行结果"))
        self.tb_stats = QtWidgets.QTableWidget(0, 2)
        self.tb_stats.setHorizontalHeaderLabels(["项", "值"])
        self.tb_stats.horizontalHeader().setStretchLastSection(True)
        self.tb_stats.verticalHeader().setVisible(False)
        self.tb_stats.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb_stats, 1)
        return box

    def _log_panel(self):
        box = QtWidgets.QGroupBox("日志")
        v = QtWidgets.QVBoxLayout(box)
        self.txt_log = QtWidgets.QPlainTextEdit()
        self.txt_log.setReadOnly(True)
        self.txt_log.setMaximumBlockCount(4000)
        f = QtGui.QFont("Consolas", 9)
        self.txt_log.setFont(f)
        v.addWidget(self.txt_log)
        h = QtWidgets.QHBoxLayout()
        h.addStretch(1)
        b = QtWidgets.QPushButton("清空日志")
        b.clicked.connect(self.txt_log.clear)
        h.addWidget(b)
        b2 = QtWidgets.QPushButton("保存日志")
        b2.clicked.connect(self.on_save_log)
        h.addWidget(b2)
        v.addLayout(h)
        return box

    # ---------- 状态 ----------
    def _restore_state(self):
        saved = set(self.state.get("checked") or [])
        if saved:
            for tb in self.tables.values():
                for r in range(tb.rowCount()):
                    it = tb.item(r, 0)
                    k = it.data(QtCore.Qt.UserRole)
                    it.setCheckState(QtCore.Qt.Checked if k in saved
                                     else QtCore.Qt.Unchecked)
        self.log(f"已加载 {len(self.tasks)} 个任务；"
                 f"上次勾选 {len(saved)} 个")

    def checked_keys(self):
        out = []
        for tb in self.tables.values():
            for r in range(tb.rowCount()):
                it = tb.item(r, 0)
                if it.checkState() == QtCore.Qt.Checked:
                    out.append(it.data(QtCore.Qt.UserRole))
        return out

    def _saved_checked_keys(self):
        # Retired presentation entries stay in old saved profiles without running.
        hidden = set(self.state.get("checked") or []) & WUI.HIDDEN_TASKS
        return self.checked_keys() + sorted(hidden)

    def _set_all(self, v):
        for tb in self.tables.values():
            for r in range(tb.rowCount()):
                tb.item(r, 0).setCheckState(
                    QtCore.Qt.Checked if v else QtCore.Qt.Unchecked)

    def _invert(self):
        for tb in self.tables.values():
            for r in range(tb.rowCount()):
                it = tb.item(r, 0)
                it.setCheckState(QtCore.Qt.Unchecked
                                 if it.checkState() == QtCore.Qt.Checked
                                 else QtCore.Qt.Checked)

    def _set_status(self, key, status, detail=""):
        """★ 5 列布局：0=勾选 1=名称 2=战斗配置 3=状态 4=说明。

        状态写第 3 列；说明列保持协议说明不动（详情只进日志）。
        """
        for tb in self.tables.values():
            for r in range(tb.rowCount()):
                it = tb.item(r, 0)
                if it.data(QtCore.Qt.UserRole) == key:
                    st = tb.item(r, 3)
                    if st is None:
                        st = QtWidgets.QTableWidgetItem("")
                        tb.setItem(r, 3, st)
                    st.setText(status)
                    head = status.split()[0] if status else ""
                    # ★ 五态配色（已就绪是灰蓝「正常」色，不是失败红）
                    color = {"✅": "#0a7d20", "○": "#4a6a9a", "-": "#888",
                             "❌": "#c00", "..": "#06c"}.get(head, "#000")
                    st.setForeground(QtGui.QColor(color))
                    # 详情附加到说明列末尾（不覆盖原协议说明）
                    if detail:
                        dcol = tb.item(r, 4)
                        if dcol is not None:
                            base = (dcol.text() or "").split("  |  ")[0]
                            dcol.setText(f"{base}  |  {detail}")
                            dcol.setToolTip(detail)
                    tb.scrollToItem(it)
                    return

    # ---------- 日志 ----------
    def log(self, s):
        """★ 日志（带缓冲，防卡顿）。

        ★★ 为什么改（用户反馈「点一下就卡」）：
            原来每来一行就 `appendPlainText` + `setValue(scrollbar.maximum())`
            —— 一条命令好几帧日志，GUI 事件循环被重绘占满 ⇒ 卡。
            ⇒ 改成**攒 120ms 一起刷**（定时器），并把滚动也一起做。
        """
        if QtCore.QThread.currentThread() != self.thread():
            self._queued_log.emit(str(s))
            return
        ts = time.strftime("%H:%M:%S")
        password = getattr(self, "ed_password", None)
        secrets = [password.text()] if password is not None else []
        line = redact(f"[{ts}] {s}", secrets)
        sink = getattr(self, "_session_log", None)
        if sink is not None and not sink.write(line):
            if not getattr(self, "_session_log_error", None):
                self._session_log_error = "write-failed"
                self._log_buf.append(
                    f"[{ts}] [日志] 自动保存失败，界面日志仍保留")
        # 同步到仪表盘日志（也走缓冲）
        try:
            if getattr(self, "dash", None):
                self._log_buf_dash.append(line)
        except Exception:
            pass
        self._log_buf.append(line)
        if getattr(self, "_log_timer", None) is None:
            self._log_timer = QtCore.QTimer(self)
            self._log_timer.setSingleShot(True)
            self._log_timer.setInterval(120)
            self._log_timer.timeout.connect(self._flush_log)
        if not self._log_timer.isActive():
            self._log_timer.start()

    def _flush_log(self):
        """把攒下的日志一次性写进控件（120ms 一批）。"""
        buf, self._log_buf = getattr(self, "_log_buf", []), []
        if buf:
            self.txt_log.appendPlainText("\n".join(buf))
            sb = self.txt_log.verticalScrollBar()
            sb.setValue(sb.maximum())
        dbuf = getattr(self, "_log_buf_dash", [])
        if dbuf and getattr(self, "dash", None):
            self._log_buf_dash = []
            try:
                self.dash.append_log("\n".join(dbuf))
            except Exception:
                pass

    # ---------- 动作 ----------
    def _operation_active(self, *, allow_settings=None, ignore_version=False):
        return bool(getattr(self, "_care_reconciler", None) is not None
                    or (not ignore_version and getattr(getattr(self, "_app_update", None), "blocked", False))
                    or getattr(getattr(self, "_activity_discovery", None), "prefetch_worker", None) is not None
                    or getattr(getattr(self, "_recovery", None), "worker", None) is not None
                    or getattr(self, "_spend_confirming", False)
                    or getattr(self, "_care_configuring", False)
                    or (getattr(self, "_settings_dialog", None) is not None
                        and self._settings_dialog is not allow_settings)
                    or getattr(self, "_account_dialog", None) is not None
                    or getattr(self, "_login_active", False) or getattr(self, "_multi_active", False)
                    or getattr(self, "_worker_mode", None) or any(
            worker is not None and worker.isRunning() for worker in (
                getattr(self, "worker", None), getattr(self, "lw", None),
                getattr(self, "multi_worker", None))))

    def _other_window_active(self):
        status = getattr(self, "_care_status_dialog", None)
        if status is not None and status.history_worker is not None:
            return True
        for window in (getattr(self, "_panel_win", None), getattr(self, "content_win", None)):
            if window is None:
                continue
            active = getattr(window, "has_active_work", None)
            if callable(active) and active():
                return True
            panels = getattr(window, "panels", [])
            owners = [window] + (list(panels.values()) if isinstance(panels, dict)
                                 else [panel for _name, panel in panels])
            threads = list(window.findChildren(QtCore.QThread))
            for owner in owners:
                if getattr(owner, "_daily_busy", False) or getattr(owner, "_login_busy", False):
                    return True
                threads.extend(getattr(owner, key, None) for key in ("_worker", "_wk", "worker", "_th"))
            if any(isinstance(worker, QtCore.QThread) and worker.isRunning() for worker in threads):
                return True
        return False

    def _busy(self, b):
        if b and not self._busy_controls:
            widgets = [getattr(self, key, None) for key in (
                "btn_start", "btn_daily", "btn_daily_batch", "btn_multi_daily", "btn_gapscan",
                "btn_login", "btn_connect", "btn_refresh", "btn_device", "btn_bind_care",
                "btn_reconnect",
                "ed_account", "ed_password", "cb_known", "cb_channel", "btn_add_account", "lst_roles", "btn_content",
                "btn_cfg", "btn_cfg_one", "btn_formation", "btn_accounts", "btn_sched", "btn_care_settings",
                "btn_all", "btn_none", "btn_invert", "chk_dispatch_diamonds", "btn_multi",
                "btn_multi_accounts", "sp_conc", "dash")]
            widgets.extend(self.tables.values())
            widgets.extend(self.activity_center.controls())
            widgets.append(getattr(self, "_panel_win", None))
            if (getattr(self, "_formation_editor_target", None) is None
                    and getattr(self, "_content_target", None) is None):
                widgets.append(getattr(self, "content_win", None))
            self._busy_controls = [(widget, widget.isEnabled()) for widget in widgets if widget is not None]
            for widget, _enabled in self._busy_controls:
                widget.setEnabled(False)
        elif not b:
            for widget, enabled in self._busy_controls:
                widget.setEnabled(enabled)
            self._busy_controls = []
            self.btn_connect.setEnabled(bool(self.roles and self.login_obj))
            self._update_care_binding()
        self.btn_stop.setEnabled(b)
        self.btn_daily_stop.setEnabled(b)

    @yield_activity_prefetch
    def _start_worker(self, keys, action="run", cred=None, account=None, srv=None, params=None):
        # ★ 批量模式下允许连跑（旧 worker 已结束，只是对象还留着）
        if (self._operation_active() or self._other_window_active()
                or getattr(getattr(self, "_desktop", None), "paused", False)):
            self.log("已有操作正在运行，未启动另一项任务")
            return
        if self.worker is not None and not self.worker.isRunning():
            self.worker = None          # 清掉已结束的旧 worker
        # ★ 必须已进服（有 bot）才能跑任务
        if not getattr(self, "bot", None):
            QtWidgets.QMessageBox.information(
                self, "提示", "请先「登录（纯脱机）」并「连接进服」")
            return
        self._busy(True)
        # 区服从选中的角色取（GUI 没有独立的区服输入框）
        srv_id = srv
        if not srv_id:
            _r = self._sel_role()
            if _r:
                srv_id = _r.get("srv_id")
        from copy import deepcopy
        options = deepcopy(self.params if params is None else params)
        self._worker_mode = action
        self._pending_worker_results = None
        self.worker = None
        try:
            if action == "simple_daily":
                self.worker = GB.GuiDailyWorker(self.bot, keys, params=options,
                                               formation=self.formation_no)
            elif action == "dashboard":
                self.worker = GB.GuiDashboardWorker(self.bot)
            elif action == "detail":
                detail = options["detail"]
                self.worker = GB.GuiDetailWorker(self.bot, detail["kind"], detail["values"])
            elif action == "content":
                values = options["content"]
                target = self._content_target
                generation = values["generation"]
                form_generation = target.p_form._generation
                roster = target._roster_snapshot if values["section"] in ("growth", "partner_detail") else None
                self.worker = GB.GuiContentWorker(
                    self.bot, values["section"], mode=values["mode"], selected=values["selected"],
                    roster=roster,
                    valid=lambda: generation == target._query_generation and not self._closing
                    and (roster is None or target._roster_snapshot is roster)
                    and (values["section"] != "all" or form_generation == target.p_form._generation))
            elif action in ("formation", "formation_editor"):
                formation = options["formation"]
                generation = formation["generation"]
                target = getattr(self, "_formation_editor_target", None)
                valid = ((lambda: target._generation == generation and not self._closing)
                         if action == "formation_editor" else
                         (lambda: generation == self._formation_generation and not self._closing))
                self.worker = GB.GuiFormationWorker(
                    self.bot, formation["action"], formation["mode"], plan=formation["plan"],
                    valid=valid)
            else:
                self.worker = Worker(keys, action=action, cred=cred,
                                     account=account or self.ed_account.text().strip(),
                                     srv=srv_id, bot=self.bot, params=options,
                                     formation=self.formation_no)
            self.worker.log_line.connect(self.log)
            self.worker.status.connect(self._set_status)
            if action == "simple_daily":
                self.worker.status.connect(self._on_daily_status)
            self.worker.done.connect(self._on_done)
            self.worker.finished.connect(self._on_worker_finished)
            self.worker.resources_ready.connect(self._show_resources)
            self.worker.bag_ready.connect(self._show_bag)
            self.worker.progress.connect(self._on_worker_progress)
            self.worker.start()
            return True
        except Exception as error:
            if self.worker is not None and self.worker.isRunning():
                self.worker.stop()
                self.log("任务启动异常，已请求停止并等待线程结束")
                return False
            self._worker_mode = None
            self._pending_worker_results = None
            self._busy(False)
            self.log("任务未启动：" + type(error).__name__)
            if action == "dashboard":
                self.dash.lb_key.setText("活动查询未启动")
            return False

    @QtCore.pyqtSlot(int, int)
    def _on_worker_progress(self, i, n):
        self.progress.setMaximum(n)
        self.progress.setValue(i)
        if self._worker_mode == "simple_daily":
            self.daily_progress.setMaximum(n)
            self.daily_progress.setValue(i)

    @QtCore.pyqtSlot(str, str, str)
    def _on_daily_status(self, key, state, detail):
        if state == "执行中":
            self.lb_daily.setText("执行中：" + self.tasks[key].name)

    def _set_daily_outcome(self, outcome, bar=None):
        bar = self.daily_progress if bar is None else bar
        bar.setProperty("outcome", outcome)
        bar.style().unpolish(bar)
        bar.style().polish(bar)
        bar.update()

    @yield_activity_prefetch
    def on_simple_daily(self):
        if self._operation_active() or self._other_window_active():
            self.log("已有操作正在运行，未重复启动日常")
            return
        if self.bot is not None and self._connected_account != (
                self.ed_account.text().strip(), self._cur_channel()):
            self.log("当前账号与已进服会话不同，请先重新登录并连接")
            self.lb_daily.setText("日常未启动：请确认登录账号")
            return
        import daily_runtime as DR
        try:
            keys, params = DR.simple_daily_profile(
                self.params, dispatch_refresh_diamonds=self.chk_dispatch_diamonds.isChecked())
        except ValueError as error:
            self.log("日常设置无效：" + str(error))
            self.lb_daily.setText("日常未启动：设置无效")
            self._set_daily_outcome("error")
            return
        self._last_daily_result = None
        self.lb_daily.setText("日常：准备执行")
        self._set_daily_outcome("running")
        if not self._start_worker(keys, action="simple_daily", params=params) and not self._operation_active():
            self.lb_daily.setText("日常未启动，请查看日志")
            self._set_daily_outcome("error")

    def _cur_channel(self):
        """当前选中的渠道 id。"""
        try:
            return self.cb_channel.currentData() or "gjx"
        except Exception:
            return "gjx"

    def get_bot(self):
        return None if self._closing else self.bot

    @yield_activity_prefetch
    def _start_detail_operation(self, dialog, kind, values=None):
        if self._closing or self._operation_active() or self._other_window_active():
            dialog.set_status("已有操作正在运行，未重复执行")
            return False
        if self.bot is None or not dialog.source_current(self.bot):
            dialog.set_status("详情不属于当前进服角色，未操作")
            return False
        self._detail_target = dialog
        dialog.operation_started(kind)
        if not self._start_worker(["detail"], action="detail",
                                  params={"detail": {"kind": kind, "values": values or {}}}):
            if self._worker_mode == "detail" and self.worker is not None and self.worker.isRunning():
                return False
            from task_registry import TaskResult
            self._detail_target = None
            dialog.operation_finished(TaskResult(False, 0, "详情操作未启动"), None)
            return False
        return True

    def _start_formation_editor_operation(self, editor, action, plan=None):
        if (self._closing or self._operation_active() or self._other_window_active()
                or getattr(editor.owner.parentWidget(), "_content_closing", False)):
            editor.lb.setText("已有操作正在运行，未重复执行布阵")
            return False
        if (self.bot is None or self._connected_account != (
                self.ed_account.text().strip(), self._cur_channel())
                or (action != "editor_query" and not editor.source_current())):
            editor.lb.setText("布阵页面不属于当前账号或连接，请重新查询")
            return False
        self._formation_editor_target = editor
        started = self._start_worker(["formation"], action="formation_editor", params={
            "formation": {"action": action, "mode": editor.cb_mode.currentData(), "plan": plan,
                          "generation": editor._generation}})
        if started or (self.worker is not None and self.worker.isRunning()
                       and self._worker_mode == "formation_editor"):
            editor.operation_started(action)
        else:
            self._formation_editor_target = None
            from task_registry import TaskResult
            editor.operation_finished(TaskResult(False, 0, "布阵操作未启动"), None, None)
        return bool(started)

    def _start_content_operation(self, tabs, section, selected=None):
        if self._closing or self._operation_active() or self._other_window_active():
            return False
        from content_runtime import SECTIONS
        if section not in SECTIONS:
            return False
        if (self.bot is None or self._connected_account != (
                self.ed_account.text().strip(), self._cur_channel())):
            self.lb_content.setText("当前账号未连接，请先登录对应角色")
            return False
        if section in ("growth", "partner_detail") and not tabs.source_current():
            self.lb_content.setText("所选伙伴不属于当前会话，请刷新伙伴列表")
            return False
        if section in ("growth", "partner_detail"):
            from content_runtime import RosterSnapshot, StaleRoster
            try:
                if not isinstance(tabs._roster_snapshot, RosterSnapshot):
                    raise StaleRoster("请先刷新当前角色的伙伴列表")
                tabs._roster_snapshot.check_source(self.bot)
            except StaleRoster as error:
                tabs.invalidate_roster(str(error))
                self.lb_content.setText(str(error))
                return False
        elif section in ("partners", "all"):
            tabs._roster_snapshot = None
        if not tabs.source_current():
            tabs.clear_source()
        elif section == "all":
            tabs.p_form.request_stop_work()
        tabs._query_generation += 1
        self._content_target = tabs
        mode_combo = getattr(tabs.p_form, "cb_mode", None)
        started = self._start_worker(["content"], action="content", params={"content": {
            "section": section, "selected": selected, "mode": mode_combo.currentData() if mode_combo is not None else None,
            "generation": tabs._query_generation}})
        if started or (self._worker_mode == "content" and self.worker is not None and self.worker.isRunning()):
            tabs.operation_started(section)
        else:
            self._content_target = None
            from task_registry import TaskResult
            tabs.operation_finished(TaskResult(False, 0, "游戏内容查询未启动"), None, None)
            self.lb_content.setText("游戏内容查询未启动")
        return bool(started)

    @yield_activity_prefetch
    def on_login(self):
        """nvshen_gui"""
        if (self._operation_active() or self._other_window_active()
                or getattr(getattr(self, "_desktop", None), "paused", False)):
            return
        acc = self.ed_account.text().strip()
        pw = self.ed_password.text()
        if not acc or not pw:
            QtWidgets.QMessageBox.information(self, "提示", "请填账号和密码")
            return
        self._recovery.forget()
        ch = self._cur_channel()
        try:
            role_binding = self._saved_role_binding(acc, ch)
        except Exception as error:
            self.log("[登录] 账号资料无法读取，未启动登录：" + str(error))
            return
        data_window = getattr(self, "_panel_win", None)
        if data_window is not None and not getattr(data_window, "_closed", False):
            from saved_role_account import shared_login_session
            try:
                existing = shared_login_session(
                    [bot for bot in getattr(data_window, "known_shared_sessions", lambda: [])()
                     if bot is not self.bot],
                    acc, ch, role_binding)
            except RuntimeError as error:
                self.log("[登录] " + str(error))
                return
            if existing is not None:
                self.log("[登录] 该账号已在数据窗口连接，请先在那里断开，未重复登录")
                return
        if data_window is not None and not data_window._owns_bot and data_window._bot is self.bot:
            data_window.do_logout()
        if self.bot is not None:
            self.bot.close()
            self.bot = None
        pending = getattr(self.login_obj, "_pending_cli", None)
        if pending is not None:
            pending.close()
        self.login_obj = None
        self.roles = []
        self._connected_account = None
        self._reset_session_display()
        self._login_input = (acc, pw, ch)
        self.log(f"--- 登录 {acc}（纯脱机 · 渠道 {ch}）---")
        self.lb_role.setText("登录中…")
        self.lst_roles.clear()
        self.btn_connect.setEnabled(False)

        self._launch_login_worker(
            LoginWorker(acc, pw, channel=ch, role_binding=role_binding), "login")

    def _launch_login_worker(self, worker, phase):
        self.lw = worker
        self._login_workers.append(worker)
        self._login_phase = phase
        self._login_error = ""
        self._login_active = True
        self._stop_login = False
        self._busy(True)
        worker.log_line.connect(self.log)
        if phase == "login":
            worker.roles_ready.connect(self._on_roles)
        else:
            worker.bot_ready.connect(self._on_bot)
        worker.failed.connect(self._on_login_fail)
        worker.finished.connect(self._on_login_thread_finished)
        worker.start()

    def _on_login_fail(self, msg):
        self._login_error = msg
        self.log(f"[!] {msg}")
        self.lb_role.setText("登录失败")

    @QtCore.pyqtSlot()
    def _on_login_thread_finished(self):
        phase = self._login_phase
        self._login_active = False
        success = not self._login_error and not self._stop_login
        if not success:
            if self.bot is not None:
                self.bot.close()
                self.bot = None
            pending = getattr(self.login_obj, "_pending_cli", None)
            if pending is not None:
                pending.close()
            self.login_obj = None
            self.roles = []
            self.lst_roles.clear()
            self._connected_account = None
            self._login_input = ("", "", "")
            self._reset_session_display()
            self.lb_role.setText("登录已停止" if self._stop_login else "登录失败")
        self._busy(False)
        self.login_stage_finished.emit(phase, success)
        if getattr(self, "_closing", False):
            QtCore.QTimer.singleShot(0, self.close)
            return
        if not success:
            if getattr(self, "_batch_queue", None) is not None:
                self._on_login_fail_quiet(self._login_error or "已停止登录")
            return
        if phase == "login" and getattr(self, "_batch_queue", None) is not None:
            self._batch_connect_first()
        elif phase == "connect" and getattr(self, "_pending_batch_run", False):
            self._pending_batch_run = False
            keys = getattr(self, "_batch_keys", None) or []
            if keys:
                started = self._start_worker(keys, action="run")
                if not started and not self._operation_active():
                    self._on_batch_fail("任务未启动，未执行本账号任务")
            else:
                self._next_batch()

    def _on_roles(self, roles, cred, login_obj=None):
        """★ 三参数版：login_obj 随 signal 到（修 bug2 的赋值竞态）。"""
        if self._stop_login:
            pending = getattr(login_obj, "_pending_cli", None)
            if pending is not None:
                pending.close()
            self._login_error = "已停止登录"
            return
        self.roles = roles
        self.cred = cred
        if login_obj is not None:
            self.login_obj = login_obj
        self.lst_roles.clear()
        for r in roles:
            tag = f"{r.get('srv_name') or r['srv_id']}  {r['name']}  lev={r['lev']}"
            it = QtWidgets.QListWidgetItem(tag)
            it.setData(QtCore.Qt.UserRole, r)
            if r.get("is_online"):
                it.setForeground(QtGui.QColor("#c60"))
            self.lst_roles.addItem(it)
        if roles:
            self.lst_roles.setCurrentRow(0)
        self.lb_role.setText(
            f"已登录 {cred.get('username')}（{cred.get('user_id')}）\n"
            f"{len(roles)} 个角色，选一个后点「连接进服」")
        self.log(f"[登录] 成功，{len(roles)} 个角色可选（纯脱机，无需模拟器）")

    def _sel_role(self):
        it = self.lst_roles.currentItem()
        return it.data(QtCore.Qt.UserRole) if it else None

    @yield_activity_prefetch
    def on_connect(self):
        """用纯脱机会话 + 选中角色进服（复用登录时的连接）。"""
        if (self._operation_active() or self._other_window_active()
                or getattr(getattr(self, "_desktop", None), "paused", False)):
            return
        if self._login_input[0::2] != (self.ed_account.text().strip(), self._cur_channel()):
            self.log("账号或渠道已改变，请先重新登录")
            return
        r = self._sel_role()
        if not r:
            QtWidgets.QMessageBox.information(self, "提示", "请先选一个角色")
            return
        if not getattr(self, "login_obj", None):
            QtWidgets.QMessageBox.information(
                self, "提示", "请先点「登录（纯脱机）」")
            return
        self.log(f"--- 连接 {r['name']} @ {r['srv_id']} ---")
        # ★ 传入缓存的登录器实例（gui_bridge 用它，不再依赖未赋值的 self._ol）
        self._launch_login_worker(
            LoginWorker(self.ed_account.text().strip(), self.ed_password.text(),
                        action="connect", role=r, login_obj=self.login_obj,
                        channel=self._cur_channel()), "connect")

    def _on_bot(self, bot, recovering=False):
        if self._stop_login:
            bot.close()
            self._login_error = "已停止登录"
            return
        self._reset_session_display(keep_daily=recovering)
        self.bot = bot
        self._connected_account = (self._login_input[0], self._login_input[2])
        self._recovery.bind(bot)
        self._activity_discovery.bind(bot)
        self.lb_connection.setText("连接正常")
        self.lb_role.setText(
            f"已进服 {bot.role.get('name')} lev={bot.role.get('lev')} "
            f"@{bot.role.get('srv_id')}")
        self.log("[进服] ✅ 可以开始跑任务了")
        # ★ 仪表盘：填角色卡 + 任务统计
        try:
            if getattr(self, "dash", None):
                self.dash.set_role(bot.role, self._cur_channel(),
                                   bot.role.get("srv_id"))
                self.dash.set_task_stats(self.tasks, set(self.checked_keys()))
        except Exception:
            pass
        from nvshen_bot import valid_asset_snapshot
        assets = getattr(bot, "assets", None)
        if valid_asset_snapshot(assets):
            self._show_resources(assets)
        self.lb_info.setText("已连接，尚未执行任务")


    def on_read_device(self):
        if self._operation_active():
            return
        """从 CONFIG.xml 读凭据（adb root）。"""
        self.log("--- 读取设备凭据 ---")
        try:
            import subprocess, re, base64
            adb = r"C:\Users\demo_user\AppData\Local\Android\platform-tools\adb.exe"
            serial = "127.0.0.1:7555"
            xml = "/data/data/com.game.nns.gjx/shared_prefs/CONFIG.xml"
            subprocess.run([adb, "-s", serial, "root"], capture_output=True,
                           timeout=30)
            time.sleep(2)
            r = subprocess.run([adb, "-s", serial, "exec-out", "cat", xml],
                               capture_output=True, timeout=40)
            raw = r.stdout
            if b"<map>" not in raw:
                self.log("[!] 读不到 CONFIG.xml（未登录/权限不足）")
                return
            s = re.sub(r"\x00", "", raw.decode("utf-8", "replace"))
            m = re.search(r'<string name="user_info">(.*?)</string>', s, re.S)
            if not m:
                self.log("[!] CONFIG.xml 里没有 user_info（未完成 SDK 登录）")
                return
            b = base64.b64decode(re.sub(r"\s|&#10;", "", m.group(1)))
            toks, i = [], 0
            while i < len(b) - 3:
                if b[i] == 0x74:
                    n = int.from_bytes(b[i + 1:i + 3], "big")
                    if 0 < n <= 4096:
                        try:
                            t = b[i + 3:i + 3 + n].decode("utf-8")
                            if all(ord(ch) >= 32 for ch in t):
                                toks.append(t); i += 3 + n; continue
                        except UnicodeDecodeError:
                            pass
                i += 1
            lit = [t for t in toks if t and t != "Ljava/lang/String;"]
            nums = [t for t in lit if t.isdigit()]
            app = nums[0] if nums else None
            uid = next((t for t in reversed(nums) if t != app), None)
            code = next((t for t in lit
                         if 18 <= len(t) <= 24 and re.fullmatch(r"[A-Za-z0-9_\-]+", t)
                         and t not in (app, uid) and not t.isdigit()), None)
            if not (uid and code):
                self.log(f"[!] 解析失败：找到 {len(lit)} 个字段，"
                         "未获得完整设备凭据")
                return
            self.ed_account.setText(str(uid))
            self.log(f"[设备] account={uid} code=[redacted]")
            self.lb_info.setText(f"设备凭据\naccount={uid}\ncode={code}")
            # 直接用它登录
            self._start_worker([], action="login", cred=code, account=uid)
        except Exception as e:
            self.log(f"[!] 读取设备凭据失败 {type(e).__name__}: {e}")

    @yield_activity_prefetch
    def on_refresh(self):
        if self._operation_active() or self._other_window_active():
            return
        self.log("--- 刷新资源/背包 ---")
        keys = [k for k in ("resources", "bag") if k in self.tasks]
        self._start_worker(keys, action="refresh")

    # ---------- ★ 设置（对标参考工具的 4 个设置对话框）----------
    # ---------- 菜单动作 ----------
    def on_about(self):
        QtWidgets.QMessageBox.information(self, "关于", AI.about_text())

    def on_help(self):
        txt = f"""{AI.APP_NAME} v{AI.VERSION} —— 使用说明

【第一次使用】
  1. 菜单「帮助 → 环境自检」，确认依赖齐全
  2. 左侧填「账号 / 密码」（或从下拉选已存账号）
  3. 点「登录（纯脱机）」→ 出现角色列表
  4. 选一个角色 → 点「连接进服」
  5. 勾选要跑的任务（可「全选」）→ 点「开始」

【全程不需要模拟器】
  账号密码 → SDK 登录 → 换票(base_info) → 区服表
  → 网关 1110 登录 → 10102 进服 → 跑任务

【四个页签】
  资源 ：刷新资源面板 / 背包 / 副本奖励 / 活跃度宝箱
  日常 ：邮件/签到/在线/活跃任务/小助手/快速作战/招募
  活动 ：活动领奖/七天/月卡/七日目标/特权/基金
  战斗 ：公会Boss/星命塔/竞技场/扫荡/无尽（需阵容）

【常用设置】
  · 日常设置：按任务配参数（点金档位、招募次数、竞技场场次…）
  · 战斗配置：选阵容方案编号（0 = 用游戏当前阵容）
  · 账号管理：多账号保存；勾选多个可「批量执行」
                （串行执行，避免同账号并发互踢）

【注意】
  · 同一账号不要同时开两个客户端，会互相顶下线
  · 「跳过」= 合法状态（无可领 / 次数用尽），不是失败
  · 日志可「保存日志」导出，出问题请附日志
"""
        d = QtWidgets.QDialog(self)
        d.setWindowTitle("使用说明")
        d.resize(620, 560)
        v = QtWidgets.QVBoxLayout(d)
        t = QtWidgets.QTextEdit()
        t.setReadOnly(True)
        t.setPlainText(txt)
        v.addWidget(t)
        h = QtWidgets.QHBoxLayout()
        h.addStretch(1)
        b = QtWidgets.QPushButton("关闭")
        b.clicked.connect(d.accept)
        h.addWidget(b)
        v.addLayout(h)
        d.exec_()

    def on_selfcheck(self):
        try:
            import bootstrap
            import io
            buf = io.StringIO()
            old = sys.stdout
            sys.stdout = buf
            try:
                ok, problems, created = bootstrap.check(fix=True)
            finally:
                sys.stdout = old
            body = buf.getvalue()
            if problems:
                body += "\n⚠️ 问题：\n" + "\n".join(f"· {p}" for p in problems)
            else:
                body += "\n✅ 全部就绪"
            QtWidgets.QMessageBox.information(self, "环境自检", body[-1800:])
            self.log("[自检] " + ("通过" if ok else f"{len(problems)} 个问题"))
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "自检失败", str(e))

    def on_open_datadir(self):
        try:
            if sys.platform.startswith("win"):
                os.startfile(AI.HERE)
            elif sys.platform == "darwin":
                os.system(f'open "{AI.HERE}"')
            else:
                os.system(f'xdg-open "{AI.HERE}"')
        except Exception as e:
            self.log(f"[!] 打开目录失败 {e}")

    @yield_activity_prefetch
    def on_task_config(self):
        """「日常设置」——按任务配置参数。"""
        if self._operation_active():
            return
        try:
            from config_dialog import AllConfigDialog
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "错误", f"加载设置模块失败：{e}")
            return
        dlg = AllConfigDialog(self, self.params)
        if dlg.exec_():
            self.params = dlg.result_params()
            import task_config as TC
            TC.save_params(self.params)
            n = sum(1 for k in TC.TASK_PARAMS)
            self.log(f"[设置] 已保存 {n} 个任务的参数")

    @yield_activity_prefetch
    def on_formation(self):
        """「战斗配置」——选择阵容方案编号。"""
        if self._operation_active():
            return
        n, ok = QtWidgets.QInputDialog.getInt(
            self, "战斗配置", "阵容方案编号（0 = 使用游戏当前阵容）：",
            self.formation_no, 0, 30, 1)
        if not ok:
            return
        self.formation_no = n
        self.log(f"[设置] 阵容方案 = {n}" if n else "[设置] 阵容方案 = 默认")
        self._refresh_formation_col()

    def _refresh_formation_col(self):
        for tb in self.tables.values():
            for r in range(tb.rowCount()):
                k_it = tb.item(r, 0)
                c_it = tb.item(r, 2)
                if not k_it or not c_it:
                    continue
                key = k_it.data(QtCore.Qt.UserRole)
                t = self.tasks.get(key)
                if t and getattr(t, "need_team", False):
                    c_it.setText(f"方案 {self.formation_no}")

    def _on_cell_dbl(self, tb, row, col):
        """★ 双击行为（对标雷小伊的二级界面）：

        · 双击「战斗配置」列 → 改阵容方案
        · 双击其它列        → 打开该任务的**专用设置面板**
                              （有专用面板的用专用，否则用通用面板）
        """
        if col == 2:
            self.on_formation()
            return
        it = tb.item(row, 0)
        if not it:
            return
        key = it.data(QtCore.Qt.UserRole)
        self.on_task_config_single(key)

    @yield_activity_prefetch
    def on_task_config_single(self, key):
        """打开单个任务的设置面板（二级界面）。

        优先用专用面板（date / guildrace），否则用通用面板。
        """
        if self._operation_active():
            return
        # ---- 专用面板 ----
        try:
            if key == "date":
                from date_dialog import DateDialog
                dlg = DateDialog(self, self.params)
                if dlg.exec_():
                    self.params = dlg.result_params()
                    import task_config as TC
                    TC.save_params(self.params)
                    self.log("[设置] 酒吧约会参数已保存")
                return
            if key == "guildrace":
                from date_dialog import GuildRaceDialog
                dlg = GuildRaceDialog(self, self.params)
                if dlg.exec_():
                    self.params = dlg.result_params()
                    import task_config as TC
                    TC.save_params(self.params)
                    self.log("[设置] 公会副本竞态参数已保存")
                return
        except Exception as e:
            self.log(f"[!] 专用面板加载失败：{e}")

        # ---- 通用面板 ----
        try:
            from config_dialog import TaskConfigDialog
            import task_config as TC
            if key not in TC.TASK_PARAMS:
                QtWidgets.QMessageBox.information(
                    self, "提示",
                    f"「{self.tasks[key].name}」没有可配参数。\n"
                    f"（双击「战斗配置」列可改阵容方案）")
                return
            source_bot, source_account = self.bot, self._connected_account
            dlg = TaskConfigDialog(self, task_key=key, params=self.params)
            if dlg.exec_():
                self.params = dlg.result_params()
                saved = TC.save_params(self.params)
                if key == "blackshop" and not saved:
                    self.log("[黑市] 配置保存失败，未执行")
                    return
                self.log(f"[设置] {self.tasks[key].name} 参数已保存")
                if key == "blackshop" and dlg.run_requested:
                    if (source_bot is None or self.bot is not source_bot
                            or self._connected_account != source_account
                            or source_account != (self.ed_account.text().strip(), self._cur_channel())):
                        self.log("[黑市] 当前连接或账号已变化，未执行")
                        return
                    if self._confirm_spend([key]):
                        self._start_worker([key], action="run", params=self.params)
        except Exception as e:
            self.log(f"[!] 设置面板加载失败：{e}")

    def on_config_for_selected(self):
        """「设置」按钮：对当前选中的任务打开设置面板。"""
        if self._operation_active():
            return
        # 从当前页签的选中行取任务
        cur = self.tabs.currentWidget()
        if cur not in self.tables.values():
            self.on_task_config()
            return
        rows = {i.row() for i in cur.selectedIndexes()} if cur else set()
        if not rows:
            # 没有选中行 → 用当前页签第一行
            rows = {0} if cur and cur.rowCount() else set()
        if not rows:
            QtWidgets.QMessageBox.information(self, "提示", "请先选中一个任务")
            return
        r = sorted(rows)[0]
        itk = cur.item(r, 0)
        if not itk:
            return
        self.on_task_config_single(itk.data(QtCore.Qt.UserRole))

    @yield_activity_prefetch
    def on_accounts(self):
        """「账号管理」——多账号保存/切换/批量。"""
        if self._closing or self._operation_active() or self._other_window_active():
            return
        try:
            from account_dialog import AccountDialog
            dlg = AccountDialog(self)
        except Exception as e:
            QtWidgets.QMessageBox.warning(self, "错误", f"加载账号模块失败：{e}")
            return
        self._account_dialog = dlg
        self._busy(True)
        try:
            dlg.exec_()
        finally:
            self._account_dialog = None
            self._busy(False)
        if self._closing:
            return
        self._reload_known_accounts()
        pick = getattr(dlg, "picked", None)
        if not pick:
            return
        # 批量执行
        if isinstance(pick, dict) and pick.get("batch"):
            keys = self.checked_keys()
            if not keys:
                QtWidgets.QMessageBox.information(
                    self, "提示", "请先在主界面勾选要批量执行的任务")
                return
            if not self._confirm_spend(keys):
                return
            batch = pick["batch"]
            self.log(f"=== 批量执行：{len(batch)} 个账号 × {len(keys)} 个任务 ===")
            self._batch_bots = []
            self._batch_stop = False
            self._batch_done = []
            self._batch_queue = list(batch)
            self._batch_keys = keys
            self._next_batch()
            return
        # 单个账号回填
        self._apply_saved_account(pick)
        self.log(f"[账号] 已选择 {pick.get('account')}")

    # ---------- 多账号批量执行 ----------
    def _next_batch(self):
        """取下一个账号：登录 → 进服 → 跑同一套任务 → 再下一个。"""
        q = getattr(self, "_batch_queue", [])
        if not q or getattr(self, "_batch_stop", False):
            self.log("=== 批量执行结束 ===")
            self._batch_queue = None
            self._batch_keys = None
            self._batch_account = None
            self._pending_batch_run = False
            self._busy(False)
            return
        a = q.pop(0)
        self._batch_account = a
        idx = len(getattr(self, "_batch_done", []))
        total = idx + 1 + len(q)
        label = (a.get("primary_role") or {}).get("name") or a.get("note") or a.get("account")
        self.log(f"\n--- [{idx+1}/{total}] {label} ---")
        self.ed_account.setText(a.get("account", ""))
        self.ed_password.setText(a.get("password", ""))
        # ★ 账号若带渠道，切到那个渠道；否则用当前选择
        ch = a.get("channel") or self._cur_channel()
        if a.get("channel"):
            for i in range(self.cb_channel.count()):
                if self.cb_channel.itemData(i) == ch:
                    self.cb_channel.setCurrentIndex(i)
                    break
            self.log(f"    （该账号指定渠道 {ch}）")
        # 关掉上一个账号的连接
        if getattr(self, "bot", None):
            try:
                self.bot.close()
            except Exception:
                pass
            self.bot = None
        pending = getattr(self.login_obj, "_pending_cli", None)
        if pending is not None:
            pending.close()
        self.login_obj = None
        self.roles = []
        self._connected_account = None
        self.lst_roles.clear()
        self._reset_session_display()
        self.btn_connect.setEnabled(False)
        # 复用已有登录线程（登录 → 进服）
        self._login_input = (a.get("account", ""), a.get("password", ""), ch)
        self._launch_login_worker(
            LoginWorker(a.get("account", ""), a.get("password", ""),
                        channel=ch, role_binding=a.get("primary_role")), "login")

    def _on_batch_fail(self, msg):
        self.log(f"[!] {msg}")
        self._on_login_fail_quiet(msg)

    def _on_login_fail_quiet(self, msg):
        """批量模式下不弹窗，直接记失败并继续。"""
        if getattr(self, "_batch_queue", None) is not None:
            self._batch_done = getattr(self, "_batch_done", [])
            self._batch_done.append({"err": msg})
            self._next_batch()
        else:
            self._on_login_fail(msg)

    def _batch_connect_first(self):
        """批量模式下，登录完拿第一个角色进服。"""
        if not getattr(self, "_batch_queue", None) and \
                getattr(self, "_batch_keys", None) is None:
            return False
        roles = getattr(self, "roles", None) or []
        if not roles:
            self.log("  该账号无角色，跳过")
            self._next_batch()
            return True
        # 选等级最高的角色
        from saved_role_account import select_primary_role
        try:
            best = select_primary_role(roles, getattr(self, "_batch_account", {}).get("primary_role"))
        except ValueError as error:
            self._on_batch_fail(str(error))
            return True
        for i in range(self.lst_roles.count()):
            it = self.lst_roles.item(i)
            d = it.data(QtCore.Qt.UserRole)
            if d and d.get("rid") == best.get("rid") and d.get("srv_id") == best.get("srv_id"):
                self.lst_roles.setCurrentRow(i)
                break
        self.log(f"  选角 {best.get('name')} lev={best.get('lev')} "
                 f"@{best.get('srv_id')}")
        self._pending_batch_run = True
        self.on_connect()
        return True

    def _task_context_menu(self, table, pos):
        row = table.rowAt(pos.y())
        item = table.item(row, 0) if row >= 0 else None
        key = item.data(QtCore.Qt.UserRole) if item else None
        if key not in self.tasks:
            return
        menu = QtWidgets.QMenu(table)
        action = menu.addAction("单独执行此项")
        if menu.exec_(table.viewport().mapToGlobal(pos)) == action:
            if self._confirm_spend([key]):
                self.log(f"--- 单独执行：{self.tasks[key].name} ---")
                self._start_worker([key], action="run")

    @yield_activity_prefetch
    def on_start(self):
        if self._operation_active() or self._other_window_active():
            return
        keys = self.checked_keys()
        if not keys:
            QtWidgets.QMessageBox.information(self, "提示", "没有勾选任何任务")
            return
        # ★★ 消费确认（真实用户视角）：会花钻石的任务先问一遍
        if not self._confirm_spend(keys):
            return
        save_choices(self._saved_checked_keys(), self.ed_account.text().strip())
        self.log(f"--- 开始 {len(keys)} 个任务 ---")
        self._start_worker(keys, action="run")

    def _confirm_spend(self, keys):
        """已识别的钻石消费需确认；消费检查失败时不启动任务。"""
        if self._closing or self._operation_active() or self._other_window_active():
            return False
        try:
            import spend_guard as SG
            risky = SG.audit(keys, self.params)
        except Exception as error:
            self.log("消费检查未完成：" + type(error).__name__ + "；未执行任务")
            return False
        if not risky:
            return True
        total = sum(c for _k, c, _d in risky)
        lines = [f"· {self.tasks[k].name if k in self.tasks else k}"
                 f" —— 预估 {c} 钻" for k, c, _d in risky]
        txt = (f"以下任务会花费钻石，每个账号合计约 {total} 钻：\n\n"
               + "\n".join(lines)
               + "\n\n确定要执行吗？\n"
                 "（可在「任务设置」里把「钻石预算」设为 0 来禁止花钱）")
        from copy import deepcopy
        def context():
            client = getattr(self.bot, "cli", None)
            role = getattr(self.bot, "role", {}) or {}
            return (self.params, self.ed_account.text().strip(), self._cur_channel(),
                    self.formation_no, tuple(self.checked_keys()), self.bot, self.login_obj,
                    tuple(keys), client, getattr(client, "sock", None),
                    tuple(role.get(key) for key in ("rid", "srv_id", "name")))
        try:
            before = context()
            before = (deepcopy(before[0]),) + before[1:]
        except Exception as error:
            self.log("消费确认未开始：" + type(error).__name__ + "；未执行任务")
            return False
        self._spend_confirming = True
        self._spend_cancelled = False
        try:
            self._busy(True)
            answer = QtWidgets.QMessageBox.question(
                self, "★ 消费确认", txt,
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                QtWidgets.QMessageBox.No)
            if self._closing or self._spend_cancelled:
                self.log("消费确认已停止；未执行任务")
                return False
            if answer != QtWidgets.QMessageBox.Yes:
                self.log(f"用户取消：会花 {total} 钻，已中止")
                return False
            if before != context():
                self.log("账号、任务或设置已变化，请重新确认消费；未执行任务")
                return False
            self.log(f"用户确认：本次将花约 {total} 钻")
            return True
        except Exception as error:
            self.log("消费确认未完成：" + type(error).__name__ + "；未执行任务")
            return False
        finally:
            self._spend_confirming = False
            self._busy(False)

    def on_stop(self):
        monitor = getattr(self, "_activity_discovery", None)
        if monitor is not None:
            monitor.stop()
        recovery = getattr(self, "_recovery", None)
        if recovery is not None:
            recovery.stop()
        status = getattr(self, "_care_status_dialog", None)
        if status is not None and status.history_worker is not None:
            status.close()
        reconciler = getattr(self, "_care_reconciler", None)
        if reconciler is not None:
            reconciler.cancel()
        dialog = getattr(self, "_settings_dialog", None)
        if dialog is not None:
            dialog.reject()
        dialog = getattr(self, "_care_dialog", None)
        if dialog is not None:
            self._care_cancelled = True
            dialog.reject()
        if getattr(self, "chk_care", None) is not None and self.chk_care.isChecked():
            self.chk_care.setChecked(False)
        self._batch_stop = True
        if getattr(self, "_spend_confirming", False):
            self._spend_cancelled = True
            for box in self.findChildren(QtWidgets.QMessageBox):
                if box.isVisible() and box.windowTitle() == "★ 消费确认":
                    button = box.button(QtWidgets.QMessageBox.No)
                    if button is not None:
                        button.click()
        dialog = getattr(self, "_account_dialog", None)
        if dialog is not None:
            dialog.reject()
        if self._multi_active:
            self.on_multi_stop()
        if self._login_active:
            self._stop_login = True
            if self.lw is not None:
                self.lw.requestInterruption()
            self.log("[停止] 已请求停止登录")
        if self.worker:
            try:
                self.worker.stop()          # ★ gui_bridge 的新接口
            except Exception:
                pass
            self.worker._stop = True
            self.log("[停止] 已请求停止，等待当前任务结束…")

    def _on_done(self, results):
        self._pending_worker_results = results

    @QtCore.pyqtSlot()
    def _on_worker_finished(self):
        mode = self._worker_mode
        results = self._pending_worker_results
        if results is None:
            from task_registry import TaskResult
            results = {key: TaskResult(False, 0, "线程退出但未返回结果")
                       for key in self.worker.keys}
        if mode in ("dashboard", "detail", "formation", "formation_editor", "content"):
            if self.worker._stop or self.bot is not self.worker.bot or not self.worker.source_current():
                from task_registry import TaskResult
                self.worker.snapshot = None
                key = "formation" if mode == "formation_editor" else mode
                previous = results.get(key)
                results = {key: TaskResult(False, previous.done if previous else 0,
                                           "操作已停止或连接已变化",
                                           previous.replies if previous else [])}
        self._pending_worker_results = None
        self._worker_mode = None
        self._busy(False)
        self._display_worker_results(mode, results)
        self.task_batch_finished.emit(mode, results)
        if self._closing:
            QtCore.QTimer.singleShot(0, self.close)

    def _display_worker_results(self, mode, results):
        if mode == "content":
            target, self._content_target = self._content_target, None
            result = results.get("content")
            if target is not None:
                target.operation_finished(result, self.worker.snapshot, self.worker)
            if result and result.ok and self.worker.snapshot is not None:
                assets = self.worker.snapshot.get("assets")
                if assets is not None:
                    self._show_resources(assets)
                self.lb_content.setText("游戏内容已刷新")
            else:
                self.lb_content.setText("游戏内容未完成：" + (result.detail if result else "未收到结果"))
            return
        if mode == "formation_editor":
            editor, self._formation_editor_target = self._formation_editor_target, None
            if editor is not None:
                editor.operation_finished(results.get("formation"), self.worker.snapshot, self.worker)
                if getattr(self, "lb_content", None) is not None:
                    result = results.get("formation")
                    self.lb_content.setText("布阵操作已结束" if result and result.ok else "布阵未完成，请查看页面状态")
            return
        if mode == "formation":
            from formation_runtime import summary
            self._last_formation_result = result = results.get("formation")
            snapshot = self.worker.snapshot
            if result and result.ok and snapshot is not None and not self._closing:
                current = snapshot["current"]
                text = summary(current)
                if "plan" in snapshot:
                    plan = snapshot["plan"]
                    self._dash_lineup = plan
                    self._dash_lineup_source = (
                        self.bot, self.worker.client, self.worker.socket,
                        self.worker.identity, self.worker.mode)
                    self.dash.btn_form_save.setEnabled(True)
                    count = sum(len(team["pos_info"]) for team in plan["target"])
                    power = sum(row["power"] for row in plan["selected"])
                    text = f"{current['label']}：预览 {count} 人，总战力 {power:,}；尚未保存"
                elif self.worker.action == "save":
                    text = result.detail + "；" + text
                self.dash.set_formation_status(text, TH_C("ok"))
                self.log("[布阵] " + text)
            else:
                self._dash_lineup = None
                self._dash_lineup_source = None
                self.dash.btn_form_save.setEnabled(False)
                detail = result.detail if result else "线程未返回结果"
                self.dash.set_formation_status("布阵未完成：" + detail, "#d29922")
                self.log("[布阵] " + detail)
            return
        if mode == "detail":
            dialog, self._detail_target = self._detail_target, None
            if self.worker.kind in ("activity_claim", "activity_one_claim"):
                self._activity_discovery.detail_cache.clear()
                self._activity_discovery.detail_errors.clear()
            if dialog is not None:
                dialog.operation_finished(results.get("detail"), self.worker.snapshot)
            return
        if mode == "dashboard":
            result = results.get("dashboard")
            snapshot = self.worker.snapshot
            self._last_dashboard_result = result
            if result and result.ok and snapshot is not None and not self._closing:
                self._show_resources(snapshot["assets"])
                self.dash.set_activities(snapshot["groups"], snapshot["claimable"])
                self.log(f"[仪表盘] 活动 {len(snapshot['activities'])} 个，"
                         f"可领 {len(snapshot['claimable'])} 个")
            else:
                detail = result.detail if result else "线程未返回结果"
                self.dash.lb_key.setText("活动刷新未完成：" + detail)
                self.log("[仪表盘] " + detail)
            return
        if isinstance(results, dict):
            from task_registry import task_result_kind, task_result_summary
            self.lb_info.setText(task_result_summary(results))
            self.tb_stats.setRowCount(0)
            if results:
                for k, r in results.items():
                    row = self.tb_stats.rowCount()
                    self.tb_stats.insertRow(row)
                    name = self.tasks[k].name if k in self.tasks else k
                    kind = task_result_kind(k, r)
                    status = {"unexecuted": "未执行", "failed": "失败", "skipped": "跳过",
                              "queried": "已查询", "ready": "已就绪"}.get(
                                  kind, getattr(r, "status_text", str(r)))
                    name_item = QtWidgets.QTableWidgetItem(name)
                    name_item.setToolTip(name)
                    item = QtWidgets.QTableWidgetItem(status)
                    item.setToolTip(redact(str(getattr(r, "detail", "")), [self.ed_password.text()]))
                    self.tb_stats.setItem(row, 0, name_item)
                    self.tb_stats.setItem(row, 1, item)
            if mode == "run":
                try:
                    save_choices(self._saved_checked_keys(), self.ed_account.text().strip())
                except Exception:
                    pass
            if mode == "simple_daily":
                self._last_daily_result = result = results.get("actchain")
                final = next((row["finalization"] for row in reversed(result.replies)
                              if isinstance(row, dict) and "finalization" in row), {}) if result else {}
                failed = [row for row in (result.replies if result else [])
                          if isinstance(row, dict) and row.get("key") and not row.get("ok")]
                pending = {row["name"]: row for row in final.get("pending", []) if row.get("name")}
                from daily_runtime import pending_daily_rewards
                pending.update({row["name"]: row for row in
                                pending_daily_rewards(result.replies if result else [])})
                if self.worker._stop:
                    self.lb_daily.setText("日常已停止，剩余项目保留待办")
                    self._set_daily_outcome("stopped")
                elif final:
                    text = f"流程结束；活跃宝箱 {len(final.get('chests', []))}/4"
                    if pending:
                        text += f"；待办 {len(pending)} 项"
                    if failed or final.get("errors"):
                        text += f"；待检查 {len(failed) + len(final.get('errors', []))} 项"
                    elif not result.ok:
                        text += "；部分流程未确认"
                    self.lb_daily.setText(text)
                    from daily_runtime import daily_outcome
                    self._set_daily_outcome(daily_outcome(result))
                else:
                    self.lb_daily.setText("日常未完成，请查看日志")
                    self._set_daily_outcome("error")
                self.lb_info.setText(self.lb_daily.text())
                detail = result.detail if result else ""
                if pending:
                    detail += "\n待办：" + "、".join(pending)
                self.lb_daily.setToolTip(detail)
                self.daily_progress.setToolTip(self.lb_daily.text())
                self.tb_stats.setRowCount(0)
                for key, event in getattr(self.worker, "task_states", {}).items():
                    row = self.tb_stats.rowCount()
                    self.tb_stats.insertRow(row)
                    self.tb_stats.setItem(row, 0, QtWidgets.QTableWidgetItem(self.tasks[key].name))
                    state = {"ok": "已确认", "skip": "已达标", "err": "失败", "running": "未完成",
                             "pending": "未执行"}.get(event["state"], event["state"])
                    row_pending = pending.get(self.tasks[key].name)
                    if row_pending and event["state"] in ("ok", "skip"):
                        counters = row_pending.get("progress", [])
                        counts = "、".join(f"{row['value']}/{row['target']}" for row in counters)
                        if row_pending.get("remaining"):
                            counts = f"待领{row_pending['remaining']}项"
                        state = "待办" + (" " + counts if counts else "")
                    item = QtWidgets.QTableWidgetItem(state)
                    item.setToolTip(event.get("detail", ""))
                    self.tb_stats.setItem(row, 1, item)
        self.log("--- 结束 ---")
        # ★ 批量模式：本账号跑完 → 下一个
        if mode not in ("simple_daily", "schedule") and getattr(self, "_batch_queue", None) is not None:
            self._batch_done = getattr(self, "_batch_done", [])
            self._batch_done.append({
                "account": self.ed_account.text().strip(),
                "ok": sum(1 for r in (results or {}).values()
                          if getattr(r, "ok", False) and not getattr(r, "skipped", False)),
                "skip": sum(1 for r in (results or {}).values()
                            if getattr(r, "skipped", False)),
                "fail": sum(1 for r in (results or {}).values()
                            if not getattr(r, "ok", False) and not getattr(r, "skipped", False)),
            })
            self._next_batch()

    def closeEvent(self, event):
        desktop = getattr(self, "_desktop", None)
        if desktop is not None and desktop.hide_on_close():
            event.ignore()
            return
        self._closing = True
        if desktop is not None:
            desktop.update_power()
        if self._operation_active(ignore_version=True) or self._other_window_active():
            self.on_stop()
            self.on_multi_stop()
            self.centralWidget().setEnabled(False)
            for window in (getattr(self, "_panel_win", None), getattr(self, "content_win", None)):
                if window is not None:
                    stop = getattr(window, "request_stop_work", None)
                    if callable(stop):
                        stop()
                    for widget in [window] + window.findChildren(QtWidgets.QWidget):
                        if hasattr(widget, "_stop"):
                            widget._stop = True
            event.ignore()
            QtCore.QTimer.singleShot(100, self.close)
            return
        data_window = getattr(self, "_panel_win", None)
        if data_window is not None and not getattr(data_window, "_closed", False):
            if not data_window.close():
                event.ignore()
                QtCore.QTimer.singleShot(100, self.close)
                return
        updater = getattr(self, "_app_update", None)
        if updater is not None and not updater.prepare_close():
            event.ignore()
            QtCore.QTimer.singleShot(100, self.close)
            return
        if self.bot is not None:
            self.bot.close()
            self.bot = None
        pending = getattr(self.login_obj, "_pending_cli", None)
        if pending is not None:
            pending.close()
        for window in (getattr(self, "_panel_win", None), getattr(self, "content_win", None)):
            if window is not None:
                window.hide()
        if self._session_log is not None:
            self._flush_log()
            self._session_log.close()
        if getattr(self, "_care_timer", None) is not None:
            self._care_timer.stop()
        if getattr(self, "_health_timer", None) is not None:
            self._health_timer.stop()
        if getattr(self, "_recovery", None) is not None:
            self._recovery.timer.stop()
        if getattr(self, "_activity_discovery", None) is not None:
            self._activity_discovery.timer.stop()
        if getattr(self, "_care_state", None) is not None:
            self._care_state.close()
        if desktop is not None:
            desktop.close()
        super().closeEvent(event)

    def _show_resources(self, d):
        # ★ 仪表盘资源总览
        try:
            if getattr(self, "dash", None):
                self.dash.set_resources(d)
        except Exception:
            pass
        ps = (getattr(self, "params", None) or {}).get("resources") or {}
        show_zero = bool(ps.get("show_zero", False))
        self.tbl_res.setRowCount(0)
        for key, label in RESOURCE_FIELDS:
            v = d.get(key)
            if v is None:
                continue
            if not show_zero and v == 0:
                continue
            r = self.tbl_res.rowCount()
            self.tbl_res.insertRow(r)
            self.tbl_res.setItem(r, 0, QtWidgets.QTableWidgetItem(label))
            self.tbl_res.setItem(r, 1, QtWidgets.QTableWidgetItem(
                f"{v:,}" if isinstance(v, int) else str(v)))
        if d.get("lev"):
            role = getattr(getattr(self, "bot", None), "role", {}) or {}
            self.lb_role.setText(f"{role.get('name') or '已登录'}  lev={d['lev']} "
                                 f"{role.get('srv_id') or ''}")

    def _show_bag(self, items):
        from game_data import item_name
        self.tbl_bag.setRowCount(0)
        for bid, qty in sorted(items.items(), key=lambda x: -x[1])[:400]:
            r = self.tbl_bag.rowCount()
            self.tbl_bag.insertRow(r)
            item = QtWidgets.QTableWidgetItem(item_name(bid))
            item.setData(QtCore.Qt.UserRole, bid)
            self.tbl_bag.setItem(r, 0, item)
            self.tbl_bag.setItem(r, 1, QtWidgets.QTableWidgetItem(f"{qty:,}"))

    def on_save_log(self):
        p = os.path.join(TR.HERE, f"gui_log_{time.strftime('%Y%m%d_%H%M%S')}.txt")
        open(p, "w", encoding="utf-8").write(self.txt_log.toPlainText())
        self.log(f"日志已保存 {os.path.basename(p)}")


def _install_crash_log():
    """★ EXE 兼容：无控制台时把崩溃写到文件，方便诊断。

    windowed 模式的 exe 崩溃时**什么都不显示** —— 必须落盘。
    """
    def _hook(exctype, value, tb):
        try:
            import paths as _P
            _P.safe_stdout()
            p = os.path.join(HERE, "logs",
                             f"crash_{time.strftime('%Y%m%d_%H%M%S')}.txt")
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "w", encoding="utf-8") as f:
                f.write(f"{AI.version_string()}\n")
                try:
                    import paths
                    f.write(f"env: {paths.info()}\n")
                except Exception:
                    pass
                f.write("\n")
                traceback.print_exception(exctype, value, tb, file=f)
            # 有控制台就顺便打出来
            traceback.print_exception(exctype, value, tb)
            print(f"\n[崩溃] 已写 {p}")
        except Exception:
            pass
    sys.excepthook = _hook

    # Qt 事件循环里的异常也要抓（否则会静默吞掉）
    try:
        def _qthook(t, v, tb):
            _hook(t, v, tb)
        sys._excepthook = sys.excepthook
    except Exception:
        pass


def exe_selfcheck():
    """★ EXE 自检：不弹窗，只验证能否正常构建（供 build_exe.py 调用）。

    返回码 0 = 通过。

    ★ windowed 模式的 exe 输出重定向不可靠，所以**同时写报告文件**
      `logs/exe_selfcheck.txt`，调用方读文件即可。
    """
    import paths as _P
    _P.safe_stdout()

    lines = []

    def emit(s=""):
        lines.append(str(s))
        print(s)

    emit(AI.version_string())
    emit(f"env = {json.dumps(_P.info(), ensure_ascii=False)}")

    ok = True
    # 1) 资源文件
    for f in ("protos.json", "config.json"):
        p = os.path.join(HERE, f)
        hit = os.path.exists(p)
        emit(f"[{'OK' if hit else 'NG'}] {f}  {p}")
        ok = ok and hit

    # 2) 协议表能加载
    try:
        import nvshen_bot as NB
        d = json.load(open(os.path.join(HERE, "protos.json"),
                           encoding="utf-8"))
        c = NB.Codec(d)
        emit(f"[OK] Codec 载入（send={len(d.get('send', {}))} "
             f"recv={len(d.get('recv', {}))}）")
    except Exception as e:
        emit(f"[NG] Codec: {type(e).__name__}: {e}")
        ok = False

    # 3) 渠道表
    try:
        import channels as CH
        emit(f"[OK] 渠道 {len(CH.CHANNELS)} 个，默认 {CH.DEFAULT}")
    except Exception as e:
        emit(f"[NG] channels: {type(e).__name__}: {e}")
        ok = False

    # 4) 任务表
    try:
        import task_runner as TR
        ts = TR.build_tasks()
        emit(f"[OK] 任务 {len(ts)} 个")
        for k in ("date", "guildrace"):
            emit(f"     {k}: {'有' if k in ts else '缺'}")
    except Exception as e:
        emit(f"[NG] task_runner: {type(e).__name__}: {e}")
        ok = False

    # ★ 4.5) 英雄头像（**必须有图，不能是文字** —— 用户点名）
    #   ★ EXE 下资源在 `sys._MEIPASS`，不在 exe 目录 ⇒ 这里专门验一次
    #   ★ 必须**在 QApplication 之后**（QPixmap 要求先有 QGuiApplication）
    _avatar_check = {}

    # ★ 4.6) 游戏 UI 图标（ClickGUI 主题用）
    _icon_check = {}

    # 5) 动态导入的模块都能进来吗
    for m in ("date_dialog", "date_tiers", "config_dialog", "account_dialog",
              "throttle", "guild_race", "date_task", "multi_instance",
              "paths", "sanitize"):
        try:
            __import__(m)
            emit(f"[OK] import {m}")
        except Exception as e:
            emit(f"[NG] import {m}: {type(e).__name__}: {e}")
            ok = False

    # ★ 开发专用模块：发行版**故意不带**，缺了不算失败
    for m in ("seed_accounts",):
        try:
            __import__(m)
            emit(f"[OK] import {m}（开发工具）")
        except Exception:
            emit(f"[--] import {m} 未打包（发行版正常，含账号名不带出去）")

    # 6) GUI 能构建
    try:
        app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
        w = MainWindow()
        emit(f"[OK] MainWindow（任务 {len(w.tasks)}，"
             f"渠道下拉 {w.cb_channel.count()} 项，"
             f"页签 {[w.tabs.tabText(i) for i in range(w.tabs.count())]}）")
        emit(f"[OK] 多开表 {w.tb_multi.columnCount()} 列，"
             f"并发数默认 {w.sp_conc.value()}")

        import app_update_ui as _AU
        import tempfile as _tempfile
        from pathlib import Path as _Path
        with _tempfile.TemporaryDirectory() as _fixture_dir:
            probe = _AU.UpdateWorker("fixture", str(_Path(_fixture_dir) / "probe.exe"), w)
            received = []
            loop = QtCore.QEventLoop()
            probe.policy_ready.connect(lambda value: received.append(value))
            probe.finished.connect(loop.quit)
            QtCore.QTimer.singleShot(10000, loop.quit)
            original_fetch, original_accept, original_available = _AU.V.fetch, _AU.V.accept, _AU.V.update_available
            try:
                _AU.V.fetch = lambda source: {"release": {}}
                _AU.V.accept = lambda value, path: value
                _AU.V.update_available = lambda value, sequence: False
                probe.start()
                loop.exec_()
                joined = probe.wait(10000)
            finally:
                _AU.V.fetch, _AU.V.accept, _AU.V.update_available = original_fetch, original_accept, original_available
            callback_ok = joined and received == [{"release": {}}] and not probe.error
            emit(f"[{'OK' if callback_ok else 'NG'}] Qt compiled update-worker signal delivery")
            ok = ok and callback_ok
            probe.deleteLater()
        hidden_ok = not w._stargod_equipment_action.isVisible()
        for _click in range(9):
            w.navigation.buttons[0].click()
            hidden_ok = hidden_ok and not w._advanced_mode and not w._stargod_equipment_action.isVisible()
        w.navigation.buttons[0].click()
        hidden_ok = hidden_ok and w._advanced_mode and w._stargod_equipment_action.isVisible()
        emit(f"[{'OK' if hidden_ok else 'NG'}] Advanced entry visibility transitions")
        ok = ok and hidden_ok

        # ★★ 4.5/4.6) 头像 + UI 图标（必须在 QApplication 之后）
        try:
            import content_view as CV
            n = CV.avatar_count()
            pm = CV.avatar_pixmap(10512, 40)
            hit = bool(n) and pm is not None and not pm.isNull()
            emit(f"[{'OK' if hit else 'NG'}] 英雄头像 {n} 张"
                 f"（10512 -> {'有图' if pm else '无图'}）")
            if not hit:
                emit(f"     头像目录: {CV._avatar_dir()}")
            ok = ok and hit
        except Exception as e:
            emit(f"[NG] 头像: {type(e).__name__}: {e}")
            ok = False
        try:
            import theme as _TH
            if _TH.has_assets():
                n_ic = sum(1 for k in _TH.ASSETS if _TH.icon_pixmap(k))
                emit(f"[OK] UI 图标 {n_ic}/{len(_TH.ASSETS)}")
            else:
                emit("[--] UI 素材未打包（退化纯样式表，不影响功能）")
        except Exception as e:
            emit(f"[--] theme: {type(e).__name__}: {e}")
        w.close()
    except Exception as e:
        emit(f"[NG] MainWindow: {type(e).__name__}: {e}")
        emit(traceback.format_exc())
        ok = False
        w.close()
    except Exception as e:
        emit(f"[NG] MainWindow: {type(e).__name__}: {e}")
        emit(traceback.format_exc())
        ok = False

    # 7) ★ 真实联网测试（传了 --account / --password 才做）
    acc = pw = None
    ch = "gjx"
    for flag, dst in (("--account", "acc"), ("--password", "pw"),
                      ("--channel", "ch")):
        if flag in sys.argv:
            i = sys.argv.index(flag)
            if i + 1 < len(sys.argv):
                if dst == "acc":
                    acc = sys.argv[i + 1]
                elif dst == "pw":
                    pw = sys.argv[i + 1]
                else:
                    ch = sys.argv[i + 1]
    if acc and pw:
        emit(f"\n[联网] 渠道 {ch}，账号 {acc}")
        try:
            from offline_login3 import OfflineLogin
            ol = OfflineLogin(acc, pw, log=lambda s: emit("     " + str(s)),
                              channel=ch)
            roles = ol.fetch_roles()
            emit(f"[{'OK' if roles else 'NG'}] 角色 {len(roles)} 个")
            if roles:
                r0 = max(roles, key=lambda r: r.get("lev") or 0)
                bot = ol.connect(r0)
                if bot:
                    emit(f"[OK] 进服 {r0.get('name')} @{r0.get('srv_id')}")
                    import task_runner as TR
                    tasks = TR.build_tasks()
                    runner = TR.Runner(bot, log=lambda s: emit("     " + str(s)))
                    res = runner.run_task(tasks["resources"])
                    emit(f"[{'OK' if getattr(res,'ok',False) else 'NG'}] "
                         f"跑任务 resources -> {res}")
                    ok = ok and bool(getattr(res, "ok", False))
                    try:
                        bot.close()
                    except Exception:
                        pass
                else:
                    emit("[NG] 进服失败")
                    ok = False
            else:
                ok = False
        except Exception as e:
            emit(f"[NG] 联网测试异常: {type(e).__name__}: {e}")
            emit(traceback.format_exc())
            ok = False

    if _P.FROZEN:
        from candidate_entry import external_module_origins
        external = external_module_origins(sys.modules, _P.RES_DIR)
        import_audit = {
            "passed": not external,
            "frozen": True,
            "build": AI.BUILD,
            "taskCount": len(locals().get("ts", {})),
            "dataDirectory": _P.APP_DIR,
            "resourceDirectory": _P.RES_DIR,
            "externalModuleOrigins": external,
            "developmentSeedImported": "seed_accounts" in sys.modules,
            "fullFunctionVerified": False,
        }
        ok = ok and import_audit["passed"] and not import_audit["developmentSeedImported"]
        emit(f"[{'OK' if import_audit['passed'] else 'NG'}] "
             f"Frozen module origins ({len(external)} external)")
        try:
            os.makedirs(_P.app_path("logs"), exist_ok=True)
            with open(_P.app_path("logs/exe_import_selfcheck.json"), "w", encoding="utf-8") as stream:
                json.dump(import_audit, stream, ensure_ascii=False, indent=2)
        except OSError as error:
            emit(f"[NG] Import audit: {type(error).__name__}")
            ok = False

    emit("SELFCHECK " + ("PASS" if ok else "FAIL"))

    # ★ 写报告文件（windowed exe 输出重定向不可靠）
    try:
        d = os.path.join(HERE, "logs")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "exe_selfcheck.txt"), "w",
                  encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")
    except Exception:
        pass
    return 0 if ok else 1


def configure_application(app):
    """Use the same saved theme for the normal launcher and GUI acceptance tools."""
    app.setStyle("Fusion")
    if not app.property("nvshenFontsLoaded"):
        fonts = os.path.join(os.environ.get("WINDIR", "C:/Windows"), "Fonts")
        for name in ("msyh.ttc", "msyhbd.ttc"):
            path = os.path.join(fonts, name)
            if os.path.isfile(path):
                QtGui.QFontDatabase.addApplicationFont(path)
        app.setProperty("nvshenFontsLoaded", True)
    app.setFont(QtGui.QFont("Microsoft YaHei", 10))
    # ★ ClickGUI 深色主题（含 OpenZen 风格，用户点名抄的）
    try:
        import theme as _TH
        # ★ 恢复上次选的主题
        try:
            import task_registry as _TR
            _st = _TR.load_saved_choices() or {}
            if _st.get("theme"):
                _TH.set_theme(_st["theme"])
        except Exception:
            pass
        _TH.apply(app)
    except Exception:
        pass


def main():
    if "--apply-app-update" in sys.argv:
        from app_updater import helper_main
        index = sys.argv.index("--apply-app-update")
        sys.exit(helper_main(sys.argv[index + 1]))
    if "--exe-selfcheck" in sys.argv:
        sys.exit(exe_selfcheck())
    _install_crash_log()
    app = QtWidgets.QApplication(sys.argv)
    configure_application(app)
    w = MainWindow()
    w.show()
    sys.exit(app.exec_())


if __name__ == "__main__":
    main()
