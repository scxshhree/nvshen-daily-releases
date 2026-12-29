# 女神日常 · Python / Rust 源码与历史版本

我已经退游，后续不再承诺维护和适配。把两套客户端和开发中碰到的问题一起公开，方便还在用的朋友自己接着做。欢迎 Fork，修改和再发布请遵守 [GPL-3.0-only](LICENSE)。

**拿安装包**：[历史 Releases](https://github.com/scxshhree/nvshen-daily-releases/releases) · **接着开发**：[Python](python) / [Rust 与 Vue](rust) · **365 登录失败**：[渠道适配与排查](docs/channels.md) · **换游戏复用**：[独立模板 Idle RPG Kit](https://github.com/scxshhree/idle-rpg-kit)

这是 2026-12-29 整理的开发快照，包含客户端、任务逻辑、配置表和测试。公开源码用演示值替代生产密钥，默认关闭真实 SDK 登录。可以在本地阅读、编译、运行离线测试和预览界面。历史安装包有各自的配置和依赖，不与这个快照逐字节对应。

## 做到了哪一步

| 版本 | 现有实现 | 接手时先看 |
| --- | --- | --- |
| Python / PyQt5 | 桌面界面、账号和角色、任务勾选与预设、批量日常和周常、托管、派遣、阵容、迷宫、星际开拓、竞技场、消费记录 | [任务注册](python/task_runner.py) · [日常流程](python/daily_runtime.py) · [桌面入口](python/nvshen_gui.py) |
| Rust / Tauri 2 / Vue 3 | Windows 工作台、Android 工程、凭据存储、角色与会话管理、任务执行和回执、调度、迁移、签名更新 | [核心](rust/crates/nvshen-core/src) · [桌面与移动端入口](rust/src-tauri/src) · [前端](rust/src) |

Python 的 `build_tasks()` 返回 97 项，Rust 的 `tasks::ENABLED` 列出 97 项。目录里也有查询、手动操作和条件任务。这个数字不代表两个版本的行为完全一致，也不代表各渠道全部实测通过。历史安装包里，Windows 最近一次公开发布为 [202612200003](https://github.com/scxshhree/nvshen-daily-releases/releases/tag/tauri-windows-202612200003)，Android 为 [2133 / 202612100002](https://github.com/scxshhree/nvshen-daily-releases/releases/tag/android-202612100002)。

## 已知问题

- **365 / 绝区女神：旧登录链路有连接重置反馈，尚未修复。** 可能是渠道换了 SDK 或迁移了服务。现有日志不足以确定 SDK 已过期。Plus18 和 365 有各自的登录分支；Rust 另有溪谷适配。其余条目只代表历史登记信息。
- **断线和扣款**：连接中断时，最后一个操作可能已经生效。遇到未知结果先读取角色状态、奖励或剩余次数核对，不能直接重跑整批。只确认某次请求未发出，不能推断之前的请求也都没发出。
- **任务细节**：快速作战区分免费次数、道具和付费次数；迷宫击败首领后还可能有猜拳或换层；有绑定关系的伙伴不能同时上阵。处理这些问题可从 [迷宫](python/labyrinth_runtime.py)、[阵容](python/formation_runtime.py)、[消费账本](python/spending.py) 和 [Rust 任务入口](rust/crates/nvshen-core/src/tasks.rs) 开始。
- **资料和发布环境**：账号、日志、历史抓包、私有管理配置、发布证书、渠道原包、游戏美术和原版脚本不随源码提供。部分旧面板缺图片或名称表；基于原版资源重新导表的测试和历史打包脚本需要额外输入。开源副本已附阵法、星舰名称等运行所需的结构化快照。自行发布时要配置自己的应用标识、更新源、策略和签名，不能依赖原维护者的后端。

## 本地运行和验证

以下命令均从仓库根目录开始。Python 版按 Windows 环境整理，验证使用 Python 3.9。启动桌面界面前请用单独的目录保存本地配置。

```powershell
cd python
python -m venv .venv
.\.venv\Scripts\python -m pip install -r requirements.txt
.\.venv\Scripts\python -X utf8 -m unittest test_community_channels test_formation_runtime test_labyrinth_runtime test_labyrinth_cycle test_dispatch_runtime test_daily_rewards test_task_result_summary
if (!(Test-Path config.json)) { Copy-Item config.example.json config.json }
.\.venv\Scripts\python -X utf8 nvshen_gui.py
```

Rust 版需要 Node.js、npm、Rust 工具链；Windows 桌面还需要 MSVC C++ 构建工具、Windows SDK 和 WebView2。只看 Vue 界面可执行 `npm run dev`。Android 工程位于 [gen/android](rust/src-tauri/gen/android)，需另配 JDK、Android SDK/NDK 和 Gradle Wrapper，仓库没有签名文件。

```powershell
cd rust
npm ci
npm run build
npm test
cargo check --workspace --locked
npm run desktop:dev
```

本次检查范围见 [验证记录](docs/validation.md)。如果只是要适配另一款同类游戏，建议从独立模板起步，它没有这个客户端的发布和账号迁移依赖。

本仓库自有代码按 GNU GPL 第 3 版发布。分发修改后的程序时，请保留许可声明并按 GPL 提供对应源码。第三方依赖、商标和渠道 SDK 各自适用原许可。
