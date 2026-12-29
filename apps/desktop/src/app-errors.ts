const outputLimit = "The reply reached the model output limit. Ask for a shorter answer.";
const incompleteReply = "The model did not complete the requested response.";
const missingText = "The model did not return a text answer.";

// Offer a fresh picker only for generation failures, never on denial or uncertain usage.
export function canReselectAiFiles(message?: string | null) {
  return message === outputLimit || message === incompleteReply || message === missingText;
}

// The first string matches the native error exactly. Supply an English label
// when the native message describes an implementation detail.
const messages: [native: string, chinese: string, english?: string][] = [
  ["This sign-in could not be saved. You are still signed in.", "无法保存账号，你仍处于登录状态。", "Couldn’t save this account. You’re still signed in."],
  ["Could not read the saved sign-in from this device.", "无法读取本机保存的账号。", "Can’t read the saved account on this device."],
  ["The saved sign-in could not be updated.", "无法更新本机保存的登录信息。", "Couldn’t update your saved sign-in."],
  ["The local file is no longer available.", "本地文件已移动或删除。"],
  ["Could not show the file in its folder.", "无法打开文件所在位置。"],
  ["Switch accounts in the main window.", "请在主窗口切换账号。"],
  ["Remove a saved account from the main sign-in window.", "请在登录页移除已保存的账号。", "Remove saved accounts from the sign-in screen."],
  ["Enter a server address such as https://chat.example.com", "请输入服务器地址，如 https://chat.example.com。"],
  ["Use an HTTPS server address without a path. Local development can use HTTP on loopback.", "请输入服务器地址，例如 https://chat.example.com。请勿添加网页路径。", "Enter an HTTPS server address without a page path, such as https://chat.example.com."],
  ["Use Add server before signing in.", "登录前才能添加服务器。", "Add servers before signing in."],
  ["Could not load saved servers.", "无法读取已保存的服务器。"],
  ["Could not save the server list.", "无法保存服务器列表。"],
  ["Zibblu Online is already available.", "官方服务器已在列表里。"],
  ["Use a shorter server label.", "备注限 40 个字符，请去掉换行。"],
  ["First forget the saved accounts for this server.", "先忘记这台服务器上的已存账号。"],
  ["Could not open the window. Please try again.", "无法打开窗口，请重试。"],
  ["Could not open the openUrain account center.", "无法打开 openUrain 账号中心。"],
  ["The sign-in state changed.", "登录状态已变化，请重新打开窗口。", "Your sign-in changed. Reopen the window."],
  ["Sign in to continue", "请先登录。"],
  ["Sign in first", "请先登录。"],
  ["The session has ended", "已退出，请重新登录。", "You’re signed out. Sign in again."],
  ["Your session has expired. Sign in again.", "登录已过期，请重新登录。", "Your sign-in expired. Sign in again."],
  ["The saved sign-in is unavailable. Enter your password to sign in.", "已保存的登录信息不可用，请重新登录。", "Can’t use this saved sign-in. Sign in again."],
  ["The saved sign-in was rejected and could not be removed. Enter your password to sign in.", "已保存的登录信息已失效，暂时无法移除。请重新登录。", "This saved sign-in no longer works and couldn’t be removed. Sign in again."],
  ["This sign-in could not be saved for next time.", "无法保存本次登录，下次需重新登录。", "Couldn’t save this sign-in. Sign in again next time."],
  ["The saved sign-in could not be replaced or removed.", "无法更新或移除本机保存的登录信息。", "Couldn’t update or remove this saved sign-in."],
  ["The server address could not be saved.", "无法保存服务器地址。"],
  ["This device was registered again. Older messages may have expired while it was inactive.", "此设备已重新登记，停用期间的部分消息可能已过期。", "This device was registered again. Some messages may have expired while you were away."],
  ["Could not read saved server settings. Check preferences.json in your Zibblu data folder and restart the app.", "无法读取服务器设置，请重启 Zibblu。", "Can’t read your server settings. Restart Zibblu."],
  ["Enter a valid account handle", "请输入有效的用户名。", "Enter a valid username."],
  ["Check your username and password.", "请检查用户名和密码。"],
  ["Choose a valid public ID.", "公开 ID 格式不正确或属于保留名称，请换一个。"],
  ["You can change your public ID once every 7 days.", "公开 ID 每 7 天只能修改一次。"],
  ["Public ID changed. Reopen your profile and try again.", "公开 ID 已变更，请重新打开个人资料后重试。"],
  ["That username is already in use.", "此用户名已被使用。"],
  ["Enter a greeting of up to 200 characters", "验证消息最多 200 个字符。"],
  ["Enter a greeting of up to 200 characters.", "验证消息最多 200 个字符。"],
  ["This person already sent you a request. Respond in Contacts.", "对方已发来申请，请到联系人中处理。"],
  ["You can have up to 200 outgoing contact requests.", "已有 200 条申请待处理。请等待回复，或取消部分申请后重试。", "You have 200 pending requests. Wait for a reply or cancel one before trying again."],
  ["Email verification is unavailable on this server.", "此服务器暂不支持邮箱验证。"],
  ["Could not send the verification email. Try again in a minute.", "验证码发送失败，请 1 分钟后重试。"],
  ["Enter a valid email address.", "请输入有效的邮箱地址。"],
  ["Enter your username or verified email address.", "请输入用户名或已验证的邮箱地址。"],
  ["Too many recovery requests. Wait and try again.", "操作过于频繁，请稍后重试。"],
  ["Check your current password.", "请检查当前密码。"],
  ["This email is already verified for your account.", "此账号已验证该邮箱。"],
  ["This email is already linked to another account.", "此邮箱已绑定其他账号。"],
  ["The code is incorrect, expired, or used. Request a new code if needed.", "验证码错误、已过期或已使用，请核对或重新获取。"],
  ["The reset authorization has expired or was used. Request a new code.", "本次密码重置已失效，请重新获取验证码。", "This password reset expired or was already used. Request a new code."],
  ["Use a password of at least 12 characters (256 bytes maximum).", "请检查密码长度，至少需要 12 个字符。", "Check the password length. Use at least 12 characters."],
  ["The service could not complete the request.", "服务器暂时无法处理，请稍后重试。", "The server couldn’t complete this. Try again later."],
  ["Use a username of 3–32 letters, numbers or underscores starting with a letter, and a password of at least 12 characters (256 bytes maximum).", "用户名需以字母开头，包含 3–32 个字母、数字或下划线。密码至少 12 个字符。", "Start the username with a letter and use 3–32 letters, numbers or underscores. Use at least 12 characters for the password."],
  ["Update Zibblu to sign in and sync with this service.", "请更新 Zibblu 后再登录和同步。"],
  ["Could not reach the Zibblu server. Check your connection and that the server is online.", "无法连接服务器，请检查网络和服务器状态。", "Can’t connect. Check your network and the server status."],
  ["The Zibblu server is temporarily unavailable. Try again later.", "服务器暂不可用，请稍后重试。"],
  ["Too many requests. Wait a moment and try again.", "操作过于频繁，请稍后重试。"],
  ["File verification failed. Retry the upload.", "文件校验未通过，请重新上传。"],
  ["The service's attachment storage limit was reached.", "服务器附件存储空间不足。"],
  ["The upload position changed. Resume to synchronize it.", "上传进度已变化，请继续上传以同步进度。"],
  ["The Zibblu server took too long to respond. Try again in a moment.", "服务器响应超时，请稍后重试。"],
  ["The server's security certificate could not be verified. Check the address and your system clock, or contact the server administrator.", "无法验证服务器的安全证书。请检查地址与系统时间，或联系服务器管理员。"],
  ["The service returned an invalid response.", "无法读取服务器返回的内容，请重试。", "Can’t read the server’s reply. Try again."],
  ["Run the current Windows installer interactively to enable AI.", "请打开当前版本的 Windows 安装包，完成安装后再使用 AI。"],
  ["Open the main Zibblu window to see the current data notice before using AI.", "请先在 Zibblu 主窗口查看本版数据说明。"],
  ["AI data access changed. Ask again.", "AI 数据权限已变更，请重新提问。"],
  ["AI access to this data is off. Review AI data access in Settings.", "已撤销此类数据的读取权限。可在设置中管理 AI 数据权限。"],
  ["The assistant configuration changed.", "助手设置已变更，请核对当前模型后重新提问。"],
  ["The AI terms changed. Review the current version.", "AI 条款已更新，请重新阅读。"],
  ["Could not read AI terms acceptance", "无法确认是否已同意 AI 条款，请重试。", "Can’t confirm whether you accepted the AI terms. Try again."],
  ["Could not record AI terms acceptance", "未能保存你对 AI 条款的同意，请重试。", "Couldn’t save your acceptance of the AI terms. Try again."],
  ["Configure this provider in Settings first.", "请先在设置中添加此 AI 服务。", "Add this AI service in Settings first."],
  ["The provider settings changed. Review the new destination.", "AI 服务设置已更改，请核对新的发送地址。", "AI settings changed. Check the new destination before sending."],
  ["Wait for the current answer or stop it.", "请等本次回答结束，或先停止生成。"],
  ["Assistant history changed. Ask again.", "对话记录已更改，请重新提问。"],
  ["Choose a model that supports images.", "请选择支持识图的模型。"],
  ["Invalid title", "请使用不超过 80 个字符的对话名称。"],
  ["Web search is unavailable for this model.", "当前模型不支持联网搜索。"],
  ["Web search cannot include chats or files.", "联网搜索时请先移除聊天与文件。"],
  ["The provider did not run a web search.", "这次没有搜索网页，请重试或换个模型。"],
  ["No verifiable web sources were returned.", "没找到可以核对的网页来源。"],
  ["Could not read this video", "无法读取这段视频。", "Can’t read this video."],
  ["Could not load video thumbnails", "暂时无法显示画面缩略图。", "Video thumbnails are unavailable."],
  ["Download and verify the original video before editing", "下载原视频后即可剪辑。", "Download the original to start editing."],
  ["The media viewer has closed", "媒体窗口已关闭。", "The media window is closed."],
  ["Could not export the edited media", "导出失败，请重试。", "Export failed. Try again."],
  ["Another export is in progress", "正在导出，请稍候。"],
  ["Keep the selected file format", "请保留所选的文件扩展名。"],
  ["The edited file is not ready", "文件还没准备好。"],
  ["The model does not support this thinking effort.", "此模型不支持所选思考强度。"],
  ["Could not save assistant settings", "无法保存助手设置。"],
  ["Enter a valid model ID.", "请核对模型名。", "Check the model name."],
  ["Enter a question within the AI prompt size limit.", "请输入问题，内容太长时请缩短后重试。", "Enter a question. Shorten it if it’s too long."],
  ["Select an ordinary conversation.", "请选择普通聊天。", "Choose a regular chat."],
  ["This conversation is unavailable", "聊天已不可用。"],
  ["Open the active private conversation from the main chat list.", "请从主窗口的聊天列表打开此私密聊天。", "Open this private chat from the main chat list."],
  ["Open General settings in the main window.", "请打开设置中的“通用”。", "Open Settings and select General."],
  ["Open the QR scanner in the main window", "请在主窗口打开“扫一扫”。", "Open Scan QR code in the main window."],
  ["Use your device's available camera", "请使用本机摄像头。"],
  ["This attachment is unavailable or expired", "此附件不可用或已过期。"],
  ["The file was not found.", "未找到文件。"],
  ["Choose a save location", "请选择保存位置。"],
  ["Choose a local save location", "请选择本地保存位置。"],
  ["Pause this transfer before choosing another filename", "请先暂停传输，再更改文件名。"],
  ["Choose a folder outside Zibblu's app data.", "请保存在 Zibblu 数据文件夹之外。", "Save outside Zibblu’s data folder."],
  ["Could not prepare a read-only copy. Try Save As.", "无法打开，请试试“另存为”。", "Can’t open this file. Try Save as."],
  ["Some AI attachment copies could not be cleared. Close open files and try again.", "部分 AI 附件副本未能清理，请关闭打开的文件后重试。"],
  ["This attachment is unavailable", "此附件不可用。"],
  ["The saved attachment is unavailable.", "本地文件不可用。"],
  ["The saved file no longer matches this attachment.", "本地文件与原附件不一致。"],
  ["Windows could not open the saved file. Check the default app and file permissions.", "Windows 无法打开文件，请检查默认应用和文件权限。"],
  ["Could not open the saved file. Try again.", "暂时无法打开已保存的文件，请重试。"],
  ["This file type cannot be opened on this device. Try sharing the file instead.", "此设备无法打开这类文件，可尝试分享。"],
  ["Could not prepare the app's download folder", "无法打开下载文件夹，请检查权限。", "Can’t access the downloads folder. Check its permissions."],
  ["Opening the saved attachment was interrupted", "打开文件时中断，请重试。", "Opening the file was interrupted. Try again."],
  ["Choose a new save location on this device", "请在此设备上重新选择保存位置。"],
  ["Choose a regular file to replace", "请选择要覆盖的普通文件。"],
  ["The destination changed. Choose the save location and confirm replacement again.", "目标文件已变更，请重选位置并确认覆盖。", "The file changed. Choose a location and confirm replacement again."],
  ["The save destination already exists. Choose the location again to confirm replacement.", "已有同名文件，请重选位置并确认覆盖。", "A file with this name exists. Choose a location and confirm replacement."],
  ["The save destination is read-only. Choose another location or change its permissions.", "无法在这里保存，请换个文件夹。", "Choose another folder to save this file."],
  ["The save destination is in use. Close the file and retry.", "文件正在使用中，请关闭后重试。", "This file is in use. Close it and try again."],
  ["Permission denied at the save destination. Check its permissions or choose another location.", "无权在此保存，请检查权限或更换位置。", "You can’t save here. Check permissions or choose another location."],
  ["There is not enough disk space to save the file. Free up space and retry.", "存储空间不足，请清理后重试。", "Not enough storage. Free up space and try again."],
  ["Could not save the attachment", "无法保存附件。"],
  ["Something went wrong. Try again.", "操作未完成，请重试。"],

  // Accounts
  ["Could not remove the saved sign-in from this device.", "无法移除本机保存的登录信息。", "Couldn’t remove the saved sign-in on this device."],
  ["Signed out on this device. The service could not confirm revocation.", "已从本机退出，但服务器尚未确认此次登录已失效。", "Signed out here. The server hasn’t confirmed that this sign-in was revoked."],
  ["Sign out before changing accounts", "请先退出当前账号。", "Sign out before changing accounts."],
  ["Sign out before changing servers.", "请先退出当前账号，再更换服务器。"],
  ["Open the main sign-in window.", "请打开登录主窗口。"],
  ["This account profile is already open in another Zibblu window", "此账号已在另一个 Zibblu 窗口打开。", "This account is already open in another Zibblu window."],
  ["Could not open the local chat history", "无法打开本机聊天记录。", "Can’t open chat history on this device."],

  // Chat and attachments
  ["This message is unavailable", "消息已不可用。", "Message unavailable."],
  ["This reply is unavailable.", "回复已不可用。"],
  ["This conversation is no longer available", "聊天已不可用。", "Chat unavailable."],
  ["This attachment is no longer available", "附件已不可用。", "Attachment unavailable."],
  ["This attachment was recalled", "附件已撤回。", "Attachment recalled."],
  ["This attachment draft is no longer available", "待发附件已不可用，请重新添加。", "Unsent attachment unavailable. Add it again."],
  ["This attachment belongs to another conversation", "此附件属于其他聊天。", "This attachment belongs to another chat."],
  ["This attachment is already being queued", "此附件已在等待发送。", "This attachment is already waiting to be sent."],
  ["This attachment was already sent.", "此附件已发送。"],
  ["Could not read the staged attachment", "无法读取待发附件，请重新添加。", "Can’t read this attachment. Add it again."],
  ["Could not verify whether this attachment was already forwarded. Reconnect and try again.", "无法确认附件是否已转发，请重新连接后重试。", "Can’t confirm whether this attachment was forwarded. Reconnect and try again."],
  ["Could not verify whether this attachment was already sent. Reconnect and try again.", "无法确认附件是否已发送，请重新连接后重试。", "Can’t confirm whether this attachment was sent. Reconnect and try again."],
  ["Choose one to nine target conversations", "请选择 1 到 9 个聊天。", "Choose 1 to 9 chats."],
  ["Select an available conversation before sharing", "请先选择可用的聊天。", "Choose an available chat first."],
  ["The downloaded file is unavailable", "下载的文件已不可用。", "Downloaded file unavailable."],
  ["Pause a running transfer or wait for it to finish", "请先暂停传输，或等待传输完成。", "Pause the transfer or wait for it to finish."],
  ["Pause the transfer before discarding it", "请先暂停传输，再删除未完成的文件。", "Pause the transfer before discarding it."],
  ["Could not remove the partial transfer", "无法删除未传输完的文件。", "Can’t remove the unfinished transfer."],
  ["Could not save transfer progress", "无法保存传输进度。", "Can’t save transfer progress."],
  ["Choose an absolute save path", "请重新选择完整的保存位置。", "Choose a full save location."],
  ["Choose a save folder", "请选择保存文件夹。", "Choose a folder to save to."],
  ["Could not check the save destination", "无法检查保存位置，请重新选择。", "Can’t check the save location. Choose it again."],
  ["Choose a file or ZIP archive on Android", "请在 Android 上选择文件或 ZIP 压缩包。", "On Android, choose a file or ZIP archive."],
  ["Choose a file or ZIP archive on iOS.", "请在 iOS 上选择文件或 ZIP 压缩包。"],

  // AI
  ["Use 1–32 letters, numbers, underscores or hyphens for the mention name", "助理名限 1–32 个字母、数字、下划线或短横线。", "Use 1–32 letters, digits, underscores or hyphens for the assistant name."],
  ["That mention name is already in use", "助理名已被使用。", "That assistant name is taken."],
  ["openUrain AI requires Zibblu Online.", "AI 暂不可用。", "AI is unavailable."],
  ["Sign in again with openUrain Account to use AI.", "请重新登录 openUrain 账号以使用 AI。", "Sign in to openUrain Account again to use AI."],
  ["Sign in with openUrain Account to use AI.", "请先登录 openUrain 账号。", "Sign in with openUrain Account."],
  ["AI tool interaction failed. Ask again.", "工具调用未完成，请重新提问。"],
  ["The task reached its retrieval limit. Ask a narrower question.", "已达到检索上限。请指定联系人、时间或关键词，缩小搜索范围。"],
  ["AI retrieval reached its context limit. Ask a narrower question.", "检索内容过多。请缩小时间范围或指定一段对话。"],
  ["The task reached its attachment analysis limit.", "已达到附件分析上限。请指定要查看的文件或图片。"],
  ["Choose fewer messages or files. AI context is limited to 256 KiB.", "所选内容过多，请减少消息或文件。"],
  ["This model cannot search chats. Choose a model with tools.", "当前模型无法搜索聊天记录。请换用支持检索的模型。"],
  ["Use the tool appropriate to the retrieved file type.", "模型选错了附件读取方式。请明确要查看的文件或图片。"],
  ["Invalid model tool call.", "模型返回的工具请求无效。"],
  ["Invalid model tool id", "工具调用标识无效，无法继续检索。"],
  ["Invalid model arguments", "模型返回的检索参数无效。"],
  ["This model cannot process that request.", "当前模型不支持这次请求，请检查模型或附件。"],
  ["This document is protected.", "文件受保护，请先解除保护。"],
  ["Document reading is unavailable on this server version.", "服务版本不支持文档读取，请更新服务后重试。"],
  ["This document requires a vision model.", "文档含图片或扫描页，请改用支持视觉的模型。"],
  ["This document contains unsupported content.", "文档包含无法完整读取的内容，请转为 PDF 或纯文本。"],
  ["This document cannot be opened.", "无法打开文档，请检查格式或加密状态。"],
  ["No readable content was found in the document.", "文档中没有可读取的内容。"],
  ["Select up to three files.", "每次提问最多添加 3 个文件。"],
  ["The selected file is empty.", "所选文件为空。"],
  ["The document exceeds the processing limits.", "文档超过处理限制，请拆分后再试。"],
  ["AI reply was interrupted. Usage may be pending.", "回复中断，未自动重试。本次请求可能已计入用量。", "Reply interrupted. This request may count toward usage. It wasn’t retried automatically."],
  ["This AI request was already submitted.", "这次提问已提交，请勿重复发送。"],
  ["Thinking mode unavailable. Select the model again.", "思考模式不可用，请重新选择模型。"],
  ["Could not reach openUrain AI", "暂时无法连接，请稍后再试。", "Can't connect. Try again later."],
  ["openUrain AI is unavailable.", "AI 暂不可用。", "AI is unavailable."],
  ["Platform AI is not authorized.", "此账户尚未获授权使用平台 AI，请联系管理员。", "Platform AI is not authorized for this account. Contact your administrator."],
  ["openUrain AI is paused.", "AI 已暂停。", "AI is paused."],
  ["AI is busy. Try again later.", "请稍后再试。"],
  ["The weekly AI limit has been reached.", "当前可用额度不足。", "Not enough quota available."],
  ["This model is no longer available. Refresh the model list.", "请重新选择模型。", "Choose a model again."],
  ["Thinking effort unavailable. Select the model again.", "该思考强度已不可用，请重新选择模型。", "Thinking effort unavailable. Select the model again."],
  ["Select a model with retrieval support for this task.", "请选择支持检索的模型。"],
  ["Select a model that supports the attached files.", "这个模型不支持所选附件。", "This model doesn't support these files."],
  ["Invalid openUrain AI model list", "模型暂不可用。", "Models are unavailable."],
  ["openUrain AI accepts images and audio up to 8 MiB.", "图片或音频不能超过 8 MB。", "Choose images or audio up to 8 MB."],
  ["The selection exceeds the openUrain AI request limit. Select fewer attachments.", "内容过多，请减少附件。", "Select fewer attachments."],
  ["Could not reach the AI provider", "暂时连不上 AI 服务。", "Can’t reach the AI service."],
  ["Could not start the provider connection", "无法连接 AI 服务。", "Can’t connect to the AI service."],
  ["Could not build the AI provider request", "发送失败，请核对 AI 设置。", "Couldn’t send. Check your AI settings."],
  ["Invalid model list. Enter a model ID manually.", "暂时无法获取模型列表，可直接填写模型名。", "Model list unavailable. You can enter a model name."],
  ["The AI provider response was interrupted", "连接中断，回复不完整。", "Connection lost before the reply finished."],
  ["The AI provider response was too large", "AI 回复过长。", "The AI reply was too long."],
  ["The AI provider returned no answer", "未收到 AI 回复。", "No reply from the AI service."],
  ["The AI provider returned no answer. Try a shorter prompt or a different model.", "未收到 AI 回复。请缩短问题或更换模型。"],
  ["No AI answer returned", "未收到 AI 回复。", "No reply from the AI service."],
  ["Invalid AI answer", "无法显示这次回复。", "Can’t display the reply."],
  ["Invalid openUrain AI response", "无法显示这次回复。", "Can’t display the reply."],
  ["Invalid AI provider response", "无法显示 AI 回复。", "Can’t display the AI reply."],
  ["Malformed model tool call", "这次检索未完成。", "Search did not finish."],
  ["The selected model did not perform autonomous retrieval.", "模型没有检索聊天记录。", "The model didn’t search chat history."],
  [incompleteReply, "模型未完成回复。请缩小问题范围或更换模型。", "The model didn’t finish. Try a narrower question or another model."],
  [missingText, "模型没有返回文字。请缩短问题或更换模型。", "No text returned. Try a shorter question or another model."],
  [outputLimit, "回复超出模型长度上限。请要求简短回答，或分几次提问。"],
  ["The provider filtered the reply.", "AI 服务商过滤了这次回复。"],
  ["The AI provider returned unsupported content", "无法显示这种格式的回复。", "This reply format isn’t supported."],
  ["The AI provider returned an unsupported action", "不支持此 AI 操作。", "That AI action isn’t supported."],
  ["The model returned an unsupported action.", "不支持此模型操作。", "That model action isn’t supported."],
  ["Enter a prompt of up to 8 KiB", "问题过长，请分开提问。", "That question is too long. Try splitting it up."],
  ["Select an ordinary chat to share this reply.", "请选择普通聊天来分享这条回复。", "Choose a regular chat for this reply."],
  ["The selected context has changed", "所选内容已变化，请重新确认。", "The selected content changed. Review it again."],
  ["Invalid AI endpoint", "请检查 AI 服务地址。", "Check the AI service address."],
  ["Enter the provider's model ID", "请核对模型名。", "Check the model name."],
  ["Configure this AI assistant in Settings", "请先在设置中添加此 AI 助手。", "Set up this assistant in Settings first."],
  ["Open a normal chat to ask an AI assistant", "请在普通聊天中向 AI 提问。", "Ask AI in a regular chat."],
  ["Select a UTF-8 text file", "请选择 UTF-8 格式的文本文件。", "Choose a UTF-8 text file."],
  ["File selection was interrupted", "文件选择已中断，请重新选择。", "File selection was interrupted. Choose the file again."],

  // Private chats
  ["Private chat is unavailable. Check the local network and sign-in.", "私密聊天不可用，请检查局域网连接和登录状态。", "Can’t start private chat. Check your local network and sign-in."],
  ["Private chat is unavailable. Allow Local Network access for Zibblu and check Wi-Fi.", "私密聊天不可用，请允许 Zibblu 访问本地网络并检查 Wi-Fi。", "Can’t start private chat. Allow Local Network access for Zibblu and check Wi-Fi."],
  ["No approved IPv4 LAN interface is available.", "未找到支持的局域网，请检查 Wi-Fi 或有线网络。", "No supported local network found. Check your Wi-Fi or wired connection."],
  ["The LAN is unavailable.", "局域网不可用，请检查网络连接。", "Local network unavailable. Check your connection."],
  ["The LAN changed. Wait for the list to refresh.", "网络已切换，请等列表刷新。", "Network changed. Wait for the list to refresh."],
  ["Select a device from another account.", "请选择其他账号的设备。"],
  ["Nearby discovery is unavailable.", "暂时无法查找附近设备。", "Can’t search for nearby devices."],
  ["This device is no longer listed.", "此设备已不在附近设备列表中。"],
  ["Unexpected device account.", "设备上的账号与所选账号不符。", "The device is signed in to a different account."],
  ["Could not authenticate the selected device over the LAN. Check that it is running and direct UDP is allowed.", "无法通过局域网验证此设备。请确认对方已打开 Zibblu，且网络允许设备直连。", "Can’t verify this device on the local network. Check that Zibblu is open there and the network allows direct connections."],
  ["The selected device did not open a private connection.", "所选设备未建立私密连接。", "The selected device didn’t connect to the private chat."],
  ["This private session was closed on this device.", "本机已关闭此私密聊天。", "This private chat was closed on this device."],
  ["The private session has ended.", "私密聊天已结束。", "Private chat ended."],
  ["The private session ended.", "私密聊天已结束。", "Private chat ended."],
  ["Private session closed.", "私密聊天已关闭。", "Private chat closed."],
  ["Open an existing conversation first.", "请先打开已有聊天。", "Open an existing chat first."],
  ["End a private chat before starting another.", "请先结束一个私密聊天，再发起新聊天。"],
  ["Open a private QR session first.", "请先发起扫码私密聊天。", "Start a private chat with a QR code first."],
  ["This private chat uses named invitations.", "此私密聊天仅限受邀账号加入。", "Only invited accounts can join this private chat."],
  ["This private QR code has expired.", "私密聊天二维码已过期。", "Private chat QR code expired."],
  ["The private QR code expired.", "私密聊天二维码已过期。", "Private chat QR code expired."],
  ["Invalid private QR code.", "私密聊天二维码无效。", "Invalid private chat QR code."],
  ["This QR session is unavailable.", "此扫码聊天不可用。", "This QR chat is unavailable."],
  ["This QR code does not match the private session.", "此二维码与私密聊天不匹配。", "This QR code doesn’t match the private chat."],
  ["The private QR session is unavailable on this LAN.", "当前局域网无法加入此私密聊天。", "Can’t join this private chat on the current local network."],
  ["This invitation is unavailable.", "此邀请已不可用。"],
  ["This invitation already has a response.", "此邀请已处理。", "This invitation was already answered."],
  ["The invitation ended.", "邀请已结束。"],
  ["Enter private text up to 2 KiB.", "私密消息不能为空，内容太长时请分开发送。", "Enter a private message. Split long messages before sending."],
  ["A participant must join first.", "请等对方加入后再发送。", "Wait for someone to join before sending."],
  ["Join the private session first.", "请先加入私密聊天。", "Join the private chat first."],
  ["The connection closed.", "连接已断开。"],
  ["Select at least one participant.", "请至少选择一位参与者。"],
  ["This invitation belongs to another account.", "此邀请属于其他账号。"],
  ["Authenticate the selected LAN device first.", "请先验证所选局域网设备。", "Verify the selected device on the local network first."],
  ["A nearby invitation is for one account.", "一次只能邀请一个附近账号。", "Invite one nearby account at a time."],
  ["The sender is outside this conversation.", "发送者不在此聊天中。", "The sender isn’t in this chat."],
  ["A participant is outside this conversation.", "有参与者不在此聊天中。", "Someone you selected isn’t in this chat."],
  ["The device disconnected.", "设备已断开连接。"],
  ["Device already connected.", "设备已连接。"],
  ["This account is outside the invitation.", "此账号未受邀。", "This account wasn’t invited."],
  ["This invitation was declined.", "邀请已被拒绝。"],
  ["Resume on the device that approved the session.", "请在接受邀请的设备上继续。", "Continue on the device that accepted the invitation."],
  ["The accepting device did not confirm session continuity.", "对方设备未确认继续此次私密聊天。", "The other device didn’t confirm it could resume this private chat."],
  ["Approval belongs to another device.", "邀请已由另一台设备接受。", "Another device accepted this invitation."],
  ["This private group is full.", "私密群聊人数已满。"],
  ["A private session with this contact already exists.", "你与此联系人已有私密聊天。", "You already have a private chat with this person."],
  ["A nearby invitation requires fresh consent.", "附近设备的邀请需重新确认。", "Confirm this nearby invitation again."],
];

const chineseErrors = new Map<string, string>();
const englishErrors = new Map<string, string>();
for (const [native, chinese, english] of messages) {
  chineseErrors.set(native, chinese);
  if (english) englishErrors.set(native, english);
}

// Tauri and OS failures can include command names, local paths and other
// details that don't help someone complete the action.
function technicalFailure(message: string): [string, string] | undefined {
  if (/^runtime error: failed to (?:send|receive) message (?:to|from) (?:the )?webview/i.test(message)) {
    return ["The window didn’t respond. Try again.", "窗口暂时没有响应，请重试。"];
  }
  if (/^(?:error returned from database:|SQLITE_[A-Z_]+|database is locked|error communicating with database:)/i.test(message)) {
    return ["Local data is unavailable. Try again.", "暂时无法读写本机数据，请重试。"];
  }
  if (/\(os error \d+\)/i.test(message)) {
    return ["Couldn’t complete the action on this device.", "此设备暂时无法完成这项操作。"];
  }
  if (/^(?:invalid args \x60|failed to deserialize|IPC channel |command .+ not found$)/i.test(message)) {
    return ["Something went wrong. Try again.", "操作未完成，请重试。"];
  }
  if (message.startsWith("Unsupported file format: ")) return [
    "This file type cannot be analyzed. Choose text, PDF, DOCX, XLSX, PPTX, an image or supported audio.",
    "暂不支持分析这种文件。请选择文本、PDF、DOCX、XLSX、PPTX、图片或支持的音频。",
  ];
  if (/^(Invalid model |Missing model tool|The model requested an unsupported tool)/.test(message)) return [
    "The model returned an invalid tool request.", "模型返回的工具请求无效，检索未完成。",
  ];
  // Older jobs might contain untrusted provider error bodies after the status.
  if (!message.startsWith("The AI provider rejected the request")) return;
  const status = Number(/\(HTTP (\d{3})\b/.exec(message)?.[1]);
  switch (status) {
    case 401: return ["Sign in to openUrain Account again.", "请重新登录 openUrain 账号。"];
    case 403: return ["The AI service denied access.", "没有权限使用这项 AI 服务。"];
    case 404: return ["Check the service address and model name.", "请核对服务地址和模型名。"];
    case 413: return ["Send less content at once.", "内容太多，请分开发送。"];
    case 429: return ["AI usage limit reached. Try again later.", "已达 AI 使用上限，请稍后再试。"];
    default: return status >= 500
      ? ["The AI service is unavailable. Try again later.", "AI 服务暂时不可用，请稍后再试。"]
      : ["The AI service declined this request.", "AI 服务未接受这次请求。"];
  }
}

export function englishErrorMessage(message: string) {
  return technicalFailure(message)?.[0] ?? englishErrors.get(message) ?? message;
}

export function chineseErrorMessage(message: string) {
  const dropLimit = /^Drop up to (\d+) files or folders at a time\.$/.exec(message);
  if (dropLimit) return `每次最多拖入 ${dropLimit[1]} 个文件或文件夹。`;
  return technicalFailure(message)?.[1] ?? chineseErrors.get(message) ?? message;
}
