---
name: frontend-design-system
description: "在 openUrain Zibblu 中新增、修改或审查前端页面、组件、CSS、主题、Design Tokens、响应式布局和可见交互时使用。覆盖三种视口的浏览器截图与回归，纯后端任务无需触发。"
---

# Zibblu 前端设计与验收

1. 从本 Skill 所在仓库根目录读 [AGENTS.md](../../../AGENTS.md)、[DESIGN.md](../../../DESIGN.md)、[基础刻度](../../../apps/desktop/src/foundations.css) 和 [产品变量](../../../apps/desktop/src/tokens.css)。按 AGENTS.md 加载适用产品契约。先看受影响页面及相邻组件，保留用户改动。
2. 用同一合成场景和尺寸留存改前证据。先选现有语义色和布局变量，再考虑补 Token。检查改动中新增的裸色值、字号、圆角、间距、投影和时长，保留有依据的图形、断点与平台例外。私密消息仅限加密 LAN 直连，测试只用虚构普通会话。保留 AI 授权提示、传输状态、撤销与失败反馈。
3. 每轮前端修改后，在 `apps/desktop` 完成依赖准备并运行 `npm run test:design`。该命令重新构建并启动无头浏览器。设置 `DESIGN_OUT` 为本轮独立的绝对路径，避免覆盖改前证据。`tests/design.mjs` 用 Vite preview 绑定 127.0.0.1 的随机端口，在测试浏览器中注入合成 Tauri 响应。默认 Chrome，可用 `DESIGN_BROWSER=msedge` 选择已安装的 Edge。默认输出在仓库 `.local/design/`。
4. 查看 390×844 手机、820×1180 平板、1440×900 桌面 PNG。逐张比较标题基线、阅读顺序、断行、遮挡、滚动、对比度、弹层与触控目标。实际测试主要动作、鼠标无键盘圈、Tab 焦点可见和返回路径。检查搜索过滤、头像与搜索框对齐、开会话、Shift+Enter、手机返回与草稿恢复。手机和平板使用不同的模拟平台标识，实际 iOS、Android、Windows 窗口、IME 和私密连接另行验证。运行 `npm test`。
5. 内置场景未覆盖本次改动时，用同一合成夹具补受影响页面及关键状态，包含相关的空、错、长文或加载态。修复发现的问题，重新构建并完整重跑三端。汇报命令、截图位置和未验证平台。保留本机证据，远程操作依当前授权。
