# Decision log

Small, durable decisions only. Add a dated entry when an actual choice changes; do not create an ADR document for every minor preference.

| ID | Decision | Reason | Status |
| --- | --- | --- | --- |
| D-001 | Brand is **Zibblu**; slogan **Chat freely. Share privately.** | Young, friendly identity with privacy as a user-controlled capability. | Accepted |
| D-002 | Three modules: **Chat & Files**, **LAN Private Chat**, **AI Assistants**. | Keep boundaries visible and development sequential. | Accepted |
| D-003 | Private chat is **opt-in, mutual-consent, LAN-only and ephemeral**; failure never falls back to cloud. | A private-mode label must match actual routing. | Accepted |
| D-004 | Cloud AI is invoked through custom `@name`, receives only one explicitly authorized read-only context snapshot. | Minimize disclosure and prevent modification of data. | Accepted |
| D-005 | Desktop-first; start with Tauri/React/TypeScript and Rust. | Reuse one Rust core for networking and file handling without premature platform work. | Provisional |
| D-006 | Implement an entire module, then run the smallest meaningful acceptance checks. Use stop-that-shit prompts/Guard where installed. | Keep Codex scoped and avoid overengineering. | Accepted |
| D-007 | M1 uses an authenticated PostgreSQL feed and resumable attachment chunks, with SQLite and staged transfers per local account. | One online service can deliver offline history and verify uploads without a separate relay, queue, or object store. | Accepted |
| D-008 | M2 uses private IPv4 mDNS discovery, QUIC, and per-session code comparison with the expected contact. | Both participants verify their current encrypted connection without a persistent key directory or online signaling. | Superseded by D-009 |
| D-009 | M2 uses short-lived account-bound device certificates, signed per-account approval, and a temporary room coordinated by the initiating device. Managed sites can opt in to routed private subnets. | Invitations and QR joins work across devices without sending private content through the account service. | Accepted |
| D-010 | Normal group QR admission grants access from the message sequence recorded at join. | New members see post-join messages and attachments. | Accepted |
| D-011 | M3 sends a one-use snapshot directly to a configured provider. Replies start in local memory; sharing requires a separate explicit normal-chat post. | The authorization covers a single inference request and the user controls group visibility. | Accepted |
| D-012 | `docs/DESIGN_SYSTEM.md` defines the corresponding Windows, iPhone and iPad WeChat interfaces as the interaction baseline under Issue #54. Zibblu keeps its original assets. D-022 supersedes the original color choice. | Platform-specific layouts and system behaviors make everyday tasks familiar. | Accepted |
| D-013 | **Chat and profile/settings reference WeChat**. D-022 updates the message bubbles. Desktop uses three panes; phone four bottom tabs; tablet two panes; maintain native platform fonts and gestures. | Preserve familiar interaction logic while avoiding destructive bubble redesign or pixel-identical platform copies. | Accepted |
| D-014 | **Files view lists only non-inline-previewable/download-required ordinary attachments.** Photos/videos live in chat media history. File cards and in-chat transfer progress follow WeChat; management and media viewer capabilities follow QQ. | Separate media discovery from downloadable documents; combine QQ efficiency with a quiet chat surface. | Accepted |
| D-015 | Normal UI is **light** with the palette in D-022. M2 private mode remains independently dark. Small-radius controls, translucent surfaces with opaque fallbacks, line icons with filled selected state and restrained motion. | Maintain usability, legibility and consistent appearance without overdecorating. | Accepted |
| D-016 | Keep AI visually integrated in ordinary chat, with explicit one-shot authorization; forbid excess ornamentation, crowded controls and inconsistent interaction logic. | Visual simplicity must not conceal M2 safety or M3 disclosure states. | Accepted |


| D-017 | Interfaces should explain themselves through layout and purposeful controls, not excess instructional text; choose sliders, checkboxes, switches and selectors by actual state semantics; avoid redundant nested selection affordances (e.g. border plus checkbox for one state); express primary, secondary, tertiary and destructive importance through clear visual hierarchy. | Improve scanability, operation logic and visual clarity across devices while keeping critical security, error and AI-disclosure text explicit. | Accepted |

## D-018 · M1 Local-First 与临时文件投递

**2026-11-15 · Owner 已确认数据归属及附件 A 方案。** 普通聊天以按服务端和账号隔离的 SQLite 及本地已保存文件为长期数据源。服务器负责身份、权限、可靠临时投递和有期限的文件下载。设备间由用户确认迁移或从备份恢复。新设备登记覆盖后续投递及账号尚未完成接收的有效积压。此决策更新 D-007 的长期保留语义，保留 PostgreSQL 投递和分块实现。

| 微信公开行为 | Zibblu 选择 |
| --- | --- |
| 微信隐私保护指引第 1.34–1.35 节说明聊天记录留在终端，可由用户备份、删除或迁移，群名称、群成员昵称等必要资料由服务端保存。[微信隐私保护指引](https://oper.my-qcloud.com/cgi-bin/readtemplate?lang=zh_CN&s=privacy&t=weixin_agreement) | 本地保留历史、搜索、引用和已存文件。服务端长期持有账号、目录权限和投递所需的最小无正文记录，无跨设备自动漫游。 |
| 腾讯客服在 2024 年公开答复未接收消息可暂存约三天。图片、视频、文件、CDN 或已投递未下载的精确期限缺少同等级公开依据。[腾讯客服公开答复](https://www.ithome.com/0/787/941.htm) | 离线文字初始目标 72 小时。图片、视频和文件采用独立下载期限，元数据与核验完成分别确认。RFC 提案期限须经过验收及上线审批。 |
| 微信个人聊天没有已读回执，腾讯于 2026 年再次说明。[腾讯公开说明](https://www.ithome.com/0/949/153.htm) | 双方主动开启时，按 #39 已决定的范围仅展示当前单聊最后一条、由自己发出的消息状态。单勾依据真实持久化，双勾依据实际查看。 |

服务端在暂存期限内可读 M1 内容，HTTPS 提供传输保护。E2EE 需要独立协议审查及设备密钥生命周期设计。WAL、备份和代理缓存的实际保存期限属于上线披露的一部分。[安全边界](SECURITY.md)

[Issue #46](https://github.com/openUrain/Zibblu/issues/46) 在隔离的 Windows 和 Docker 环境实现 [v2 投递协议](ARCHITECTURE.md#m1-local-first-rfc)，采用新库和新本地资料结构。离线文字默认可投递 72 小时，文件、上传、设备和清理任务由各自的部署参数控制。[Issue #49](https://github.com/openUrain/Zibblu/issues/49) 随后批准 Win11 公网 v2 的保留和回收策略，适用范围见 [部署手册](ONLINE_DEPLOYMENT.md#载荷期限与后台回收)。后续生产配置变更和旧数据重置须由 Owner 单独批准。

## D-019 · Always UI 成为 UI 设计方法（历史，已由组织 Impeccable 决策取代）

**2026-11-20 · Owner 明确确认。** Zibblu 后续 UI 设计、局部优化与审查使用 [Always UI](https://github.com/handFOOLed/always-ui)（`creative` / `design` / `improve` 和独立 `check`），强制先读各模式要求的 reference、优先复用已有设计 Token，缺失时从分类 `value-presets.md` 选数值，不凭个人偏好创造视觉预设。原 `interaction-design-rules` Skill 已删除，不再调用。

此决定**取代早期 2026-11-14 问卷中作为默认审美处方的 Apple/iMessage 等表述**，也取代跨文件复制维护的泛用 UI 规则；不废除 D-012—D-017 中明确的产品/平台行为及安全承诺（Lavender 品牌、各平台微信交互基线、正常/私密聊天主题与文件媒体分界、权限、无障碍、已经批准的组件）。`creative` 仍需 Owner 对所改区域明确授权。现行契约见 [DESIGN_SYSTEM](DESIGN_SYSTEM.md)，来源和安装见 [SKILLS](SKILLS.md)。GOV-04D 按 Owner 新决定改用 Impeccable，原产品行为、安全与品牌约束继续有效。

## D-020 · 在线视频衍生资源

普通聊天视频的原片保留独立下载及校验语义。封面、压缩预览是原片的有期限独立资源，由现有在线服务异步处理，不引入额外消息或队列服务。衍生资源继承访问它的独立附件授权与期限，物理原片及衍生资源由转发引用共同保留；预览不比原片小或生成失败时保留原片下载。使用增量表和原有 PostgreSQL 分块存储、配额与 feed 锁，兼容旧客户端。客户端播放及缓存使用现有授权接口，见 [ARCHITECTURE](ARCHITECTURE.md#视频衍生资源)。

## D-021 · Windows 私密聊天与 AI 自主检索

[Issue #154](https://github.com/openUrain/Zibblu/issues/154) 确认同一联系人在 Windows 私密会话期间使用单一入口，不同联系人可独立并行。已同意的设备可在 LAN 暂时恢复时重新认证会话。分享引用以接收者的当前访问权限为准。

[Issue #157](https://github.com/openUrain/Zibblu/issues/157) 确认方案 A。Windows AI 默认提供只读自主检索，由安装流程或应用内入口披露外发范围并取得当前条款版本的同意。普通聊天中主动提交 `@名称` 默认仅授权当前普通会话，跨普通会话仍须对具体会话授予本次权限。

[Issue #160](https://github.com/openUrain/Zibblu/issues/160) 升级 Windows AI 条款至第 2 版：对已接受第 2 版条款的用户，在内置「Zibblu 助手」中主动提交问题不再重复弹出单次发送确认或跨普通会话授权卡片；如需检索普通聊天，须在当次提问输入区显式关联目标普通会话，由后端固定本次任务的会话范围（不通过提问文本子串自动扩权，且发送后清空避免跨任务复用）；未接受最新条款仍由后端阻断外发，普通聊天 `@名称` 跨会话单次授权、账号与成员权限校验及 M2 私密会话隔离保持不变。

## D-022 · 2026-12-15 · 应用内蓝白配色与消息密度

按 Owner 确认，普通界面采用 openUrain 蓝白配色，保留原创双气泡图标与独立的深色私密模式。采用浅蓝玻璃背景，个人缺省头像用灰底首字，群头像按首次入群顺序拼接至多四位当前成员的头像。按钮仅在悬停时改变外观，保留键盘焦点与选择状态。本方消息使用纯色亮蓝底，接收消息使用白底，Markdown 框分别用近白和浅灰。缩减气泡内边距，保留正文行高与消息间距。此决定更新 D-012、D-013、D-015 和 D-019 中的配色与气泡约定。具体数值见 [设计规范](DESIGN_SYSTEM.md)。

## D-023 · 2026-12-15 · 桌面材质、会话识别和普通文件操作

本项更新 D-022 中的窗口背景、默认头像和按钮反馈。Windows 左栏与顶栏使用中性半透明材质，内容面板保持实色。个人缺省头像使用明暗分面的半身像，群头像保留成员拼图，内置助手使用应用图标。免打扰会话的未读提示收至头像右上角。普通文件在桌面端收到时自动下载到受管目录，在移动端按需下载。打开时提供只读副本，另存为写到用户选择的外部位置。详情见[设计规范](DESIGN_SYSTEM.md)与[附件边界](SECURITY.md)。

## D-024 · 2026-12-16 · 桌面登录、设置与文件中心

登录、添加服务器和设置采用固定尺寸单卡片。首次登录使用密码或扫码，后续按当前服务器选择头像。桌面端可保留多份受保护的免密凭据。切换不撤销，退出只处理当前账号，启动页可逐个移除。自建服务可在 `/icon.ico` 公开图标。服务器栏的固定加号添加服务，账号区的加号添加当前服务的账号。设置是可独立移动的双栏窗口，通用排在首位。文件中心按可用宽度排布固定卡片，窄屏和会话详情仍使用列表。适用范围见[安全说明](SECURITY.md)和[设计规范](DESIGN_SYSTEM.md)。

## D-025 · 2026-12-23 · AI 数据权限

[Issue #174](https://github.com/openUrain/Zibblu/issues/174) 的后续 Owner 决定取代 D-004、D-016、D-021 中关于单次授权和安装器接受条款的规定。2026-12-27 经 Owner 确认，Windows 安装包显示当前条款全文，安装即同意。交互式安装完成后记录，安装取消或跳过条款页不产生新同意。登录和主窗口不显示条款提示。其他平台保留首次使用告知。全文可在「设置 → 关于」查看。每个本机账号默认持续允许读取已有权限的普通消息、附件、联系人公开资料和群资料。各项均可撤销和恢复。历史临时授权不作迁移。

仅限主动提问，按需取用。2026-12-26 经 Owner 批准，取得当前版本同意后，聊天内助手和内置助手都可按需检索本人已授权的普通会话。内置助手明确关联了会话时限于所选范围。旧版同意不能沿用，分项撤销持续有效。文件选择器仅授予本次明确选中的文件。保留平台授权、设备会话、成员资格、用途和模型目标检查。私密聊天、任意本机路径、凭据和写入操作始终排除。撤销阻断后续读取与外发，已经送达第三方的内容无法追回。部署及回滚顺序见 [M3 架构](ARCHITECTURE.md#m3-assistant-requests)。

## Open decisions

1. Online-message encryption protocol and key lifecycle; do not claim E2EE until implemented.
2. Private file transfer and automatic normal-chat history roaming are deferred. Linux and Android clients and cross-platform sessions landed in [PR #163](https://github.com/openUrain/Zibblu/pull/163). Current platform packages and acceptance status are tracked in [Releases](https://github.com/openUrain/Zibblu/releases).

## Change format

```text
YYYY-MM-DD · D-00X · Decision
Context:
Decision:
Consequences:
```
