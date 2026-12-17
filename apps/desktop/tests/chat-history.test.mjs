import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null }, appType: "custom" });
after(() => vite.close());
const { readLocalAiHistory } = await vite.ssrLoadModule("/src/chat-ai-history.ts");
const { captureUnread, currentUnread, unreadTarget } = await vite.ssrLoadModule("/src/unread-target.ts");

test("a local history read retries only the failed section and never mixes conversations", async () => {
  const calls = [];
  const result = await readLocalAiHistory("here", () => true, {
    prompts: async () => { calls.push("prompts"); return [{ conversation_id: "here" }, { conversation_id: "elsewhere" }]; },
    jobs: async () => { calls.push("jobs"); return []; },
    replies: async () => {
      if (calls.includes("replies")) { calls.push("retry"); return [{ conversation_id: "here" }]; }
      calls.push("replies");
      throw new Error("local read interrupted");
    },
  });
  assert.deepEqual(calls, ["prompts", "jobs", "replies", "retry"]);
  assert.equal(result.incomplete, false);
  assert.deepEqual(result.items, { prompts: [{ conversation_id: "here" }], jobs: [], replies: [{ conversation_id: "here" }] });
});

test("unavailable prompts leave local replies and active tasks intact", async () => {
  const record = { conversation_id: "here" };
  let attempts = 0;
  const result = await readLocalAiHistory("here", () => true, {
    prompts: async () => { attempts++; throw new Error("unavailable"); },
    jobs: async () => [record],
    replies: async () => [record],
  });
  assert.equal(attempts, 2);
  assert.equal(result.incomplete, true);
  assert.deepEqual(result.items, { prompts: [], jobs: [record], replies: [record] });
});

test("changing conversations cancels retry of a stale local read", async () => {
  let current = true;
  let attempts = 0;
  await readLocalAiHistory("old", () => current, {
    prompts: async () => { attempts++; await Promise.resolve(); current = false; throw new Error("stale"); },
    jobs: async () => [],
    replies: async () => [],
  });
  assert.equal(attempts, 1);
});

const msg = (seq, id, fields = {}) => ({ seq, sender: { id }, ...fields });
const entry = { read_through: 4, latest_seq: 20, unread: 5, latestAiSeq: 0 };

test("entry target ignores later arrivals, local drafts, self, hidden history gaps, withdrawals and expired messages", () => {
  const page = { has_more: false, items: [
    msg(21, "other"), msg(20, "a"), msg(18, "b"), msg(14, "b"), msg(11, "c"), msg(10, "d"),
    msg(9, "e", { pending: {} }), msg(8, "me"), msg(7, "f", { recalled: true }), msg(6, "g", { expired: "file" }),
    msg(4, "i"), msg(1, "j"), msg(-1, "k"),
  ] };
  const target = unreadTarget(page, entry, "me");
  assert.equal(target.first, 10);
  assert.deepEqual(target.portraits.map(user => user.id), ["a", "b", "c"]);
  assert.equal(target.count, 5);
  assert.equal(target.remaining, 0);
});

test("an incomplete page requests only older unread rows, stopping at the previous incoming read boundary", () => {
  const page = { has_more: true, items: [msg(20, "a"), msg(10, "b"), msg(3, "me")] };
  assert.equal(unreadTarget(page, entry, "me").remaining, 3);
  page.items.push(msg(6, "a", { recalled: true }), msg(4, "b"));
  const target = unreadTarget(page, entry, "me");
  assert.equal(target.first, 10);
  assert.equal(target.remaining, 0);
  assert.equal(target.count, 2);
  assert.equal(unreadTarget({ items: [msg(6, "a", { recalled: true })], has_more: false }, entry, "me").first, undefined);
});

test("a newly shared answer may sit behind previously read messages because it keeps the original time", () => {
  const snapshot = { read_through: 100, latest_seq: 102, unread: 2, latestAiSeq: 101 };
  const items = Array.from({ length: 59 }, (_, i) => msg(100 - i, "peer"));
  assert.equal(unreadTarget({ items, has_more: true }, { ...snapshot, latest_seq: 101, unread: 1 }, "me").remaining, 1);
  items.unshift(msg(102, "peer"));
  assert.equal(unreadTarget({ items, has_more: true }, snapshot, "me").remaining, 1);
  items.push(msg(101, "peer", { ai_provider: "open_ai" }));
  const target = unreadTarget({ items, has_more: true }, snapshot, "me");
  assert.equal(target.first, 101);
  assert.equal(target.remaining, 0);
});

test("a vanished last unread does not expand the whole history when another chat has newer AI replies", () => {
  const chat = { read_through: 2000, latest_seq: 2001, unread: 1 };
  const page = { has_more: true, items: [msg(2001, "peer"), msg(2000, "peer"), msg(1999, "me")] };
  const snapshot = captureUnread(chat, page, "me", 2201);
  const other = new Set([2000, 1999]);
  assert.equal(currentUnread(snapshot, page, other, other).unread, 1);
  const recalled = new Set([2001]);
  const filtered = currentUnread(snapshot, page, other, recalled);
  assert.equal(filtered.unread, 0);
  const older = { has_more: true, items: page.items.slice(1) };
  assert.equal(unreadTarget(older, filtered, "me").remaining, 0);
  assert.equal(currentUnread(snapshot, older, recalled, other).unread, 0);
});
