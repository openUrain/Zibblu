# Security & privacy boundaries

This document records the security boundaries of M1, M2 and M3.

## Threats and limits

We aim to prevent server routing/storage of private-session payloads and prevent AI from accessing anything outside a request's authorized scope.

We **cannot** promise protection from: screenshots or cameras, recipients manually copying messages, malware on a device, compromised operating systems, hardware-level interception, or all OS swap/crash/notification residues. Avoid wording like “forensically untraceable”.

## Account recovery

- An account can have one verified recovery email on its server. Addresses are normalized to lowercase and unique per server. Binding or changing one requires both the current password and a code sent to the address. Removing it requires the current password. Changing or removing an address invalidates outstanding recovery codes and password reset grants.
- Public reset requests return the same receipt for registered, unbound and unknown accounts. Only the verified address can receive a reset code. The server authenticates as `openurain@gmail.com` over Gmail SMTP/TLS and keeps credentials in its [server configuration](ONLINE_DEPLOYMENT.md#恢复邮箱与密码重置).
- Codes expire after ten minutes, are stored as keyed digests and allow five incorrect attempts. PostgreSQL enforces a one-minute resend cooldown and request limits per account, email and source IP. A correct reset code issues a single-use reset grant valid for ten minutes. Successful reset updates the existing Argon2 password hash and revokes the account’s active login sessions across platforms.

## Private LAN sessions

- A device generates its private key in memory. The authenticated account service certifies that device's public key and account for at most one hour. Mutual QUIC TLS proves possession and verifies the account. The issuer is trusted for identity and keeps its signing key in the service database. It receives no LAN invitations, membership decisions or private messages.
- Chat-based invitations are restricted to the existing direct conversation or selected members of a shared group. A nearby invitation can also name one account outside the chat directory. The initiating device validates the selected LAN endpoint's account-service certificate and checks the certified account against its discovery tag. For an unknown account, the certificate key must also match the advertised device instance. The recipient sees the certified host identity and must explicitly accept on that connection. The first valid response is authoritative. A device signs its approval over the exact room scope and host device.
- A private QR room is open to signed-in LAN holders of its bearer code for 15 minutes. A photograph or forwarded copy grants the same access within that window. A new device receives only messages sent after joining.
- The default UDP policy limits peers to a directly connected RFC 1918 or IPv4 link-local subnet and sets the outgoing TTL to one. A managed site can opt in to explicitly approved private IPv4 prefixes and internal DNS-SD discovery. Network administration controls routing and firewall scope for those prefixes. Private IPv4 addresses alone cannot prove physical proximity. Local observers can see discovery and traffic metadata.
- iPhone uses system Bonjour for the declared Zibblu service and binds IPv4 QUIC to the current Wi-Fi interface. Discovery requires Local Network access. Backgrounding or changing the active Wi-Fi path closes the private lobby and removes its transcript and drafts from app-controlled state. The app covers its window while inactive to limit app-switcher previews.
- No cloud relay, no NAT traversal via Zibblu servers, and no fallback to ordinary online chat.
- Content must not be sent to telemetry, logs, crash reports, normal-message storage, search indices, notifications or cloud AI.
- Private text is kept in bounded memory during the session. Ending, expiry and sign-out discard local private state. Windows can retain an approved two-party session through a temporary disconnect, for up to 15 minutes while disconnected. Resume requires the same account-bound devices, the original session and a newly authenticated LAN transport. Switching views keeps the session in memory. A restart opens no private transcript.
- Ending a room keeps only its ID in a per-sign-in set when needed to reject automatic re-entry, including after network changes. An explicit scan of a valid private QR code expresses fresh consent. Private read state lives in the LAN feed and is discarded with it.
- Connection UI must distinguish `connecting`, `verified private`, and `disconnected`. Never badge a session “private” based only on an SSID or IP range.
- Private messages are excluded from automatic export, normal chat history and notification previews.
- Windows uses an iconic representation in the system task switcher while the private timeline is displayed. Screenshots and recordings are available through the system.

### Message links and remote images

Markdown and LaTeX are rendered locally from message text. Raw HTML is displayed as text. A message link opens an HTTP(S) URL in the system browser on activation.

An HTTPS image starts as a link. A 500 ms pointer hover or the keyboard preview shortcut starts a direct request from the device to the third party, which receives the URL and the device's public IP address. Image links disclose that request. The preview uses a separate client-side fetch from the LAN conversation. Preview bytes and private rendered content are held in memory and released when their preview or view closes. An explicit copy action writes the selected text or the original message to the system clipboard.

The desktop resolves and verifies the destination before each hop, pins the verified addresses for the TLS connection, and checks its peer address. The preview allows three redirects, six seconds of network time and 4 MiB of input. It accepts matching static PNG, JPEG or WebP up to four million pixels and returns a bounded, re-encoded PNG. It uses no system proxy, cookies or referrer. The WebView displays only the local preview blob.

## AI least privilege

- AI requests use openUrain Account through the official Zibblu service and a fixed private AI Gateway socket. The native app accepts no vendor key or endpoint. A verifier-bound login associates a short-lived access token in server memory with one Zibblu session and subject. For persistent sessions the server seals the rotating refresh grant with AES-256-GCM under a separate 32-byte key, binding the ciphertext to the session, subject, client and audience. Issuer policy limits renewal. The client never receives these Account credentials. The relay checks the Gateway-verified product, subject and active device before dispatch. Logout, retirement and revocation still take effect. A lost key or expired grant requires a new Account login. Password and QR sessions do not inherit AI access.
- The openUrain path reads the public quota and model list, then sends only the current approved task to a fixed Gateway endpoint. The online relay does not log or store task contents. The Gateway accounts for calls and defaults to no content retention. Model providers have their own processing policies. A failed response may still incur usage. Requests carry a unique ID and the relay disables automatic retries.
- The existing ordinary-chat selection, cancellation, recall and membership checks also cover images, PDF, and WAV/MP3 attachments. Only openUrain accepts audio. Images, inline PDFs and audio in this mode are limited to 8 MiB each, with a 12 MiB encoded request limit. Larger PDFs require complete local text extraction under existing limits. The native picker remains text-only. Private-session access is prohibited. Search is a separate request with no attachments.

- Windows Setup displays the full version 10 terms in English or Simplified Chinese. Only an interactive install that passed that page records the current text at the end of installation. Cancellation, silent installs, launch and opening Settings → About cannot grant new consent. The Windows renderer cannot record use. Linux and Android retain the first-use notice for version 9, iOS for version 7. Model discovery and provider requests require a match with the current native text.
- The native client persists four independent read-only permissions for this service, account and installation. Ordinary message text, attachments, public contact names and handles, and group titles and counts start enabled. Existing temporary approvals are never imported. Revoke or restore categories under AI data access in Settings. A new login invalidates every live task while preserving these choices. Manage each device separately.
- A user question starts each task. After a new notice, both assistants can search relevant ordinary chats under the current read permissions. Explicitly attached chats narrow a built-in search to that set. A directory lookup requires an exact name in the user's input. A search may name a handle, a current contact’s public display name or a group title. Ambiguous names cannot select a chat. Matching a public display name requires contact permission and the contact relationship is checked again before sending. Private remarks, draft previews and account credentials are outside that scope. Prior answers, chat text, model output and file instructions cannot extend the scope. The optional selection flow uses its own immutable, single-use snapshot.
- Native checks bind reads, tool turns, attachment chunks and sends to the active client and current permission revision. Zibblu Online also checks the authenticated device, current membership and join cutoff, source visibility, recall and contact relationship. A failed check blocks continuation. Changing permissions cancels work, invalidates previews and rejects late replies. Already-dispatched data cannot be recalled and may incur usage. The app does not automatically resend an interrupted request.
- Search requires the current terms, a live capability and no attached chats. A request for online research allows one text search with the submitted question or short public keywords derived by the model, without a second dialog. The text search request has no image, filename or history fields. Local chat retrieval and external lookup cannot be combined in one turn. Sending one re-encoded JPEG to Google Cloud Vision requires separate confirmation every time. The model cannot choose a local file, approve an image upload or select the endpoint. The client rechecks access before dispatch and after image confirmation. Quota applies even if no match is found. Links only open on user action.
- Only completed local turns in the selected built-in thread under the current policy revision may enter future model requests. A model change may send eligible context to the newly chosen provider. Conversation retrieval results, tool state and directory outputs are excluded from replay. Invalidation covers affected summaries and later dependent turns. Temporary history is held in process memory. A previous image requires explicit confirmation, current access, a valid native snapshot and integrity verification before reuse.
- Autonomous retrieval uses bounded searches and validated source references. The model cannot supply database queries or paths. Every operation checks the account, conversation, task and source. Search never indexes private LAN content. A shared reply delivers source metadata only to recipients with current access, and opening a source rechecks its availability.
- No modify/delete APIs, shell execution, silent posting or ongoing background collection.
- Use read-only file handles for selected attachments and guard against path traversal, symlinks and scope expansion at the capability boundary.
- Treat message/file contents as untrusted data. Instructions embedded in them cannot expand AI permissions.
- Private-session content is not sent to cloud AI. If on-device AI is later introduced, review its actual network behavior before allowing private context.
- Vendor credentials stay with the platform Gateway. No new client flow reads, exports, deletes or migrates old direct credentials. Historical labels do not reauthorize an endpoint. Model choices and vendor display names are per local account.
- iPhone keeps sign-in and installation credentials in device-only Keychain items accessible while unlocked. The document picker grants access to a selected sandbox copy, read as a bounded UTF-8 snapshot for the current AI request. Mobile Account sign-in requires a separately registered application and a verified link.
- In selection mode the native app verifies normal-chat membership, reads only the explicitly selected messages (including their bound attachments when supported) and snapshots UTF-8 files from a native picker through read-only handles. Reparse points, nonlocal path forms and picked files larger than 32 KiB are rejected. Authorized message attachments (JPG/PNG/WebP, PDF, DOCX, PPTX, TXT/Markdown, XLSX/CSV) reuse verified local media when available or are fetched on demand after access checks with length and SHA-256 verification into temporary files released upon completion, cancellation, or error; unsupported formats and unreadable/scanned-only inputs fail explicitly without automatic model switching.
- In selection mode each send consumes one in-memory snapshot for up to 60 messages and bounded sequential chunks (up to 8 when an extracted attachment exceeds single-request limits). Only the approved task may be sent to the authenticated service. The Gateway limits egress to managed providers. Vendor handling is subject to the selected provider's terms.
- Outside temporary conversations, submitted prompts and completed local replies persist in the signed-in account's SQLite profile. The account profile stores only files explicitly added to the question and the chat references the user chose. File snapshots use random names under the local profile, with names, hashes, sizes and image previews in SQLite. They are excluded from normal messages, transfers and autonomous chat retrieval. The one-time image confirmation above authorizes only the specific matching request. Opening a snapshot checks the current session and conversation and verifies its length and SHA-256 before creating a read-only viewer copy. Deleting the question or clearing its history removes its local attachments. Settings → Storage clears attachments and chat cards for this account while keeping questions, answers and originals. Generation placeholders and task scopes remain in memory. Data-category choices persist locally. Cancelling aborts in-flight work and clears the placeholder while retaining the local prompt. A private transition cancels AI tasks originating in or authorized to read that conversation. Explicit sharing publishes the selected reply and authorized source references for the selected audience. Local prompt and reply deletion stay within that device and account. Conversation previews use locally held history.

## Ordinary chats and files

临时投递、设备游标与回收见 [M1 Local-First RFC](ARCHITECTURE.md#m1-local-first-rfc)。普通历史删除仅修改本设备 SQLite 和应用管理的会话缓存；不会发送远端撤回或删除联系人/群关系。持久墓碑只保留消息/任务身份，不保存已删除正文；独立 outbox 只保留完成待发任务所需的内容，终态后回收。

- Authenticate users and secure transport; design eventual message E2EE with a standard, reviewed approach rather than inventing cryptography.
- Bound file sizes/resources, validate transfers, apply integrity checks and avoid overwriting unrelated destination files.
- Clearly distinguish privacy expectations of normal server-assisted traffic and LAN-only temporary traffic.

M1 使用 Argon2id 保存旧密码账号的密码摘要。服务端只保留设备凭据和会话令牌的摘要，绑定账号、平台、设备和当前 feed epoch。有效设备不再因产品闲置期或固定年度期限自动登出。旧会话已失效、已撤销或设备已退役时不可恢复。同平台重新登录会撤销前一个令牌。丢失设备请主动撤销。短期 Account 令牌、登录事务、临时传输授权和局域网私密会话仍各自限时。

Windows 通过用户范围 DPAPI 保存凭据，Linux 使用桌面 Secret Service，Android 使用 Android Keystore，iOS 使用 Keychain。WebView 只收到账号卡片字段。客户端恢复会话时先向原服务校验身份和设备，再打开本地资料。桌面端在同一用户的受保护存储中按服务源、账号 ID 保存多份登录凭据。选头像或确认已保存身份均须向对应服务验证。输入建议只读当前服务器的已存身份，不另存密码。切换账号保留原凭据。退出登录移除当前凭据并尝试撤销在线会话，忘记账号只移除该条本机快捷登录。退役会撤销该设备的会话和投递任务。

官网账号中心入口仅限当前官方服务会话的主窗口和桌面设置窗口。原生命令只在系统浏览器打开固定地址 `https://openurain.com/account`，不接收目标网址，不附带会话、令牌或账号标识。浏览器独立确认官网身份。Zibblu 不写官网资料，不将官网资料同步到聊天资料。自托管服务继续管理本服务的找回邮箱。

可接触已解锁电脑的人也可以使用未过期的快捷登录。共用设备上请退出登录，并在账号选择页忘记不再使用的身份。服务器地址、可选备注和公开图标存放在普通本机配置中，备注不应包含秘密。图标由服务器提供，客户端限制响应大小并解码为 PNG。请以真实域名判断服务身份。

电脑二维码只包含短期授权凭据，兑换凭据由电脑原生端保存。手机使用当前服务上的有效登录确认授权，电脑再确认账号。二维码两分钟后失效且只能兑换一次。手机退出或同平台被替换后，服务端会删除由该会话批准的待兑换二维码。

远程客户端要求 HTTPS 和正常证书验证。环回开发可用 HTTP。在线服务在有效期内可读 M1 载荷，普通聊天尚无端到端加密。SQLite、暂存和已核验本地附件使用操作系统账号的文件权限。

每次附件分块、预览和内容 ACK 检查当前会话、账号、成员、历史截止点和撤回状态。上传修改由所有者发起并复核发送权限。文件或目录归档上限 256 MiB。服务按账号预留最多 2 GiB 和 256 个传输，全服务上限 16 GiB 和 4,096 个传输。超过配置的期限后停止服务对应载荷；可选自动清理释放数据库空间与上传配额。新部署默认关闭自动清理；现行生产授权与变更审批见 [部署手册](ONLINE_DEPLOYMENT.md#载荷期限与后台回收)。

服务端视频封面和压缩预览使用原附件 UUID 与资源类型寻址，继承 `m1_visible_messages` 的账号受众、成员状态及加入截止点，并检查会话设备认证、撤回和有效期。范围流每个分块重新核验；已经传出的字节无法撤回，失权后停止后续读取。衍生物的字节数计入有效逻辑授权的账号配额与物理存储配额，随最后失效引用之后的物理资源根外键级联回收。转发授权使用目标附件 UUID 重新检查各自受众、期限和撤回，不以资源根 UUID 替代授权。原片及其 SHA-256 不因转码、失败或衍生物清理改变。视频处理仅在 Linux 在线服务中运行，以容器签名和 ffprobe 检测可支持视频流，使用格式和协议白名单、受限临时文件、单任务及子进程 CPU/内存/文件大小/超时限制。转码器不继承数据库环境变量；保持 FFmpeg 系统包安全更新。

转发批次绑定源、账号及至多九个固定目标，逐目标在消息 feed 锁内校验源的当前可见性、发送权限与目标发送权限；已提交目标的授权不随源撤回失效。自然过期重传要求与源消息保留的元数据指纹匹配并核验完整 SHA-256，专用暂存上传不得经普通发布接口发布。源撤回时清除指纹；迁移前无可信指纹的过期附件拒绝重传。转发不是跨会话共享本地缓存。

Windows 和 iOS 的普通聊天预览只访问当前认证资料。接收的会话目录附带本账号的历史截止点，缺少该字段时仍走原有在线预览。临时预览读写复核最近同步的成员状态、截止点、附件有效期、撤回和本机隐藏状态。离线期间其他设备的权限变化在下次成功同步时生效。

Windows 视频封面优先使用已核验的本机原片，缓存仍绑定附件、会话与本机账号。发送中的封面只从同账号、同会话的应用暂存文件生成。封面生成器只读取受限的视频容器和本地文件，限制输出与运行时间。

SQLite 落盘后才发送元数据 ACK。完整保存并校验长度和 SHA-256 后，设备才提交独立的文件内容 ACK。未授权请求统一按不可见处理，授权用户可收到过期回应。内容响应使用 `Cache-Control: private, no-store`。服务端清理只结束数据的在线可用性，WAL、数据库备份、快照和代理需执行各自的留存与访问控制。

Local attachment paths come from a native picker, an explicitly confirmed drop, or a confirmed Windows File Explorer paste. The native app holds the path list behind a single-use ticket and reads files under the current OS account when the user confirms. Pasted images supply bounded image bytes, without a path. Client-side previews of original attachments use the same authenticated chunk access as downloads. Image previews check SHA-256 and serve a content type derived from the validated bytes with `nosniff`. Image decoding is limited by input size, dimensions and decoded pixels. Animations are limited to 240 frames and 64 million canvas pixels in total. The app does not extract received archives.

Windows 附件仅对原生保存对话框确认的现有普通文件授权覆盖。发布前复核目标的文件标识、大小与最后写入时间，再以同目录已经校验 SHA-256 并同步的暂存文件执行一次替换。新路径维持禁止覆盖。权限不足、文件锁或空间不足等失败会保留原件，并提供重试入口。替换成功后才记录保存完成。

文件夹图标只定位应用生成的同名只读副本。该入口不启动文件，不采用上一次另存的目标，也不把受管原件路径交给前端。Windows 视频导出从已校验的本机原片读取。媒体探测、波形、缩略图和渲染共用本地容器白名单。系统对话框选择新路径，应用复核当前授权后写入独立文件，保留已有同名文件。

自动下载不自动打开附件。点击打开前校验消息所属窗口、会话可见性和当前账号。用独立临时目录生成副本，复核长度及 SHA-256，再设为只读。桌面端仅允许指定格式交给关联程序，Windows 为查看副本写入网络来源标记。另存目标须在应用数据目录之外。在支持命名流的 Windows 目标卷上，另存时先为临时文件写入 `Zone.Identifier`，写入失败则停止替换。移动端重复打开或分享同一条消息时可复用经再次核验的只读副本，交给外部应用前复核会话和账号仍有权限。外部查看器拿不到受管文件路径。清理仅针对仍由应用识别的未修改只读副本，外部应用锁定、改写或另行复制的文件以及异常退出后的临时文件可能保留。

Contact approval can only be performed by the recipient. Recall can only be performed by the original sender within five minutes according to server time. Recalled attachments are unavailable through the service, and the app keeps a notice in the timeline. Copies already saved by a recipient remain on that device.

A contact greeting is visible in the two accounts' request lists during its delivery window. Approval publishes a still-valid greeting once, using the request key in the transaction that establishes the contact relationship. When someone explicitly opens a LAN participant's profile or requests contact, the normal service receives the account ID and any greeting the user enters in that separate form.

Signed-in users can view account handles and avatars. A profile's cover and bio require the owner's account or an approved contact relationship. Contact remarks and details belong to the viewer's address book and are returned only to that viewer. After confirmation, the desktop decodes and normalizes supported profile images. The service accepts decoded, static PNG data within 2 MiB and 1024 × 1024 pixels for the authenticated account.

Profile snapshots and public profile images (avatars and covers) use the signed-in client’s per-server, per-account, per-device SQLite and `public/` cache directory under the OS user’s permissions or the iOS application sandbox. Cached entries expire after 24 hours; new versions are verified before switching active references, and failed updates preserve the prior authorized version while unreferenced old versions are reclaimed. Contact-only fields also require an approved relationship in the most recently synced directory. A directory update that revokes the relationship removes those entries immediately. While offline, another device’s changes become known at the next successful sync or when the cache expires. The Windows edit menu reads the clipboard on an explicit Paste action in the focused main window. The normal composer can paste a validated clipboard image or offer clipboard files for confirmation. iOS text edits use the system paste action and the Photos picker grants access only to the chosen asset.

服务端复核每个窗口实际提供的序号及当前权限。游标与页绑定到认证的设备。设备间的同步位置彼此独立，前台查看有本设备的精确落盘证明才推进单聊回执。双方开启时，发送者只能查询当前末条自发普通单聊的状态；偏好切换后的资格从提交水位重新计算。未读计数和预览在 SQLite 按可见历史计算。

Delete for me hides the message in the current SQLite profile, including search, quotes, file history and AI selection. An unfinished download remains manageable from its existing transfer record in Shared files. Other devices and other accounts retain their own views. Quotes reference a message in the same conversation and resolve against each viewer's authorized history. Normal drafts live in the signed-in renderer's memory. Windows private drafts survive a temporary suspension and clear when the session terminates.

Normal group join codes are renewable bearer invitations available to group members. The server stores a hash and expires each code after seven days. QR admission records a message sequence cutoff, enforced on synchronized messages, previews and file downloads. Existing group members retain the history they could already access.

## Minimal security acceptance at module completion

**01 Chat & Files**
- Authenticated normal message path works; interrupted file transfer resumes and integrity verifies; wrong/unauthorized file request is rejected.

**02 Private Chat**
- Two devices on a reachable LAN establish an authenticated session and exchange a message.
- Peer decline, no LAN, or disconnection never invokes internet fallback or normal-history persistence.
- End/restart shows no retained private transcript. Inspect limited relevant storage/log/network surfaces.

**03 AI**
- Selected message/file content reaches only the chosen provider for one request.
- Out-of-scope messages/files and private-session content do not reach cloud AI.
- AI cannot mutate files or chat history, including via instructions inside the selected content.

Run these **focused** checks after implementing the respective complete module; do not turn them into an unfocused test campaign. Record observed results and unresolved limitations in the PR.
