import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const root = new URL("../src-tauri/", import.meta.url);
const read = path => JSON.parse(readFileSync(new URL(path, root), "utf8"));

test("the packaged WebView uses local content and the native IPC connection", () => {
  const { csp, devCsp, capabilities, assetProtocol, dangerouslyDisableAssetCspModification } =
    read("tauri.conf.json").app.security;
  const directives = new Map();
  for (const part of csp.split(";")) {
    const [name, ...values] = part.trim().split(/\s+/);
    assert.ok(!directives.has(name), `duplicate CSP directive: ${name}`);
    directives.set(name, values.sort());
  }
  assert.deepEqual(directives, new Map([
    ["default-src", ["'self'"]],
    ["connect-src", ["http://ipc.localhost", "ipc:"]],
    ["img-src", ["'self'", "blob:", "data:", "http://zibblu-media.localhost", "zibblu-media:"]],
    ["media-src", ["'self'", "blob:", "http://zibblu-media.localhost", "zibblu-media:"]],
    ["style-src", ["'self'", "'unsafe-inline'"]],
    ["object-src", ["'none'"]],
    ["base-uri", ["'none'"]],
    ["frame-src", ["'none'"]],
  ]));
  assert.ok(!devCsp && !capabilities && !assetProtocol?.enable && !dangerouslyDisableAssetCspModification);
  for (const name of readdirSync(root).filter(name => /^tauri\..+\.conf\.json$/.test(name))) {
    assert.equal(read(name).app?.security, undefined, name);
  }
});

test("capabilities expose local events and bounded window controls", () => {
  const windows = {
    main: "main",
    settings: "settings",
    "add-server": "add-server",
    "chat-window": "chat-*",
    "image-viewer": "image-viewer",
    "private-invitation": "private-invitation",
  };
  const platforms = { settings: ["windows", "linux"], "add-server": ["windows", "linux"], "private-invitation": ["windows"], "chat-window": ["windows", "linux"],
    "image-viewer": ["windows", "linux"] };
  const directory = new URL("capabilities/", root);
  const files = readdirSync(directory).sort();
  assert.deepEqual(files, Object.keys(windows).map(id => `${id}.json`).sort());
  const windowControls = new Set([
    "close", "destroy", "is-fullscreen", "is-maximized", "minimize", "set-fullscreen",
    "start-dragging", "toggle-maximize", "internal-toggle-maximize",
  ].map(name => `core:window:allow-${name}`));

  for (const file of files) {
    const rule = read(`capabilities/${file}`);
    assert.equal(file, `${rule.identifier}.json`);
    assert.deepEqual(rule.windows, [windows[rule.identifier]]);
    assert.deepEqual(rule.platforms, platforms[rule.identifier]);
    assert.equal(rule.webviews, undefined);
    assert.equal(rule.remote, undefined);
    assert.notEqual(rule.local, false);
    for (const permission of rule.permissions) {
      const events = permission === "core:event:allow-listen" || permission === "core:event:allow-unlisten";
      assert.ok(events ||
        (["main", "settings"].includes(rule.identifier) && permission === "core:app:allow-version") ||
        (rule.identifier !== "private-invitation" && windowControls.has(permission)),
      `${file}: unexpected permission ${permission}`);
    }
  }
});
