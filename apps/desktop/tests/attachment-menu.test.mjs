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
const { attachmentChoices, AttachedChat, BuiltinAssistant, threadPromptIds } = await vite.ssrLoadModule("/src/builtin-assistant.tsx");
const { People } = await vite.ssrLoadModule("/src/common.tsx");
const { captureMenuTarget, menuItemName, MenuItems, moveMenuFocus } = await vite.ssrLoadModule("/src/context-menu.tsx");
const { builtinAssistantId } = await vite.ssrLoadModule("/src/ai-api.ts");
const { applyAppLanguage } = await vite.ssrLoadModule("/src/locale.ts");
test("an open or long-pressed menu expires with the message or its available file actions", () => {
  const row = { dataset: { menuState: "40:ready" }, contains: target => target === anchor };
  const anchor = { isConnected: true, closest: () => row };
  const message = captureMenuTarget(anchor);
  assert.equal(message(), true);
  row.dataset.menuState = "40:recalled";
  assert.equal(message(), false);
  row.dataset.menuState = "41:downloading";
  const transfer = captureMenuTarget(anchor);
  assert.equal(transfer(), true);
  row.dataset.menuState = "41:local";
  assert.equal(transfer(), false);
  const downloaded = captureMenuTarget(anchor);
  anchor.isConnected = false;
  assert.equal(downloaded(), false);
  const toolbar = { isConnected: true, closest: () => null };
  const normal = captureMenuTarget(toolbar);
  assert.equal(normal(), true);
  toolbar.isConnected = false;
  assert.equal(normal(), false);
});

const me = { id: "own", handle: "Rowan" };
const a = { id: "first", handle: "Maya" }, b = { id: "second", handle: "Alex" };
const chat = (id, title, ...members) => ({
  id, title, members: [me, ...members],
  get preview() { throw new Error("Message content must not be used for disambiguation"); },
});

test("a lone chat keeps its name, duplicate ids collapse and the assistant is never offered", () => {
  const group = chat("group", "Film Club", a, b);
  const options = attachmentChoices([group, group, chat(builtinAssistantId, "Film Club")], me.id, {});
  assert.deepEqual([...options.values()], [{ id: "group", label: "Film Club" }]);
  const chip = renderToStaticMarkup(h(AttachedChat, { chat: options.get("group"), busy: false, remove() {} }));
  assert.doesNotMatch(chip, /<small|Maya|Alex/);
});

test("duplicate remarks distinguish direct chats from groups in menus, chips and removal names", () => {
  const chats = [chat("a", null, a), chat("b", null, b), chat("c", "社团", a, b)];
  for (const lang of ["zh-CN", "en"]) {
    applyAppLanguage(lang);
    const options = attachmentChoices(chats, me.id, { first: "社团", second: "社团" });
    assert.equal(options.get("a").detail, "@Maya");
    assert.equal(options.get("b").detail, "@Alex");
    assert.match(options.get("c").detail, lang === "en" ? /Group of 3/ : /群聊 · 3 人/);
    const items = [...options.values()].map((item, index) => ({ ...item, checked: !index, action() {} }));
    const menu = MenuItems({ items, choose() {} });
    assert.deepEqual(menu.map(element => element.key), ["a", "b", "c"]);
    const html = renderToStaticMarkup(menu);
    assert.equal(html.match(/role="menuitemcheckbox"/g)?.length, 3);
    assert.equal(html.match(/aria-checked="true"/g)?.length, 1);
    for (const item of items) {
      const chip = renderToStaticMarkup(h(AttachedChat, { chat: item, busy: false, remove() {} }));
      const name = menuItemName(item);
      assert.ok(html.includes('aria-label="' + name + '"'));
      assert.ok(chip.includes('aria-label="' + (lang === "en" ? "Remove " : "移除 ") + name + '"'));
      for (const view of [chip, html]) assert.ok(view.includes('<small dir="auto">' + item.detail + '</small>'));
    }
  }
});

test("only matching member descriptions receive short numbers, stable across activity reorder", () => {
  const title = "海边摄影".repeat(20);
  const groups = [chat("c", title, a), chat("a", title, a), chat("b", title, b)];
  const options = attachmentChoices(groups, me.id, {});
  const reordered = attachmentChoices([...groups].reverse(), me.id, {});
  assert.deepEqual([...options.keys()], ["c", "a", "b"]);
  assert.match(options.get("a").detail, /Maya #1$/);
  assert.match(options.get("c").detail, /Maya #2$/);
  assert.match(options.get("b").detail, /Alex$/);
  for (const [id, item] of options) assert.deepEqual(item, reordered.get(id));
  assert.doesNotMatch(menuItemName(options.get("a")), /Rowan/);
});

test("same-name groups with the same first two members prefer their distinctive members", () => {
  const first = chat("a", "Film Club", a, b, { id: "m", handle: "Martin" });
  const second = chat("b", "Film Club", a, b, { id: "s", handle: "Sonia" });
  const options = attachmentChoices([first, second], me.id, { m: "Marty" });
  assert.match(options.get("a").detail, /Marty/);
  assert.match(options.get("b").detail, /Sonia/);
  for (const choice of options.values()) assert.doesNotMatch(choice.detail, /#/);
  assert.deepEqual(first.members.map(user => user.id), ["own", "first", "second", "m"]);
});

test("long menus scroll only their own panel and keep enabled targets fully visible on wrap and jumps", () => {
  const panel = {
    scrollTop: 0, clientHeight: 112, scrollHeight: 0, ownerDocument: { activeElement: null },
    querySelectorAll(selector) {
      assert.equal(selector, "button:not(:disabled)");
      return rows.filter(row => !row.disabled);
    },
  };
  const rows = Array.from({ length: 40 }, (_, i) => {
    const offsetTop = panel.scrollHeight;
    const offsetHeight = i % 2 ? 32 : 52;
    panel.scrollHeight += offsetHeight;
    return { offsetTop, offsetHeight, disabled: [0, 2, 39].includes(i),
      focus(options) {
        assert.equal(options.preventScroll, true);
        panel.ownerDocument.activeElement = this;
      },
    };
  });
  for (const [key, expected] of [
    ["Home", 1], ["ArrowDown", 3], ["End", 38], ["ArrowDown", 1], ["ArrowUp", 38],
    ["ArrowUp", 37], ["Home", 1],
  ]) {
    moveMenuFocus(panel, key);
    const active = panel.ownerDocument.activeElement;
    assert.equal(active, rows[expected]);
    assert.ok(active.offsetTop >= panel.scrollTop);
    assert.ok(active.offsetTop + active.offsetHeight <= panel.scrollTop + panel.clientHeight);
  }
});

test("right-click then keyboard has independent focus, danger and high-contrast styles without a Tab prerequisite", async () => {
  const { code } = await vite.transformRequest("/src/style.css?direct");
  assert.match(code, /\.app-menu\s*\{[^}]*max-height:\s*calc\(100dvh - 16px\)[^}]*overflow:\s*auto/);
  assert.match(code, /^\.app-menu\[data-navigation="keyboard"\] button:enabled:focus::before\s*\{[^}]*outline:\s*2px solid currentColor/m);
  assert.match(code, /^\.app-menu\[data-navigation="keyboard"\] button\.danger:enabled:focus,[^{]*\{[^}]*--menu-row-highlight:\s*var\(--danger-bg\)/m);
  assert.match(code, /@media \(forced-colors: active\)\s*\{\s*\.app-menu\[data-navigation="keyboard"\] button:enabled:focus::before,[^{]*\{[^}]*outline:\s*2px solid Highlight/);
});

test("the assistant heading uses the account remark or the localized assistant name", () => {
  function render(remark) {
    const props = { server: "", own: { id: "me" }, assistants: [], chats: [], prompts: [],
      replies: [], jobs: [], ready: true, hidden: new Set(), recalled: new Set() };
    return renderToStaticMarkup(h(People.Provider, { value: { remarks: { [builtinAssistantId]: remark } } },
      h(BuiltinAssistant, props)));
  }
  applyAppLanguage("zh-CN");
  try {
    assert.match(render("我的助手"), /class="chat-title" title="我的助手">我的助手<\/span>/);
    assert.match(render("  "), /class="chat-title" title="Zibblu 助手">Zibblu 助手<\/span>/);
  } finally {
    applyAppLanguage("en");
  }
  assert.match(render(), /class="chat-title" title="Zibblu Assistant">Zibblu Assistant<\/span>/);
});

test("assistant history keeps earlier, saved and temporary prompts separate", () => {
  const data = { threads: [{ id: "A", prompts: ["p1"] }, { id: "B", prompts: ["p2"] }], prompts: [{ id: "temp" }] };
  const rows = ["legacy", "p1", "p2"];
  assert.deepEqual([...threadPromptIds(data, { id: "A" }, rows)], ["p1"]);
  assert.deepEqual([...threadPromptIds(data, { id: "" }, rows)], ["legacy"]);
  assert.deepEqual([...threadPromptIds(data, { id: "tmp", temporary: true }, rows)], ["temp"]);
  assert.equal(threadPromptIds(data, { id: "new" }, rows).size, 0);
});
