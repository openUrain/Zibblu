import assert from "node:assert/strict";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement as h, createRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

const vite = await createServer({
  root: fileURLToPath(new URL("../", import.meta.url)),
  configFile: false, server: { watch: null, ws: false }, appType: "custom",
});
after(() => vite.close());
const { Selector } = await vite.ssrLoadModule("/src/selector.tsx");

test("changing file filter language preserves one native control, its ref and the selected file type", () => {
  const ref = createRef();
  const onChange = () => {};
  for (const lang of ["zh-CN", "en", "zh-CN"]) {
    const [label, all, file, folder] = lang === "en"
      ? ["File type", "All types", "Files", "Folders"] : ["文件类型", "所有类型", "文件", "文件夹"];
    const options = [
      h("option", { key: "all", value: "" }, all),
      h("option", { key: "file", value: "file" }, file),
      h("option", { key: "folder", value: "folder" }, folder),
    ];
    const select = Selector({
      ref, value: "file", lang, onChange, children: options, "aria-label": label, className: "compact",
    });
    assert.equal(select.type, "select");
    assert.equal(select.key, null);
    assert.equal(select.props.ref, ref);
    assert.equal(select.props.onChange, onChange);
    assert.equal(select.props.children, options);
    const html = renderToStaticMarkup(select);
    assert.equal(html.match(/<select\b/g)?.length, 1);
    assert.equal(html.match(/ selected=/g)?.length, 1);
    assert.ok(html.includes(`aria-label="${label}"`));
    assert.ok(html.includes(`value="file" selected="">${file}</option>`));
    assert.match(html, /class="zibblu-selector compact"/);
    assert.doesNotMatch(html, /<button|role=|tabindex=|[✓✔]/i);
  }
});

test("native validation, disabled options, listbox mode and long dialog labels stay intact", () => {
  const long = "校刊编辑部".repeat(30);
  const select = h(Selector, {
    "aria-label": "分享目标", "aria-describedby": "detail", dir: "rtl",
    multiple: true, size: 4, required: true, defaultValue: ["a", "b"],
  }, h("optgroup", { label: "工作" },
    h("option", { value: "a" }, long),
    h("option", { value: "b" }, "ملفات"),
    h("option", { value: "c", disabled: true }, "Unavailable")));
  const html = renderToStaticMarkup(h("dialog", { open: true }, select));
  assert.match(html, /<dialog[^>]*><select[^>]*aria-label="分享目标"/);
  assert.match(html, /aria-describedby="detail"/);
  for (const attribute of ['dir="rtl"', 'multiple=""', 'size="4"', 'required=""', '<optgroup label="工作">', long, "ملفات"]) {
    assert.ok(html.includes(attribute), attribute);
  }
  assert.match(html, /<option[^>]* disabled=""[^>]*>Unavailable/);
  assert.equal(html.match(/ selected=/g)?.length, 2);
  assert.match(renderToStaticMarkup(h(Selector, { disabled: true })), /<select[^>]* disabled=""/);
  // Temporary saving state must not blur a focused field by disabling it.
  const pending = Selector({ "aria-disabled": true });
  assert.equal(pending.props.disabled, undefined);
  assert.equal(pending.props["aria-disabled"], true);
});

test("only an open picker consumes Escape propagation, preserving native actions and IME", t => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "CSS");
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, "CSS", previous);
    else Reflect.deleteProperty(globalThis, "CSS");
  });
  let supported = true;
  Object.defineProperty(globalThis, "CSS", {
    configurable: true, value: { supports: rule => supported && rule === "selector(select:open)" },
  });
  const keys = [];
  const { onKeyDown } = Selector({ onKeyDown: event => keys.push(event.key) }).props;
  function press(key, open, isComposing = false) {
    let stopped = false;
    onKeyDown({
      key, nativeEvent: { isComposing },
      currentTarget: { matches: rule => {
        assert.ok(supported);
        assert.equal(rule, ":open");
        return open;
      } },
      preventDefault: () => assert.fail("Native picker behavior must remain available"),
      stopPropagation: () => { stopped = true; },
    });
    return stopped;
  }
  assert.equal(press("Escape", true), true);
  assert.equal(press("Escape", false), false);
  assert.equal(press("Escape", true, true), false);
  const nativeKeys = ["Enter", "Tab", " ", "ArrowDown", "Home", "End", "简"];
  for (const key of nativeKeys) assert.equal(press(key, true), false);
  supported = false;
  assert.equal(press("Escape", true), false);
  assert.deepEqual(keys, ["Escape", "Escape", "Escape", ...nativeKeys, "Escape"]);
});

test("the GameLedger picker preserves native selection, checkmarks and keyboard focus", async () => {
  const { code } = await vite.transformRequest("/src/selector.css?direct");
  assert.match(code, /@supports[^{}]*base-select[^{}]*::picker\(select\)[^{}]*::checkmark/);
  assert.match(code, /option::checkmark\s*\{[^}]*order:\s*1[^}]*margin-inline-start:\s*auto/);
  assert.match(code, /&::picker\(select\)\s*\{[^}]*padding:\s*6px[^}]*border-radius:\s*10px/);
  assert.match(code, /& option\s*\{[^}]*padding:\s*9px 12px[^}]*border-radius:\s*7px/);
  assert.match(code, /option:checked\s*\{[^}]*background-color:\s*var\(--menu-selected\)[^}]*color:\s*var\(--menu-selected-text\)/);
  assert.match(code, /option:enabled:focus-visible\s*\{[^}]*outline:/);
  assert.match(code, /forced-colors:\s*active/);
  assert.match(code, /prefers-reduced-motion:\s*no-preference/);
  assert.match(code, /overflow-wrap:\s*anywhere/);
});

test("clicks and touch clear keyboard rings until the next Tab, even when a dialog traps Tab", async () => {
  const events = new EventTarget();
  const flags = new Set();
  events.documentElement = {
    setAttribute: name => flags.add(name),
    removeAttribute: name => flags.delete(name),
  };
  const previous = globalThis.document;
  try {
    globalThis.document = events;
    await vite.ssrLoadModule("/src/keyboard-focus.ts");
    const tab = (options = {}) => events.dispatchEvent(Object.assign(new Event("keydown"), { key: "Tab" }, options));
    tab();
    assert.equal(flags.has("data-tab-focus"), true);
    for (const pointerType of ["mouse", "touch", "pen"]) {
      events.dispatchEvent(Object.assign(new Event("pointerdown"), { pointerType }));
      events.dispatchEvent(Object.assign(new Event("keydown"), { key: "a" }));
      tab({ ctrlKey: true });
      assert.equal(flags.has("data-tab-focus"), false);
      tab({ shiftKey: true });
      assert.equal(flags.has("data-tab-focus"), true);
    }
  } finally {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  }
});

test("composite controls only draw keyboard outlines during Tab navigation", async () => {
  for (const [sheet, selector] of [
    ["ai", ".builtin-effort-popover:focus-visible"],
    ["nearby-devices", ".nearby-tile:has(input:focus-visible)"],
    ["profile", ".profile-swatch:has(input:focus-visible)"],
    ["video-trimmer", ".trim-fade-grip:focus-visible::before"],
  ]) {
    const { code } = await vite.transformRequest("/src/" + sheet + ".css?direct");
    assert.ok(code.includes(":where(html[data-tab-focus]) " + selector), selector);
  }
});
