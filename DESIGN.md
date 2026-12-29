---
name: "openUrain · Zibblu"
description: "会话、联系人与文件，基于 Fluent 2 的 openUrain 前端规范 v1"
colors:
  primary: "#076ede"
  canvas: "#f5f6f8"
  surface: "#ffffff"
  text: "#191c22"
typography:
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, \"PingFang SC\", \"Microsoft YaHei UI\", \"Noto Sans CJK SC\", sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.55
rounded:
  control: "8px"
  surface: "12px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
---

# Zibblu · 会话、联系人与文件

## Overview

优先识别会话对象、最新消息和未读标记。进入对话后，消息正文和输入位置是最重要的两条线索。保留头像、双气泡品牌、平台原生行为与普通/私密会话边界。

以 [Fluent 2 布局](https://fluent2.microsoft.design/layout) 和 [Design Tokens](https://fluent2.microsoft.design/design-tokens) 为主。三个应用都有长时间操作的工作区，适合统一基础刻度、交互层次与按用途命名的变量。[产品交互契约](docs/DESIGN_SYSTEM.md) 和 [安全边界](docs/SECURITY.md) 约束产品行为。[基础刻度](apps/desktop/src/foundations.css) 与 [产品变量](apps/desktop/src/tokens.css) 是运行时取值来源，文档头记录浅色基准。`apps/desktop/src/main.tsx` → `style.css` → `tokens.css` → `foundations.css`。`ios.css` 负责移动布局，`ios.ts` 判断分栏，`.private-chat` 在局部重绑定颜色。

辅助参考只取各自解决的问题。[Apple HIG](https://developer.apple.com/design/human-interface-guidelines/layout) 用于阅读顺序和安全区，[Material 3](https://m3.material.io/foundations/layout/canonical-examples/overview) 用于列表与详情重排，[Carbon](https://www.carbondesignsystem.com/building-blocks/foundations/spacing/overview) 用于紧凑数据分组，[Ant Design](https://ant.design/docs/spec/layout/) 用于固定导航与弹性主栏，[Atlassian](https://atlassian.design/foundations/spacing) 用于间距复用。保留现有 React 和 CSS，无需引入第二套组件库。

## Colors

`--bg` 是工作区，`--panel` 是实色内容，`--ink` 为正文。图标 `--sky` #087cf0，按钮和本人气泡 `--primary` / `--own`，小号蓝字 `--accent` #075fb9，提醒 `--notification` #dd2545，危险动作 `--danger` #bd291e。收到的消息用 `--received` 和 `--received-text`。私密面板使用局部深蓝变量和连接文字，禁止让亮色主题覆盖。

正文与实际背景对比目标 ≥4.5∶1，大字与关键图形 ≥3∶1。状态同时有文字或图标。交互控件保留默认、悬停、按下、选中、禁用、键盘焦点的区别。禁用时不响应触发，不依赖悬停传达必要信息。

## Typography

使用系统字体。桌面基础文字 14，名称与消息 15，预览 13，时间 12。移动根字号 16 乘 `--ios-text-scale`，名称 1rem、预览 0.875rem、时间 0.75rem。名称、摘要、时间分别用 `--type-name`、`--type-preview`、`--type-time`，摘要单行省略，消息正文允许换行和复制。

正文行高 1.55，紧凑标题 1.35。常规字重 400，中等 500，强调 600。界面中文与数字用 `--font-sans`，数表启用 `tabular-nums`。测试长名称、金额、窄窗和字体放大。

## Layout

| 场景 | Token | CSS px |
| --- | --- | --- |
| 图标与短标签 | `--space-1` / `--space-2` | 4 / 8 |
| 行内容及相关控件 | `--space-3` / `--space-4` | 12 / 16 |
| 独立分区与面板 | `--space-5` / `--space-6` | 20 / 24 |
| 大块留白 | `--space-8` / `--space-10` | 32 / 40 |

以 4px 为基本单位。图标光学对齐可用 2、6、10px 的 half 刻度。相邻内容的间距由容器的 gap 负责，避免两边重复加 margin。滚动区域与弹性列设 `min-width: 0` 或 `minmax(0, 1fr)`，长表格局部滚动。触屏主要控件目标至少 44×44px，图标按可点击区域验收。

Windows 使用 64px 导航栏、`clamp(224px,25vw,300px)` 列表和余宽内容，≤740px 逐级返回。iPad 和 Android 可用宽度 ≥700px 时列表为 `clamp(260px,33vw,350px)`，其余空间给会话。手机按聊天、联系人、文件、我的四个入口逐级导航。遵守安全区、键盘高度与文字缩放，避免只靠 viewport 猜平台。

搜索框和头像以 `--list-edge` 对齐，桌面 12px、移动 16px。会话行至少 64px，头像 38px，文字间隔 12px。分隔线起点由行内距、头像和间隔推导。消息与输入栏共用 `--chat-edge`，桌面 20px、移动 16px。

## Elevation & Depth

系统 Acrylic 留给 Windows 窗框。普通消息用实色，轻浮层用 `--shadow`，菜单用 `--popover-shadow`。减少透明度时切换实色，强制颜色交给系统。

## Shapes

标准控件 8px、38px 头像 10px、面板 12px。气泡 14px，在发送者一侧收为 5px。群头像遵循拼图规则。输入胶囊与窗口控件保留各自平台尺寸。

## Components

用 `FloatingField`、`WorkspaceSearchField`、`PersonAvatar` 和原有 `ComposerInput`。保留输入法、草稿、单行起步与六行内滚动。选中、置顶、静音和未读分别表达。按压反馈 `--feedback`，窗口进入 `--ou-enter`。`data-tab-focus` 控制键盘轮廓。

鼠标或触屏点击不显示键盘焦点圈。Tab / Shift+Tab 恢复 2px 可见轮廓，输入框自身的编辑边框可以保留。弹层管理焦点和返回路径，尊重强制颜色。系统减少动态效果时取消非必要动画，避免内容出现依赖动画结束。

## Do's and Don'ts

- 新样式先复用现有组件与产品语义变量，缺少的值按用途补进 `tokens.css`。仅跨项目复用的刻度进入 `foundations.css`。调整基础刻度时核对同版三份文件，按授权范围同步，单库构建不引用仓库外路径。
- CSS 自定义属性不能直接作媒体查询条件。新增断点需在本节说明触发依据。平台尺寸、图形几何、1px 边框允许就地声明。普通组件避免直接写颜色、重复间距、字号、阴影、动画时长。
- 私密消息仅限加密 LAN 直连，测试只用虚构普通会话。保留 AI 授权提示、传输状态、撤销与失败反馈。
- 每轮改动按 [frontend-design-system](.agents/skills/frontend-design-system/SKILL.md) 执行 `npm run test:design`。检查 390×844、820×1180、1440×900 的实际截图，新增页面补场景，发现问题修复后重跑。
