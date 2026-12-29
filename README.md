<div align="center">

<a href="https://zibblu.openurain.com/">
  <img src="assets/showcase/brand-banner.svg" alt="Zibblu — Chat freely. Share privately." width="100%">
</a>

<br>

<h1>Zibblu</h1>

<p><strong>A calmer place for conversations, resumable files, and private LAN sessions.</strong></p>

<p>
  <a href="https://github.com/openUrain/Zibblu/releases/tag/v0.1.18"><img src="https://img.shields.io/badge/Release-v0.1.18-076ede?style=flat-square" alt="Release v0.1.18"></a>
  <img src="https://img.shields.io/badge/Platform-Windows%20%C2%B7%20Linux%20%C2%B7%20Android%20%C2%B7%20iOS-241b3d?style=flat-square" alt="Windows, Linux, Android, and iOS">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-4e4663?style=flat-square" alt="License Apache-2.0"></a>
</p>

<p>
  <a href="#get-zibblu"><strong>Windows v0.1.18</strong></a>
  &nbsp;·&nbsp;
  <a href="https://zibblu.openurain.com/">Product Website</a>
  &nbsp;·&nbsp;
  <a href="docs/ONLINE_DEPLOYMENT.md#enterprise-self-hosting">Self-Hosting</a>
  &nbsp;·&nbsp;
  <a href="docs/SECURITY.md">Security Boundaries</a>
  &nbsp;·&nbsp;
  <a href="README.zh-CN.md">简体中文</a>
</p>

</div>

<br>

<p align="center">
  <a href="assets/showcase/preview-chat.png">
    <img src="assets/showcase/preview-chat.png" width="96%" alt="Zibblu chat with an unread group, a muted group and a PDF file card">
  </a>
  <br>
  <sub>Windows v0.1.16 · Sample conversations and files</sub>
</p>

<br>

## Built for everyday focus and clear boundaries

<p align="center">
  <img src="assets/showcase/capabilities-strip.svg" alt="Zibblu core capabilities: Everyday Chat, Reliable Files, Private LAN Mode, and Read-Only AI" width="100%">
</p>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <a href="assets/showcase/preview-compact.png">
        <img src="assets/showcase/preview-compact.png" alt="A compact Zibblu conversation with a PDF map" width="88%">
      </a>
      <br>
      <sub><strong>Compact chat</strong> · Open a downloaded document from its card. Choose Save As to keep a separate copy.</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <a href="assets/showcase/preview-private.png">
        <img src="assets/showcase/preview-private.png" alt="Preview of a private chat on a local network" width="88%">
      </a>
      <br>
      <sub><strong>Private LAN chat</strong> · A separate dark view for encrypted text after both people agree to connect.</sub>
    </td>
  </tr>
</table>

### Your chats, on your terms

- **Local-first history.** Ordinary messages received by a device are stored in its local SQLite profile, keeping saved conversations readable offline.
- **Resumable, verified file sharing.** Send files and folders, resume interrupted downloads, and verify completed transfers with SHA-256 integrity checks.
- **Private LAN chat.** Start a separate, consent-based, mutual-TLS encrypted text session directly between verified devices on an allowed local network—with no internet relay or silent fallback.
- **Read-only AI.** Sign in to Zibblu Online with an authorized openUrain Account. Windows Setup displays the full AI terms. Installation signifies agreement. Read the terms in **Settings → About**. In a chat, ask `@name` or open the standalone assistant. With the current terms accepted, either assistant can search authorized ordinary chats when you ask a question. Attach specific chats in the standalone assistant to limit the search, or use **+** to share selected messages or files. AI can read relevant ordinary messages, attachments, public contact details and group information by default when you ask. Revoke or restore each category under **Settings → AI assistants → AI data access** on each device. Self-hosted accounts can manage the local index here but cannot enable AI services. Private LAN chats always stay out. Supported web searches share the AI Gateway weekly allowance. Settings and the assistant’s model picker show the remaining percentage for the shared allowance and any separate Zibblu limit.

Reasoning is automatic. Select the magnifying glass to search the web for one question.

### Files and video editing on Windows

Select the folder icon in Files to locate a document on your computer. Right-click and choose **Save as** to keep an editable copy.

Open a video and choose the scissors. Right-click a clip and choose **Unlink** to edit the soundtrack separately. Select the audio clip to fade either end. Press **Ctrl+M** to export an MP4, or use **Export audio** for M4A, MP3 or WAV.

[![Video editor with linked picture and sound tracks](assets/showcase/preview-editor.png)](assets/showcase/preview-editor.png)

<br>

## Architecture & privacy boundaries

<p align="center">
  <img src="assets/showcase/architecture-flow.svg" alt="Zibblu transport and privacy boundaries comparing online server-routed chats, direct Private LAN, and scoped read-only AI" width="100%">
</p>

> [!IMPORTANT]
> **Privacy, accurately:** Ordinary chats travel through your selected online server (Zibblu Online or your self-hosted instance), which can access messages and attachments during delivery; **ordinary chats are not end-to-end encrypted**. Private LAN text uses a separate direct local-network channel with no internet fallback. Ending a private session clears app-managed in-memory text, but cannot remove screenshots or operating-system traces. See [docs/SECURITY.md](docs/SECURITY.md) for the complete threat model.

<br>

## Get Zibblu

| Platform | Target & Notes | Direct Download | Verification | Release Notes |
| --- | --- | --- | --- | --- |
| **Windows** | Windows 10 / 11 · x64 (unsigned) | [Zibblu_0.1.18_windows-x64_Setup.exe](https://github.com/openUrain/Zibblu/releases/download/v0.1.18/Zibblu_0.1.18_windows-x64_Setup.exe) | [SHA256SUMS.windows](https://github.com/openUrain/Zibblu/releases/download/v0.1.18/SHA256SUMS.windows) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.18) |
| **Linux** | Debian / Ubuntu · amd64 (`.deb`) | [Zibblu_0.1.16_linux-amd64.deb](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_linux-amd64.deb) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |
| **Android** | arm64-v8a (test-signed APK) | [Zibblu_0.1.16_android-arm64-v8a-debug.apk](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_android-arm64-v8a-debug.apk) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |
| **iOS** | iOS 16.4+ · arm64 (unsigned IPA) | [Zibblu_0.1.16_ios-arm64-unsigned.ipa](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/Zibblu_0.1.16_ios-arm64-unsigned.ipa) | [SHA256SUMS](https://github.com/openUrain/Zibblu/releases/download/v0.1.16/SHA256SUMS) | [GitHub Release](https://github.com/openUrain/Zibblu/releases/tag/v0.1.16) |

This table lists released builds. Windows 0.1.18 and the other platforms at 0.1.16 may differ from this source. Verify each download using the checksum in its row. In this source version, choose **openUrain Account** for Zibblu Online. Saved accounts show display names. Existing sessions and QR sign-in still work. Add a compatible self-hosted server with **+** to use its password sign-in.

On Zibblu Online, go to **Settings → Account & devices → Open account center** to edit your openUrain account profile on the website. Use **Your profile** to edit your Zibblu chat name, avatar and public ID separately.

- **Windows**: The setup executable is unsigned and installs Microsoft WebView2 on demand if missing.
- **Linux**: Install on Debian / Ubuntu amd64 with `sudo apt install ./Zibblu_0.1.16_linux-amd64.deb`.
- **Android**: The temporary test signature may prevent an in-place update. Back up important chats before uninstalling, as this removes local history.
- **iOS**: The `.ipa` is unsigned and must be signed with your own Apple Developer certificate or sideloading tool (such as AltStore, SideStore, or Sideloadly).

<p align="center">
  <a href="assets/showcase/preview-signin.png">
    <img src="assets/showcase/preview-signin.png" alt="Choose a server, enter a password or switch to a QR code" width="316">
  </a>
  <a href="assets/showcase/preview-accounts.png">
    <img src="assets/showcase/preview-accounts.png" alt="Saved accounts for the selected server and the Add account tile" width="316">
  </a>
  <br>
  <sub>Windows · Select a server, then sign in or choose a saved account</sub>
</p>

<p align="center">
  <a href="assets/showcase/preview-settings.png">
    <img src="assets/showcase/preview-settings.png" alt="General settings with language choices and close button previews" width="640">
  </a>
  <br>
  <sub>Windows · Settings opens in a separate window so you can keep chatting.</sub>
</p>

<br>

## Self-hosting

Deploy **Zibblu Online + PostgreSQL** with Docker Compose on infrastructure your organization manages. Clients signed in to your HTTPS server keep ordinary message and file delivery on that infrastructure without routing through the official Zibblu service.

- [**Enterprise Self-Hosting Guide**](docs/ONLINE_DEPLOYMENT.md#enterprise-self-hosting)
- [System Architecture](docs/ARCHITECTURE.md) · [Product Specification](docs/PRODUCT.md) · [Design System](docs/DESIGN_SYSTEM.md)

<br>

## Local development

The desktop client is built with **Tauri 2 · React · TypeScript**; the core library and online service are written in **Rust**, backed by **PostgreSQL** on the server and **SQLite** on clients.

```powershell
# From the repository root, with a local PostgreSQL database:
$env:DATABASE_URL = 'postgres://zibblu:<password>@127.0.0.1:5432/zibblu'
cargo run --locked -p zibblu-online
```

```powershell
# In a separate terminal:
cd apps/desktop
npm ci
npm run tauri dev
```

The Tauri client requires Rust 1.97.1 or newer, Node.js, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). For builds, local-network setup, and contribution rules, see the [deployment guide](docs/ONLINE_DEPLOYMENT.md), [roadmap](docs/ROADMAP.md), [workflows](.github/workflows), and [AGENTS.md](AGENTS.md).

**Debian 13 desktop client**

Install the Tauri prerequisites for Debian, a desktop Secret Service such as GNOME Keyring, `libsecret-tools`, `ffmpeg`, `gstreamer1.0-libav`, and `gstreamer1.0-plugins-good`. Build the `.deb` from the repository root.

```bash
cd apps/desktop
npm ci
npm run tauri -- build --bundles deb -- --locked
```

**Android debug APK**

Install JDK 21, Android SDK 36 and NDK r29. Set `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME`, then run these commands from the repository root.

```bash
rustup target add aarch64-linux-android
cd apps/desktop
npm ci
bash src-tauri/android/prepare.sh
npm run tauri -- android build --debug --apk --target aarch64 -- --locked
```

Use the phone's QR scanner to approve desktop sign-in. Both clients must use the same Zibblu server, upgraded through migration `0012_platform_sign_in.sql`.

The [client release workflow](.github/workflows/release.yml) builds a draft GitHub Release from a version tag on `main`. It packages the Windows x64 installer, Linux amd64 Debian package, Android arm64-v8a APK (signed with release keystore secrets when configured, or a temporary test key with `-debug.apk` suffix otherwise), and unsigned iOS arm64 IPA, then generates `SHA256SUMS`. See the [release setup](README.zh-CN.md#github-release-安装包) for the Android signing secrets.

---

<div align="center">
  <sub>Built by <a href="https://openurain.com/">openUrain</a> &nbsp;·&nbsp; <a href="https://zibblu.openurain.com/">zibblu.openurain.com</a> &nbsp;·&nbsp; <a href="docs/SECURITY.md">Security</a> &nbsp;·&nbsp; <a href="docs/DESIGN_SYSTEM.md">Design System</a></sub>
</div>
