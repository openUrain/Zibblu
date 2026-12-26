<div align="center">

<a href="https://zibblu.openurain.com/">
  <img src="assets/showcase/brand-banner.svg" alt="Zibblu — Chat freely. Share privately." width="100%">
</a>

<br>

<h1>Zibblu</h1>

<p><strong>让日常聊天、断点续传文件与局域网私密交流，都回归从容与清晰。</strong></p>

<p>
  <a href="https://github.com/openUrain/Zibblu/releases/tag/v0.1.18"><img src="https://img.shields.io/badge/Release-v0.1.18-076ede?style=flat-square" alt="版本 v0.1.18"></a>
  <img src="https://img.shields.io/badge/Platform-Windows%20%C2%B7%20Linux%20%C2%B7%20Android%20%C2%B7%20iOS-241b3d?style=flat-square" alt="Windows、Linux、Android 与 iOS">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-4e4663?style=flat-square" alt="Apache-2.0 许可证"></a>
</p>

<p>
  <a href="#下载安装包"><strong>Windows v0.1.18</strong></a>
  &nbsp;·&nbsp;
  <a href="https://zibblu.openurain.com/">产品官网</a>
  &nbsp;·&nbsp;
  <a href="docs/ONLINE_DEPLOYMENT.md#enterprise-self-hosting">自建服务器</a>
  &nbsp;·&nbsp;
  <a href="docs/SECURITY.md">安全边界</a>
  &nbsp;·&nbsp;
  <a href="README.md">English</a>
</p>

</div>

<br>

<p align="center">
  <a href="assets/showcase/preview-chat.png">
    <img src="assets/showcase/preview-chat.png" width="96%" alt="Zibblu 会话列表里的普通未读数和免打扰红点，聊天中显示 PDF 文件卡片">
  </a>
  <br>
  <sub>Windows v0.1.16 · 聊天和文件均为示例</sub>
</p>

<br>

## 为专注交流与清晰边界而设计

<p align="center">
  <img src="assets/showcase/capabilities-strip-zh.svg" alt="Zibblu 核心能力：日常聊天、可靠文件分享、局域网私密空间、只读 AI 助手" width="100%">
</p>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <a href="assets/showcase/preview-compact.png">
        <img src="assets/showcase/preview-compact.png" alt="窄窗口下包含 PDF 地图的聊天记录" width="88%">
      </a>
      <br>
      <sub><strong>紧凑聊天</strong> · 点击文件卡片打开已下载的文档，通过「另存为」保留独立副本。</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <a href="assets/showcase/preview-private.png">
        <img src="assets/showcase/preview-private.png" alt="局域网私密聊天的深色会话界面预览" width="88%">
      </a>
      <br>
      <sub><strong>局域网私密聊天</strong> · 双方同意并建立加密直连后，在独立的深色界面里发送文字。</sub>
    </td>
  </tr>
</table>

### 熟悉、轻盈、边界透明

- **Local-First 本地历史**：接收过的普通消息保存在设备本机 SQLite 资料中，离线时依然可以翻阅已有记录。
- **可靠文件分享**：支持文件与文件夹传输、中断恢复以及下载完成后的 SHA-256 完整性校验。
- **局域网私密聊天**：在允许的局域网内，经双方明确同意并与已验证设备建立加密文字直连；不经公网服务器中转，也不做隐式互联网回退。
- **只读 AI 助手**　在官方服务使用已获平台授权的 openUrain 账号登录。使用 Zibblu 即同意 AI 条款，首次使用和「关于」可查阅。新版说明展示后继续使用，普通聊天中的 `@名称` 和独立助手均可在你主动提问时按需检索已授权的普通会话。仍可点名会话、在独立助手中关联会话限制检索范围，或点加号选取消息和文件。默认授权范围包括普通聊天文字、附件、联系人公开资料和群资料。在各设备的「设置 → AI 助理 → AI 数据权限」可逐项撤销或恢复。自托管账号可在此管理本机检索索引，无法启用模型服务。局域网私密聊天始终排除。支持的联网搜索与对话共用 AI Gateway 周额度。

<p align="center">
  <a href="assets/showcase/preview-assistant-slider-zh.png"><img src="assets/showcase/preview-assistant-slider-zh.png" width="420" alt="Zibblu 助手的思考强度滑块、放大镜和网页来源"></a>
  <br>
  <sub>点击仪表调节思考强度。点亮放大镜，仅用本次问题搜索网页。</sub>
</p>

### Windows 文件与视频剪辑

在文件中心点文件夹图标就能找到文件。要保留可编辑的副本，右键选择「另存为」。

打开视频，点剪刀进入剪辑。右键素材选择「取消链接」，就能单独剪声音。选中音频片段，拖动两端圆点调整淡入淡出。按 **Ctrl+M** 导出 MP4，或通过「导出音轨」保存 M4A、MP3 或 WAV。

[![视频剪辑器中的画面和声音轨道](assets/showcase/preview-editor-zh.png)](assets/showcase/preview-editor-zh.png)

<br>

## 传输架构与隐私边界

<p align="center">
  <img src="assets/showcase/architecture-flow.svg" alt="Zibblu 三通道传输与安全边界示意图：在线中转普通聊天、局域网加密直连、按次授权只读 AI" width="100%">
</p>

> [!IMPORTANT]
> **如实说明隐私边界**：普通聊天经由所选在线服务器（Zibblu Online 或企业自建服务）投递，服务器在在线投递期间可以访问消息及附件，**普通聊天并非端到端加密**。局域网私密聊天使用独立的设备直连通道，无互联网回退；结束私密会话会清理应用可控的内存正文，但无法消除截图或操作系统层面的痕迹。完整威胁模型请阅读 [docs/SECURITY.md](docs/SECURITY.md)。

<br>

## 下载安装包

| 适用平台 | 架构与说明 | 安装包直链 | 校验文件 | 发布说明 |
| --- | --- | --- | --- | --- |
| **Windows** | Windows 10 / 11 · x64（未签名） | [Zibblu_0.1.18_windows-x64_Setup.exe](https://github.com/openUrain/Zibblu/releases/download/v0.1.18/Zibblu_0.1.18_windows-x64_Setup.exe) | [SHA256SUMS.windows](https://github.com/openUrain/Zibblu/releases/download/v0.1.18/SHA256SUMS.windows) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.18) |
| **Linux** | Debian / Ubuntu · amd64（`.deb`） | [Zibblu_0.1.16_linux-amd64.deb](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_linux-amd64.deb) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |
| **Android** | arm64-v8a（测试签名 APK） | [Zibblu_0.1.16_android-arm64-v8a-debug.apk](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_android-arm64-v8a-debug.apk) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |
| **iOS** | iOS 16.4+ · arm64（未签名 IPA） | [Zibblu_0.1.16_ios-arm64-unsigned.ipa](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_ios-arm64-unsigned.ipa) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |

此表只列已经发布的安装包。Windows 0.1.18 和其他平台 0.1.16 的功能可能与当前源码不同。请按对应行校验下载。当前源码中，官方服务显示 **openUrain 账号** 登录入口，已保存账号显示昵称。现有会话和扫码登录保留。通过服务器栏的 **＋** 添加自建服务器后可使用其密码登录。

- **Windows**：安装程序尚未代码签名；如设备缺少 Microsoft WebView2，安装程序会按需引导安装。
- **Linux**：在 Debian / Ubuntu amd64 上执行 `sudo apt install ./Zibblu_0.1.16_linux-amd64.deb` 安装。
- **Android**：安装包使用临时测试签名，可能无法覆盖安装。卸载会删除本机聊天记录，请先备份重要内容。
- **iOS**：当前提供未签名 `.ipa`，需使用个人开发者证书或自签工具（如 AltStore / SideStore / Sideloadly）签名后安装。

<p align="center">
  <a href="assets/showcase/preview-signin-zh.png">
    <img src="assets/showcase/preview-signin-zh.png" alt="选择服务、输入密码或切换扫码" width="316">
  </a>
  <a href="assets/showcase/preview-accounts-zh.png">
    <img src="assets/showcase/preview-accounts-zh.png" alt="所选服务器的账号头像和添加账号入口" width="316">
  </a>
  <br>
  <sub>Windows · 选择服务器后输入密码、扫码或点击已保存的头像</sub>
</p>

<p align="center">
  <a href="assets/showcase/preview-settings-zh.png">
    <img src="assets/showcase/preview-settings-zh.png" alt="通用设置中的并排语言选项和两种关窗动作预览" width="640">
  </a>
  <br>
  <sub>Windows · 设置可在独立窗口中打开，聊天仍可收发消息。</sub>
</p>

<br>

## 自建服务器

使用 Docker Compose 在自有基础设施部署 **Zibblu Online + PostgreSQL**，让团队成员连接你托管的 HTTPS 服务完成日常消息与文件投递，不经由官方 Zibblu 服务器中转。

- [**企业自建部署指南**](docs/ONLINE_DEPLOYMENT.md#enterprise-self-hosting)
- [技术架构](docs/ARCHITECTURE.md) · [产品规格](docs/PRODUCT.md) · [设计规范](docs/DESIGN_SYSTEM.md)

<br>

## 本地开发

桌面客户端基于 **Tauri 2 · React · TypeScript**，核心逻辑与在线服务使用 **Rust**；服务端使用 **PostgreSQL**，客户端本地使用 **SQLite**。

```powershell
# 仓库根目录，先准备本地 PostgreSQL 数据库：
$env:DATABASE_URL = 'postgres://zibblu:<password>@127.0.0.1:5432/zibblu'
cargo run --locked -p zibblu-online
```

```powershell
# 另开终端：
cd apps/desktop
npm ci
npm run tauri dev
```

需要安装 Rust、Node.js 及 [Tauri 开发环境](https://v2.tauri.app/start/prerequisites/)。构建步骤、局域网配置与协作约定请参阅 [部署文档](docs/ONLINE_DEPLOYMENT.md)、[开发路线图](docs/ROADMAP.md)、[工作流](.github/workflows) 与 [AGENTS.md](AGENTS.md)。

**Debian 13 桌面客户端**

安装 Tauri 的 Debian 开发依赖，并准备桌面 Secret Service（例如 GNOME Keyring）、`libsecret-tools`、`ffmpeg`、`gstreamer1.0-libav` 和 `gstreamer1.0-plugins-good`。从仓库根目录构建 `.deb`：

```bash
cd apps/desktop
npm ci
npm run tauri -- build --bundles deb -- --locked
```

**Android 调试包**

准备 JDK 21、Android SDK 36 和 NDK r29，设置 `JAVA_HOME`、`ANDROID_HOME` 和 `NDK_HOME`。从仓库根目录运行：

```bash
rustup target add aarch64-linux-android
cd apps/desktop
npm ci
bash src-tauri/android/prepare.sh
npm run tauri -- android build --debug --apk --target aarch64 -- --locked
```

手机通过「扫一扫」确认电脑的登录二维码。电脑和手机需连接同一 Zibblu 服务，服务端需应用 `0012_platform_sign_in.sql`。

### GitHub Release 安装包

在 `main` 上为已合并的版本提交创建 `v主版本.次版本.修订号` 标签。在 GitHub Actions 运行「客户端 Release 安装包」并输入该标签。工作流会生成待发布的 Release 草稿及 `SHA256SUMS` 文件。

| 平台 | 文件名 |
| --- | --- |
| Windows x64 | `Zibblu_<版本>_windows-x64_Setup.exe` |
| Linux amd64 | `Zibblu_<版本>_linux-amd64.deb` |
| Android arm64-v8a | `Zibblu_<版本>_android-arm64-v8a.apk`（未配置签名 Secrets 时为 `-debug.apk`） |
| iOS arm64 | `Zibblu_<版本>_ios-arm64-unsigned.ipa` |

Android 安装包优先使用仓库的 `ANDROID_RELEASE_KEYSTORE_BASE64`、`ANDROID_RELEASE_KEY_ALIAS`、`ANDROID_RELEASE_STORE_PASSWORD` 和 `ANDROID_RELEASE_KEY_PASSWORD` Actions Secrets 正式签名；未配置时自动回退为临时测试密钥并输出 `-debug.apk`。后续版本使用同一正式签名证书，用户才能覆盖升级。

---

<div align="center">
  <sub>由 <a href="https://openurain.com/">openUrain</a> 打造 &nbsp;·&nbsp; <a href="https://zibblu.openurain.com/">zibblu.openurain.com</a> &nbsp;·&nbsp; <a href="docs/SECURITY.md">安全说明</a> &nbsp;·&nbsp; <a href="docs/DESIGN_SYSTEM.md">设计规范</a></sub>
</div>
