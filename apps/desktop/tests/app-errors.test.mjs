import assert from "node:assert/strict";
import test from "node:test";
import { chineseErrorMessage, englishErrorMessage } from "../src/app-errors.ts";

test("keeps save replacement recovery instructions in Chinese", () => {
  assert.equal(
    chineseErrorMessage("The destination changed. Choose the save location and confirm replacement again."),
    "目标文件已变更，请重选位置并确认覆盖。",
  );
  assert.match(
    chineseErrorMessage("The save destination already exists. Choose the location again to confirm replacement."),
    /已有同名文件，请重选位置并确认覆盖/,
  );
});

test("preserves unmapped diagnostic details", () => {
  const diagnostic = "The server needs a newer client. Update and retry.";
  assert.equal(chineseErrorMessage(diagnostic), diagnostic);
});

test("AI failures use only the status, even for older jobs that saved provider details", () => {
  const prefix = "The AI provider rejected the request (HTTP ";
  for (const [status, english, chinese] of [
    [401, /openUrain Account/, /openUrain 账号/], [403, /access/, /权限/], [404, /model/, /模型/],
    [413, /less/, /太多/], [429, /limit/, /上限/], [502, /unavailable/, /暂时不可用/],
    [400, /declined/, /未接受/],
  ]) {
    const current = prefix + status + ")";
    const old = prefix + status + " Reason): echoed private text";
    for (const [format, expected] of [[chineseErrorMessage, chinese], [englishErrorMessage, english]]) {
      assert.equal(format(current), format(old));
      assert.match(format(old), expected);
      assert.doesNotMatch(format(old), /HTTP|echoed private text/);
    }
  }
});

test("login and model settings describe the action in both languages", () => {
  for (const [key, zh, en] of [
    ["Use Add server before signing in.", /登录前/, /before signing in/],
    ["Malformed model tool call", /检索/, /Search/],
    ["That mention name is already in use", /助理名/, /assistant name/],
    ["Enter a prompt of up to 8 KiB", /分开提问/, /question/],
  ]) {
    assert.match(chineseErrorMessage(key), zh);
    assert.match(englishErrorMessage(key), en);
  }
});

test("technical failures omit native implementation details in both languages", () => {
  for (const msg of [
    "runtime error: failed to send message to the webview",
    "error returned from database: SQLITE_BUSY",
    "The file is missing at example.txt (os error 2)",
    "failed to deserialize the IPC reply",
  ]) {
    const zh = chineseErrorMessage(msg);
    const en = englishErrorMessage(msg);
    assert.match(zh, /[\u4e00-\u9fff]/);
    assert.notEqual(en, msg);
    assert.doesNotMatch(zh + en, /IPC|example\.txt|os error|SQLITE|webview/i);
  }
});
