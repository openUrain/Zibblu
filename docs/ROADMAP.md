# Roadmap and minimum acceptance

**Approach:** three complete functional modules, in order. Implement only what is necessary for each outcome. No calendar promises, premature microservices or test matrices.

> **文档定位（2026-11-20）**：M1/M2/M3 下方是功能交付范围与最小验收基线，**不是尚未实现事项的实时任务板**。当前安装包见 [GitHub Releases](https://github.com/openUrain/Zibblu/releases)；实际当前功能、已知限制与部署方式以 [PRODUCT](PRODUCT.md)、[SECURITY](SECURITY.md)、[ONLINE_DEPLOYMENT](ONLINE_DEPLOYMENT.md)、GitHub Issues/PRs 为准。UI 分模块整改见 [Issue #59](https://github.com/openUrain/Zibblu/issues/59)，设计/审查使用 [Impeccable](DESIGN_SYSTEM.md)。

## M1 — Normal Chat & Files

**Deliverable:** a usable desktop messenger with standard online direct/group communication and strong file handling.

Scope:
- Desktop shell, login/identity and contacts needed for real chats.
- Message sending, receiving, persistent history and basic offline delivery.
- Basic group conversation.
- Send file/folder; progress, pause/resume, integrity check, clear failure state.
- Per-chat file history plus a minimal global Files view.

**Done when:** two desktop clients can exchange normal messages, receive a queued message after reconnecting, and transfer/resume a nontrivial file that matches the source. File history is findable from the UI.

**Minimum test at completion:** one end-to-end normal conversation, one offline/reconnect case, one interrupted/resumed file with integrity check. Add focused rejection coverage for an unauthorized file request. No broad stress suite yet.

## M2 — LAN Private Chat

**Deliverable:** explicit temporary **text** sessions on the same reachable LAN, separate from normal chats.

Scope:
- Ghost control in direct and group chats, in-app full-window invitations, lower-right prompts when minimized on Windows, QR rooms, account-wide approval, and authenticated local transport.
- Clear verified/private/failed states.
- Memory-scoped conversation and session keys.
- View-independent sessions and cleanup on end or expiry. On Windows, approved two-party sessions may reconnect over an eligible LAN while both devices retain the session in memory. Support routed internal subnets under an explicit company LAN policy.
- No server transcripts, no cloud AI, no private-content notifications or indexing.

**Done when:** two LAN peers start by consent, exchange text, close and see no persisted private history; out-of-LAN/unreachable peers cannot silently send via cloud.

**Minimum test at completion:** direct invitation, staggered group and same-account device joins, QR expiry, cross-VLAN discovery with approved routing, and denied or unreachable peers. Verify no private transcript after restart and that group QR users see only post-join normal history.

## M3 — AI Assistants

**Deliverable** — Read-only `@custom-name` AI requests with durable category controls, bounded retrieval and revocation.

Scope:
- Managed models from the AI Gateway and per-account mention names.
- Disclose terms during Windows installation or on first use on other platforms. Keep the full text in Settings → About. Guard discovery and requests by the current notice version, session, platform authorization and quota. The four local data categories default to allowed and remain revocable. After the current disclosure, both assistants can search authorized ordinary chats on demand. Attaching chats to a built-in request restricts that search to the selected chats. iOS uses ordinary chat with optional explicit selection.
- Explicit selections send only the disclosed snapshot. Autonomous replies include verified sources, with source access checked when opening or sharing them.
- Show response in chat according to an explicit visibility choice.
- No file/chat mutation, arbitrary file system access, background access or private-mode cloud context.

**Done when** a user can ask about eligible context, review a chosen snapshot, revoke categories, and return after restarting with the same choices. AI tools cannot expand access or change files.

**Minimum test at completion** covers repeated requests, category changes, sign-in and device changes, revocation during reads and sends, unavailable files, stale membership, injected instructions, and private LAN isolation.

## Long-term product and commercialization (direction, not committed milestones)

**Owner decision (2026-11-23):** Zibblu adopts **one product, free personal use, paid advanced organizational capabilities** as its long-term direction. Do not split the client into separate consumer and enterprise messengers. The same core chat, file and protocol experience should work across personal, team and enterprise deployments.

**Positioning:** a simple, local-first messenger with reliable file collaboration, opt-in private LAN sessions and permission-bounded AI. Small technical/project teams are an initial market to validate, not a restriction on free individual use. Avoid becoming a general office suite or copying attendance, approvals, CRM and other unrelated modules.

| Layer | Intended value | Commercial direction |
| --- | --- | --- |
| **Community / personal** | Ordinary direct/group chat, file sharing and resume, local history, private LAN chat and personally configured read-only AI | Core product remains free; community self-hosting remains an option |
| **Team Cloud** | Official hosted service, reduced deployment/maintenance burden and organization-oriented collaboration features | Potential subscription; hosting storage/traffic can have reasonable published quotas, without crippling core chat |
| **Enterprise** | Organization administration, role/policy controls, SSO, managed model configuration, backup/retention/audit capabilities and professional deployment/support | Potential commercial licensing, support or service contracts for validated needs |

These are **potential capability boundaries, not a current pricing table, feature-completion claim or promise to ship three editions**. Keep one maintainable codebase and add organization features only when backed by user evidence. Core messaging reliability, essential security updates and existing basic privacy controls must not become paywall incentives.

**Non-negotiable boundaries:**
- M1 ordinary server-routed messages are not end-to-end encrypted; commercial materials must describe their actual privacy model. An enterprise's self-hosted server can access content during online delivery as documented in [SECURITY](SECURITY.md).
- M2 private LAN text stays authenticated, consent-based and LAN-only with no cloud/AI fallback. Organization policy may enable or disable this mode, **never add a silent administrator backdoor to read private sessions**. Any enterprise retention or audit behavior must be transparent and must not silently change M2's security contract.
- M3 AI access remains explicitly permission-bounded and read-only. Enterprise model connections or knowledge retrieval must follow the same authorization rules, not gain implicit cross-chat or file access.
- Before monetization, review public source and third-party licenses, ownership, the commercial module boundary, and account/data governance. The root [LICENSE](../LICENSE) and README badges say Apache-2.0; Rust workspace [Cargo.toml](../Cargo.toml) declares MIT. The Owner must resolve the discrepancy before the project changes either declaration.

**Validation order, not dates:** (1) make the free core trustworthy and pleasant for daily use, including mobile basics and dependable file/message handling; (2) observe sustained use by real small teams, especially conversation-to-file and AI knowledge workflows; (3) test willingness to pay for hosting, organization control and support; (4) scope enterprise capabilities and billing only after demand and operating costs are understood. Do not open implementation Issues for billing, subscriptions, enterprise administration or a second client solely because this direction is recorded.

## Issue / PR discipline

- One module per implementation PR unless a clearly necessary dependency is separated first.
- Explain completed behavior and explicit omissions; avoid claiming future scope is implemented.
- At module completion, run the above minimal checks and report actual commands/results.
- Review against the module acceptance criteria and security invariants. Fix substantive findings, then merge only per repository owner's instruction.

**Platform status / future scope.** Public artifacts cover Windows, Linux, Android and iOS. Android debug APKs and unsigned iOS IPAs are previews; real-device acceptance and store distribution are tracked independently. Wider production support, calls, social feeds, a public bot marketplace, plugin systems, autonomous agents, private attachment exchange and multi-cloud infrastructure are outside the committed v1 deliverables.
