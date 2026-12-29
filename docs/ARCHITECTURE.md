# Architecture — minimal target

This document describes boundaries and a proposed build order, **not** a requirement to scaffold every component on day one.

## Conceptual layout

```text
Tauri desktop UI (React / TypeScript)
  ├─ 01 Chat & Files ── persistent chat store ── online message/file service
  ├─ 02 Private Chat ─── ephemeral session ─── authenticated LAN P2P
  └─ 03 AI Assistants ─ revocable category permissions and bounded task context ─ read-only provider adapter
            │
       Rust / Tokio core (explicit typed interfaces)
```

The three modules share UI primitives and contact identity but **do not share implicit access** to each other's message payloads.

## Initial implementation decisions

- Clients: Tauri 2, React, TypeScript. Linux reuses the Windows desktop surfaces. Android reuses the mobile navigation and adapts the layout to the available window width.
- Core: Rust + Tokio for transport, file streams and privacy-critical checks.
- Normal chat: SQLite locally; minimum online Rust service and PostgreSQL where remote messaging actually needs them.
- Private LAN: mDNS/DNS-SD discovery and Quinn peer-to-peer transport, with per-session verification by both participants.
- AI: provider configuration and a narrowly scoped `read_selected_context` flow. Providers receive the prepared snapshot, never a broad database handle or writable file system.

**Folder layout when code exists** (do not create placeholders):
```text
apps/desktop/       # Tauri UI and integration
crates/core/        # Rust transport, storage and capability boundaries
services/online/    # online service, introduced during Module 01 if needed
docs/               # living product and engineering decisions
```

Use fewer packages if implementation proves simpler.

## M1 delivery and storage

普通聊天使用 [M1 Local-First 协议](#m1-local-first-rfc)。客户端在 SQLite 维护长期记录和出站队列，在线服务使用 PostgreSQL 维护账号、权限和有期限的投递载荷。

- Axum 默认只监听环回。Docker 内监听 `0.0.0.0:7841`，宿主机仅发布环回端口。远程连接经 HTTPS 代理。[在线部署](ONLINE_DEPLOYMENT.md)
- 联系人须双方批准。普通单聊发送要求有效的联系人关系。删除联系人终止后续发送，原普通会话的本地记录仍可查看。群聊退出终止该成员的在线访问，重新加入产生新的历史截止点。
- 群聊目录按 `members.first_join_order` 返回当前有效成员，客户端取前四人的头像拼图。建群者排首位，初始邀请按勾选顺序去重，后续入群在现有事务锁内追加顺位。退出时保留顺位，重进时复用。迁移 `0014` 按历史 `joined_after` 和账号 ID 回填，旧记录无法还原同一消息进度内的先后及重入前的顺序。历史可见性仍由 `joined_after` 判定。扫码加入前的预览仅展示原有群信息。
- 客户端按规范化服务地址和账号隔离资料。Windows 使用 DPAPI，Linux 使用桌面 Secret Service，Android 使用 Android Keystore，iOS 使用 Keychain。恢复时先向原服务校验账号和设备，再打开对应的 SQLite。同一设备重新验证账号后可以继续待发任务。
- 桌面版按规范化服务源和账号 UUID 管理多个密封的快捷登录条目，兼容原单条记录。每次只运行一个登录会话。切换账号时结束私聊、AI 任务和工作线程，关闭账号相关窗口。退出登录额外移除当前条目并请求服务端撤销。手机仍保存单个身份。
- 服务书签在本机 `login-servers.json` 中记录地址、备注和经重编码的图标。服务端启动时一次读取可执行文件同目录的 `icon.ico`，公开固定路径 `GET /icon.ico`。原生客户端仅在添加或登录时向相应服务刷新图标，不遍历所有服务器。图标请求使用无会话的独立客户端并拒绝重定向。
- 桌面端的 `add-server` 和 `settings` 是独立单例窗口。工具窗的调用清单由原生端限制。主窗口负责投递与同步，设置只接收必要的账号和目录字段，修改设置后通过本机事件同步。关闭工具窗不结束聊天。
- `sessions` 按账号和平台维持唯一登录。确定设备可用后，服务端在同一事务中替换相同平台的令牌。手机在重启应用后自动恢复登录，活动会话滚动续期。电脑可通过密码登录，或生成两分钟内有效的二维码，由已登录手机授权后在电脑上确认账号。
- 文件采用固定 UUID、块偏移和 SHA-256。上传前把文件复制到应用管理的暂存目录。接收端核验后才发布保存文件并记录内容 ACK。已核验的本地副本支持离线预览和再次保存。
- 主窗口与独立聊天窗口各自在当前登录内保留最近八个会话各 60 条普通消息。首次显示前，只有本地修订号、最新消息序号和入群截止点均匹配时才使用缓存页。普通消息和本地助手记录并行读取，合并后一次定位到最新消息。过期的异步结果丢弃，助手记录读取失败不阻塞普通消息。切换不会向 AI 服务发送请求。
- 客户端媒体按服务器、账号、设备和会话隔离存储在 `profiles-v2/<hash>/media/<device-id>/conversations/<conversation-id>/{images,video_covers,video_previews,videos,attachments}`，不同会话禁止物理去重或硬链接；同一会话内相同 SHA-256 与资源变体共享一份物理文件并由 SQLite `media_files` / `media_refs` 维护精确引用，最后一个有效引用解除后才物理回收。图片、视频封面、压缩预览、原视频与普通附件按变体区分，压缩预览不冒充原始文件。下载、预览落盘与外部另存为均经临时文件、长度和可信 SHA-256 校验后原子提交；进程重启和会话切换直接复用已核验磁盘缓存，服务器附件 TTL 到期不删除已核验的本地缓存，但读取仍遵守撤回、隐藏和群成员截止点边界。启动后台执行非阻塞一致性检查：缺失或损坏文件仅标记不可用并在访问时按需重取，不明归属文件移入 `quarantine/` 保护。
- Windows 在登录会话内共享已解码的缩略图、目录头像和已授权封面。按会话、消息序号、附件 ID 和摘要区分缩略图，按账号对象及资源版本区分资料图片。离开视口的图片按最近访问次序保留在 128 项、24 MiB 的内存预算内，持久来源始终以磁盘会话目录和公共缓存为准。撤回、隐藏、会话可见范围变化、未缓存附件到期和退出登录会让对应内存缓存失效。
- 联系人列表先读同步目录的 SQLite 副本，详情和快捷卡共享 SQLite 资料快照及正在进行的校验。头像与资料封面存放在独立的公共缓存域 `media/<device-id>/public/{avatars,covers}`，由 `public_cache_files` / `public_cache_refs` 管理：新版先下载校验再原子切换引用，获取失败时保留旧版，旧版无引用后自动回收；联系人关系撤销时立即清理封面。通用「清理缓存」仅清理确认过期或无引用的公共缓存以及非活动临时文件，绝不删除任何聊天媒体、有效 outbox（`transfers/`）或撤回/隐藏墓碑；用户「另存为」始终生成独立副本。快照有效期为 24 小时，有效快照可在已登录后的断网期间读取，Windows 冷启动仍需服务器确认账号和设备。
- Windows 图片查看器使用独立的顶层窗口。同一进程复用一个查看窗口，由原生端绑定当前登录、打开时的普通会话及选中图片。预览复用本机媒体缓存，切图、复制和保存继续检查附件可见性及权限。
- 文件中心将待发布上传与普通附件历史一起分页。发件设备按原任务创建时间排序，发布后仍显示服务端确认的发送时间。下载状态按附件 ID 关联。桌面端仅对首次同步边界之后收到的普通非媒体文件排入后台任务，手动传输优先。下载完成后，「打开」和「在文件夹中显示只读副本」复用同名临时文件，使用前复核文件标识、长度与 SHA-256。「另存为」独立选择目标，不影响定位。移动端在用户首次点按时才发起普通文件下载。
- 桌面端在普通文字写入 SQLite 后唤醒原生发件箱任务，任务独立于接收同步处理待发送和到期重试。发布回包和接收同步可分别确认同一 nonce，SQLite 仍以事务合并。
- Windows 用已认证的 HTTP 同步及页 ACK 确认连接可用。连续失败时轮询有界退避，系统报告网络恢复时可提前发起一次同步。普通文字对网络错误和服务端暂时错误实行带抖动的短退避，按会话中的入队顺序自动补发。

## Data ownership and flow

| Data | Normal chat | Private chat | AI request |
| --- | --- | --- | --- |
| Message text | persisted in normal store; online delivery as needed | memory-only for active session; never copied into normal store | bounded retrieval for a user question or an explicit snapshot |
| Files | local disk + normal transfer pipeline | not in initial private MVP | eligible chat attachments and explicitly picked files, read-only |
| Keys | stored using suitable identity/key storage | per-session secrets cleared on end | provider keys managed only by AI Gateway |
| Cloud | normal chat service allowed | **not allowed for session payload/relay** | only permitted, relevant content sent to the chosen model provider |

Important: ordinary online messaging should target authenticated, encrypted transport and later end-to-end encrypted message content. Do not advertise full E2EE until a concrete protocol, key lifecycle and verification exist.

## M2 private transport

Each signed-in desktop generates an in-memory key and obtains a short-lived client and server certificate over the authenticated account-service connection. It advertises its private UDP endpoint via mDNS and a server-scoped account tag. An optional company discovery domain is queried through DNS-SD for approved routed subnets. Discovery records never grant access to a chat.

The nearby list reads the existing mDNS cache and configured site DNS-SD records. It filters addresses through the LAN policy and groups addresses by service instance. The renderer gets eligible instances even with an empty conversation directory. Shared conversation membership supplies tentative account matches. Graceful departures remove entries through mDNS. After a lost connection, cached entries can remain until their discovery records expire.

The host device coordinates a temporary room over mutually authenticated QUIC streams. Named room scope identifies the source conversation and exact invited accounts, and the receiver checks that scope against its cached directory. The first device decision for an account is applied by the host. The accepting device signs the session scope. Other devices verify that approval before they enter automatically. A QR join presents an expiring capability through the authenticated stream. The host sends participant metadata and new text to currently joined devices, with no historical replay.

A nearby invitation uses the same consent exchange and stays on the selected connection. The initiator connects to an advertised address allowed by LAN policy, verifies the account-service certificate, and compares the authenticated account to the discovery tag. A shared conversation uses the existing room scope. Otherwise the scope contains exactly the two accounts and no conversation ID. The latter path requires the nearby certificate name on the target and support for standalone invitations on both clients.

Ordinary private transport filters both IPv4 source and destination to a directly connected subnet and applies TTL one. An explicitly configured company site binds to an approved local interface and allows direct UDP among the specified private prefixes. The private runtime owns no M1 storage handle. An adapter change retires the old transport, even when the new adapter has the same address. Windows preserves approved two-party sessions in memory while re-establishing the transport. The host offers the original session on a newly authenticated QUIC connection. The original accepting device must still hold the session and sign that scope again before the host resumes sending. Invitation windows check the Windows notification state independently of certificate renewal.

```text
Existing chat ──[ghost]──> Named invitation
Private QR ──[valid scan]──> Joining
Named invitation ──[verified account accepts]──> Joined on eligible devices
Joined ──[ghost]────────> Switch modes in the source conversation
Named participant ends ──> Clear local room and return to normal chat
```

Private data does **not** travel on the normal channel during discovery, failure, reconnection or cleanup. Explicit confirmation is required for a new private session.

On Windows, an established private session for a direct conversation owns that conversation's list entry until it ends. Other views can remain open while the LAN lobby holds the private feed in memory. The unread dot reflects messages from other participants after the last visible, focused view. The Windows invitation window and the main view share one invitation decision. A closed direct room drops its transcript, unread state, drafts and connection state.

### Windows 视频剪辑

原生查看器按账号、当前附件和窗口内的选择版本授权。前端编辑计划只传 V1、A1 的来源位置、时间线位置、长度、淡入淡出与链接和静音状态。原生端校验区间、轨道顺序、片段数量和格式，生成本地 FFmpeg 参数。音频按 48 kHz 处理，先应用片段增益，再插入静音。视频按绝对帧边界取整以避免多次截断累积误差。临时片段按任务管理。导出和发送只能消费同一选择版本下已经完成的任务一次，发送只接受 MP4。

## M3 assistant requests

Windows Setup presents the current text and records it in the per-user app data directory at the end of an interactive installation. The Windows application can only read the record. Other platforms show the current notice before a trusted user action records use. The native client matches the complete English or Chinese text for this platform. An old notice or temporary task approval cannot satisfy a newer version. The AI settings page manages model choices and data access. Settings → About contains the full terms.

Each local service/account profile has one `ai_data_access` row in SQLite. It stores the account, current registered device, policy revision and four category flags. A new row defaults to allowing all four. Device re-registration preserves previous denials. Each client instance adds a fresh nonpersistent identifier. A stale editor, task or preview cannot reuse an earlier revision, including after revoke and restore. Permission changes and result writes check the revision within their transactions. The local full-text index on Windows, Linux and Android follows the message and attachment permissions. iOS searches the bounded ordinary-chat store directly.

The native backend constructs a task after the user submits a question. It limits attached chats to eight, filters directory records by exact user-supplied names, omits private remarks, and rejects ambiguous matches. Mentions default to the current chat. Both assistants can search across authorized ordinary chats on demand. An explicit set of attached chats limits the built-in search to that set. The optional selection flow uses a fixed snapshot of up to 60 messages and files chosen with the native picker. Explicit sharing is a separate user action.

The native Tauri client uses one in-memory Rig AgentRun per question. Rig maintains the current turn, tool pairing and transcript. The client generates tool parameters from Rust types with Schemars, validates arguments with Rig and keeps the managed gateway’s original call envelopes for exact replay. It never persists this run or adds prior prompts. Up to eight tool attempts are allowed. A duplicate-only batch or exhausted allowance closes retrieval. Every call in the batch receives a result, including refusals, before the final answer with tools disabled. No model request is retried automatically.

The search tool may supply a literal chat name from the current question. Aho-Corasick checks the supplied spelling in the prompt. Directory lookup requires a unique exact match on a handle, public contact display name or permitted group title. A display-name lookup also requires a current contact relationship. An unresolved target produces a clarification request instead of falling back to a wider unnamed search. Direction uses the account UUID. Attachment type uses the same format list as previews. Both filters precede the result limit in the candidate and authorized reads.

For selected, recent and searched messages, SQLite first returns only candidate sequence numbers. The backend checks those numbers online before fetching content, then reapplies the same local visibility rules and access revision to those exact candidates. New arrivals cannot replace an approved source. Contact and group searches likewise resolve only candidate IDs before Online checks membership and relationships. The local query must still match exactly the same IDs before loading public details. Before retrieval and dispatch, `POST /v2/ai/check-access` sends ordinary conversation IDs with join cutoffs, source sequence numbers and applicable contact IDs to the signed-in Zibblu service. The service checks its current device session, membership, source audience, recall status and contact relationships, and returns the current account and device IDs. It forwards none of this check to the AI Gateway. The native backend rechecks local access, private-chat transitions, assistant destination and cancellation across asynchronous work. Losing access cancels pending work and prevents later sends or late reply persistence. Dispatches that have already left the device may still incur usage.

Deploy the compatible Online service before upgrading clients. An older service cannot authorize new context checks or parse documents. Context checks use the current schema. Public ID edits require migration 0019. Older clients keep their earlier task behavior and do not enforce these new local denials. To roll back, suspend AI use on affected clients, restore the compatible versions in reverse order and retain local profiles and permission rows.

New model requests use the official online service. `GET /v2/ai/me`, `POST /v2/ai/chat/completions`, `POST /v2/ai/web-search` and `POST /v2/ai/documents/{kind}/{model}` forward to a single private Unix socket. Catalog and quota reads carry no chat content. Search accepts either a single query or one bounded JPEG. Every request revalidates the device session and Account identity. Historical direct-provider messages remain readable without invoking a vendor API.

Set `ZIBBLU_AI_PROJECT_ID` and `ZIBBLU_AI_GATEWAY_SOCKET` together. Register the native client for that Account audience. To persist rotation, also grant offline access and mount an independent, restricted 32-byte key at the absolute path in `ZIBBLU_AI_SESSION_KEY_FILE`. Keep the key separate from the database. Validate issuer, client, audience, active status and subject on each use. Grant recovery requires the original key and active device. A failed refresh needs a new Account login. Never substitute a service credential.

On Windows, Linux and Android, the built-in assistant is a local conversation projected separately from the server membership directory. It uses the same Account grant. The account profile stores the provider and model. Old manual reasoning settings are ignored, and new requests leave both effort and mode to the provider. The user can ask a question with no chats attached and allow relevant ordinary chats to be searched under the current permission revision. The existing Rig loop offers at most one external lookup for a single photo, separate from ordinary retrieval. It binds image confirmation to a native job and an immutable file. Direct text search remains available. The local ai_thread_turns table groups prompts, retaining only eligible recent pairs for context and compacting earlier turns into bounded local summaries. Model-generated summaries count toward usage. Temporary threads never insert prompts, file copies or replies in SQLite. The native client checks model eligibility before requesting hosted web search. Cited page metadata is stored locally with that reply and kept separate from conversation references. The native client records ordered local uploads and selected chat references in ai_prompt_items alongside the question. Only preview metadata is listed. Files stay in the local account profile and can be cleared separately from the conversation. The retrieval adapter converts task-relative dates to device-local calendar boundaries and formats source timestamps with their local UTC offset before sending them to the provider.

The Gateway advertises the model's capabilities, default reasoning effort and mode, supported settings and limits. Online passes through this catalog and announces stream support. Settings and the assistant share a native 60-second catalog cache scoped to the live client. Manual refresh bypasses the cache. After an AI job reaches a potentially billable step, success, failure or cancellation invalidates this cache for the same live session. Open views share the next read. A focused settings page or open model picker rechecks the cache on focus and about once per minute to reflect usage from other products. A model edit writes only the local selection. Dispatch validates the current session, route, permission, parameters and allowance at the Gateway. Older relays default to JSON. Streaming replies use server-sent events. A final answer requires a valid finish and a completed stream. Transient text and tool replay keys stay out of local history. An interrupted request is never automatically resubmitted.

`GET /v2/ai/me` forwards the Gateway's integer `remaining_percent` and boolean `reservation_pending` for the shared weekly allowance. When a Zibblu limit exists, `product_remaining_percent` and `product_reservation_pending` describe that limit independently. The Gateway has already deducted reservations. All four fields are optional during upgrades. Rounded usage fields remain for older clients and cannot identify an exact balance. Upgrade the Gateway and Online relay to enable the new display.

For a selected PDF the client first checks the live model's native document capability and byte limit. Other PDFs, DOCX, XLSX and PPTX use the private Gateway extraction route after the same authorization checks. Online forwards X-Zibblu-Coverage: 1 only for compatible clients. Partial responses include warnings alongside sections and images. The client carries the warnings through chunk analysis and chat tools and attaches them to the saved answer. A missing file alone does not trigger inference. Older clients receive an explicit error for partial responses. Upload cards are local history. Each new question requires a fresh file selection or a newly authorized chat lookup. Text and visual page references are bounded. A model without the required input capability reports the limitation. The native backend performs chat authorization, verifies downloads and rechecks all sources before sending each chunk. The Gateway has no direct access to local files or chat storage.

## Public IDs and uploads

Migration 0019 keeps UUID relationships and Account subjects unchanged. New Account sign-ins receive an `open_` ID followed by nine digits. Self-hosted password registration still accepts an explicitly chosen username. Renaming requires the current session, the expected previous ID and case-insensitive uniqueness. A successful edit immediately releases the old ID. Each change starts a seven-day cooldown on the server. A failed edit or a no-op leaves the deadline unchanged. Password sign-in and recovery by name follow only the current ID. A new contact QR code verifies the account UUID after resolving its current name. Older contact codes ask the recipient to check the profile. Synchronization refreshes the public ID without moving the local profile.

Roll out the compatible Gateway, then Online with the forward migration, then clients. Keep original database backup and a compatible Online binary for rollback. Pause ID changes before downgrading Online. Keep the current IDs, cooldown deadlines, identity rows, usage and pending publications. Never restore released IDs from an earlier snapshot over the current owners. Do not undo applied migrations or reset client profiles as a routine rollback.

Ordinary uploads retain the same transfer key across queue, retry and publication. After repeated rejection or stalled chunks on a responsive service, retain the spool and show the retry action. Being offline alone does not exhaust the retry budget. Pausing interrupts the initial request or a chunk. A publication with uncertain status is reconciled using the original key.

## Boundaries worth keeping strict

1. The private-session transport API has **no relay endpoint** and no permission to write a transcript to the persistent chat store.
2. AI context extraction requires a user question and an active, revocable scope. It has **read-only capabilities**, no arbitrary filesystem handle and no chat database write handle.
3. File streaming should be chunked/resumable with transfer identity and integrity verification; do not overbuild distributed storage or deduplication.
4. Only introduce offline queues, migrations, reconnection complexity and cross-device syncing when the current module's user journeys require them.

## Design trade-offs pending implementation

- Choice and audit of an established E2EE protocol for online messages.
- Mobile background constraints and platform-specific discovery.
- Optional on-device AI models and their privacy review.

Record decisions in [DECISIONS.md](DECISIONS.md) when one is actually made.

## M1 Local-First RFC

**状态 · [Issue #46](https://github.com/openUrain/Zibblu/issues/46)，Windows 实施。** 数据归属依据 [D-018](DECISIONS.md#d-018--m1-local-first-与临时文件投递)。本节描述 v2 和隔离验收路径。对外部署及回收参数的批准范围见 [部署手册](ONLINE_DEPLOYMENT.md#载荷期限与后台回收)。

### 数据归属与期限

| 数据 | 数据源及期限 |
| --- | --- |
| 聊天历史、回显、未读、搜索、引用和已保存的附件 | 按服务、账号和安装实例隔离的 SQLite 与应用管理文件。正常会话离线期间可读本机历史及排队发送。重启后验证登录再打开资料。 |
| 待投递文字和显式共享的 AI 文本 | 自发布起默认 72 小时。重试沿用原截止点。到期从在线路径返回无正文占位，开启回收后分批清除正文。SQLite 中原有正文继续可用。 |
| 成品文件、未发布上传、设备活动 | 期限、设备上限和清理间隔使用部署参数。默认值与已批准的生产策略见 [部署手册](ONLINE_DEPLOYMENT.md#载荷期限与后台回收)。新建隔离库时可用短 TTL。文件内容 ACK 不缩短可下载期限。 |
| 服务端无内容记录 | 账号、目录权限、发布键、顺序、受众、引用、撤回和设备任务结果。文本或文件过期后保留轻量消息头，待确认事件在该活跃设备 ACK 或退役前保持可扫描。 |

应用的数据库和受管文件是长期副本。无其它本地副本时，设备损坏可能使已过期的历史无法恢复。

### 发布、设备与权限

1. **先入 Outbox。** SQLite 在同一事务保存稳定 nonce、会话、内容或待分享受众、创建时间和发送状态。附件用持久化传输任务和受管暂存文件，原上传 UUID 同时作为发布键。网络或临时服务错误退避重试；明确拒绝保存在本地，用户可以按原键重试。服务端发布响应和自己的同步回送都按同一键合并。正式副本、确认结果与删除出站任务同事务提交。
2. **服务端原子发布。** 发布、入群、设备登记、撤回和同步检查点使用同一 PostgreSQL feed 锁。发布分配全局 `seq`，写入账号受众、各活跃设备的任务及已提交水位。相同发送者和 nonce 或附件 UUID 返回原序号、时间和期限。会话、类型、引用及 AI 受众不一致时拒绝，仍暂存的载荷也校验一致性。
3. **设备登记与退役。** Windows 持久化随机安装凭据后发起密码登录。服务保存摘要并颁发设备 ID，把会话绑定到账号、设备及 feed epoch。登录续签需同一个安装凭据。设置页可退役本账号其他设备。退役、账号撤销、配置的活跃期到期或 epoch 变更都会阻断旧会话。每次正常页 ACK（含空页）更新活跃时间。
4. **多设备。** 每台活跃设备独立接收已分配消息。首次登记从当时水位开始；账号仍未确认且未到期的积压会分给新设备，起点提前到第一条积压之前。附件只有元数据 ACK 时，新设备仍可接续内容任务。已完成的云端投递不用于自动历史漫游。保留原本机历史的设备重新登记后，用 `/v2/history/status` 对授权序号批量补齐撤回。
5. **受众。** 消息头及账号受众在发布时固定。同步、引用、附件访问和 ACK 均按当前账号、成员状态以及 `joined_after` 复核。群退出及重入期间的旧线上序号无法重新访问。AI 只向明确选择的受众及发布者发事件。联系问候先在本机出站队列保存请求 UUID；审批前的问候暂存有期限，批准时有内容才按该键发布。
6. **回执。** 单聊双方开启时，仅当前最末条普通、自发、未撤回的消息可以显示回执。对端任一设备的精确元数据 ACK 产生单勾；实际前台视口显示该消息后，由持有对应落盘证明的设备报告查看，才可产生双勾。偏好变更以提交水位划定新资格。到期占位不产生送达或未读。发送方在本地可看到在线投递窗口结束；关闭回执时仍保留投递所需的内部证据。

### 同步窗口与确认

- `GET /v2/sync?cursor=…` 使用已认证设备的当前确认游标。在事务中读取提交水位 `H`，从 `(acked_after, H]` 中扫描已分配事件。发布和撤回同序列，撤回以 `event_seq` 指向原 `message_seq`。页满时推进至最后扫描项，穷尽时推进至 `H`，包括空页。
- 同一个设备只有一个待确认窗口，随机 `page_id` 固定。重取时按当前权限与服务端时钟投影原窗口。失权事件省略，过期或撤回降级为占位。不给其他设备或未知游标提供页面。
- 普通文字上限为 64 KiB UTF-8。新窗口每页最多扫描 32 个事件，为 JSON 转义和元数据保留空间，兼容已有客户端的 16 MiB 响应上限。此前已发出的未确认窗口按原页继续。
- 客户端在一个 SQLite 事务写入本页消息、撤回、目录及待发 ACK。撤回墓碑先于迟到的发布响应，已保存的正文及附件描述不会被 TTL 占位覆盖。失败则仍可从原游标重取。
- 本机删除已落盘的消息时，在同一 SQLite 事务写入独立的 `local_deleted_messages` 精确序号墓碑、移除历史及解除消息媒体引用；墓碑不保存正文或媒体，不改变服务端权限或同步游标。发布响应和同步重放均检查墓碑，未接收的缺口序号仍可正常接收。清空历史与删除会话按文本 nonce / 上传 UUID 标记既有出站任务，隐藏其本地历史而不取消投递；已删除会话通过独立标记退出本机列表，首次真正补收或主动打开联系人时恢复同一会话身份。同步页可选 `own_attachment_keys` 仅返回当前发送账号附件的稳定 UUID，即使载荷已过期或撤回，也能与删除前出站任务关联；不改变文本 nonce 的语义。确定成功静默清理；明确永久失败原子移除任务并登记一次失败通知，临时或未知结果按原键重试。已确认的末次媒体引用释放同事务登记待回收路径，重启继续按路径锁与再引用检查清理。单条删除保留独立已发起的下载，删除整个会话取消未提交下载，不删除用户已另存的外部副本。
- `POST /v2/sync/ack` 包含 `page_id` 与实际落盘的 `metadata_received` 序号。服务端校验窗口、名单与有效性，再记设备与账号结果。已过期载荷只确认窗口。客户端持久化服务端返回的 `cursor` 后继续下一页，丢失 ACK 或响应时补发已保存的 ACK。最近一页重复确认返回原结果。

### 文件内容确认

- 上传块和字节偏移同事务提交。最后验证长度和 SHA-256，发布消息、确定成品期限并分发任务。发布响应丢失后，可以凭原 UUID 查询和完成同一次上传。
- 元数据 ACK 只确认卡片。分块、预览和范围读取均复核当前权限。已授权且成品过期返回 `410`。未保存的卡片提示文件过期并可联系发送者重发；已保存的原文件继续在本机可用。
- `POST /v2/files/{id}/download` 为下载建立设备内容任务。桌面客户端为新收到且仍有效的普通文件自动排队，排除本人发送、助手消息、图片与视频，初次同步不批量下载历史附件。移动端由用户点按文件卡片发起下载。安全保存目标并校验 SHA-256 后，客户端把本地文件清单和待发 ACK 同传输结果提交。`POST /v2/files/{id}/ack` 表示 `content_downloaded_and_sha256_verified`，提交摘要并复核设备、权限、成品和有效期。续传半途、预览、摘要错误和目标冲突都不计入内容 ACK。
- 文件完整副本可从受管目录再次保存，无需请求服务器块。取消、到期和撤回处理在线与应用管理的入口，用户另存的副本由用户保管。

### 视频衍生资源

原片完整校验后按原协议发布；对具有 MP4/MOV、Matroska/WebM 或 AVI 容器特征的普通文件，在同一事务登记待处理的封面和预览。独立后台工作器以数据库事务 advisory lock 限制同一库的并发为一，读取原片分块到有界临时目录，以 ffprobe 检测真实视频流，再生成 JPEG 封面和 H.264/AAC MP4 预览。转码期间不持有消息 feed 锁；提交衍生资源前取得 feed 锁复核源附件与消息期限、撤回及配额。仅在仍有未过期、未撤回的附件授权引用时保留迟到结果。进程中断回滚待处理事务，重新启动可继续处理仍有效的任务。

`video_resources` 以原附件 UUID 与 `cover` / `preview` 作为独立资源身份，`video_resource_chunks` 保存独立分块。每项有自己的状态、MIME（JPEG/MP4）、字节数和 SHA-256；失败项没有字节数和摘要。只有成品衍生资源占用持久化字节配额，现有单账号 2 GiB、服务 16 GiB 和原附件数量上限不变。衍生资源通过外键随物理资源根删除；各会话授权以独立附件 UUID 寻址，其读取不建立原片内容 ACK。

- `GET /v2/files/{id}/media`：Bearer 鉴权，返回 `attachment_id` 与 `cover`、`preview` 两项。每项含 `id`（原 UUID/类型）、`status`、`mime`、`size`（字节或 null）、`sha256`（独立摘要或 null）。状态为 `pending`、`ready`、`unsupported`、`failed`、`not_smaller`、`quota`。没有衍生资源记录的历史附件或非视频为 `unsupported`。
- `GET /v2/files/{id}/media/{kind}`：Bearer 鉴权读取对应资源；`HEAD` 返回完整资源的 MIME、Content-Length 与 Accept-Ranges。GET 支持单一 bytes 范围、后缀范围与无结束位置范围，成功为 206 并带 Content-Range，非法或不支持的多范围为 416 并带总长度；无 Range 为 200。每次从数据库读取最多一个原生分块并重新校验授权、撤回及期限。
- 无认证 401；非可见、已撤回或原件不存在 404；已授权但到期 410；处理中 409；生成失败 422；不支持或预览不比原片小 415；配额不足 507。不能通过衍生资源路径获取服务器任意文件。所有响应私有且禁止缓存。

### 附件转发

- `POST /v2/files/{id}/forward` 接收稳定的 `batch_id` 与 1–9 个不同目标（`conversation_id`、`attachment_id`）。批次固定源、账号及目标列表；各目标在独立 feed 事务内复核源可见性、发送权限、目标权限、配额及撤回。每项返回状态、发布凭证或错误；重复请求返回已提交项的原序号和到期时间。无需客户端取得原片即可直接转发。
- 各目标附件、消息、受众、ACK 及期限独立；到期时间由目标首次提交时的文件 TTL 配置决定。附件 `payload_id` 指向原片及衍生物的物理资源根，不形成引用链。回收先移除已失效授权，最后移除无引用且已失效的根。账号配额按有效逻辑授权（含其衍生资源）及未完成上传预留计算；仅供其他授权引用的根和已完成的专用重传根不额外占账号逻辑配额。衍生资源生成同时检查所有有效授权所有者的配额；服务字节按物理资源及上传预留计算，服务数量包含所有附件行，原有上限不变。
- 自然到期的源可返回 410。只有已核验本地原片才可使用 `POST /v2/files/{id}/forward-upload`（原请求及原附件元数据），返回专属上传 UUID 和进度；沿用分块端点，普通上传完成接口不得发布此暂存对象。服务器保留原附件元数据指纹，不保留过期的原文件名或内容，以便匹配原片；迁移前已清理且没有可信指纹的旧附件不允许重传。再次请求转发时服务器核验上传 SHA-256、源权限和目标权限后才发布。暂存原片供同批次各目标共享。客户端使用会话独立持久缓存和消息引用；已提交结果的重试可重新收敛本地原片缓存，不重复上传，缓存失败与发布结果分别报告。

- 不改变现有发布、同步、上传、原片下载或内容 ACK 的请求及响应。旧客户端继续访问原片；新客户端可单独获取衍生资源，无需先下载原片。

### 存储、回收与回滚

| 组件 | 用途 |
| --- | --- |
| `m1_feed`、`m1_devices`、`sessions` | 提交水位、epoch、每设备游标与未确认窗口、账号和设备绑定 |
| `messages`、`m1_recipients`、`m1_device_events` | 轻量消息头、限时正文、受众与精确投递证明、独立文件内容状态 |
| `attachments`、`attachment_chunks`、`m1_expired_uploads` | 限时描述与分块，以及短期未发布上传终止标记 |
| SQLite `inbox`、`outbox`、`sync_checkpoint`、`recall_tombstones`、`local_read_positions`、`local_files`、`media_files`、`media_refs`、`public_cache_files`、`public_cache_refs` | 长期历史、待发送与确认、每设备未读、已核验会话媒体索引/引用及独立公共缓存索引 |

- 可选清理任务在有界事务中回收过期文字、问候与上传分块，清理到期设备和已终结任务。读取始终先判定期限。事务失败整批回滚，下次轮询重试。
- WAL、快照和备份有各自的保留期限；应用侧到期只说明在线访问已结束。常规备份批准期限及适用范围见 [部署手册](ONLINE_DEPLOYMENT.md#载荷期限与后台回收)。恢复归档应加密并限权，介质与复制滞留另行核验。[安全边界](SECURITY.md)
- `0007` 只允许在没有旧账号的 Zibblu 数据库应用。旧数据和旧客户端保留在旧环境。Windows 使用新资料结构；签入 v2 后历史不会自动导入。当前交付提供新资料目录初始化和通过授权重新登记，手动备份包导入、跨设备历史迁移及生产 PITR 切换演练仍待后续工作。[隔离初始化及回滚](ONLINE_DEPLOYMENT.md)
- 普通消息及附件走 M1。M2 内容只走已认证的局域网连接。M3 提供商只接收本次任务授权的数据，显式共享回复另行按 M1 处理。

### 本机验收

用隔离 Docker PostgreSQL 配合 Rust 集成测试覆盖稳定 nonce、提交前失败、服务器提交后响应丢失、跨设备游标、空页和分页、退役及积压接续、过期回收事务回滚、撤回与受众、附件权限和双 ACK。两个独立 Windows 资料目录用于 WebView2 实机验收。Dell 与 Win11 物理双机验证独立记录，生产 TTL 需另行启用。
