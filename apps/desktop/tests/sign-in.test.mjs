import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

Object.defineProperty(globalThis, "navigator", {
  configurable: true, value: { userAgent: "Windows", platform: "Win32", language: "en" },
});
const bridge = { metadata: { currentWindow: { label: "main" } } };
globalThis.window = { matchMedia: () => ({ matches: false }), __TAURI_INTERNALS__: bridge };
const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { accountKey, AccountPicker, SavedIdentity, signInChoices } = await vite.ssrLoadModule("/src/account-picker.tsx");
const { api } = await vite.ssrLoadModule("/src/api.ts");
const { actions, savedLabel } = await vite.ssrLoadModule("/src/locale.ts");

test("a saved language choice is confirmed in the destination language before the event arrives", () => {
  assert.equal(actions.saved, "Saved");
  assert.equal(savedLabel("zh-CN"), "已保存");
  assert.equal(savedLabel("en"), "Saved");
  assert.equal(actions.saved, "Saved");
});
const home = "https://studio.example";
const saved = [
  { server: home, user: { id: "user1", handle: "open_135791357" }, display_name: "Alex" },
  { server: home + "/", user: { id: "user2", handle: "open_024680246" }, display_name: "小蓝" },
  { server: home + ":8443", user: { id: "user1", handle: "open_135791357" }, display_name: "Alex" },
];

test("only the current server switches from first sign-in to the account picker", () => {
  const empty = signInChoices(saved, "https://new.example", true, false);
  assert.deepEqual(empty, { serverAccounts: [], picking: false, addingAccount: false, localAccounts: [] });
  const options = signInChoices(saved, "https://STUDIO.example:443/", true, false);
  assert.equal(options.picking, true);
  assert.equal(options.addingAccount, false);
  assert.deepEqual(options.serverAccounts, saved.slice(0, 2));
  assert.deepEqual(options.localAccounts, []);
  assert.notEqual(accountKey(saved[0]), accountKey(saved[2]));
  const html = renderToStaticMarkup(createElement(AccountPicker, { accounts: options.serverAccounts, official: home }));
  assert.match(html, /Continue as 小蓝/);
  assert.match(html, /<strong dir="auto">小蓝<\/strong>/);
  assert.match(html, /Forget Alex/);
  assert.match(html, /Add account/);
  assert.doesNotMatch(html, /:8443|type="password"|open_\d+/);
});

test("a legacy saved card without a nickname never falls back to its public ID", () => {
  const account = { server: home, user: saved[0].user };
  const html = renderToStaticMarkup(createElement(AccountPicker, { accounts: [account], official: home }));
  assert.match(html, /Continue as Saved account/);
  assert.doesNotMatch(html, /open_\d+/);
});

test("only Add account may suggest local identities, without any password field in the identity row", () => {
  const options = signInChoices(saved, home, false, false);
  assert.equal(options.picking, false);
  assert.equal(options.addingAccount, true);
  assert.deepEqual(options.localAccounts, saved.slice(0, 2));
  assert.deepEqual(signInChoices(saved, home, false, true).localAccounts, []);
  for (const invalid of [home + "/other", home + "?q", "https://name@studio.example", "invalid"]) {
    assert.deepEqual(signInChoices(saved, invalid, false, false).localAccounts, []);
  }
  const html = renderToStaticMarkup(createElement(SavedIdentity, { account: saved[0] }));
  assert.match(html, /Saved on this device/);
  assert.match(html, /Use password/);
  assert.doesNotMatch(html, /<input/);
});

test("a lost utility dispatch retries the same destination exactly once", async () => {
  const calls = [];
  bridge.invoke = async (name, args) => {
    calls.push([name, args]);
    if (calls.length === 1) throw "runtime error: failed to send message to the webview";
  };
  await api.openUtility("add-server");
  const call = ["open_utility", { tool: "add-server", assistants: false }];
  assert.deepEqual(calls, [call, call]);
});

test("a recurring bridge error is translated, while session errors are never retried", async () => {
  let attempts = 0;
  bridge.invoke = async (_, args) => {
    assert.deepEqual(args, { tool: "settings", assistants: true });
    attempts++;
    throw new Error("runtime error: failed to receive message from webview");
  };
  await assert.rejects(api.openUtility("settings", true), /Could not open the window/);
  assert.equal(attempts, 2);
  const denied = { expired: true, message: "Sign in again." };
  bridge.invoke = async () => { attempts++; throw denied; };
  await assert.rejects(api.openUtility("settings"), error => error === denied);
  assert.equal(attempts, 3);
});

test("registration and recovery use short feedback for Unicode length limits", async () => {
  const { newPasswordIssue } = await vite.ssrLoadModule("/src/account-recovery.tsx");
  assert.match(newPasswordIssue("𝒜".repeat(11)), /12 characters/);
  assert.equal(newPasswordIssue("𝒜".repeat(12)), "");
  assert.equal(newPasswordIssue("界".repeat(85) + "x"), "");
  assert.equal(newPasswordIssue("界".repeat(86)), "This password is too long.");
});
