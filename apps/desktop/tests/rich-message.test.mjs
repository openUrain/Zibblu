import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null }, appType: "custom" });
after(() => vite.close());
const { renderMessage, messageSummary, conversationSummary, safeWebUrl } = await vite.ssrLoadModule("/src/rich-markdown.ts");
const { ChatHistoryCache, historyVersion } = await vite.ssrLoadModule("/src/chat-history-cache.ts");

function walk(node, fn) {
  if (node) {
    fn(node);
    for (const child of node.children ?? []) walk(child, fn);
  }
}

function elements(tree, tag) {
  const found = [];
  walk(tree, node => { if (node.tagName === tag) found.push(node); });
  return found;
}

function text(tree) {
  const parts = [];
  walk(tree, node => { if (node.type === "text") parts.push(node.value); });
  return parts.join("");
}

test("linked source numbers require an unambiguous annotation and cannot modify cached chat text", () => {
  const key = {};
  const url = "https://example.org/report";
  const source = "山🌅[1]，再看【2】 [3]。";
  const plain = renderMessage(source, key);
  const cited = renderMessage(source, key, [{ url, marks: [[2,5],[8,11]] }]);
  assert.equal(text(cited), source);
  assert.deepEqual(elements(cited, "a").map(link => [text(link), link.properties.href]), [["[1]",url],["【2】",url]]);
  assert.equal(elements(plain, "a").length, 0);
  assert.equal(renderMessage(source, key), plain);
  assert.equal(messageSummary(source, key), source);
  const invalid = renderMessage(source, key, [
    { url, marks: [[2,5], [0,2], [8,12], [-1,4]] },
    { url: "https://example.net/", marks: [[2,5]] },
    { url: "javascript:hello", marks: [[8,11]] },
  ]);
  assert.equal(elements(invalid, "a").length, 0);
});

test("web annotations leave formulas, code and existing Markdown links alone", () => {
  const source = "`[1]` / [[1]](https://example.net/) / $[1]$ / **[[1]]**";
  const marks = [...source.matchAll(/\[1\]/g)].map(match => [match.index, match.index + 3]);
  marks[3] = [marks[3][0] - 1, marks[3][1] + 1];
  const cited = renderMessage(source, {}, [{ url: "https://example.org", marks }]);
  const links = elements(cited, "a");
  assert.deepEqual(links.map(link => link.properties.href), ["https://example.net/", "https://example.org/"]);
  assert.equal(text(links[1]), "[[1]]");
  assert.equal(elements(elements(cited,"code")[0],"a").length, 0);
});

test("the on-demand highlighter keeps code literal and falls back on large or unknown input", async () => {
  const { highlight } = await vite.ssrLoadModule("/src/code-highlighter.ts");
  const source = 'const example = "<img src=x onerror=example()>";';
  const highlighted = highlight("JS", source);
  assert.equal(text(highlighted), source);
  assert.ok(elements(highlighted, "span").length > 0);
  assert.equal(elements(highlighted, "img").length, 0);
  assert.deepEqual(highlighted.children, highlight("javascript", source).children);
  assert.equal(highlight("unknown-language", source), undefined);
  assert.equal(highlight("js", "a".repeat(8193)), undefined);
  assert.equal(text(highlight("js", "a".repeat(8192))), "a".repeat(8192));
});

test("math delimiters keep prices, escapes and code literal", () => {
  const source = [
    "价格 $5，我花了 $10；$8,$12；\\$3；`$y$`；`\\(z\\)`；\\\\(escaped\\\\)",
    "Inline $E=mc^2$ and \\(a^2+b^2=c^2\\). Price $5 and $x$.",
    "",
    "$$x^2$$",
    "",
    "$$",
    "y^2",
    "$$",
    "",
    "\\[",
    "\\frac{1}{2}",
    "\\]",
    "",
    "```math",
    "$x$ \\(a\\)",
    "```",
  ].join("\n");
  const tree = renderMessage(source);
  assert.equal(elements(tree, "math").length, 6);
  assert.equal(elements(tree, "span").filter(node => node.properties.className?.includes("rich-formula-block")).length, 3);
  assert.match(text(tree), /价格 \$5，我花了 \$10；\$8,\$12；\$3；\$y\$/);
  assert.ok(text(tree).includes("\\(escaped\\)"));
  assert.match(text(elements(tree, "pre")[0]), /\$x\$ \\\(a\\\)/);
});

test("GFM keeps line breaks, allows read-only tasks and never interprets raw HTML", () => {
  const tree = renderMessage([
    "one", "two", "", "# Heading", "", "- [x] done", "- [ ] next",
    "", "| A | B |", "| --- | --- |", "| **one** | ~~two~~ |", "",
    "<script>globalThis.unsafe = true</script>", "", "broken $\\notACommand$ still here",
    "Blocked $\\includegraphics{https://example.com/image.png}$",
  ].join("\n"));
  assert.ok(elements(tree, "br").length >= 1);
  assert.equal(elements(tree, "table").length, 1);
  assert.equal(elements(tree, "strong").length, 1);
  assert.equal(elements(tree, "del").length, 1);
  assert.deepEqual(elements(tree, "input").map(node => [node.properties.disabled, node.properties.checked]), [[true, true], [true, false]]);
  assert.equal(elements(tree, "script").length, 0);
  assert.equal(elements(tree, "img").length, 0);
  assert.ok(text(tree).includes("<script>globalThis.unsafe = true</script>"));
  assert.ok(text(tree).includes("broken \\notACommand still here"));

  const emphasis = renderMessage("*斜体* _italic_ ***粗斜体*** ___bold italic___ **粗体**");
  assert.equal(elements(emphasis, "em").length, 4);
  assert.equal(elements(emphasis, "strong").length, 3);
});

test("summaries use source text without rendered content or truncated destinations", () => {
  assert.equal(messageSummary("# Heading\n\n**A** ![diagram](https://example.com/p.png) $x^2$"), "Heading A diagram x^2");
  assert.equal(conversationSummary("![diagram](https://example.com/" + "x".repeat(69)), "diagram");
  assert.equal(messageSummary("界".repeat(145)), "界".repeat(140) + "…");
  for (const unsafe of ["javascript:alert(1)", "file:///test", "data:image/png;base64,AB", "//example.com/a", "HTTPS://user@example.com/"]) {
    assert.equal(safeWebUrl(unsafe), undefined);
  }
  assert.equal(safeWebUrl("https://example.com/path?q=a#b"), "https://example.com/path?q=a#b");
});

test("normal rendering is cached by record and content; complex inputs fall back locally", () => {
  const record = {};
  assert.strictEqual(renderMessage("**v1**", record), renderMessage("**v1**", record));
  assert.notStrictEqual(renderMessage("**v1**", record), renderMessage("**v2**", record));
  assert.notStrictEqual(renderMessage("**private**"), renderMessage("**private**"));
  assert.equal(renderMessage("plain\ntext"), null);
  assert.equal(renderMessage("> ".repeat(48) + "nested"), null);
  assert.equal(renderMessage("|" + " h |".repeat(48) + "\n|" + " --- |".repeat(48) + "\n" + "| x |\n".repeat(40)), null);
});

test("reopening a mixed chat never seeds old media after an update, a new message or a group rejoin", () => {
  const history = new ChatHistoryCache();
  const chat = { latest_seq: 72, preview_seq: 72, joined_after: 2 };
  const version = historyVersion(1, chat);
  const items = Array.from({ length: 70 }, (_, i) => ({ seq: 72 - i, text: null, attachment: { id: String(i) } }));
  history.save("room", version, { items, has_more: false });
  assert.deepEqual(history.get("room", version), { items: items.slice(0, 60), has_more: true });
  assert.equal(history.get("room", historyVersion(2, chat)), undefined);
  assert.equal(history.get("room", historyVersion(1, { ...chat, latest_seq: 73 })), undefined);
  assert.equal(history.get("room", historyVersion(1, { ...chat, joined_after: 40 })), undefined);
  assert.equal(history.get("room", historyVersion(1, { ...chat, preview_seq: 74 })), undefined);
  history.retain(new Set(["other"]));
  assert.equal(history.get("room", version), undefined);
  history.save("room", version, { items, has_more: false });
  history.discard("room");
  assert.equal(history.get("room", version), undefined);
});

test("history refresh reuses unchanged rendering by conversation, sequence and source", () => {
  const history = new ChatHistoryCache();
  const previous = { seq: 1, text: "**source**" };
  const refreshed = { ...previous };
  history.save("first", "1/1/", { items: [previous], has_more: false });
  const tree = renderMessage(previous.text, previous);
  history.save("first", "2/1/", { items: [refreshed], has_more: false });
  assert.strictEqual(renderMessage(refreshed.text, refreshed), tree);
  const updated = { ...refreshed, text: "*edited*" };
  history.save("first", "3/1/", { items: [updated], has_more: false });
  assert.notStrictEqual(renderMessage(updated.text, updated), tree);
  const other = { ...refreshed };
  history.save("second", "1/1/", { items: [other], has_more: false });
  assert.notStrictEqual(renderMessage(other.text, other), tree);
});
