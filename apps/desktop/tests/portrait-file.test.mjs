import assert from "node:assert/strict";
import { access } from "node:fs/promises";
import { after, test } from "node:test";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { covers, defaultCover, defaultPortrait, femalePortraits, malePortraits, portraits } =
  await vite.ssrLoadModule("/src/avatar-face.tsx");
const { canViewFile, fileMark, splitFileName } = await vite.ssrLoadModule("/src/file-labels.ts");

test("portrait and cover choices resolve to distinct bundled assets", async () => {
  assert.equal(new Set(portraits).size, 24);
  assert.equal(malePortraits.length, 12);
  assert.equal(femalePortraits.length, 12);
  assert.deepEqual(new Set(portraits), new Set([...malePortraits, ...femalePortraits]));
  assert.equal(new Set(covers).size, 6);
  await Promise.all([...portraits, ...covers].map(url => access(new URL(url))));
});

test("a stable account ID draws from the declared group or the entire collection", () => {
  const ids = Array.from({ length: 1000 }, (_, index) => "sample-account-" + index);
  for (const [gender, choices] of [["male", malePortraits], ["female", femalePortraits], [null, portraits], [undefined, portraits]]) {
    assert.deepEqual(new Set(ids.map(id => defaultPortrait(id, gender))), new Set(choices));
  }
  assert.deepEqual(new Set(ids.map(defaultCover)), new Set(covers));
  for (const id of ids) {
    assert.equal(defaultPortrait(id, null), defaultPortrait(id));
    assert.equal(defaultPortrait(id, "male"), defaultPortrait(id, "male"));
  }
});

test("file icons preserve format identity and multi-part extensions", () => {
  for (const [name, result] of [
    ["介绍.PPTX", ["slides", "P"]], ["a.doc", ["word", "W"]], ["名单.XLSX", ["sheet", "X"]],
    ["Map.Pdf", ["pdf", "PDF"]], ["backup.tar.gz", ["archive", ""]], ["draft.blend", ["design", "3D"]],
  ]) assert.deepEqual(fileMark(name), result);
  assert.deepEqual(splitFileName("a.long.backup.tar.gz"), ["a.long.backup", ".tar.gz"]);
  assert.deepEqual(splitFileName(".config"), [".config", ""]);
});

test("only the final extension of the platform allowlist enables direct desktop opening", () => {
  for (const name of ["Report.PDF", "slides.pptx", "draft.DOCX", "list.xlsx", "backup.tar.gz"]) {
    assert.equal(canViewFile(name), true, name);
  }
  for (const name of [".pdf", "no-extension", "run.Js", "invoice.pdf.exe", "run.cmd", "link.URL", "shortcut.lnk", "macro.xlsm"]) {
    assert.equal(canViewFile(name), false, name);
  }
});
