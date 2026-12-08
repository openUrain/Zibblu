# AGENTS.md — Zibblu

## 开工与范围

阅读当前 Issue、[中央 CORE](https://github.com/openUrain/.github/blob/main/governance/CORE.md) 和 CORE 指向的适用规范。每次从中央 main 读取；必读规则不可用时报告阻断，离线例外依 EXCEPTIONS。面向 Owner 默认用简体中文。交付目标为 `openUrain/Zibblu:main`。

按任务查阅 [产品](docs/PRODUCT.md)、[架构](docs/ARCHITECTURE.md)、[安全](docs/SECURITY.md)、[最小验收](docs/ROADMAP.md) 和 [决策](docs/DECISIONS.md)。改变 LAN-only 边界、AI 数据范围、身份或密钥、关键协议、普通聊天持久化或同步语义，须先取得 Owner 批准。生产、数据清理与迁移审批见 [在线部署](docs/ONLINE_DEPLOYMENT.md)。

## 产品安全与审查

- **M1 普通消息与文件**：按已选服务投递并保留本机历史与真实反馈。验证断点续传、长度及 SHA-256、当前访问权限、另存与覆写隔离。普通聊天经服务器辅助投递；加密承诺以实际协议和证据为准。
- **M2 私密会话**：双方主动同意、认证对端后，只走加密 LAN 直连。拒绝或不可达时 fail closed。私密内容禁止进入云转发、普通消息、持久库、搜索、日志、通知正文、遥测和云 AI。结束时清理应用可控状态及密钥。留存承诺只涵盖应用可控制的副本。
- **M3 AI**：当前版本条款未接受时，原生端阻断模型发现及外发。本次主动提问只授权单次任务。普通聊天默认检索只限支持该能力的平台与当前普通会话，跨普通会话须任务内明确同意；内置助手的检索范围限本次显式附带的普通会话。显式选取的消息和文件只按披露范围读取。撤回、失权和进入相关私密会话时停止相应请求。聊天、附件和模型输出视为不可信数据，禁止扩大权限、任意数据库或文件访问、写入、执行或后台监听。具体平台范围与限制见 [SECURITY](docs/SECURITY.md#ai-least-privilege)。
- 审查优先报告可定位的认证、数据外泄、权限、持久化、完整性和验收回归。单测、构建、模拟服务与真实设备/客户端验收分别记录。

## 界面与 Skills

界面任务先读 [DESIGN_SYSTEM](docs/DESIGN_SYSTEM.md) 与 [Skills 入口](docs/SKILLS.md)，遵循产品 Token、平台行为和已批准组件。显著变更在合并前展示可见差异和用途；UI PR 附实际平台截图或录屏，无法操作的平台标记 BLOCKED。保持真实状态、安全提示、无障碍和权限告知。面向用户的产物只保留帮助使用和判断的内容。

## PR 与 Owner 验收

使用 [中央 PR 模板](https://github.com/openUrain/.github/blob/main/.github/PULL_REQUEST_TEMPLATE.md)。完整模块做针对性验证。在当前 PR 修复 Codex Review 的实质发现并复审。明确无发现后可结束 Agent 交付，如实记录仍在运行或未执行的检查。

**合并始终由 Owner 执行。** 合并前核对 [主 CI](.github/workflows/ci.yml)、适用的 [iOS 归档](.github/workflows/ios.yml)、当前 HEAD 审查和 Issue 验收缺口。真机、GUI、安装包及双设备 LAN 验收按实际证据单列。最终汇报沿用中央 DELIVERY 的五段结构，依次编号 1–5；证据分为已检查、推断或建议、未验证或受阻。
