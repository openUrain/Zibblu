import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

globalThis.window = {
  matchMedia: () => ({ matches: false }),
  __TAURI_INTERNALS__: { metadata: { currentWindow: { label: "main" } }, convertFileSrc: id => "mock:" + id },
};
const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { ServerClockOffset } = await vite.ssrLoadModule("/src/common.tsx");
const { SharedFile } = await vite.ssrLoadModule("/src/files.tsx");
const { MediaViewer } = await vite.ssrLoadModule("/src/chat-media.tsx");

const file = { id: "attachment", kind: "file", name: "map.pdf", size: 1234 };
const message = { seq: 7, attachment: file, expires_at: Date.now() - 300_000 };

test("a file card uses the same expiry decision as the chat menu when the device clock is ahead", () => {
  const render = expired => renderToStaticMarkup(createElement(SharedFile, { message, expired }));
  assert.match(render(false), /aria-disabled="false"/);
  assert.match(render(true), /aria-disabled="true"/);
});

function renderMedia(offset, overrides = {}, options = {}) {
  return renderToStaticMarkup(createElement(ServerClockOffset.Provider, { value: offset },
    createElement(MediaViewer, {
      message: { ...message, attachment: { ...file, name: "map.jpg" }, ...overrides },
      transfers: [], hidden: new Set(), recalled: new Set(), ...options,
    })));
}

test("media expiry follows server time for both fast and slow device clocks", () => {
  assert.match(renderMedia(-900_000), /media-viewer-stage/);
  assert.doesNotMatch(renderMedia(900_000, { expires_at: Date.now() + 300_000 }), /media-viewer-stage/);
  assert.doesNotMatch(renderMedia(0), /media-viewer-stage/);
});

test("a verified local copy survives expiry but cannot bypass recall or local hiding", () => {
  const local = { local_file: true, expired: "file" };
  assert.match(renderMedia(0, local), /media-viewer-stage/);
  assert.doesNotMatch(renderMedia(0, local, { recalled: new Set([message.seq]) }), /media-viewer-stage/);
  assert.doesNotMatch(renderMedia(0, local, { hidden: new Set([message.seq]) }), /media-viewer-stage/);
});
