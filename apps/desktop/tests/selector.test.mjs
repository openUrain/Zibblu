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

test("the enhanced picker uses a light track and a white selected surface without extra marks", async () => {
  const { code } = await vite.transformRequest("/src/selector.css?direct");
  assert.match(code, /@supports[^{}]*base-select[^{}]*::picker\(select\)[^{}]*::checkmark/);
  assert.match(code, /option::checkmark\s*\{[^}]*display:\s*none/);
  assert.doesNotMatch(code, /option[^{}]*::(before|after)|[✓✔]/);
  assert.match(code, /&::picker\(select\)\s*\{[^}]*background-color:\s*var\(--soft\)/);
  assert.match(code, /& option\s*\{[^}]*color:\s*var\(--muted\)/);
  assert.match(code, /option:checked\s*\{[^}]*background-color:\s*var\(--panel\)[^}]*color:\s*var\(--ink\)[^}]*font-weight:\s*600/);
  assert.match(code, /option:enabled:focus-visible\s*\{[^}]*outline:/);
  assert.match(code, /forced-colors:\s*active/);
  assert.match(code, /prefers-reduced-motion:\s*no-preference/);
  assert.match(code, /overflow-wrap:\s*anywhere/);
});
