# Zibblu · 软件展示素材

本目录集中管理 Zibblu 的产品截图和品牌矢量图。中英文 README 与 openUrain 产品页使用v0.1.16 的界面截图，聊天、文件和助手回复均使用示例数据。

## 素材清单

| 文件 | 场景 | 展示重点 |
| --- | --- | --- |
| `preview-signin.png` / `preview-signin-zh.png` | 登录页预览 | Windows 密码、扫码与服务器选择 |
| `preview-accounts.png` / `preview-accounts-zh.png` | 账号选择预览 | 当前服务的账号与添加入口 |
| `preview-chat.png` | 宽窗口预览 | 会话列表、群头像、免打扰红点、文件卡片 |
| `preview-compact.png` | 紧凑窗口预览 | 窄窗口里的聊天与输入区 |
| `preview-editor.png` / `preview-editor-zh.png` | 视频剪辑 | 本地生成的山景视频、V1 缩略图、A1 波形与播放头 |
| `preview-assistant-slider.png` / `preview-assistant-slider-zh.png` | Zibblu 助手（历史截图） | 旧版思考强度滑块，当前版本已移除 |
| `preview-settings.png` / `preview-settings-zh.png` | 独立设置 | 左侧分类、语言与关闭行为 |
| `preview-private.png` | 私密会话预览 | 文字聊天与连接状态 |
| `01-sign-in.png` | Windows 登录 / 继续登录 | 品牌首屏、登录账户选择 |
| `02-desktop-chat.png` | Windows 常规双栏聊天 | 会话列表、Markdown 长消息和输入框 |
| `03-private-lan.png` | Windows 局域网私密聊天 | LAN-only 会话入口与深色专属界面 |
| `04-compact-chat.png` | Windows 窄窗口聊天 | 紧凑布局、Markdown 富文本、AI 提问入口 |
| `brand-banner.svg` | README 顶部品牌横幅 | 蓝白双气泡和纸飞机 |
| `capabilities-strip.svg` / `capabilities-strip-zh.svg` | 中英文 README 核心能力条 | 四项核心能力（日常聊天、可靠文件、私密 LAN、只读 AI）的原创图标 |
| `architecture-flow.svg` | README 传输与隐私边界图 | 普通在线/自建中转、局域网加密直连与按次授权只读 AI 的通道隔离示意 |

`preview-*.png` 展示 v0.1.16 的界面，由 Windows 上的 Edge 使用模拟数据渲染，含中英文版本。联系人、文件和连接状态均为示例，未使用真实局域网连接或模型服务。编号 01 至 04 的旧版原生客户端截图由 Owner 于 2026-11-23 提供，聊天已脱敏。

## 使用约定

- **以真实产品截图为准**：不要借用其他软件界面、伪造已实现功能或把设计概念图标注成真实运行画面。
- **不改动源码**：这里保存的只是展示素材，不引入运行时依赖；不自动将素材打包进客户端。
- **展示时要写明状态**：UI 后续调整时检查截图是否过期；尤其是独立窗口、AI、LAN 状态及版本号，不把旧截图当成最新实测。
- **链接方式**：仓库 README 使用相对路径，例如 `assets/showcase/preview-chat.png`；网站引用需使用其构建系统支持的静态资源路径或固定版本 URL。
- **清晰度**：保留原始 PNG；网页需要优化时可以另外生成 WebP/AVIF 派生图，不覆盖原始素材。
- **文件命名**：按场景描述命名，避免设备账号名、私人用户昵称和日期作为主文件名；未来新增图片按场景分类，避免不断创建嵌套文件夹。

> 本文件是素材目录索引。正式在 README / 官网上显示图片前，须确保对应文件已提交到本目录。
