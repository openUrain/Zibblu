# Product specification

**Product:** Zibblu — *Chat freely. Share privately.*  
See [README downloads](../README.md#get-zibblu) and [GitHub Releases](https://github.com/openUrain/Zibblu/releases) for Windows, Linux, Android and iOS packages. The Android debug APK and unsigned iOS IPA are test builds. Check the relevant release notes for device acceptance and distribution status.

**Goal:** Give organizations a choice of server for everyday chats and file sharing. Give participants a separate, consent-based mode for private text on a reachable LAN.

## Enterprise Self-Hosting

Organizations can [deploy the v2 online service and PostgreSQL on their own infrastructure](ONLINE_DEPLOYMENT.md#enterprise-self-hosting). At sign-in, use **+** beside the server icons to add that service’s HTTPS origin and an optional label. Ordinary messages and attachments between accounts on the same self-hosted service go through that service, without routing through the official Zibblu server.

The selected server handles accounts, contacts, groups, devices and delivery. It can read ordinary chat payloads during online availability because ordinary chats have no end-to-end encryption. Long-term received history is stored in the client’s per-server, per-account SQLite profile. Private LAN text uses its own direct connection. An explicitly authorized remote AI request sends the reviewed context to the selected provider. [Security boundaries](SECURITY.md)

## Interface

The [current cross-platform design system](DESIGN_SYSTEM.md) preserves Zibblu-specific behavior and branding; **Impeccable** supplies the UI design and review workflow. [Issue #54](https://github.com/openUrain/Zibblu/issues/54) is historical evidence; [Issue #59](https://github.com/openUrain/Zibblu/issues/59) tracks subsequent Windows refinements.

- Windows, iPhone and iPad each follow WeChat on that platform for navigation, chat, profile and settings. Zibblu pairs its original imagery with the openUrain blue and white palette.
- Desktop has three panes for navigation, conversation list and content. **Chats · Contacts · Files** are direct entries. The signed-in user's avatar opens their profile. The gear opens one movable Settings window with categories on the left and the current page on the right. General opens first. Chat stays active. The bottom-left menu separates About, Switch account and Sign out. iPhone uses **Chats · Contacts · Files · Me**. iPad uses list and detail panes when the window fits and pushes detail onto the navigation stack in narrow windows.
- Desktop shows a selected contact beside the searchable contact list. Use **Add contact** to look up an account on the server. Opening a chat from the list focuses the composer. Enter sends and Shift+Enter inserts a new line. On Windows, the composer starts at one line, grows up to six lines, and scrolls internally for longer drafts.
- **Settings → General → App language** chooses Simplified Chinese or English, including the terms in **Settings → About**. Windows Setup displays the complete terms before installation and records agreement at the end of an interactive install. Both translations of the same version share one local record.
- The group heading shows the current member count. Group avatars combine up to four current members in first-join order, with the creator first and the original invitees in selection order. Three-person groups show one avatar above two. Older groups use the earliest available membership records. Actions open by right-click on desktop and long press on touch. Only the active input area and related scroll region adjust to the keyboard.
- Files lists ordinary attachments that require a download. Chat previews and conversation media history contain pictures and videos. Transfer progress, save and retry stay with the chat attachment. In an ordinary chat, use **Add files** for pictures, videos, documents and other files. You can also drag or paste supported files. Files without a preview still use the normal transfer controls.
- On Windows, the signed-in user's avatar opens a compact profile card beside the navigation rail. The card keeps the current conversation or contact visible behind it. Editors and the personal QR code return to the layer that opened them. iPhone and iPad use their profile navigation. Select and crop a photo before confirming. Edit your display name and public ID in your profile. A new openUrain account receives `open_` followed by nine digits. After a change, the old ID becomes available to others immediately. You can change the ID again after seven days. Share your new ID or a fresh QR code. Your account, chats and files stay together. For self-hosted password sign-in use your current ID. Profile, image and contact data render from the signed-in account's cache first and update in the background.
- Ordinary chats use a light blue-gray canvas. Outgoing messages are blue with near-white Markdown panels. Incoming messages are white with light gray panels. M2 private chat keeps a separate dark theme and explicit LAN-only indicators. Windows AI is available from an ordinary chat by `@name` or through the built-in assistant. Both flows disclose their request scope.
- Preserve the existing semantic tokens, platform-native fonts, Zibblu’s original icons, small corner radii and approved floating-label inputs. Use Impeccable and its task-specific playbooks as specified by [DESIGN_SYSTEM](DESIGN_SYSTEM.md); follow required references, existing-token-first sizing and evidence-based visual discipline rather than copying an obsolete universal visual recipe.
- The first visible message has a local time label. A new label appears when consecutive messages cross a local date boundary or are more than 10 minutes apart. Chat timelines, the chat list and Files use the app language for dates and weekdays. Two days ago appears as a short date in English and 前天 in Chinese. Dates outside the current year include the year in English. Today uses `HH:mm`.


## 01 — Chat & Files (normal mode)

在「我的资料」可以改昵称和公开 ID。新接入的 openUrain 账号默认分配 `open_` 加九位随机数字的 ID，现有账号保持原值。修改成功后，旧 ID 立即开放给其他人使用，七天后才能再次修改。联系人、会话、文件、消息作者及绑定跟随内部账号，不能靠取得旧 ID 继承。通过旧版二维码添加前请核对对方身份。

普通聊天以当前 Windows 设备的本地历史为准。已登录时断网可以查阅本机历史，普通文本和已暂存的附件会排队。重连后使用原发送键继续。新设备只接收有效的账号积压及之后的投递。离线文字默认可投递 72 小时，错过期限时显示过期占位。文件下载期限由部署配置决定，保存并验证的本机文件可继续打开和另存。普通附件可直接转发至最多九个会话，各目标从首次发送成功起获得独立下载期限。自然过期且本机保有完整校验原片时可重新上传转发；已撤回或无权限的源不可通过此方式转发。[D-018](DECISIONS.md#d-018--m1-local-first-与临时文件投递)

桌面端自动接收新到的普通文件，保存在应用数据目录，首次同步不批量下载旧文件。点击已下载的文件卡片可查看常用文档的只读副本。文件中心的文件夹图标始终定位到同名临时只读副本，即使另存过文件也一样。要保留可编辑的文件，请用「另存为」选择应用数据目录之外的位置。手机端点一次下载，完成后再点打开。两端都不会在收到文件时自动打开它。

普通会话开启免打扰后，未读消息只在头像右上角标一个小红点，不触发系统通知、托盘和聊天入口提醒。文件入口只用于查找文件。

On Windows, the standalone client defaults to **Zibblu Online** on a fresh profile. Sign in or create an account directly. Use **+** beside the server icons to add another server. The middle icon identifies the current server. Choose a neighboring icon to switch. Changing servers clears the form. Local-First clients require a v2 service and use a profile separate from pre-v2 clients. The client uses local SQLite. PostgreSQL runs with the server.

On the official server, Windows offers openUrain Account first. Existing password accounts have a separate sign-in option. Use Account for password recovery. Self-hosted servers retain their own sign-in flow. The account picker always verifies a saved identity against its original server. A network failure allows retry. A revoked session requires a new sign-in.

On Zibblu Online, **Settings → Account & devices → Open account center** opens the openUrain website in the system browser. Only the website can edit the openUrain account profile. The Zibblu chat name, avatar and public ID remain independently editable in **Your profile**. Self-hosted servers keep their existing recovery email settings.

**Switch account** keeps quick sign-in on this computer. **Sign out** removes the current credential and requests revocation. **Forget account** removes one local sign-in without clearing chat history. Settings lists the account’s active devices and can retire another installation.

In **Settings → Account and devices → Recovery email**, enter your current password and verify the code sent to the address. The current password is also required to change or remove that address. If you forget your password, select **Forgot password?** on the sign-in page for your account’s server and enter your username or verified email. After verifying the code, set a new password and sign in again on your devices.

iPhone and iPad use the same sign-in and sync flows. Choose a file from the system document picker and profile images from the system photo picker. Downloads stay in the app sandbox until you choose **Share** to export a verified file. To share a directory, zip it and choose the archive in Files.

Registration asks for the new password twice. On Windows, the main window starts centered in the work area of its initial display. The first close asks whether to exit or hide to the system tray. Settings lets you change this local preference. Minimize still uses the taskbar. The tray can show the same window or exit the app. Launching again with the same data directory restores its window. Separate directories can run independent clients.

On Windows, a left click on the tray icon restores and activates the main window. The tray icon marks unread ordinary conversations, including muted conversations. Storage settings show capacity by volume and keep cache cleanup limited to eligible Zibblu files.

**User flow:** sign in → find a username → send a contact request → wait for approval → send messages or start a group → share files and find them in Files.

Initial functional scope:
- Direct and basic group chat, local message history and offline delivery through the online service.
- Normal chat text supports up to 64 KiB of UTF-8 per message with a compatible online service. The composer keeps over-limit text available for editing and shows the limit.
- Usernames keep their registered capitalization. Sign-in and contact lookup are case-insensitive.
- Contact requests can include a greeting that becomes a normal message upon approval. Profiles show a handle and avatar to signed-in accounts, with the cover and bio available to approved contacts. Private address-book remarks take precedence across the app.
- The chat list shows unread counts. With receipts enabled by both accounts, the latest outgoing message in an open direct chat shows one check after a recipient device saves it, then two checks after the recipient views it in the foreground. Changing either preference clears eligibility for messages sent before that change. Group chats and earlier messages have no checkmarks. A message can be copied, quoted or deleted on this device. Chat details offer clearing history locally without removing the contact or leaving the group; deleting a conversation locally stays in the chat list's context menu. Already queued sends continue; an independent download survives single-message deletion, while deleting the conversation stops unfinished downloads. New messages or opening the contact can restore the chat without restoring deleted history. Drafts are kept per conversation in memory for the current sign-in.
- The sender can recall an ordinary message or shared attachment within five minutes. Participants receive a recall notice in the timeline.
- Sending files/folders with persistent transfer progress, pause/resume and SHA-256 verification. Folders are shared as ZIP downloads. An expired online copy shows a resend prompt when the device has no verified copy.
- On Windows, the composer’s **+** menu opens the file and folder pickers. Copy up to eight files or folders in File Explorer and paste into the composer, then confirm the filenames and destination chat before sharing. Use Ctrl+V or the composer's **Paste** action to add a clipboard image. The separate image viewer sizes its window to the selected image within the display's work area and fits the image proportionally. Scroll at a point to zoom, drag an enlarged image to pan, and double-click to switch between fit and original size. Videos open in the chat media viewer. If a format cannot be previewed or decoded, save the original attachment. The online service may provide a separate frame cover and a smaller streaming MP4 preview for supported videos. Neither replaces the original downloadable attachment; preview availability depends on processing, authorization and the original's online retention window.
- On Windows, the conversation drawer opens below the chat header and overlays only the right side of the conversation. It opens the peer's profile in a direct chat or shows the synced members and invite QR code in a group. **Search chat** contains text search and the photos and videos gallery. **Shared files** lists attachments in the current conversation. The drawer stays open while viewing its secondary screens, retaining the selected conversation and draft. The sidebar Files view searches ordinary attachments across chats, with newest first as the default. File transfer progress and recovery actions appear beside the corresponding file. Open a supported document with its Windows default app. The folder icon reveals a temporary, read-only copy under its original filename. Right-click for **Save as**. Manage unfinished media downloads in the conversation's gallery.
- Standard online routing is **separate** from private mode; ordinary messages can involve the server.

### Video editing on Windows

Open the original from a conversation and choose the scissors. Small viewers expand for editing and return to their previous bounds when you leave the editor. Move the playhead, press **I** and **O** to set boundaries or edit the timecodes. Press **Space** to preview, **Ctrl+K** to split, and **Ctrl+Z** to undo.

Opening the same item again brings the viewer forward without resetting the playhead. If you have unsent edits, **Keep editing** is the default when you open another item. While exporting, the viewer keeps your current job in view.

V1 and A1 move together until you right-click a clip and choose **Unlink**. Linked deletions close the gap. Independent cuts leave silence or black frames where a track is empty. Select an A1 clip and drag its corner handles to fade the sound. **Ctrl+M** saves the current edit as MP4. **Export audio** saves the edited A1 track as M4A, MP3 or WAV. Select **Done** to preview, export or send the result. The original stays intact.

Voice and video calls, social feeds, automatic cloud-drive sync and complex administration are outside v1.

### Message formatting

Compose messages as plain text. Sent messages and assistant replies display Markdown, tables, code and LaTeX. Use single dollars or `\(…\)` for inline math and double dollars or `\[…\]` for display math. Copying a message keeps its original formatting syntax. The code block's copy button copies its contents.

Remote images appear as links. On Windows, hover over an HTTPS image link for 500 ms or press Shift+Enter on the focused link to preview the whole image. The link identifies the third-party request. Activating a link opens it in the system browser.

### Desktop image formats

| Format | Avatar and cover | Chat attachment |
| --- | --- | --- |
| PNG, JPEG/JPG, BMP | Confirm to save a static PNG | Preview and save the original |
| GIF, WebP, animated PNG (APNG) | Confirm to save the first frame as a static PNG | Preview with animation where present and save the original |
| AVIF, HEIC/HEIF and other unsupported images | Choose a supported format | Download the original without an inline preview |

Image inputs for profiles, clipboard pastes and inline previews are capped at 16 MiB and 8192 pixels per side. Static PNG previews allow up to 16,777,216 pixels, including 4096 × 4096 images. Other inputs allow up to 16 million pixels. Animation preview also has frame and decoded pixel limits. Profile images are resized proportionally to fit 1024 × 1024 pixels and 2 MiB. Images that cannot be previewed stay in chat media history when their file type is recognized. Chat attachments can still be sent and saved under the ordinary file size limit.

## 02 — Private Chat (opt-in LAN-only mode)

**User flow:** open a direct conversation or select members from a shared group → send a private invitation → each receiving account accepts on any device → exchange text in a separate temporary view. An open private QR session provides a 15-minute join window for signed-in devices on the LAN.

Rules:
- Devices need direct UDP on the same subnet or between explicitly approved subnets inside a managed site. The app verifies account-bound device certificates before showing an invitation.
- **Nearby** lists discoverable Zibblu instances after sign-in. On Windows, open it from the chat list’s search-side plus menu or the top bar. A selected device can receive a private invitation without a shared conversation or contact relationship. The selected device must authenticate and accept before chatting. In an active session, open a participant's profile to send a separate contact request.
- A direct invitation shows the sender and **Accept** and **Decline**. A group invitation also shows the invitees. Accepted accounts can join as they respond, and a late account or device sees new text only.
- Invitations cover the app window. Windows shows a compact lower-right prompt while the main window is minimized to the taskbar. Accepting brings the private chat forward. Declining keeps the main window minimized. While hidden to the tray, pending invitations stay in the app.
- No server relay, online forwarding or unnoticed switch back to normal mode. Connection failure means private mode is unavailable.
- No private messages or attachments written to normal chat history. MVP private mode supports **text**; private file transfer requires a separate later decision.
- Switching views keeps the private session available alongside ordinary chats. Ending the session or quitting the host closes the channel and clears the in-memory conversation.
- On Windows, an established private session for a direct chat takes over that chat's list entry. Several contacts can have independent active sessions. Temporary LAN loss pauses sends, and the same two approved devices can restore the session while both retain it in memory. Ending the session returns to ordinary chat history.
- On iPhone, invitations appear inside the foreground app. Going to the background or losing the current Wi-Fi path ends the local private session. Nearby discovery resumes when Wi-Fi is available in the app again.
- Private content stays out of cloud AI, notifications, search indexing, out-of-session previews, analytics and logs.
- The app cannot retract screenshots, recipient copies or guarantee removal of OS memory/swap remnants. UX copy must not claim absolute erasure.

## 03 — AI Assistants

**Ordinary chats on Windows, Linux, Android and iOS.** Use an authorized openUrain Account on Zibblu Online. Choose a model and an assistant name. Ask `@name` in an ordinary chat. After the current notice, a retrieval-capable model can search authorized ordinary chats when needed. To specify one conversation, write `chat "Project"` or `chat @Alice` in your question. Ask for `contact @Alice` or `group "Project"` to get public details. Quoted names must match exactly. Ambiguous names are unavailable. Replies and cancellable tasks appear in the timeline with eligible sources.

**Zibblu Assistant on Windows, Linux and Android.** Open it from Chats or Contacts and write a question directly. In Contacts, edit the assistant’s private remark. Its display name follows the same alphabetical or pinyin grouping as other contacts. Use the header plus to start a conversation and the clock to resume, rename or delete one. Temporary conversations stay in memory until you leave. Earlier ungrouped records remain available for review. All AI requests use automatic reasoning, including web searches. The composer has no reasoning control. Model settings are independent of in-chat mentions. Use **+** to attach up to three files, drag them in or paste them when supported. Check the file names and remove any you do not wish to send. Sent files appear above the question and open as local read-only copies. The first linked chat stays on top of a fixed stack. Settings → Storage → AI prompt attachments clears the copies, previews and chat cards while keeping the text and answers. Streaming text is temporary until the answer finishes. Cancel to stop generation. Send starts the request. The assistant asks before sending an image to Google or using generated keywords for a web search. When the user explicitly attaches ordinary chats to a question, retrieval for that task is restricted to relevant messages and attachments from those chats. The local timeline retains previous replies for review.

**Searching messages and files.** You can ask “What did I send Alice?” or “我给 Alice 发的那张图片里有什么？” Use the exact handle, public contact name or group title. A private remark cannot identify a chat for AI. If the name is ambiguous, attach the intended chat in Zibblu Assistant. Image analysis needs a model with both retrieval and image support. Videos can be located by their metadata.

**File questions.** Repeated coverage warnings share a list of locations. If output ends at a model limit partway through a multi-part answer, the app labels the completed parts and stops. When a file-only question fails to generate an answer, the file picker can restore the question into an empty composer. Choose the files again and send when ready. The app never submits old uploads automatically.

**Image and web search on Windows, Linux and Android.** With a compatible model, send one photo and ask a question. The assistant can describe it directly. When you ask for online research, it can search using your question or public keywords inferred from the image without asking again. The magnifying glass requests one web search. Detach ordinary chats first. If Google Cloud Vision is available, matching the photo itself still requires separate confirmation for each upload. You can decline and continue without sending the image. Keyword results cannot verify a match, and matching pages do not establish who published a photo first. Search and model usage share the weekly allowance. Expand **Sources** to inspect links.

**Follow-ups.** Switching models keeps the current conversation. The selected provider receives recent eligible turns, including previous file analysis. Longer conversations may use a model-generated summary. For ordinary chat retrieval the assistant can reuse the question but must retrieve the evidence again. Select a document again to reread its contents. The most recent single photo in the active context can be matched after a new confirmation, even after intervening text questions. Starting a new conversation separates topics.

Installing Zibblu on Windows means agreeing to the current AI terms. Other platforms show a notice before first use. Read the terms in **Settings → About**. Launching, restoring a session or opening the notice alone does not send data to a model. In an ordinary chat, **+** after a mention opens an optional preview for the prompt, specific messages, a bounded recent range or individually chosen files. Sending this preview restricts the request to that snapshot. iOS has ordinary-chat assistants only.

**Data controls**
- **Settings → AI assistants → AI data access** shows four read-only categories for this account on this device. Ordinary text, attachments, public contact names and handles, and group titles and counts default to allowed. Revoke or restore each independently. Choices persist after restart and sign-in. Changes stop active tasks and discard late results. Data already sent may count toward usage and cannot be recalled. AI does not monitor conversations in the background. Self-hosted accounts can manage these local preferences and remove text or file entries from the local AI search index. This does not enable the AI service or send content from a self-hosted account.
- For an explicit selection, read only that snapshot, including supported attachments and files picked for this request. The provider receives no arbitrary filesystem paths. Earlier tasks cannot expand the current request.
- Assistant responses cannot overwrite message history or modify/delete local files. No execution, plugin actions, continuous agents or write tools.
- Remote-provider use must disclose that selected content and attachments are sent outside Zibblu. Vendor credentials are managed centrally by the Gateway.
- Private mode excludes cloud AI. A future on-device AI option needs a separate privacy review.
- Context is capped at 60 messages and bounded sequential chunking within the single authorized request when large documents require splitting. The scope selector displays the exact outbound snapshot, attachments, and destination before sending.
- Assistant mention names keep their original capitalization in settings, suggestions, and chat. Matching and uniqueness checks ignore case across configured providers. For a name saved in lowercase by an earlier version, adjust the capitalization once and save the name again.
- Submitted `@name` prompts appear beside the sender's avatar, marked **Only visible to you**. Prompts and completed replies reappear in the account's local timeline after restart. The in-chat generation placeholder can be cancelled. **Visible to** shares the selected reply with chosen members. Local prompts and replies can be deleted separately. A shared reply is an ordinary message that its sender can recall within the existing time window.
- On Zibblu Online, sign in with openUrain Account. AI access requires administrator approval. Models come from the Gateway catalog. Each provider lists the newest dated models first and uses natural version ordering where dates are unavailable.
- Settings and the assistant's model picker show the weekly quota shared with Stratide, a separate Zibblu limit when configured, and the reset time in Beijing. Both bars show the percentage remaining after reservations. Any use drops a full allowance to 99% or lower. Percentages round down, with a minimum of 1% while any quota remains. Only an empty allowance shows 0%. Older services without precise remaining percentages show “Unknown”.
- AI settings and the assistant menu load the same catalog automatically and reuse it for up to 60 seconds per signed-in session. To fetch the latest list immediately, select **Refresh models**. In AI settings choose a vendor and set a personal mention name, for example Lumi for OpenAI. The name applies to that vendor on the current account, preserves model names and does not rename history. When a model is disabled, refresh and select another explicitly.
- Only approved models with a configured search charge offer one-question search. It uses the same weekly allowance. Selected ordinary-chat attachments can include WAV or MP3 audio with a compatible model. The assistant reports unsupported formats and model limits before submitting unsupported content to a model.
- The current client has no direct model key, custom endpoint or personal fallback. Historical conversations remain local. Self-hosted chat does not automatically grant access to managed AI.

The [Google Gemini icon](https://github.com/simple-icons/simple-icons/blob/develop/icons/googlegemini.svg) in the model list comes from Simple Icons. Its [license](https://github.com/simple-icons/simple-icons/blob/develop/LICENSE.md) and the brand owner's applicable terms apply.

## Brand

Name: **Zibblu**. Tagline: **Chat freely. Share privately.**  
Personality: **Warm, precise and familiar in everyday use.**

- **Main hue** is a light openUrain blue (`#108AFF`), with `#0075DE` behind white text. Shared color tokens and contrast requirements are defined in [DESIGN_SYSTEM](DESIGN_SYSTEM.md).
- **Normal mode** uses white surfaces, pale blue-gray backgrounds and dark navy text.
- **Private LAN mode:** preserve independent dark theme; use explicit text/icon security states instead of relying on color as a privacy claim.
- **Interface reference:** Windows WeChat, iPhone WeChat and iPad WeChat for their respective platforms. Keep file and media organization and transfer progress as described above.


## Success definition

The product must make it obvious whether a message is **normal online**, **private LAN-only**, or part of an **AI disclosure**. No background change of transport or data access may surprise the user.
