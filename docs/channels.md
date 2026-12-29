# 渠道适配与 365 登录问题

## 365：目前能确认什么

2026-12-29 收到的旧 Python 版反馈：选择 `h365`（绝区女神）后在 SDK 登录阶段失败，出现 `WinError 10054`。此时还没拿到角色列表，调整区服、托管主号、阵容或任务勾选解决不了这个错误。

日志先显示 `api.zuczxt.cn`，最后报 `api.h365.games` 连接被重置。原因可以从代码读出来：[OfflineLogin.sdk_login](../python/offline_login3.py) 先打印候选列表的第一项；[h365_sdk.login](../python/h365_sdk.py) 遍历多个候选，后面的失败信息会覆盖前面的。最后一行只反映最后一次失败，无法确认所有地址都以同一原因失败。仓库里的 [离线回归测试](../python/test_community_channels.py) 用两个 `.invalid` 地址模拟了这条路径。

原维护者怀疑渠道更换了 SDK，旧接口可能已停用。连接重置本身不能确定是版本过期、服务迁移还是网络链路中断，也没有证据指向密码错误。**目前没有确认的新地址或可用的替换 SDK。**

排查时先记录官方客户端版本、包名、系统、时间和网络环境，确认同一渠道的官方客户端能否正常登录。若官方客户端也失败，先查渠道服务状态；若官方正常而旧版失败，向渠道获取现行接入文档和测试环境，比较支持的版本、登录回调、身份字段与区服目录。逐次记录阶段、主机、耗时、HTTP 状态或系统错误码，不要把账号、密码、授权头、票据、完整响应贴到 Issue。

## 各渠道的实现程度

| 标识 | Python | Rust |
| --- | --- | --- |
| `gjx` / Plus18 | [sdk_api.py](../python/sdk_api.py) | [login/auth.rs](../rust/crates/nvshen-core/src/login/auth.rs) 的 Plus18 分支 |
| `h365` / 绝区女神 | [h365_sdk.py](../python/h365_sdk.py) 的独立逻辑 | 同一 `auth.rs` 的 H365 分支。候选域名也需要核对 |
| `xigu` / 溪谷、女神魅之章 | 只有历史登记，旧界面有“西瓜”叫法 | [login/xigu.rs](../rust/crates/nvshen-core/src/login/xigu.rs) 和 [应用入口](../rust/src-tauri/src/xigu_sdk.rs)。旧版首次使用需导入对应原包；未实现 SDK 小号自动选择 |
| `lsj`、`jgg`、`gk`、`erolabs`、`jsgame`、`g18` | 历史包名和渠道参数 | 有枚举，旧代码共用默认分支。未逐一验证独立认证 |

公开源码保留了历史接口结构，生产参数已替换。Python 的 `SDK_CONFIGURED` 和 Rust 的 `COMMUNITY_SDK_CONFIGURED` 默认关闭真实登录。只改开关或把渠道改名不会获得有效的渠道接入。没有对应适配器时应明确提示“不支持”，不要把用户输入交给另一个渠道。

## 自己接入一个渠道

1. **登记渠道。** 选一个稳定的内部 ID，例如 `demo`，把展示名和包名独立保存。Python 维护 [channels.py](../python/channels.py) 的 `CHANNELS`、`ALIASES`、`detect_from_package`；Rust 维护 [Channel](../rust/crates/nvshen-core/src/login/mod.rs) 和 `id`、`app_name`、`web`，并更新 [前端类型](../rust/src/types.ts) 和 [下拉列表](../rust/src/accounts.ts)。先用虚构数据验证保存、重启和回读。旧 ID 不要重新分配给其他渠道。
2. **单独实现 SDK 入口。** 用渠道提供的 SDK 和测试应用。在 Python 的 `OfflineLogin.sdk_login` 和 Rust 的 `AuthClient::authenticate` 增加明确分支。适配器只把经过验证的用户标识和短期凭据交给后端会话，界面只显示成功、取消或脱敏的失败原因。以渠道下发的账号体系为准，分清平台账号、游戏账号和小号。密钥放在本地配置或渠道指定的服务端，不提交到 Git。
3. **先打通只读流程。** Python 看 `prepare_directory`、`fetch_roles`、`connect`；Rust 看 [directory.rs](../rust/crates/nvshen-core/src/login/directory.rs)、[gateway.rs](../rust/crates/nvshen-core/src/login/gateway.rs)。依次核对目录来源、区服、角色 ID 和新鲜资产。目标不匹配就停，不自动选择同名角色。检查取消和重新连接后是否仍是同一身份。
4. **再接玩法。** 只在确认字段、刷新时间和任务条件一致后复用任务层。不同的地方拆成策略或配置。先单角色只读，再测一项免费领取和独立回读，最后测批量与托管。回包丢失要先核对结果，禁止把一次超时当成可以重复提交的凭证。
5. **留回归样例。** 至少覆盖正常、用户取消、连接重置、证书错误、身份字段缺失、区服为空、角色不匹配和小号待选择。只用合成输入。下面的测试验证历史字段兼容性；新增渠道还要为其专属的授权回调写独立测试。

```powershell
# 仓库根目录；Python 依赖按 README 安装
.\python\.venv\Scripts\python -X utf8 tools/export_login_fixtures.py
cd rust
cargo test --locked -p nvshen-core --lib independent_python_login_bytes_match_all_nine_channels
```

报告兼容问题时可按这一行提供信息：`渠道 ID / 官方版本 / 系统 / 出错阶段 / 时间与时区 / 错误码 / 官方客户端是否正常 / 可复现的最小步骤`。
