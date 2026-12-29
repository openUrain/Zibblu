import assert from "node:assert/strict";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement as h } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

Object.defineProperty(globalThis, "navigator", {
  configurable: true, value: { userAgent: "Windows", platform: "Win32", language: "en" },
});
globalThis.window = {
  matchMedia: () => ({ matches: false }),
  __TAURI_INTERNALS__: { metadata: { currentWindow: { label: "main" } } },
};
const vite = await createServer({
  root: fileURLToPath(new URL("../", import.meta.url)),
  configFile: false, server: { watch: null, ws: false }, appType: "custom",
});
after(() => vite.close());
const { ComposerInput } = await vite.ssrLoadModule("/src/composer-input.tsx");
const { AiPromptBubble } = await vite.ssrLoadModule("/src/ai.tsx");
const { AssistantModelChoices } = await vite.ssrLoadModule("/src/builtin-assistant.tsx");
const { WebSearchButton, WebSources } = await vite.ssrLoadModule("/src/assistant-web.tsx");
const { applyAppLanguage, forwardNotice } = await vite.ssrLoadModule("/src/locale.ts");
const attach = { label: "Attach", disabled: false, expanded: true, onClick() {} };
const props = {
  value: "Hi", label: "Draft", onChange() {}, sendLabel: "Send", sendDisabled: false, sending: false,
};
const render = (variant, extra = {}) => renderToStaticMarkup(h(ComposerInput, { ...props, variant, ...extra }));

test("forward status separates sent and pending targets in both languages", () => {
  applyAppLanguage("zh-CN");
  assert.equal(forwardNotice({ sent: 2, queued: 1 }), "已发送到 2 个会话，1 个待发送");
  assert.equal(forwardNotice({ sent: 0, queued: 1 }), "待发送至 1 个会话");
  assert.equal(forwardNotice({ sent: 0, queued: 0 }), "");
  applyAppLanguage("en");
  assert.equal(forwardNotice({ sent: 1, queued: 0 }), "Sent to 1 chat");
  assert.equal(forwardNotice({ sent: 2, queued: 1 }), "Sent to 2 · 1 pending");
});

test("all composers share one label, border and submit button without taking focus", () => {
  for (const variant of ["chat", "assistant", "scope", "private"]) {
    const withMenu = ["chat", "assistant"].includes(variant);
    const html = render(variant, withMenu ? { attach } : {});
    assert.equal(html.match(/<textarea/g)?.length, 1);
    assert.equal(html.match(/class="field-outline"/g)?.length, 1);
    assert.equal(html.match(/type="submit"/g)?.length, 1);
    assert.doesNotMatch(html, /autofocus/i);
    assert.equal(html.includes('aria-expanded="true"'), withMenu);
    assert.equal(html.includes("composer-plus"), withMenu);
    assert.equal(html.includes("composer-tools"), variant === "assistant");
    assert.equal(html.includes('spellCheck="false"'), variant === "private");
  }
});

test("a pending send locks immediately without flashing a spinner", () => {
  const html = render("assistant", { attach, sending: true });
  assert.match(html, /<button[^>]*type="submit"[^>]*disabled=""[^>]*aria-busy="true"/);
  assert.doesNotMatch(html, /preview-spinner/);
});

test("a compact label leaves the full accessible name and a matching outline", () => {
  const html = render("assistant", { attach, label: "Ask with web search", shortLabel: "Search" });
  assert.match(html, /<textarea[^>]*aria-label="Ask with web search"/);
  assert.equal(html.match(/class="composer-label-short">Search</g)?.length, 2);
  assert.equal(html.match(/class="composer-label-full">Ask with web search</g)?.length, 2);
});

test("the assistant composer keeps web search beside send without a reasoning control", () => {
  for (const language of ["en", "zh-CN"]) {
    applyAppLanguage(language);
    for (const enabled of [false, true]) {
      const html = render("assistant", { attach, children:
        h(WebSearchButton, { enabled, supported: true, attached: false, busy: false, onToggle() {} }),
      });
      assert.ok(html.includes('aria-pressed="' + enabled + '"'));
      assert.doesNotMatch(html, /role="slider"|type="range"|builtin-effort|Thinking effort|思考强度/);
    }
  }
});

test("assistant model chooser lists one vendor's live choices above the remaining weekly quota", () => {
  applyAppLanguage("en");
  const quota = { used_percent: 27, remaining_percent: 73, reset_at: "2026-12-28T00:00:00+08:00", default_model: "b", models: [
    { family: "openai", name: "Active model", id: "a" }, { family: "gemini", name: "Other vendor", id: "b" },
  ] };
  const render = (selection, data = quota) => renderToStaticMarkup(h(AssistantModelChoices, {
    quota: data, selection, disabled: false, select() {},
  }));
  const html = render({ provider: "managed_openai", model: "a" });
  assert.equal(html.match(/type="radio"/g)?.length, 4);
  assert.match(html, /ai-provider-tabs.*OpenAI.*aria-pressed="true".*Active model.*Shared weekly quota remaining.*73%/);
  assert.doesNotMatch(html, /role="slider"|effort-button/);
  assert.doesNotMatch(html, /Other vendor/);
  assert.match(render(undefined), /Other vendor · Default/);
  assert.match(render(undefined, { ...quota, models: [] }), /No models available/);
  assert.match(render(undefined, { ...quota, ai_allowed: false }), /not authorized/);
});

test("weekly quota bars use Gateway integers even when rounded usage hides charges or a small balance", () => {
  applyAppLanguage("zh-CN");
  const render = fields => renderToStaticMarkup(h(AssistantModelChoices, {
    quota: { reset_at: "2027-01-04T00:00:00+08:00", models: [], ...fields }, disabled: false, select() {},
  }));
  for (const [used_percent, remaining_percent] of [[0, 100], [0, 99], [100, 1], [100, 0]]) {
    const html = render({ used_percent, remaining_percent, exhausted: remaining_percent === 0 });
    assert.ok(html.includes(`<strong>${remaining_percent}%</strong>`));
    assert.ok(html.includes(`value="${remaining_percent}" aria-label="共享周额度剩余" aria-valuetext="${remaining_percent}%"`));
    assert.equal(html.includes("本周共享额度已用完"), remaining_percent === 0);
    assert.doesNotMatch(html, /Zibblu 周额度/);
  }
  const held = render({ remaining_percent: 1, reservation_pending: true,
    product_remaining_percent: 0, product_reservation_pending: true, exhausted: true });
  assert.match(held, /共享周额度剩余.*1%.*Zibblu 周额度剩余.*0%.*待结算/);
  assert.doesNotMatch(held, /已用完/);
  const legacy = render({ used_percent: 100, product_percent: 0, exhausted: true });
  assert.match(legacy, /共享周额度剩余.*未知.*Zibblu 周额度剩余.*未知/);
  assert.doesNotMatch(legacy, /<progress|\d+%|已用完/);
});

test("a web search stays unavailable when a chat is attached or the provider is busy or unsupported", () => {
  applyAppLanguage("en");
  const button = (overrides = {}) => renderToStaticMarkup(h(WebSearchButton, {
    enabled: false, supported: true, attached: false, busy: false, onToggle() {}, ...overrides,
  }));
  for (const blocked of [{ attached: true }, { busy: true }, { supported: false }]) {
    assert.match(button(blocked), /aria-pressed="false" aria-disabled="true"/);
  }
  assert.match(button({ enabled: true }), /aria-pressed="true" aria-disabled="false"/);
  assert.match(button({ attached: true }), /Detach chats to search the web/);
});

test("historical sources stay collapsed and contain only distinct HTTP links", () => {
  const renderSources = sources => renderToStaticMarkup(h(WebSources, { sources }));
  const rejected = ["file:///sample", "javascript:void(0)", "https://name@example.org/"]
    .map(url => ({ title: "Rejected", url }));
  assert.equal(renderSources(undefined), "");
  assert.equal(renderSources(rejected), "");
  const html = renderSources([
    { url: "https://example.org", title: "Example" },
    { url: "https://example.org/", title: "Duplicate" },
    { url: "https://example.net/", title: "" },
    ...rejected,
  ]);
  assert.match(html, /<details class="assistant-sources"><summary>/);
  assert.equal(html.match(/<li>/g)?.length, 2);
  assert.match(html, />Example<\/bdi>/);
  assert.match(html, />example.net<\/bdi>/);
  assert.doesNotMatch(html, /Rejected|Duplicate|<img/);
});

test("sent local files and the first static chat card precede the question in selection order", () => {
  applyAppLanguage("zh-CN");
  const sender = { id: "own", handle: "Self" };
  const files = [
    { id: "a", name: "报价.pdf", size: 2300, has_thumbnail: false },
    { id: "b", name: "外观.png", size: 1298, has_thumbnail: true },
  ];
  const chats = [{ id: "2", name: "研发组" }, { id: "1", name: "产品组" }, { id: "3", name: "待办" }];
  const display = (items, builtin = true) => renderToStaticMarkup(h(AiPromptBubble, {
    sender, builtin, prompt: { id: "p", conversation_id: "c", prompt_text: "帮我比较", provider: "managed_openai", ...items },
  }));
  const html = display({ files, chats });
  const order = ["chat-file-card", "报价.pdf", "media-tile", "外观.png", "ai-chat-stack", "研发组", "帮我比较"];
  let position = -1;
  for (const key of order) {
    position = html.indexOf(key, position + 1);
    assert.ok(position >= 0, key);
  }
  assert.match(html, /data-tone="pdf"/);
  const stack = html.slice(html.indexOf("ai-chat-stack"), html.indexOf("ai-prompt-bubble"));
  assert.match(stack, /3 个会话/);
  assert.equal(stack.match(/ai-chat-back/g)?.length, 2);
  assert.doesNotMatch(stack, /button|tabindex|role="tab"|carousel|产品组|待办/i);
  const single = display({ chats: chats.slice(0, 1) });
  assert.match(single, /研发组/);
  assert.doesNotMatch(single, /ai-chat-back/);
  assert.doesNotMatch(display({}), /ai-chat-stack|chat-file-card|media-tile/);
  assert.match(display({ files }, false), /报价.pdf.*帮我比较.*仅自己可见/);
});
