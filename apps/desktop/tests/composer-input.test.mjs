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
const { ThinkingEffort, effortPosition } = await vite.ssrLoadModule("/src/thinking-effort.tsx");
const { AssistantModelChoices, modelEfforts } = await vite.ssrLoadModule("/src/builtin-assistant.tsx");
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

test("effort slider clamps captured drags, snaps near stops and tracks model levels", () => {
  assert.equal(effortPosition(-1, 2), 0);
  assert.equal(effortPosition(3, 2), 2);
  assert.equal(effortPosition(.5, 2), 1);
  assert.equal(effortPosition(.99, 0), 0);
  assert.equal(effortPosition(.4, 5), 2);
  assert.ok(effortPosition(.49, 2) > .98);
});

test("thinking controls show real provider levels and no controls for unsupported models", () => {
  const display = (efforts, effort) => renderToStaticMarkup(h(ThinkingEffort, { efforts, effort, busy: false, save() {} }));
  assert.equal(display([], null), "");
  applyAppLanguage("en");
  const openai = display(["low", "medium", "high"], "medium");
  assert.match(openai, /Thinking effort · Medium/);
  assert.match(openai, /<output[^>]*>Thinking effort · Medium<\/output>.*role="slider"/);
  assert.match(openai, /role="slider".*aria-valuemax="3".*aria-valuenow="2".*aria-valuetext="Medium"/);
  assert.doesNotMatch(openai, /Instant|type="range"/);
  applyAppLanguage("zh-CN");
  const deepseek = display(["low", "high", "max"], "high");
  assert.match(deepseek, /思考强度 · 高/);
  assert.match(deepseek, /<output[^>]*>思考强度 · 高<\/output>.*role="slider"/);
  assert.equal(deepseek.match(/<i /g)?.length, 3);
  assert.match(deepseek, /aria-valuetext="高"/);
  assert.match(display(["low", "high", "max"], "max"), /aria-valuetext="最高"/);
  assert.doesNotMatch(deepseek, /即时|>中</);
});

test("assistant model chooser lists one vendor's live choices above the shared weekly usage", () => {
  applyAppLanguage("en");
  const quota = { used_percent: 27, reset_at: "2026-12-28T00:00:00+08:00", default_model: "b", models: [
    { family: "openai", name: "Active model", id: "a" }, { family: "gemini", name: "Other vendor", id: "b" },
  ] };
  const render = (selection, data = quota) => renderToStaticMarkup(h(AssistantModelChoices, {
    quota: data, selection, disabled: false, select() {},
  }));
  const html = render({ provider: "managed_openai", model: "a" });
  assert.equal(html.match(/type="radio"/g)?.length, 4);
  assert.match(html, /ai-provider-tabs.*OpenAI.*aria-pressed="true".*Active model.*Weekly usage.*27%/);
  assert.match(html, /default thinking effort/);
  assert.doesNotMatch(html, /Other vendor/);
  assert.match(render(undefined), /Other vendor · Default/);
  assert.match(render(undefined, { ...quota, models: [] }), /No models available/);
  assert.match(render(undefined, { ...quota, ai_allowed: false }), /not authorized/);
});

test("only supported effort levels are selectable and default omits the Gateway field", () => {
  assert.deepEqual(modelEfforts(undefined), []);
  assert.deepEqual(modelEfforts({}), []);
  assert.deepEqual(modelEfforts({ reasoning_efforts: ["max", "custom"] }), ["auto", "max", "custom"]);
  assert.deepEqual(modelEfforts({ reasoning_efforts: ["high", "low", "high", "max"] }), ["auto", "high", "low", "max"]);
  assert.deepEqual(modelEfforts({ reasoning_efforts: ["none", "medium"] }), ["auto", "none", "medium"]);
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
  assert.match(button({ attached: true }), /Remove chats and files to search the web/);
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
