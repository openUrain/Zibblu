# Zibblu 在线服务部署

Local-First 在线服务用 PostgreSQL 17 保存账号、设备、目录、投递元数据和临时载荷。Docker 应用容器监听 `0.0.0.0:7841`，宿主机只发布环回端口。公网 HTTPS 部署须经 Owner 单独批准。开放更多注册前先完成注册和登录限流。

## Enterprise Self-Hosting

企业可将 `zibblu-online` 和 PostgreSQL 17 部署在自己的服务器上。新建自托管服务时，选用与客户端兼容的 v2 服务版本和空 PostgreSQL 17 库，从所选版本的仓库根目录启动 Compose。按 `deploy/docker/.env.example` 的变量名配置独立数据库密码，并由部署方管理真实凭据。

```sh
docker compose --env-file /path/to/zibblu.env -f deploy/docker/compose.yaml up -d --build
curl --fail http://127.0.0.1:7841/healthz
```

在宿主机为环回服务配置 HTTPS 反向代理与受客户端信任的证书。使用预览版时，点击登录器服务器图标右侧的 **＋**，在「添加服务器」窗口输入 HTTPS 源地址（无路径）和可选备注。选中后核对域名，在同一企业服务器注册或登录。v0.1.15 使用登录页的 **Advanced**。公司普通聊天和附件经该服务器投递，官方 Zibblu 服务不参与这条路径。普通聊天使用 HTTPS 传输，无端到端加密，运营方可访问在线载荷。请按企业策略设置下方的投递期限、清理、备份和访问控制。

### 自建服务器图标（可选）

将可公开的 `icon.ico` 置于 `zibblu-online` 可执行文件旁，更新后重启应用服务。Docker 部署可把宿主机上的单个文件以只读方式挂载到 `/usr/local/bin/icon.ico`，确保容器用户 `65532` 可读。图标使用普通 ICO 文件，大小不超过 256 KiB，包含 1 至 32 张边长不超过 256 像素的正方形图层。避免链接文件。

HTTPS 反向代理需要将同源的 `GET /icon.ico` 转发至应用服务。该路径公开，不需要登录。可以通过 `curl -I http://127.0.0.1:7841/icon.ico` 在宿主机核对响应。成功时类型为 `image/vnd.microsoft.icon`。未配置或文件无效时返回 404，客户端仍可用默认图案登录。登录器在添加和成功登录时刷新本机图标。域名是区分服务器的依据，即使两台服务器使用了相同的图标也应核对。

## 恢复邮箱与密码重置

在在线服务的安全环境中同时配置 `ZIBBLU_GMAIL_APP_PASSWORD` 和 `ZIBBLU_RECOVERY_HMAC_KEY`。两项留空时，邮箱验证与找回密码入口会提示服务不可用。已绑定邮箱仍可在验证当前密码后解绑。

- `ZIBBLU_GMAIL_APP_PASSWORD` 使用 `openurain@gmail.com` 在 Google 账号中生成的应用专用密码。服务需要能够连接 `smtp.gmail.com:465`，使用该账号通过 TLS 认证后发信。凭据留在服务端，部署记录只列变量名。[Google 应用专用密码](https://support.google.com/accounts/answer/185833)
- `ZIBBLU_RECOVERY_HMAC_KEY` 使用 32 字节随机密钥的十六进制编码，可用 `openssl rand -hex 32` 生成。服务实例使用同一个密钥，使有效期内的验证码在重启后仍能核验。更换密钥会使旧验证码失效。
- 经 HTTPS 代理接入时，可将 `ZIBBLU_RECOVERY_PROXY_IP` 设为服务实际观察到的代理对端 IP。配置前应确保该入口只接受可信代理发来的流量，且代理覆盖 `X-Forwarded-For` 或将其观察到的访客 IP 追加为最右一项。直连请求按套接字对端 IP 限流。

发信验收使用测试账号完成绑定和密码重置，核对两封邮件的实际发件地址、验证码和有效期。服务重启中断尚未送出的邮件时，可在一分钟后重发。

## Issue #46 · Win11 隔离验收

在 Docker Desktop 的 Linux Engine 上执行。测试脚本使用专用 Compose 项目，发布两个独立的环回端口，自动回收仅用于生成的测试库。先确认所选项目名、端口和资料目录专用于本次测试。默认资源如下。

| 资源 | 验收环境默认值 |
| --- | --- |
| 项目、数据库 | `zibblu-issue46`、`zibblu_issue46` |
| 应用、数据库容器 | `zibblu-issue46-zibblu-online-1`、`zibblu-issue46-postgres-1` |
| PostgreSQL 卷 | `zibblu-issue46_zibblu_pgdata` |
| 环回地址 | API `http://127.0.0.1:17841`，PostgreSQL `127.0.0.1:17846` |
| Windows 资料 | 分别设置 `ZIBBLU_DATA_DIR` 到两个新建目录 |

```powershell
docker --context desktop-linux compose ls
.\deploy\docker\Start-LocalFirstTest.ps1
curl.exe --fail http://127.0.0.1:17841/healthz

# 另起一套短 TTL 测试，使用独立数据库和数据卷。
.\deploy\docker\Start-LocalFirstTest.ps1 -ProjectName zibblu-issue46-ttl -HttpPort 17842 -DbPort 17847 -ShortTtl
```

脚本使用 Windows 上的 `desktop-linux` 和固定环回端口。同一项目重复执行会复用该项目的数据库。短 TTL 参数为文字和审批前问候 6 秒、成品文件 15 秒、未发布上传 8 秒、设备闲置 60 秒、回收间隔 1 秒。要并行开启两套环境，请使用不同项目名、端口和 Windows 资料目录。

在 Visual Studio x64 开发者终端构建客户端。分别用两个 PowerShell 进程从同一份检出启动。下面第一段在 A 终端执行；在 B 终端将 `client-a` 改为 `client-b`。在登录页点击服务器图标右侧的 **＋** 添加测试 API，核对回环地址与端口后创建合成账号。

```powershell
npm --prefix apps/desktop ci
npm --prefix apps/desktop run build
cargo build --locked -p zibblu-desktop --features custom-protocol

$env:ZIBBLU_DATA_DIR = Join-Path (Get-Location) '.local/issue46/client-a'
.\target\debug\zibblu-desktop.exe
```

两客户端先建立联系人关系，再测试正常消息、接收方退出及恢复、已登录发送方断网入队、关闭和重新打开设备、撤回、搜索、附件保存和暂停续传。验证历史和已保存文件的本机可用性。接收端展示文件卡片后检查元数据 ACK，实际保存并校验 SHA-256 后检查内容 ACK。短 TTL 测试让一个设备在到期前接收并保存，另一个设备在到期后同步，检查过期占位、`410` 和已保存文件仍可打开。用 Docker `exec` 从对应容器核对正文、上传和分块的在线回收。

在常规验收栈的 PostgreSQL 中另建空库，可运行同 CI 一致的 Rust 集成测试。以下使用脚本的默认合成凭据。Rust 测试将启动独立的环回 Axum 实例，并控制个别测试记录的期限及回收故障。

```powershell
docker --context desktop-linux exec zibblu-issue46-postgres-1 createdb -U zibblu zibblu_issue46_ci
$env:ZIBBLU_TEST_DATABASE_URL = 'postgres://zibblu:zibblu_issue46_fixture_only@127.0.0.1:17846/zibblu_issue46_ci'
cargo test --locked -p zibblu-online --test m1 -- --nocapture
```

设备退役或失活后，重新输入密码可登记并核对原本机记录，界面会提示旧投递可能已过期。如果设备游标与服务端不匹配，保留原资料目录，从新的 `ZIBBLU_DATA_DIR` 登录。新资料只接续仍有效的未完成投递，旧资料存在其原路径。验收结束可停止这两个指定容器以保留证据。删除旧资料、测试库或卷之前，先列清对应资源并获取 Owner 确认。

```powershell
docker --context desktop-linux stop zibblu-issue46-zibblu-online-1 zibblu-issue46-postgres-1
```

## 视频处理运行时

在线服务 Linux Docker 镜像包含 FFmpeg、ffprobe 和 prlimit（util-linux），Compose 使用 320 MiB 的 /tmp tmpfs，任务结束后清理临时目录，容器停止或重建后 tmpfs 消失；不写入数据库持久卷以外的媒体目录。原生 Linux 开发环境需安装同等工具，异常终止后仅清理该测试进程遗留的 tempfile 目录；非 Linux 原生服务仍可发布及下载原片，但不生成衍生物。

视频任务最多同时处理一个源附件；输入不超过现有 256 MiB，探测上限为 32 个流、8 MiB 探测量和 5 秒分析，最大 3840×2160 等效像素（任一边最多 4096）、10 分钟时长。子进程地址空间 2 GiB、CPU 时间 90 秒、单次分配上限 128 MiB；暂存 30 秒、探测 10 秒、封面 20 秒、预览 120 秒。封面 JPEG 最多 640×640 和 512 KiB；预览 H.264/AAC MP4、最大 1280×720、30 fps、yuv420p、CRF 25、fast、96 kbps 音频、faststart，最多 32 MiB。任何一个资源可独立失败；若压缩版本不比原片小，不存储该预览。磁盘临时文件和数据库存储限制相互独立。

生产保留和回收的批准范围见 [载荷期限与后台回收](#载荷期限与后台回收)。迁移 `0009_video_resources` 仅新增两个表及索引，不重置现有 Local-First v2 数据。已有客户端可继续使用原片接口。回退到不认识迁移 0009 的旧二进制前，先停止在线应用、备份当前数据库，并在隔离副本验证 SQLx 迁移校验。确需原地回退时，在 Owner 明确批准后于同一事务执行 `DROP TABLE video_resource_chunks; DROP TABLE video_resources; DELETE FROM _sqlx_migrations WHERE version = 9;`，仅丢弃可再生成的衍生物；保留原附件、消息、其他迁移及卷。不要将旧备份恢复到当前库覆盖新消息。

Linux 隔离集成验收（独立 PostgreSQL，禁止使用生产连接串）：

```bash
cargo test --locked -p zibblu-online --lib media::tests
cargo test --locked -p zibblu-online --test m1 video_derivatives_and_retention -- --nocapture
docker build -f deploy/docker/Dockerfile -t zibblu-online-media-test .
docker run --rm --entrypoint /usr/bin/ffmpeg zibblu-online-media-test -version
```

Windows/iOS 播放复验：在隔离服务上传视频，使用有效测试 Bearer token 获取 `/v2/files/{id}/media`，等待 preview 为 ready；在对应平台的测试播放器以认证请求读取 MP4 并拖动至中间和尾部，核对 206、音视频及画面，随后撤回并确认新范围请求被拒绝。原片另走原附件分块接口并核对 SHA-256。勿将 token 放入公开 URL 或日志。

## 升级与回滚

- 热修复先更新 Gateway 的目录、SSE、工具状态和文档入口，再更新 Online 与迁移 `0019_public_handles`，最后更新客户端。该迁移新增可空时间戳并更新开户函数，保留已有 ID 和 UUID。回退前在隔离副本验证 SQLx 迁移清单。旧版如拒绝新迁移，使用保留 0019 的兼容构建，勿删除迁移记录或还原已释放的 ID。先停用依赖新接口的客户端流量，保留授权撤销、设备及历史数据。


- 旧版迁往 Local-First v2 时使用独立 PostgreSQL 库和客户端资料。SQLx `0007_local_first` 遇到含旧账号的库会拒绝。保留旧服务、卷与库用于回滚。
- 生产升级前确认项目、镜像、库、卷、路由和迁移清单，在隔离副本验证备份与恢复。经 Owner 批准后在维护窗口切换应用，同一在线库始终只有一个服务写入。
- 回滚时按已验证方案停止新应用，恢复旧服务与对应的库，保留各版本的写入。禁止用旧快照覆盖活动库里的新事务。清理、删卷、重置及退役回滚资产分别审批。

## 载荷期限与后台回收

[Issue #49](https://github.com/openUrain/Zibblu/issues/49) 批准 Win11 公网 Local-First v2 使用文字 72 小时、成品文件 7 天（`604800` 秒）、未发布上传 24 小时、设备闲置 30 天、每账号 5 台、常规备份 7 天和后台回收间隔 15 分钟（`900` 秒）。Owner 的完成记录涵盖该次上线和首轮调度。新生产目标和配置变更须另行获准。常规备份期限仅适用于已识别的常规备份，WAL、快照与回滚资产各有留存范围。

下表列出新部署的程序默认值。启用清理前检查备份、WAL 与恢复时点，在隔离环境验证过期、撤回、附件摘要和幂等键。

| 环境变量 | 默认值与作用 |
| --- | --- |
| `ZIBBLU_TEXT_TTL_SECONDS` | `259200`。新发布文字、显式共享 AI 文字以及尚未批准的问候的在线窗口 |
| `ZIBBLU_FILE_TTL_SECONDS` | 空。部署批准后指定成品文件的下载秒数 |
| `ZIBBLU_UPLOAD_TTL_SECONDS` | 空。部署批准后指定未发布上传的保留秒数 |
| `ZIBBLU_DEVICE_IDLE_SECONDS`、`ZIBBLU_DEVICE_LIMIT` | 空。经批准可指定设备闲置秒数和每账号活跃上限 |
| `ZIBBLU_CLEANUP_INTERVAL_SECONDS` | 空。默认无后台回收。经批准可指定正数间隔 |
| `ZIBBLU_HTTP_PORT` | `7841`。宿主机环回 HTTP 端口 |

`GET /healthz` 在应用与数据库可用时返回 `200`，查询异常或超时返回 `503`。应用收到 `SIGTERM` 停止接受新连接，Compose 提供 60 秒等待进行中的请求。

排查公网断连时，在同一时间比对环回和公网 `/healthz`，再核对容器健康和 Tunnel 就绪。环回 `200` 且公网 `530 / 1033` 时，检查 Cloudflare Tunnel 的连接器状态、就绪指标和同时间段日志。[Cloudflare Tunnel 故障排查](https://developers.cloudflare.com/tunnel/troubleshooting/)

## 旧版同库搬迁记录

[PR #32](https://github.com/openUrain/Zibblu/pull/32) 的 [原始搬迁步骤和审计记录](https://github.com/openUrain/Zibblu/blob/63ed0325058513f7c951cd7266e41741998a945a/docs/ONLINE_DEPLOYMENT.md#旧版同库搬迁记录) 适用于 v2 以前的 Windows 部署。现行运维按上面的升级与回滚要求执行。
